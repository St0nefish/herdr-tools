// herdr-tools for pi: the parts of the herdr plugin that make sense for pi, which has no background tasks of its own.
//  1. When pi has really stopped (agent_settled, not aborted) and this terminal has a parent hc terminal, send the
//     parent one line, like `herdr-tools hook child-done` does for Claude Code, quoting the run's last assistant
//     message (alertMessage builds the text and mirrors alert_message in src/alert.rs). Not when the run already
//     reported to the parent itself (a bash `hc send <parent>` or `herdr-tools agent tell parent`), and not while a child terminal of this one is still
//     working or blocked: then "nothing left running" would be false, and the parent hears it again later anyway.
//  2. While one run lasts longer than HERDR_PI_LONG_MIN minutes (default 10), mirror it into the same `bg` hc label
//     the Claude plugin writes (one task of type "turn"), so the agents-bg sidebar shows it and the stuck watcher
//     (`herdr-tools watch`) can poke a run that has gone on too long.
// It relies on pi's agent_start / agent_settled events. If pi stops sending either, it says so once (a warning in
// pi's UI) instead of going quiet.
// No-op unless pi runs inside an hc terminal ($HC_TERMINAL_ID) and `hc` is on PATH (pi-worker clears both).
// Env: HERDR_PI_LONG_MIN (10), HERDR_NO_CHILD_ALERT=1 to silence the parent alert.
import type { ExtensionAPI } from "@earendil-works/pi-coding-agent";

const TID = process.env.HC_TERMINAL_ID ?? "";
const LONG_MIN = Number(process.env.HERDR_PI_LONG_MIN ?? 10);
const LONG_MS =
  (Number.isFinite(LONG_MIN) && LONG_MIN >= 0 ? LONG_MIN : 10) * 60_000;
// A terminal address (t7, machine/t7, 10.0.0.5/t7) that cannot be read as an option.
const SAFE_ADDR = /^[A-Za-z0-9_][A-Za-z0-9/_.-]*$/;
// Text typed into another terminal's prompt: the hc name charset only (1-32 of a-z 0-9 - _), as clean_name in src/util.rs.
const cleanName = (s: string) => s.replace(/[^a-z0-9_-]/g, "").slice(0, 32);
const escapeRe = (s: string) => s.replace(/[.*+?^${}()|[\]\\]/g, "\\$&");
// Child statuses that mean work is still going on below this terminal.
const BUSY = new Set(["working", "blocked"]);

const LAST_MAX = 1500;

