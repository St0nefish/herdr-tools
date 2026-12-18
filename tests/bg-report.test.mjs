// herdr-bg-report.mjs: the `bg` label writer, with the stub hc. Carries over every case of the old bash suite.
import assert from "node:assert/strict";
import fs from "node:fs";
import path from "node:path";
import { after, beforeEach, describe, test } from "node:test";
import { REPO, run, runAsync, script, sleep, world } from "./lib/harness.mjs";

const HOOK = script("plugins", "herdr", "scripts", "herdr-bg-report.mjs");
const w = world("bg");
after(() => w.cleanup());
const env = (extra = {}) => ({ ...w.env, HERDR_BG_NOW_MS: "2000", ...extra });
const hook = (payload, extra) => run(HOOK, { input: typeof payload === "string" ? payload : JSON.stringify(payload), env: env(extra) });
const labels = () => w.of("label");
// The value of the last `label t9 bg=...` call.
const lastValue = () => {
  const l = labels().at(-1);
  assert.ok(l, "a label call");
  assert.equal(l[0], "t9");
  return l[1].replace(/^bg=/, "");
};
const last = () => JSON.parse(lastValue());
const prevLabel = (bg) => w.conf({ get: { t9: { labels: { bg: typeof bg === "string" ? bg : JSON.stringify(bg) } } } });

const PAYLOAD = {
  hook_event_name: "Stop",
  background_tasks: [
    { id: "b1", type: "shell", status: "running", description: "watch\nCI run", command: "gh run watch" },
    { id: "a1", type: "subagent", status: "running", description: "explore repo", agent_type: "Explore" },
    { id: "m1", type: "monitor", status: "running", command: "tail -f log" },
  ],
  session_crons: [{ id: "c1", schedule: "*/5 * * * *", recurring: true, prompt: "x" }],
};
const sub = { ...PAYLOAD, hook_event_name: "SubagentStop" };

beforeEach(() => {
  w.conf({ get: { t9: { labels: {} } } });
  w.clearLog();
});

