// herdr-copilot.mjs: the Copilot CLI ledger, label and parent alert, with the stub hc. Replays real Copilot CLI
// 1.0.124 payloads (tests/fixtures/copilot-*.jsonl, captured live and sanitized) and synthetic edge cases.
import assert from "node:assert/strict";
import fs from "node:fs";
import path from "node:path";
import { after, beforeEach, describe, test } from "node:test";
import { REPO, run, script, sleep, world } from "./lib/harness.mjs";

const HOOK = script("plugins", "herdr-copilot", "scripts", "herdr-copilot.mjs");
const w = world("cp");
after(() => w.cleanup());
const PDATA = path.join(w.root, "pdata");
const AGENT = { status: { app: "claude-code", state: "idle" }, name: "parent" };
const SELF = { parent: "t2k", name: "cp-child" };
const BASE = { ...w.env, COPILOT_PLUGIN_DATA: PDATA, HERDR_CHILD_DONE_SYNC: "1" };
let clock = 1000000;

const fixture = (name) =>
  fs.readFileSync(path.join(REPO, "tests", "fixtures", name), "utf8").split("\n").filter(Boolean).map((l) => JSON.parse(l));
const ev = (event, payload, extra = {}) =>
  run(HOOK, { args: [event], input: JSON.stringify(payload), env: { ...BASE, HERDR_BG_NOW_MS: String((clock += 1000)), ...extra } });
const labels = () => w.of("label").map((a) => a[1].replace(/^bg=/, ""));
const sends = () => w.of("send");
const ledger = () => JSON.parse(fs.readFileSync(path.join(PDATA, "ledger-t9.json"), "utf8"));
const MAIN = "main-session";
const main = (o = {}) => ({ sessionId: MAIN, timestamp: clock, cwd: "/p", ...o });
const asyncShell = (id, args = {}) =>
  main({ toolName: "bash", toolArgs: { command: "sleep 99", mode: "async", detach: false, ...args }, toolResult: JSON.stringify({ resultType: "success", textResultForLlm: `<command started in background with shellId: ${id}>` }) });
const done = (id) => main({ message: `Shell command "x" (shellId: ${id}) has completed successfully.`, notification_type: "shell_completed" });

beforeEach(() => {
  fs.rmSync(PDATA, { recursive: true, force: true });
  fs.rmSync(path.join(w.dirs.state, "herdr-kit"), { recursive: true, force: true });
  w.conf({ get: { t9: SELF, "*": AGENT } });
  w.clearLog();
});

describe("real Copilot CLI 1.0.124 sessions", () => {
  test("background shell plus a subagent: label while the shell runs, cleared after, one alert at the real end", () => {
    const steps = fixture("copilot-1.0.124-bg-shell-and-subagent.jsonl");
    const log = [];
    for (const s of steps) {
      w.clearLog();
      ev(s.event, s.payload);
      log.push({ event: s.event, sub: Boolean(s.payload.agentId), labels: labels(), sends: sends() });
    }
    const stops = log.filter((x) => x.event === "agentStop" && !x.sub);
    assert.equal(stops.length, 2);
    const first = JSON.parse(stops[0].labels[0]);
    assert.deepEqual(first.tasks.map((t) => [t.id, t.type, t.desc]), [["shell-0", "shell", "Run sleep for 20 seconds in background"]]);
    assert.equal(stops[0].sends.length, 0, "no alert while the shell runs");
    assert.deepEqual(stops[1].labels, [""], "label removed once the shell finished");
    assert.equal(stops[1].sends.length, 1, "one alert after the real end");
    assert.match(stops[1].sends[0][1], /^finished with nothing left running\. Result: hc read t9 \(name: cp-child\)$/);
    const subStop = log.find((x) => x.event === "agentStop" && x.sub);
    assert.deepEqual(subStop.labels, [], "a subagent's own agentStop is ignored");
    assert.deepEqual(subStop.sends, []);
    const end = log.at(-1);
    assert.equal(end.event, "sessionEnd");
    assert.deepEqual(end.labels, [""]);
    assert.ok(!fs.existsSync(path.join(PDATA, "ledger-t9.json")), "ledger removed at sessionEnd");
  });
  test("a turn that ran hc send <parent> itself: no alert (R-C2)", () => {
    w.conf({ get: { t9: SELF, "*": AGENT } });
    for (const s of fixture("copilot-1.0.124-reports-to-parent.jsonl")) ev(s.event, s.payload);
    assert.deepEqual(sends(), []);
  });
});