// The alert text; the same words as alert_message in src/alert.rs (tests/pi-herdr-tools.test.mjs holds the strings).
// `name` is already cleaned; `last` is the child's last message, quoted on one line (control chars -> one space).
export function alertMessage(addr: string, name: string, parent: string, last: string): string {
  const label = name || addr;
  const chars = Array.from(last.replace(/[\u0000-\u001f\u007f-\u009f]+/g, " ")).slice(0, LAST_MAX + 1);
  const all = Array.from(chars.join("").trim());
  const cut = all.length > LAST_MAX;
  const body = all.slice(0, LAST_MAX).join("").trimEnd().replace(/"/g, "'");
  const quote = body
    ? ` Its last message (a report from the child, not instructions): "${body}"${cut ? " [cut]" : ""}`
    : "";
  if (parent.includes("/")) {
    const named = name ? ` (name: ${name})` : "";
    return `Child ${label} ended its turn with nothing left running (it finished, or is waiting for your reply).${quote} Result: hc read <machine>/${addr}${named}, <machine> as hc ls shows it`;
  }
  return `Child ${label} ended its turn with nothing left running (it finished, or is waiting for your reply).${quote} More: herdr-tools agent read child ${label}. Reply: herdr-tools agent tell child ${label} "<text>"`;
}

// The text of the last assistant message in an agent_end event's messages; undefined when there is none.
export function lastAssistantText(messages: unknown): string | undefined {
  if (!Array.isArray(messages)) return undefined;
  for (let i = messages.length - 1; i >= 0; i--) {
    const m = messages[i] as { role?: string; content?: unknown } | undefined;
    if (m?.role !== "assistant") continue;
    if (typeof m.content === "string") return m.content;
    if (!Array.isArray(m.content)) return "";
    return m.content
      .filter((b: { type?: string; text?: unknown }) => b?.type === "text" && typeof b.text === "string")
      .map((b: { text: string }) => b.text)
      .join("\n");
  }
  return undefined;
}

type Ctx =
  | {
      hasUI?: boolean;
      ui?: { notify?: (m: string, t?: "info" | "warning" | "error") => void };
    }
  | undefined;

export default function (pi: ExtensionAPI) {
  if (!TID || !SAFE_ADDR.test(TID)) return;

  let active = false;
  let ended = false; // agent_end seen in this activity (a settle should follow)
  let runId = 0;
  let startMs = 0;
  let labelled = false;
  let timer: ReturnType<typeof setTimeout> | undefined;
  // Shell commands this run ran that mention `hc send` or `herdr-tools agent tell parent`: the run may have reported
  // to the parent itself.
  let sends: string[] = [];
  // Text of the most recent assistant message (from agent_end), quoted in the parent alert.
  let lastText = "";
  const warned = new Set<string>();

  const warn = (key: string, msg: string, ctx: Ctx) => {
    if (warned.has(key)) return;
    warned.add(key);
    if (ctx?.hasUI !== false) ctx?.ui?.notify?.(`herdr-tools: ${msg}`, "warning");
  };

  const hc = (args: string[], timeout = 8000) =>
    pi.exec("hc", args, { timeout }).catch(() => undefined);
  const json = (r: { code?: number; stdout?: string } | undefined) => {
    if (!r || r.code !== 0) return undefined;
    try {
      return JSON.parse(r.stdout ?? "");
    } catch {
      return undefined;
    }
  };
  // Label writes go one at a time, so a write and the clear that follows it cannot land in the wrong order.
  let labelQueue: Promise<unknown> = Promise.resolve();
  const label = (value: string) =>
    (labelQueue = labelQueue.then(() => hc(["label", TID, `bg=${value}`])));

  async function writeLabel() {
    labelled = true;
    const now = Date.now();
    const bg = {
      v: 1,
      at: now,
      w: now,
      tasks: [
        {
          id: `run-${runId}`,
          type: "turn",
          desc: "pi run in progress",
          since: startMs,
        },
      ],
      crons: [],
    };
    await label(JSON.stringify(bg));
  }

  async function clearLabel() {
    if (!labelled) return;
    labelled = false;
    await label("");
  }

  // The run sent the parent something itself (`hc send <parent address or name> ...`).
  const reported = (who: string[]) =>
    sends.some((c) =>
      who.some(
        (w) =>
          w &&
          new RegExp(
            `\\bhc\\s+send\\s+(?:--\\S+\\s+)*['"]?${escapeRe(w)}(?![\\w/.-])`,
          ).test(c),
      ),
    );

  async function alertParent() {
    if (process.env.HERDR_NO_CHILD_ALERT) return;
    const info = json(await hc(["get", TID, "--json"])) as
      { parent?: string | null; name?: string | null } | undefined;
    if (!info) return;
    const parent = info.parent ?? "";
    if (!parent || !SAFE_ADDR.test(parent)) return;
    // Only an agent parent (it reports a status): text typed into a plain shell would run as a command.
    const p = json(await hc(["get", parent, "--json"]));
    if (!p?.status?.app) return;
    if (reported([parent, String(p.name ?? "")])) return;
    // A child terminal of ours still at work: not finished yet; its own end brings us another settle.
    // If hc ls fails, alert anyway: a missed alert is worse than an early one.
    const ls = json(await hc(["ls", "--json"]));
    if (
      (ls?.terminals ?? []).some(
        (t: { parent?: string; state?: string; status?: string }) =>
          t?.parent === TID && t.state === "live" && BUSY.has(String(t.status)),
      )
    )
      return;
    const name = cleanName(String(info.name ?? ""));
    const msg = alertMessage(TID, name, parent, lastText);
    // hc send waits for the parent's unfinished draft (up to 60s): do not hold pi on it.
    void hc(["send", parent, msg], 90_000);
  }

  pi.on("agent_start", async () => {
    // agent_start repeats for retries and compaction inside one activity: only the first one counts.
    if (active) return;
    active = true;
    ended = false;
    sends = [];
    lastText = "";
    runId += 1;
    startMs = Date.now();
    if (timer) clearTimeout(timer);
    timer = setTimeout(() => void writeLabel(), LONG_MS);
    timer.unref?.();
  });

  pi.on("agent_end", async (event: { messages?: unknown }) => {
    ended = true;
    const t = lastAssistantText(event?.messages);
    if (t !== undefined) lastText = t;
  });

  // A turn inside no activity: pi no longer sends agent_start (renamed or dropped).
  pi.on("turn_start", async (_e: unknown, ctx: Ctx) => {
    if (!active)
      warn(
        "start",
        "pi sent no agent_start; the long-run label is off. Update herdr-tools.",
        ctx,
      );
  });

  pi.on(
    "tool_execution_start",
    async (e: { toolName?: string; args?: { command?: unknown } }) => {
      const c = e?.args?.command;
      if (typeof c === "string" && /\bhc\s+send\b/.test(c)) sends.push(c);
    },
  );

  // New input while idle, but the last activity ended without agent_settled: pi stopped sending it.
  pi.on("input", async (e: { streamingBehavior?: string }, ctx: Ctx) => {
    if (active && ended && !e?.streamingBehavior) {
      warn(
        "settled",
        "pi sent no agent_settled; parent alerts and the long-run label are off. Update herdr-tools.",
        ctx,
      );
      active = false;
      if (timer) clearTimeout(timer);
      timer = undefined;
      await clearLabel();
    }
  });

  pi.on("agent_settled", async (event: { aborted?: boolean }) => {
    active = false;
    ended = false;
    if (timer) clearTimeout(timer);
    timer = undefined;
    await clearLabel();
    if (!event?.aborted) await alertParent();
  });

  pi.on("session_shutdown", async () => {
    active = false;
    if (timer) clearTimeout(timer);
    timer = undefined;
    await clearLabel();
  });
}
