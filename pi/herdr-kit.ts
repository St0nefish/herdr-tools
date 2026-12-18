// herdr-kit for pi: the parts of the herdr plugin that make sense for pi, which has no background tasks of its own.
//  1. When pi has really stopped (agent_settled, not aborted) and this terminal has a parent hc terminal, send the
//     parent one line, like plugins/herdr/scripts/herdr-child-done.sh does for Claude Code.
//  2. While one run lasts longer than HERDR_PI_LONG_MIN minutes (default 10), mirror it into the same `bg` hc label
//     the Claude plugin writes (one task of type "turn"), so the agents-bg sidebar shows it and the stuck watcher
//     (plugins/herdr/scripts/herdr-stuck-watch.sh) can poke a run that has gone on too long.
// No-op unless pi runs inside an hc terminal ($HC_TERMINAL_ID) and `hc` is on PATH (pi-worker clears both).
// Env: HERDR_PI_LONG_MIN (10), HERDR_NO_CHILD_ALERT=1 to silence the parent alert.
import type { ExtensionAPI } from "@earendil-works/pi-coding-agent";

const TID = process.env.HC_TERMINAL_ID ?? "";
const LONG_MIN = Number(process.env.HERDR_PI_LONG_MIN ?? 10);
const LONG_MS = (Number.isFinite(LONG_MIN) && LONG_MIN >= 0 ? LONG_MIN : 10) * 60_000;
// A terminal address (t7, machine/t7, 10.0.0.5/t7) that cannot be read as an option.
const SAFE_ADDR = /^[A-Za-z0-9_][A-Za-z0-9/_.-]*$/;
// Text typed into another terminal's prompt: the hc name charset only (1-32 of a-z 0-9 - _), as herdr-child-done.sh.
const cleanName = (s: string) => s.replace(/[^a-z0-9_-]/g, "").slice(0, 32);

export default function (pi: ExtensionAPI) {
  if (!TID || !SAFE_ADDR.test(TID)) return;

  let active = false;
  let runId = 0;
  let startMs = 0;
  let labelled = false;
  let timer: ReturnType<typeof setTimeout> | undefined;

  const hc = (args: string[], timeout = 8000) =>
    pi.exec("hc", args, { timeout }).catch(() => undefined);
  // Label writes go one at a time, so a write and the clear that follows it cannot land in the wrong order.
  let labelQueue: Promise<unknown> = Promise.resolve();
  const label = (value: string) => (labelQueue = labelQueue.then(() => hc(["label", TID, `bg=${value}`])));

  async function writeLabel() {
    labelled = true;
    const bg = {
      v: 1,
      at: Date.now(),
      tasks: [{ id: `run-${runId}`, type: "turn", desc: "pi run in progress", since: startMs }],
      crons: [],
    };
    await label(JSON.stringify(bg));
  }

  async function clearLabel() {
    if (!labelled) return;
    labelled = false;
    await label("");
  }

  async function alertParent() {
    if (process.env.HERDR_NO_CHILD_ALERT) return;
    const r = await hc(["get", TID, "--json"]);
    if (!r || r.code !== 0) return;
    let info: { parent?: string | null; name?: string | null };
    try {
      info = JSON.parse(r.stdout);
    } catch {
      return;
    }
    const parent = info.parent ?? "";
    if (!parent || !SAFE_ADDR.test(parent)) return;
    // Only an agent parent (it reports a status): text typed into a plain shell would run as a command.
    const p = await hc(["get", parent, "--json"]);
    try {
      if (!p || p.code !== 0 || !JSON.parse(p.stdout)?.status?.app) return;
    } catch {
      return;
    }
    const name = cleanName(String(info.name ?? ""));
    const named = name ? ` (name: ${name})` : "";
    // A parent on another machine: our own address means a different terminal there.
    const msg = parent.includes("/")
      ? `finished with nothing left running. Result: hc read <machine>/${TID}${named}, <machine> as hc ls shows it`
      : `finished with nothing left running. Result: hc read ${TID}${named}`;
    // hc send waits for the parent's unfinished draft (up to 60s): do not hold pi on it.
    void hc(["send", parent, msg], 90_000);
  }

  pi.on("agent_start", async () => {
    // agent_start repeats for retries and compaction inside one activity: only the first one counts.
    if (active) return;
    active = true;
    runId += 1;
    startMs = Date.now();
    if (timer) clearTimeout(timer);
    timer = setTimeout(() => void writeLabel(), LONG_MS);
    timer.unref?.();
  });

  pi.on("agent_settled", async (event: { aborted?: boolean }) => {
    active = false;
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
