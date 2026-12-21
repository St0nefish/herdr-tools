// Drives pi/herdr-tools.ts with a fake pi ExtensionAPI and a fake hc. Run: node --experimental-strip-types
// pi-driver.mjs <extension> <scenario>. Prints one line per hc call ("label t9 bg=...", "send t2k ..."), in order;
// "fmt" prints a pure helper (env ARGS). "warn <text>" is a warning pi's UI would show. Env for the fake hc: SELF, PARENT, LS, LABEL_DELAY_MS.
import { pathToFileURL } from "node:url";

const mod = await import(pathToFileURL(process.argv[2]).href);
const ext = mod.default;
// Pure helpers: "fmt" prints alertMessage(...JSON.parse($ARGS)).
if (process.argv[3] === "fmt") { console.log(mod.alertMessage(...JSON.parse(process.env.ARGS))); process.exit(0); }
const handlers = {};
const calls = [];
const sleep = (ms) => new Promise((r) => setTimeout(r, ms));
const pi = {
  on: (ev, fn) => { handlers[ev] = fn; },
  exec: async (cmd, args) => {
    if (args[0] === "label") {
      // The first (set) write is slow, the clear is fast: they must still land in call order.
      if (args[2] !== "bg=") await sleep(Number(process.env.LABEL_DELAY_MS ?? 0));
      calls.push(args.join(" "));
      return { code: 0, stdout: "" };
    }
    if (args[0] === "get") return { code: 0, stdout: args[1] === process.env.HC_TERMINAL_ID ? process.env.SELF : process.env.PARENT };
    if (args[0] === "ls") return process.env.LS ? { code: 0, stdout: process.env.LS } : { code: 1, stdout: "" };
    calls.push(args.join(" "));
    return { code: 0, stdout: "" };
  },
};
ext(pi);
const ctx = { hasUI: true, ui: { notify: (m) => calls.push("warn " + m) } };
const emit = async (ev, e) => handlers[ev] && (await handlers[ev](e ?? {}, ctx));
const bash = (command) => emit("tool_execution_start", { toolName: "bash", args: { command } });
switch (process.argv[3]) {
  case "quick": await emit("agent_start"); await emit("agent_settled"); break;
  case "aborted": await emit("agent_start"); await emit("agent_settled", { aborted: true }); break;
  case "long": await emit("agent_start"); await sleep(60); await emit("agent_settled"); break;
  case "race": await emit("agent_start"); await sleep(5); await emit("agent_settled"); break;
  case "reported": await emit("agent_start"); await bash("hc send t2k \"done: see /tmp/x\""); await emit("agent_settled"); break;
  case "reported-other": await emit("agent_start"); await bash("hc send t2kx hi; hc read t2k"); await emit("agent_settled"); break;
  case "tell-parent": await emit("agent_start"); await bash("cd x && herdr-tools agent tell parent \"done\""); await emit("agent_settled"); break;
  case "tell-worker": await emit("agent_start"); await bash("herdr-tools agent tell child worker hi"); await emit("agent_settled"); break;
  // MSGS: JSON arrays, one per agent_end (the messages pi sends); then one settle.
  case "ends": await emit("agent_start"); for (const m of JSON.parse(process.env.MSGS)) await emit("agent_end", { messages: m }); await emit("agent_settled"); break;
  case "repeat-start": await emit("agent_start"); await sleep(20); await emit("agent_start"); await sleep(25); await emit("agent_settled"); break;
  case "shutdown": await emit("agent_start"); await sleep(60); await emit("session_shutdown"); break;
  case "no-settled": await emit("agent_start"); await emit("agent_end"); await emit("input", {}); await emit("agent_start"); await emit("agent_end"); await emit("input", {}); break;
  case "steer": await emit("agent_start"); await emit("agent_end"); await emit("input", { streamingBehavior: "steer" }); await emit("agent_settled"); break;
  case "no-start": await emit("turn_start"); await emit("turn_start"); break;
  case "none": break;
}
await sleep(Number(process.env.LABEL_DELAY_MS ?? 0) + 30);
console.log(calls.join("\n"));
