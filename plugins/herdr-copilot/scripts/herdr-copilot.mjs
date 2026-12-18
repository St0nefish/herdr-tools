// herdr-copilot.mjs: the herdr hooks for GitHub Copilot CLI. One script, the event name as its argument.
//
// Copilot's agentStop payload carries no inventory of background work (Claude Code's Stop does), so this keeps a
// ledger per hc terminal from the events that start and end work, and writes the same `bg` label the Claude plugin
// writes (contract: plugins/herdr/README.md) when the main agent stops or when work ends while it is idle:
//   postToolUse bash|powershell, toolArgs.mode "async"   -> add shell <shellId> (id read from the tool result)
//   notification shell_completed|shell_detached_completed -> remove that shell ("(shellId: N)" in the message)
//   postToolUse stop_bash|stop_powershell|stop_agent      -> remove toolArgs.shellId / the agent id
//   subagentStart / subagentStop                          -> add / remove agent <agentId> (and its own shells)
//   postToolUseFailure task                               -> a failed subagent sends no stop: remove the newest one
//   agentStop (main agent only)                           -> write the label; if nothing is left, alert the parent
//   sessionStart / sessionEnd                             -> reset / remove label and ledger
// Entries older than HERDR_COPILOT_TTL_H (6) hours are dropped (a shell killed without a notification leaks till then).
// A subagent's own turns arrive as agentStop/userPromptSubmitted with its agentId as sessionId: ignored.
//
// Copilot hooks block the session, so this stays fast: one lock, one `hc label`; the parent alert (several hc calls
// and an `hc send` that can wait a minute) runs in a detached copy of this script.
// Never fails the session: exit 0, no output. Env: HC_TERMINAL_ID (required), HERDR_BG_HC, HERDR_NO_CHILD_ALERT=1,
// HERDR_BG_SHOW_COMMAND=1, HERDR_COPILOT_TTL_H, HERDR_COPILOT_CAPTURE=<file> (append every payload: debugging only,
// payloads hold prompts and tool output), HERDR_CHILD_DONE_SYNC=1 and HERDR_BG_NOW_MS (tests).
import fs from "node:fs";
import path from "node:path";
import { fileURLToPath } from "node:url";
import {
  SAFE_ADDR, alertTarget, buildBg, claimOnce, clip, deliver, hc, hcProgram, isObj, kitPaths, mentionsHcSend, nowMs,
  parseJson, readJson, readStdin, sentTo, setDrift, spawnDetached, withLock, writeJsonAtomic,
} from "../lib/herdr-lib.mjs";

const env = process.env;
const SELF = fileURLToPath(import.meta.url);
const SHELL_TOOLS = new Set(["bash", "powershell"]);
const MAX_SENDS = 20;

const ledgerFile = (tid) =>
  path.join(env.COPILOT_PLUGIN_DATA || kitPaths({ env }).copilot, `ledger-${tid.replace(/[^A-Za-z0-9_-]/g, "_")}.json`);

const fresh = (main = null) => ({ v: 1, main, turn: 0, idle: false, at: 0, sends: [], shells: {}, agents: {}, subs: [] });

function load(tid) {
  const l = readJson(ledgerFile(tid));
  if (!isObj(l) || l.v !== 1) return fresh();
  for (const k of ["shells", "agents"]) if (!isObj(l[k])) l[k] = {};
  for (const k of ["sends", "subs"]) if (!Array.isArray(l[k])) l[k] = [];
  return l;
}

const objArgs = (a) => (isObj(a) ? a : typeof a === "string" ? (parseJson(a) ?? {}) : {});
// toolResult arrives as a JSON string ({"resultType":..,"textResultForLlm":..}) in Copilot 1.0.124; accept an object too.
function resultText(r) {
  const o = typeof r === "string" ? (parseJson(r) ?? r) : r;
  return isObj(o) ? String(o.textResultForLlm ?? o.text ?? "") : typeof o === "string" ? o : "";
}
const shellIdIn = (s) => /shellId:\s*([A-Za-z0-9_-]+)/.exec(String(s ?? ""))?.[1];

function descOf(args, fallback) {
  const d = typeof args.description === "string" && args.description ? args.description : null;
  if (d) return clip(d);
  if (env.HERDR_BG_SHOW_COMMAND === "1" && typeof args.command === "string") return clip(args.command);
  return fallback;
}