describe("ledger", () => {
  test("async shell while idle-less turn, then agentStop: shell in the label; completion while idle rewrites it", () => {
    ev("userPromptSubmitted", main());
    ev("postToolUse", asyncShell("4", { description: "watch CI" }));
    ev("agentStop", main());
    assert.equal(JSON.parse(labels().at(-1)).tasks[0].desc, "watch CI");
    w.clearLog();
    ev("notification", done("4"));
    assert.deepEqual(labels(), [""], "removed without waiting for another agentStop");
  });
  test("subagent start/stop tracked; failed subagent (postToolUseFailure task) is dropped", () => {
    ev("userPromptSubmitted", main());
    ev("subagentStart", main({ agentId: "a1", agentType: "explore", agentName: "explore", parentAgentId: MAIN }));
    assert.deepEqual(Object.keys(ledger().agents), ["a1"]);
    ev("postToolUseFailure", main({ toolName: "task", toolArgs: { description: "x" }, error: "boom" }));
    assert.deepEqual(ledger().agents, {});
  });
  test("subagent shown with its type while it runs past the turn end", () => {
    ev("userPromptSubmitted", main());
    ev("subagentStart", main({ agentId: "a2", agentType: "general-purpose", agentName: "general-purpose", parentAgentId: MAIN }));
    ev("agentStop", main());
    const t = JSON.parse(labels().at(-1)).tasks[0];
    assert.deepEqual([t.id, t.type, t.agent_type], ["a2", "subagent", "general-purpose"]);
    assert.deepEqual(sends(), [], "no alert while a subagent runs");
    ev("subagentStop", main({ agentId: "a2", agentType: "general-purpose", parentAgentId: MAIN }));
    assert.equal(labels().at(-1), "");
  });
  test("a subagent's own async shell goes with the subagent", () => {
    ev("userPromptSubmitted", main());
    ev("subagentStart", main({ agentId: "a5", agentType: "general-purpose", parentAgentId: MAIN }));
    ev("postToolUse", { ...asyncShell("9"), sessionId: "a5", agentId: "a5", parentAgentId: MAIN });
    assert.deepEqual(Object.keys(ledger().shells), ["9"]);
    ev("subagentStop", main({ agentId: "a5", parentAgentId: MAIN }));
    assert.deepEqual(ledger().shells, {});
  });
  test("stop_bash and stop_agent remove their entries", () => {
    ev("userPromptSubmitted", main());
    ev("postToolUse", asyncShell("7"));
    ev("subagentStart", main({ agentId: "a3", agentType: "explore", parentAgentId: MAIN }));
    ev("postToolUse", main({ toolName: "stop_bash", toolArgs: { shellId: "7" }, toolResult: "{}" }));
    ev("postToolUse", main({ toolName: "stop_agent", toolArgs: { agent_id: "a3" }, toolResult: "{}" }));
    assert.deepEqual([ledger().shells, ledger().agents], [{}, {}]);
  });
  test("PowerShell async shells count too", () => {
    ev("userPromptSubmitted", main());
    ev("postToolUse", main({ toolName: "powershell", toolArgs: { command: "Start-Sleep 99", mode: "async" }, toolResult: { resultType: "success", textResultForLlm: "<command started in background with shellId: 2>" } }));
    assert.deepEqual(Object.keys(ledger().shells), ["2"]);
  });
  test("entries older than the TTL are dropped", () => {
    ev("userPromptSubmitted", main());
    ev("postToolUse", asyncShell("1"));
    clock += 7 * 3600000;
    ev("agentStop", main());
    assert.equal(labels().at(-1), "");
    assert.equal(sends().length, 1);
  });
  test("a subagent's own sessionStart/userPromptSubmitted does not reset the main ledger", () => {
    ev("userPromptSubmitted", main());
    ev("postToolUse", asyncShell("3"));
    ev("sessionStart", { sessionId: "sub-1", agentId: "sub-1", parentAgentId: MAIN });
    ev("userPromptSubmitted", { sessionId: "sub-1", agentId: "sub-1", parentAgentId: MAIN, prompt: "x" });
    assert.deepEqual(Object.keys(ledger().shells), ["3"]);
    assert.equal(ledger().turn, 1);
  });
  test("a new main session (sessionStart) starts a clean ledger and clears the label", () => {
    ev("userPromptSubmitted", main());
    ev("postToolUse", asyncShell("3"));
    w.clearLog();
    ev("sessionStart", { sessionId: "other", source: "new" });
    assert.deepEqual(ledger().shells, {});
    assert.deepEqual(labels(), [""]);
  });
  test("no shellId in an async result: a drift marker, nothing tracked", () => {
    ev("userPromptSubmitted", main());
    ev("postToolUse", main({ toolName: "bash", toolArgs: { command: "x", mode: "async" }, toolResult: '{"textResultForLlm":"started"}' }));
    assert.deepEqual(ledger().shells, {});
    const d = JSON.parse(fs.readFileSync(path.join(w.dirs.state, "herdr-kit", "drift.json"), "utf8"));
    assert.ok(d.copilot);
  });
});

