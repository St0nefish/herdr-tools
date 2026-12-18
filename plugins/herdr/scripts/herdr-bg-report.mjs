// herdr-bg-report.mjs: mirror Claude Code background work into the hc terminal label `bg`.
// Hook events: Stop, SubagentStop (write the label), SessionEnd (remove it). Never fails the session: exit 0, no output.
// Env: HC_TERMINAL_ID (required), HERDR_BG_HC (hc program, default hc), HERDR_BG_SHOW_COMMAND=1 (a task with no
// description shows its command line), HERDR_BG_NOW_MS (clock, tests only).
import {
  SAFE_ADDR, buildBg, clip, hc, hcJson, hcProgram, isObj, nowMs, parseJson, readStdin, setDrift, tostr, withLock,
} from "../lib/herdr-lib.mjs";

const env = process.env;

// Description shown for a task: its description, else its name. The command line only on request: it can carry
// tokens (curl -H "Authorization: ..."), and the label is drawn in the sidebar and copied into pokes.
function descOf(t) {
  const pick = (...vals) => vals.find((v) => v !== undefined && v !== null && v !== false);
  const d =
    env.HERDR_BG_SHOW_COMMAND === "1"
      ? pick(t.description, t.command, t.name, "")
      : pick(t.description, t.name, `background ${tostr(pick(t.type, "task"))}`);
  return clip(tostr(d));
}

async function main() {
  const tid = env.HC_TERMINAL_ID;
  if (!tid || !SAFE_ADDR.test(tid) || !hcProgram(env)) return;
  const input = parseJson(readStdin());
  if (!isObj(input)) return;
  const event = input.hook_event_name;

  if (event === "SessionEnd") {
    // Synchronous hook with a 1.5 s budget: remove the label before the session is gone.
    await hc(["label", tid, "bg="], { timeout: 1200 });
    return;
  }
  if (event !== "Stop" && event !== "SubagentStop") return;

  // A payload without the arrays is not "nothing running": Claude Code changed. Leave the label alone and say so.
  const missing = ["background_tasks", "session_crons"].filter((k) => input[k] === undefined || input[k] === null);
  if (missing.length) {
    await setDrift("claude", { at: Date.now(), event, missing, note: "Claude Code hook payload lacks these fields" });
    return;
  }
  await setDrift("claude", null);

  const now = nowMs(env);
  // Stop and SubagentStop run async and can overlap: hold a per-terminal lock across read and write, and never
  // replace a snapshot taken later than this one (`w` up to a minute ahead; more is clock trouble).
  await withLock(`bg-${tid}`, async () => {
    const cur = await hcJson(["get", tid, "--json"], { timeout: 4000 });
    const raw = isObj(cur) && isObj(cur.labels) ? cur.labels.bg : undefined;
    const parsed = typeof raw === "string" ? parseJson(raw) : undefined;
    const prev = isObj(parsed) ? parsed : {};
    const pw = prev.w !== undefined && prev.w !== null && prev.w !== false ? prev.w : prev.at;
    if (typeof pw === "number" && pw > now && pw - now < 60000) return;

    // `at` means "the last turn ended here". A SubagentStop can come mid-turn, so it keeps the previous `at`.
    const at = event === "SubagentStop" ? (typeof prev.at === "number" ? Math.floor(prev.at) : 0) : now;

    const seen = new Map();
    for (const t of Array.isArray(prev.tasks) ? prev.tasks : []) {
      if (isObj(t) && t.id !== undefined && t.id !== null) seen.set(tostr(t.id), t.since);
    }
    const objs = (a) => (Array.isArray(a) ? a.filter(isObj) : []);
    const tasks = objs(input.background_tasks).map((t) => {
      const id = tostr(t.id ?? null);
      const since = seen.get(id);
      const task = { id, type: tostr(t.type === undefined || t.type === null || t.type === false ? "unknown" : t.type), desc: descOf(t) };
      if (t.agent_type !== undefined && t.agent_type !== null) task.agent_type = t.agent_type;
      task.since = typeof since === "number" ? since : now;
      return task;
    });
    const crons = objs(input.session_crons).map((c) => ({
      id: tostr(c.id ?? null),
      schedule: c.schedule ?? null,
      recurring: c.recurring === undefined || c.recurring === null || c.recurring === false ? false : c.recurring,
    }));
    const value = buildBg({ tasks, crons, at, w: now });
    await hc(["label", tid, `bg=${value}`], { timeout: 4000 });
  });
}

main().catch(() => {}).finally(() => process.exit(0));