export function labelValue(l, now) {
  const tasks = [
    ...Object.entries(l.shells).map(([id, s]) => ({ id: `shell-${id}`, type: "shell", desc: s.desc || "background shell", since: s.since })),
    ...Object.entries(l.agents).map(([id, a]) => ({
      id,
      type: "subagent",
      desc: a.desc || a.type || "subagent",
      ...(a.type ? { agent_type: a.type } : {}),
      since: a.since,
    })),
  ].sort((x, y) => x.since - y.since);
  return buildBg({ tasks, crons: [], at: l.at || 0, w: now });
}

const empty = (l) => !Object.keys(l.shells).length && !Object.keys(l.agents).length;

// Is this payload from a subagent rather than the main agent?
function fromSubagent(l, p) {
  if (p.agentId || p.parentAgentId || p.agent_id || p.parent_agent_id) return true;
  const sid = p.sessionId;
  return typeof sid === "string" && (sid in l.agents || l.subs.includes(sid));
}

async function handle(event, p, tid) {
  const now = nowMs(env);
  const ttl = (Number(env.HERDR_COPILOT_TTL_H) > 0 ? Number(env.HERDR_COPILOT_TTL_H) : 6) * 3600000;
  let alertKey = null;
  let drift = null;
  const file = ledgerFile(tid);

  await withLock(`copilot-${tid}`, async () => {
    let l = load(tid);
    let label = false; // rewrite the label after this event
    let clear = false;
    const sub = fromSubagent(l, p);
    const sid = typeof p.sessionId === "string" ? p.sessionId : null;
    const isMain = !sub && (l.main === null || sid === null || sid === l.main);

    switch (event) {
      case "sessionStart":
        if (sub) break;
        l = fresh(sid);
        clear = true;
        break;
      case "userPromptSubmitted":
        if (!isMain) break;
        if (l.main === null) l.main = sid;
        l.turn += 1;
        l.sends = [];
        l.idle = false;
        break;
      case "postToolUse":
      case "postToolUseFailure": {
        const tool = String(p.toolName ?? "");
        const args = objArgs(p.toolArgs);
        if (SHELL_TOOLS.has(tool)) {
          if (mentionsHcSend(args.command) && l.sends.length < MAX_SENDS) l.sends.push(String(args.command).slice(0, 2000));
          if (event === "postToolUse" && args.mode === "async") {
            const id = shellIdIn(resultText(p.toolResult));
            if (id) {
              const owner = typeof (p.agentId ?? p.agent_id) === "string" ? (p.agentId ?? p.agent_id) : null;
              l.shells[id] = { since: now, detach: Boolean(args.detach), owner, desc: descOf(args, args.detach ? "detached shell" : "background shell") };
              if (l.idle) label = true;
            } else drift = { at: Date.now(), event, missing: ["shellId in toolResult"], note: "Copilot async shell result has no shellId" };
          }
        } else if (/^stop_(bash|powershell)$/.test(tool)) {
          const id = args.shellId ?? args.shell_id;
          if (id !== undefined && String(id) in l.shells) {
            delete l.shells[String(id)];
            if (l.idle) label = true;
          }
        } else if (tool === "stop_agent") {
          const id = args.agent_id ?? args.agentId ?? args.id;
          if (typeof id === "string" && id in l.agents) {
            delete l.agents[id];
            if (l.idle) label = true;
          }
        } else if (tool === "task" && event === "postToolUseFailure") {
          // A subagent that failed sends no subagentStop. Its id is not in this payload: drop the newest agent.
          const newest = Object.entries(l.agents).sort((x, y) => y[1].since - x[1].since)[0];
          if (newest) {
            delete l.agents[newest[0]];
            if (l.idle) label = true;
          }
        }
        break;
      }
      case "notification": {
        const type = String(p.notification_type ?? p.notificationType ?? "");
        if (/^shell_.*completed$/.test(type)) {
          const id = shellIdIn(p.message);
          if (id !== undefined) {
            delete l.shells[id];
            if (l.idle) label = true;
          } else drift = { at: Date.now(), event, missing: ["shellId in message"], note: `Copilot ${type} notification has no shellId` };
        }
        break;
      }
      case "subagentStart": {
        const id = p.agentId ?? p.agent_id;
        if (typeof id !== "string" || !id) break;
        const type = typeof (p.agentType ?? p.agent_type) === "string" ? (p.agentType ?? p.agent_type) : "";
        const desc = [p.agentDescription, p.description, p.agentName, p.agentDisplayName].find((x) => typeof x === "string" && x);
        l.agents[id] = { since: now, type, desc: desc ? clip(desc) : "" };
        l.subs = [...l.subs.filter((x) => x !== id), id].slice(-50);
        break;
      }
      case "subagentStop": {
        const id = p.agentId ?? p.agent_id;
        if (typeof id === "string" && id in l.agents) {
          delete l.agents[id];
          if (l.idle) label = true;
        }
        // A finished subagent's own async shells: no completion notification is promised for them. Drop them
        // rather than hold the parent alert until the TTL.
        for (const [sh, e] of Object.entries(l.shells)) {
          if (typeof id === "string" && e?.owner === id) {
            delete l.shells[sh];
            if (l.idle) label = true;
          }
        }
        break;
      }
      case "agentStop":
        if (!isMain) break;
        if (l.main === null) l.main = sid;
        l.idle = true;
        l.at = now;
        label = true;
        break;
      case "sessionEnd":
        if (!isMain) break;
        try {
          fs.rmSync(file, { force: true });
        } catch {}
        await hc(["label", tid, "bg="], { timeout: 2000 });
        return;
      default:
        return;
    }

    // Leaked entries (a shell killed without a notification, a subagent that never stopped).
    for (const k of ["shells", "agents"]) {
      for (const [id, e] of Object.entries(l[k])) {
        if (!isObj(e) || typeof e.since !== "number" || now - e.since > ttl) {
          delete l[k][id];
          if (l.idle) label = true;
        }
      }
    }
    try {
      writeJsonAtomic(file, l);
    } catch {}
    if (clear) await hc(["label", tid, "bg="], { timeout: 2000 });
    else if (label) await hc(["label", tid, `bg=${labelValue(l, now)}`], { timeout: 2000 });
    if (event === "agentStop" && empty(l)) alertKey = `${l.main ?? ""}:${l.turn}`;
    // Copilot kills a hook after its timeoutSec (5): wait for the lock at most 2.5 s.
  }, { waitMs: 2500, staleMs: 8000, env });

  if (drift) await setDrift("copilot", drift, { env });
  if (alertKey && !env.HERDR_NO_CHILD_ALERT) {
    if (env.HERDR_CHILD_DONE_SYNC) await alert(tid, alertKey);
    else spawnDetached({ file: process.execPath, pre: [SELF] }, ["alert", alertKey], env);
  }
}