describe("label text", () => {
  test("no description: generic text, the command never shown (R-B6)", () => {
    ev("userPromptSubmitted", main());
    ev("postToolUse", asyncShell("1", { command: 'curl -H "Authorization: Bearer x" https://h' }));
    ev("agentStop", main());
    assert.doesNotMatch(labels().at(-1), /Bearer|curl/);
    assert.equal(JSON.parse(labels().at(-1)).tasks[0].desc, "background shell");
  });
  test("a description with quotes, %, ^ and spaces arrives byte-identical (R0)", () => {
    const d = `say "hi" 100% ^c & 'q' $HOME %PATH%`;
    ev("userPromptSubmitted", main());
    ev("postToolUse", asyncShell("1", { description: d }));
    ev("agentStop", main());
    assert.equal(JSON.parse(labels().at(-1)).tasks[0].desc, d);
  });
  test("300 shells: the label stays under 3500 bytes", () => {
    ev("userPromptSubmitted", main());
    const l = { v: 1, main: MAIN, turn: 1, idle: false, at: 0, sends: [], subs: [], agents: {}, shells: {} };
    for (let i = 0; i < 300; i++) l.shells[i] = { since: clock + i, detach: false, desc: "x".repeat(50) };
    fs.writeFileSync(path.join(PDATA, "ledger-t9.json"), JSON.stringify(l));
    ev("agentStop", main());
    const v = labels().at(-1);
    assert.ok(Buffer.byteLength(v) <= 3500);
    assert.equal(JSON.parse(v).truncated, true);
  });
});

