// herdr-child-done.mjs: tell the parent terminal when this Claude Code session has really finished.
// Hook event: Stop. hc itself pushes only blocked/error/exit, not a plain finish, and a session waiting on
// background work looks finished to it. "Finished" here: the Stop payload lists no background tasks and no crons,
// no child terminal of this one is still working or blocked, and this turn did not already `hc send` the parent.
// At most one alert per prompt (prompt_id). No parent (top-level session) => nothing. Exit 0, no output, always.
// Env: HC_TERMINAL_ID (required), HERDR_BG_HC (hc program), HERDR_NO_CHILD_ALERT=1 (opt out),
//      HERDR_CHILD_DONE_SYNC=1 (tests: send in the foreground).
import fs from "node:fs";
import {
  SAFE_ADDR, alertTarget, claimOnce, deliver, hcProgram, isObj, mentionsHcSend, parseJson, readStdin, sentTo,
} from "../lib/herdr-lib.mjs";

const env = process.env;
const TAIL_BYTES = 8 << 20;

// A real prompt (typed, pasted or sent with hc), not a tool result or a meta entry.
function isPrompt(o) {
  if (!isObj(o) || o.type !== "user" || o.isSidechain || o.isMeta || !isObj(o.message)) return false;
  const c = o.message.content;
  if (typeof c === "string") return true;
  return Array.isArray(c) && c.some((b) => b?.type === "text") && !c.some((b) => b?.type === "tool_result");
}

// Shell commands this turn ran: tool calls with a string `command` after the last prompt in the transcript.
function turnCommands(transcript) {
  if (typeof transcript !== "string" || !transcript) return [];
  let text;
  try {
    const fd = fs.openSync(transcript, "r");
    try {
      const size = fs.fstatSync(fd).size;
      const start = Math.max(0, size - TAIL_BYTES);
      const buf = Buffer.alloc(size - start);
      fs.readSync(fd, buf, 0, buf.length, start);
      text = buf.toString("utf8");
      if (start > 0) text = text.slice(text.indexOf("\n") + 1);
    } finally {
      fs.closeSync(fd);
    }
  } catch {
    return [];
  }
  const entries = text.split("\n").map(parseJson);
  let last = -1;
  entries.forEach((o, i) => {
    if (isPrompt(o)) last = i;
  });
  const cmds = [];
  for (const o of entries.slice(last + 1)) {
    if (!isObj(o) || o.type !== "assistant" || o.isSidechain || !Array.isArray(o.message?.content)) continue;
    for (const b of o.message.content) {
      if (b?.type === "tool_use" && mentionsHcSend(b.input?.command)) cmds.push(b.input.command);
    }
  }
  return cmds;
}

async function main() {
  if (env.HERDR_NO_CHILD_ALERT) return;
  const tid = env.HC_TERMINAL_ID;
  if (!tid || !SAFE_ADDR.test(tid) || !hcProgram(env)) return;
  const input = parseJson(readStdin());
  if (!isObj(input) || input.hook_event_name !== "Stop") return;
  // Pending work, or a payload without the arrays (Claude Code changed): stay quiet.
  const { background_tasks: bt, session_crons: sc } = input;
  if (!Array.isArray(bt) || !Array.isArray(sc) || bt.length + sc.length > 0) return;

  const target = await alertTarget(tid, { env, reported: (who) => sentTo(turnCommands(input.transcript_path), who) });
  if (!target) return;
  if (typeof input.prompt_id === "string" && input.prompt_id && !(await claimOnce(`claude:${tid}`, input.prompt_id, { env })))
    return;
  await deliver(target.parent, target.msg, { env });
}

main().catch(() => {}).finally(() => process.exit(0));