// The parent alert, run detached: only if the turn that stopped is still the latest and nothing started since.
async function alert(tid, key) {
  const l = load(tid);
  if (!l.idle || !empty(l) || `${l.main ?? ""}:${l.turn}` !== key) return;
  const target = await alertTarget(tid, { env, reported: (who) => sentTo(l.sends, who) });
  if (!target) return;
  if (!(await claimOnce(`copilot:${tid}`, key, { env }))) return;
  await deliver(target.parent, target.msg, { env, wait: true });
}

async function main() {
  const event = process.argv[2] ?? "";
  const tid = env.HC_TERMINAL_ID;
  if (event === "alert") {
    if (tid && SAFE_ADDR.test(tid) && hcProgram(env)) await alert(tid, process.argv[3] ?? "");
    return;
  }
  const raw = readStdin();
  if (env.HERDR_COPILOT_CAPTURE) {
    const info = { tid: tid ?? null, hc: Boolean(hcProgram(env)), root: env.COPILOT_PLUGIN_ROOT ?? null, data: env.COPILOT_PLUGIN_DATA ?? null };
    try {
      fs.appendFileSync(env.HERDR_COPILOT_CAPTURE, `${JSON.stringify({ event, at: Date.now(), info, payload: parseJson(raw) ?? raw })}\n`, { mode: 0o600 });
    } catch {}
  }
  if (!tid || !SAFE_ADDR.test(tid) || !hcProgram(env)) return;
  const p = parseJson(raw);
  if (!isObj(p)) return;
  await handle(event, p, tid);
}

if (process.argv[1] && path.resolve(process.argv[1]) === path.resolve(SELF)) {
  main().catch(() => {}).finally(() => process.exit(0));
}