describe("parent alert", () => {
  const finish = (extra) => {
    ev("userPromptSubmitted", main(), extra);
    ev("agentStop", main(), extra);
  };
  test("own child terminal still working: no alert (R-C1)", () => {
    w.conf({ get: { t9: SELF, "*": AGENT }, ls: { terminals: [{ address: "t3", parent: "t9", state: "live", status: "working" }] } });
    finish();
    assert.deepEqual(sends(), []);
  });
  test("parent is a plain shell: no alert", () => {
    w.conf({ get: { t9: SELF, "*": { status: null } } });
    finish();
    assert.deepEqual(sends(), []);
  });
  test("HERDR_NO_CHILD_ALERT=1: no alert", () => {
    finish({ HERDR_NO_CHILD_ALERT: "1" });
    assert.deepEqual(sends(), []);
  });
  test("a second agentStop in the same turn: still one alert", () => {
    ev("userPromptSubmitted", main());
    ev("agentStop", main());
    ev("agentStop", main());
    assert.equal(sends().length, 1);
  });
  test("hc send to a sibling (t2kx) does not count as reporting", () => {
    ev("userPromptSubmitted", main());
    ev("postToolUse", main({ toolName: "bash", toolArgs: { command: "hc send t2kx hi" }, toolResult: "{}" }));
    ev("agentStop", main());
    assert.equal(sends().length, 1);
  });
  test("a send to the parent in an earlier turn does not silence this turn's alert", () => {
    ev("userPromptSubmitted", main());
    ev("postToolUse", main({ toolName: "bash", toolArgs: { command: "hc send t2k 'started'" }, toolResult: "{}" }));
    ev("postToolUse", asyncShell("5"));
    ev("agentStop", main());
    ev("userPromptSubmitted", main({ prompt: "<system_notification>" }));
    ev("notification", done("5"));
    ev("agentStop", main());
    assert.equal(sends().length, 1);
  });
  test("hc send --wait <parent> counts as reporting", () => {
    ev("userPromptSubmitted", main());
    ev("postToolUse", main({ toolName: "bash", toolArgs: { command: "hc send --wait t2k 'done'" }, toolResult: "{}" }));
    ev("agentStop", main());
    assert.deepEqual(sends(), []);
  });
  test("detached: the hook returns at once, the alert still arrives (R-C4)", async () => {
    w.conf({ get: { t9: SELF, "*": AGENT }, delay: [{ cmd: "send", match: "finished", ms: 1500 }] });
    ev("userPromptSubmitted", main(), { HERDR_CHILD_DONE_SYNC: "" });
    const t0 = Date.now();
    ev("agentStop", main(), { HERDR_CHILD_DONE_SYNC: "" });
    assert.ok(Date.now() - t0 < 1400, "agentStop hook returned before the slow send");
    for (let i = 0; i < 80 && !sends().length; i++) await sleep(100);
    assert.equal(sends().length, 1);
  });
});

describe("alert worker", () => {
  test("the detached worker re-checks: work started since, or a newer turn, means no alert", () => {
    ev("userPromptSubmitted", main());
    ev("postToolUse", asyncShell("8"));
    run(HOOK, { args: ["alert", `${MAIN}:1`], env: BASE });
    assert.deepEqual(sends(), [], "work in the ledger");
    ev("notification", done("8"));
    ev("agentStop", main());
    w.clearLog();
    run(HOOK, { args: ["alert", `${MAIN}:0`], env: BASE });
    assert.deepEqual(sends(), [], "stale turn key");
  });
});

describe("inert", () => {
  test("no HC_TERMINAL_ID or an unsafe one (-x): no hc call, no ledger (R0c)", () => {
    const e = { ...BASE };
    delete e.HC_TERMINAL_ID;
    run(HOOK, { args: ["agentStop"], input: JSON.stringify(main()), env: e });
    ev("agentStop", main(), { HC_TERMINAL_ID: "-x" });
    assert.deepEqual(w.calls(), []);
    assert.ok(!fs.existsSync(PDATA));
  });
  test("bad stdin and unknown events: exit 0, silent", () => {
    for (const [e, input] of [["agentStop", "garbage{"], ["somethingNew", "{}"]]) {
      const r = run(HOOK, { args: [e], input, env: BASE });
      assert.equal(r.status, 0);
      assert.equal(r.stdout + r.stderr, "");
    }
  });
});