describe("tasks present", () => {
  test("exit 0, no output, label bg written with v, at, 3 tasks since now", () => {
    const r = hook(PAYLOAD);
    assert.equal(r.status, 0);
    assert.equal(r.stdout + r.stderr, "");
    const v = last();
    assert.equal(v.v, 1);
    assert.equal(v.at, 2000);
    assert.equal(v.tasks.length, 3);
    assert.ok(v.tasks.every((t) => t.since === 2000));
  });
  test("desc: newline collapsed", () => {
    hook(PAYLOAD);
    assert.equal(last().tasks[0].desc, "watch CI run");
  });
  test("no description: a generic one, never the command line (R-B6)", () => {
    hook(PAYLOAD);
    assert.equal(last().tasks[2].desc, "background monitor");
  });
  test("HERDR_BG_SHOW_COMMAND=1: desc falls back to the command", () => {
    hook(PAYLOAD, { HERDR_BG_SHOW_COMMAND: "1" });
    assert.equal(last().tasks[2].desc, "tail -f log");
  });
  test("a token on a command line never reaches the label (R-B6)", () => {
    hook({ hook_event_name: "Stop", background_tasks: [{ id: "x", type: "shell", command: 'curl -H "Authorization: Bearer x" https://h' }], session_crons: [] });
    assert.doesNotMatch(lastValue(), /Authorization|Bearer|curl/);
  });
  test("name is used when there is no description", () => {
    hook({ hook_event_name: "Stop", background_tasks: [{ id: "x", type: "teammate", name: "bob", command: "secret" }], session_crons: [] });
    assert.equal(last().tasks[0].desc, "bob");
  });
  test("agent_type only on the subagent", () => {
    hook(PAYLOAD);
    const v = last();
    assert.equal(v.tasks[1].agent_type, "Explore");
    assert.ok(!("agent_type" in v.tasks[0]));
  });
  test("crons", () => {
    hook(PAYLOAD);
    assert.deepEqual(last().crons, [{ id: "c1", schedule: "*/5 * * * *", recurring: true }]);
  });
  test("SubagentStop also writes", () => {
    hook(sub);
    assert.match(lastValue(), /^\{/);
  });
});

describe("removal and carry-over", () => {
  test("both arrays empty: bg= issued", () => {
    hook({ hook_event_name: "Stop", background_tasks: [], session_crons: [] });
    assert.deepEqual(labels(), [["t9", "bg="]]);
  });
  test("since carried over for a known id, now for new ids", () => {
    prevLabel({ v: 1, at: 1000, tasks: [{ id: "b1", type: "shell", desc: "x", since: 500 }], crons: [] });
    hook(PAYLOAD);
    const v = last();
    assert.equal(v.tasks.find((t) => t.id === "b1").since, 500);
    assert.equal(v.tasks.find((t) => t.id === "a1").since, 2000);
  });
  test("garbage previous label tolerated", () => {
    prevLabel("not json");
    hook(PAYLOAD);
    assert.match(lastValue(), /^\{/);
  });
  for (const p of ["5", "[1]", '{"tasks":5}', '{"tasks":[1,null,{"id":"b1","since":"x"}]}']) {
    test(`odd previous label ${p}: label still written, since numeric`, () => {
      prevLabel(p);
      hook(PAYLOAD);
      assert.ok(last().tasks.every((t) => t.since === 2000));
    });
  }
});

describe("truncation", () => {
  test("60 long descriptions: under 3500 bytes, truncated", () => {
    hook({ hook_event_name: "Stop", background_tasks: Array.from({ length: 60 }, (_, i) => ({ id: `t${i}`, type: "shell", description: "d".repeat(200) })), session_crons: [] });
    assert.ok(Buffer.byteLength(lastValue()) <= 3500);
    assert.equal(last().truncated, true);
  });
  test("a long desc is clipped to 120", () => {
    hook({ hook_event_name: "Stop", background_tasks: [{ id: "x", type: "shell", description: "d".repeat(300) }], session_crons: [] });
    assert.equal(last().tasks[0].desc.length, 120);
  });
  test("400 tasks: the newest (by since) are kept, and it fits (R-B3)", () => {
    // since carried over from the previous label: task-i started at 1000+i, so the newest have the highest i.
    const prev = { v: 1, at: 1, tasks: Array.from({ length: 400 }, (_, i) => ({ id: `task-${i}`, type: "shell", since: 1000 + i })), crons: [] };
    w.conf({ get: { t9: { labels: { bg: JSON.stringify(prev) } } } });
    hook({ hook_event_name: "Stop", background_tasks: Array.from({ length: 400 }, (_, i) => ({ id: `task-${i}`, type: "shell", description: "x" })), session_crons: [] });
    const v = last();
    assert.ok(Buffer.byteLength(lastValue()) <= 3500);
    assert.equal(v.truncated, true);
    assert.ok(v.tasks.length > 0 && v.tasks.length < 400);
    const kept = v.tasks.map((t) => Number(t.id.slice(5))).sort((a, b) => a - b);
    assert.equal(kept.at(-1), 399, "the newest task is kept");
    assert.equal(kept[0], 400 - kept.length, "a contiguous block of the newest");
  });
  test("crons alone over the limit: crons cut, still fits, never null", () => {
    hook({ hook_event_name: "Stop", background_tasks: [{ id: "b1", type: "shell" }], session_crons: Array.from({ length: 80 }, (_, i) => ({ id: `cron-${i}-${"y".repeat(30)}`, schedule: "*/5 * * * *", recurring: true })) });
    const v = last();
    assert.equal(v.truncated, true);
    assert.ok(v.crons.length > 0 && v.crons.length < 80);
    assert.ok(Buffer.byteLength(lastValue()) <= 3500);
  });
});

describe("robustness", () => {
  test("200 KB payload still writes the label", () => {
    hook({ hook_event_name: "Stop", last_assistant_message: "x".repeat(200000), background_tasks: [{ id: "b1", type: "shell", description: "x" }], session_crons: [] });
    assert.equal(last().tasks[0].id, "b1");
  });
  test("non-object entries skipped, control chars collapsed, a non-array crons is empty", () => {
    hook('{"hook_event_name":"Stop","background_tasks":[1,"s",null,{"id":"b1","type":"shell","description":"a\\u001b[31mb\\u0007c"}],"session_crons":{"x":1}}');
    const v = last();
    assert.equal(v.tasks.length, 1);
    assert.equal(v.tasks[0].desc, "a [31mb c");
    assert.deepEqual(v.crons, []);
  });
  test("non-numeric clock falls back to the real one", () => {
    hook(PAYLOAD, { HERDR_BG_NOW_MS: "abc" });
    assert.ok(last().at > 1700000000000);
  });
  test("unset HC_TERMINAL_ID: exit 0, silent, no hc call", () => {
    const e = env();
    delete e.HC_TERMINAL_ID;
    const r = run(HOOK, { input: JSON.stringify(PAYLOAD), env: e });
    assert.equal(r.status, 0);
    assert.equal(r.stdout + r.stderr, "");
    assert.deepEqual(w.calls(), []);
  });
  test("an id that looks like an option (-x): no hc call (R0c)", () => {
    hook(PAYLOAD, { HC_TERMINAL_ID: "-x" });
    assert.deepEqual(w.calls(), []);
  });
  test("missing hc: exit 0, silent", () => {
    const r = hook(PAYLOAD, { HERDR_BG_HC: path.join(w.root, "nonexistent", "hc") });
    assert.equal(r.status, 0);
    assert.equal(r.stdout + r.stderr, "");
  });
  test("bad stdin: exit 0, silent", () => {
    const r = hook("garbage{");
    assert.equal(r.status, 0);
    assert.equal(r.stdout + r.stderr, "");
  });
  test("a description with quotes, %, ^ and spaces arrives byte-identical at hc (R0)", () => {
    const d = `say "hi" 100% ^caret & 'q' $HOME %PATH% !x`;
    hook({ hook_event_name: "Stop", background_tasks: [{ id: "q", type: "shell", description: d }], session_crons: [] });
    assert.equal(last().tasks[0].desc, d);
  });
});

describe("ordering", () => {
  test("SubagentStop keeps the previous at, w = now", () => {
    prevLabel('{"v":1,"at":1500,"w":1500,"tasks":[{"id":"b1","type":"shell","since":500}],"crons":[]}');
    hook(sub);
    const v = last();
    assert.equal(v.at, 1500);
    assert.equal(v.w, 2000);
  });
  test("SubagentStop with no previous label: at 0", () => {
    hook(sub);
    assert.equal(last().at, 0);
  });
  test("Stop: at = w = now", () => {
    hook(PAYLOAD);
    const v = last();
    assert.equal(v.at, 2000);
    assert.equal(v.w, 2000);
  });
  test("a later snapshot already written: no overwrite", () => {
    prevLabel('{"v":1,"at":2500,"w":2500,"tasks":[],"crons":[{"id":"c"}]}');
    hook(PAYLOAD);
    assert.deepEqual(labels(), []);
  });
  test("a snapshot dated far in the future (clock trouble) is replaced", () => {
    prevLabel('{"v":1,"at":99999999,"w":99999999,"tasks":[],"crons":[]}');
    hook(PAYLOAD);
    assert.match(lastValue(), /^\{/);
  });
  test("two overlapping writers with a slow hc: the later w is never overwritten (R-B2)", async () => {
    // The earlier writer's label call is slow; without the lock the later writer would land first and be overwritten.
    w.conf({ store: true, get: { t9: { labels: {} } }, delay: [{ cmd: "label", match: '"w":2000', ms: 700 }] });
    const a = runAsync(HOOK, { input: JSON.stringify(PAYLOAD), env: env({ HERDR_BG_NOW_MS: "2000" }) });
    await sleep(150);
    const b = runAsync(HOOK, { input: JSON.stringify(PAYLOAD), env: env({ HERDR_BG_NOW_MS: "3000" }) });
    await Promise.all([a, b]);
    assert.equal(JSON.parse(w.stored().t9.bg).w, 3000);
  });
});

describe("lock", () => {
  test("a lock left by a crashed writer is taken over at once, not waited out", () => {
    const who = typeof process.getuid === "function" ? String(process.getuid()) : null;
    const dir = who ? path.join(w.dirs.run, `herdr-kit-${who}`) : null;
    if (!dir) return; // Windows: the lock dir is under the user's temp folder; covered by the code path on POSIX
    fs.mkdirSync(dir, { recursive: true, mode: 0o700 });
    const lock = path.join(dir, "bg-t9.lock");
    fs.writeFileSync(lock, "dead");
    const old = new Date(Date.now() - 60000);
    fs.utimesSync(lock, old, old);
    const t0 = Date.now();
    hook(PAYLOAD);
    assert.ok(Date.now() - t0 < 5000, `took ${Date.now() - t0} ms`);
    assert.match(lastValue(), /^\{/);
    assert.ok(!fs.existsSync(lock), "released");
  });
});

describe("drift (R-B4)", () => {
  const drift = () => path.join(w.dirs.state, "herdr-kit", "drift.json");
  test("a payload without the arrays: no label at all, a drift marker recorded", () => {
    fs.rmSync(drift(), { force: true });
    hook({ hook_event_name: "Stop", background_tasks: [] });
    assert.deepEqual(labels(), []);
    const d = JSON.parse(fs.readFileSync(drift(), "utf8"));
    assert.deepEqual(d.claude.missing, ["session_crons"]);
  });
  test("a good payload later clears the marker", () => {
    hook({ hook_event_name: "Stop" });
    assert.ok(fs.existsSync(drift()));
    hook(PAYLOAD);
    assert.ok(!fs.existsSync(drift()));
  });
});

describe("SessionEnd", () => {
  test("bg= issued", () => {
    hook({ hook_event_name: "SessionEnd", reason: "other" });
    assert.deepEqual(labels(), [["t9", "bg="]]);
  });
});

describe("real Claude Code 2.1.352 payloads (R-B7)", () => {
  const fx = (n) => fs.readFileSync(path.join(REPO, "tests", "fixtures", `claude-code-2.1.352-${n}.json`), "utf8");
  test("Stop with tasks and a cron", () => {
    hook(fx("stop-tasks"));
    const v = last();
    assert.deepEqual(v.tasks.map((t) => [t.id, t.type, t.desc]), [
      ["a8278aa5a75f6f85a", "subagent", "Run echo hi"],
      ["bhnld1cie", "shell", "Sleep for 45 seconds in the background"],
    ]);
    assert.equal(v.tasks[0].agent_type, "general-purpose");
    assert.deepEqual(v.crons, [{ id: "172f4197", schedule: "47 13 * * *", recurring: false }]);
  });
  test("Stop with only a cron", () => {
    hook(fx("stop-cron-only"));
    const v = last();
    assert.deepEqual(v.tasks, []);
    assert.equal(v.crons.length, 1);
  });
  test("SubagentStop keeps at", () => {
    prevLabel({ v: 1, at: 1234, w: 1234, tasks: [], crons: [] });
    hook(fx("subagentstop"));
    assert.equal(last().at, 1234);
    assert.equal(last().tasks.length, 2);
  });
  test("SessionEnd removes", () => {
    hook(fx("sessionend"));
    assert.deepEqual(labels(), [["t9", "bg="]]);
  });
});
