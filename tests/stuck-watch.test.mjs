// herdr-stuck-watch.mjs: pokes, escalation, quiet cases, settings and start/status, with the stub hc.
// Carries over the 38 cases of the old bash suite, plus the hung-hc, poll-floor and failed-read cases.
import assert from "node:assert/strict";
import fs from "node:fs";
import path from "node:path";
import { after, beforeEach, describe, test } from "node:test";
import { REPO, run, script, world } from "./lib/harness.mjs";

const HOOK = script("plugins", "herdr", "scripts", "herdr-stuck-watch.mjs");
const w = world("sw");
after(() => w.cleanup());
const STATE = path.join(w.root, "state.json");
const NOTIFY = path.join(w.root, "notify.mjs");
fs.writeFileSync(NOTIFY, `import fs from "node:fs"; fs.appendFileSync(process.env.STUB_LOG, JSON.stringify(["notify", ...process.argv.slice(2)]) + "\\n");\n`);
const MIN = 60000;
const T0 = 10000000000;
const BASE = {
  ...w.env,
  HERDR_STUCK_NOTIFY_CMD: NOTIFY,
  HERDR_STUCK_STATE: STATE,
  HERDR_STUCK_AFTER_MIN: "30",
  HERDR_STUCK_EVERY_MIN: "30",
  HERDR_STUCK_MAX_POKES: "3",
  HERDR_STUCK_CONF: path.join(w.root, "no-such.env"),
};

const PARENT_AGENT = { address: "t2k", state: "live", status: { app: "claude-code", state: "working" } };
const PARENT_SHELL = { address: "t2k", state: "live", status: null };
let cur; // the stub config being built

// A live terminal t7 with one task; `hc ls` has no labels, `hc get` has labels and status.
function mk(parent, since, { extra = {}, type = "monitor" } = {}) {
  const p = parent === null ? null : parent;
  cur = {
    ls: { terminals: [{ address: "t7", name: "worker", state: "live", parent: p }] },
    get: {
      t2k: PARENT_AGENT,
      t7: {
        address: "t7", name: "worker", state: "live", parent: p, status: { state: "done" }, status_ms: 10000000400,
        labels: { bg: JSON.stringify({ v: 1, at: 10000000500, tasks: [{ id: "a1", type, desc: "gh run watch 9", since }], crons: [] }), ...extra },
      },
    },
  };
  w.conf(cur);
}
const patch = (fn) => {
  fn(cur);
  w.conf(cur);
};
const status = (state, ms) => patch((c) => {
  c.get.t7.status = { state };
  c.get.t7.status_ms = ms;
});
const reset = () => {
  w.clearLog();
  fs.rmSync(STATE, { force: true });
};
const passAt = (min, extra = {}) => run(HOOK, { args: ["once"], env: { ...BASE, HERDR_BG_NOW_MS: String(T0 + min * MIN), ...extra } });
const toEscalation = (extra) => [31, 62, 93, 124].forEach((m) => passAt(m, extra));
// Calls whose argv starts with these words.
const count = (...prefix) => w.calls().filter((c) => prefix.every((p, i) => c[i] === p)).length;
const sendsTo = (a) => w.calls().filter((c) => c[0] === "send" && c[1] === a);
const state = () => JSON.parse(fs.readFileSync(STATE, "utf8"));

beforeEach(reset);

describe("cadence", () => {
  test("a run to escalation, then one-shot", () => {
    mk("t2k", T0);
    passAt(29);
    assert.equal(count("send"), 0, "younger than 30m: no poke");
    passAt(31);
    assert.equal(sendsTo("t7").length, 1);
    assert.match(sendsTo("t7")[0][2], /stuck-check 1\/3/);
    assert.match(sendsTo("t7")[0][2], /monitor: gh run watch 9/);
    passAt(40);
    assert.equal(count("send"), 1, "10m later: no second poke yet");
    passAt(62);
    assert.equal(count("send"), 2);
    assert.match(sendsTo("t7")[1][2], /stuck-check 2\/3/);
    passAt(93);
    assert.equal(count("send"), 3, "third poke");
    passAt(100);
    assert.equal(count("send"), 3, "before the next interval: nothing");
    assert.equal(count("label"), 0);
    passAt(124);
    assert.equal(sendsTo("t2k").length, 1);
    assert.match(sendsTo("t2k")[0][2], /^t7 \(worker\) still has long-running/);
    assert.ok(w.calls().some((c) => c[0] === "label" && c[1] === "t7" && /^stuck=\d+$/.test(c[2])));
    assert.equal(count("notify"), 1, "after max pokes: escalates to parent, label, desktop notice");
    passAt(160);
    passAt(200);
    assert.equal(sendsTo("t2k").length, 1);
    assert.equal(count("notify"), 1);
    assert.equal(sendsTo("t7").length, 3, "escalation is one-shot");
    // cleanup: the work ended
    mk("t2k", T0 + 500 * MIN);
    passAt(230);
    assert.ok(w.calls().some((c) => c[0] === "label" && c[1] === "t7" && c[2] === "stuck="), "stuck label cleared");
    assert.deepEqual(state(), {}, "state forgotten");
  });
});

describe("quiet", () => {
  test("blocked terminal: no poke", () => {
    mk("t2k", T0);
    status("blocked", 10000000400);
    passAt(40);
    assert.equal(count("send"), 0);
  });
  test("real turn running (status newer than label): no poke", () => {
    mk("t2k", T0);
    status("working", 10000000900);
    passAt(40);
    assert.equal(count("send"), 0);
  });
  test("working only on background work: poked", () => {
    mk("t2k", T0);
    status("working", 10000000300);
    passAt(40);
    assert.equal(count("send"), 1);
  });
  test("herdr.nopoke label: no poke", () => {
    mk("t2k", T0, { extra: { "herdr.nopoke": "1" } });
    passAt(40);
    assert.equal(count("send"), 0);
  });
  test("top-level session, scope children: no poke", () => {
    mk(null, T0);
    passAt(40);
    assert.equal(count("send"), 0);
  });
  test("scope all: top-level session poked", () => {
    mk(null, T0);
    passAt(40, { HERDR_STUCK_SCOPE: "all" });
    assert.equal(count("send"), 1);
  });
  test("undelivered poke is not counted", () => {
    mk("t2k", T0);
    patch((c) => (c.fail = { send: true }));
    passAt(40);
    assert.ok(!fs.existsSync(STATE) || !(state().t7?.pokes > 0));
  });
  test("bad hc ls output: quiet, exit 0", () => {
    mk("t2k", T0);
    patch((c) => (c.ls = "not json"));
    const r = passAt(40);
    assert.equal(r.status, 0);
    assert.equal(count("send"), 0);
  });
});

describe("escalation without a parent", () => {
  test("no parent: label and desktop notice only", () => {
    mk(null, T0);
    toEscalation({ HERDR_STUCK_SCOPE: "all" });
    assert.equal(count("send"), 3);
    assert.equal(count("notify"), 1);
    assert.ok(w.calls().some((c) => c[0] === "label" && /^stuck=/.test(c[2] ?? "")));
  });
});

describe("pi interrupt", () => {
  test("pi run, option off: parent told how to interrupt, no interrupt sent", () => {
    mk("t2k", T0, { type: "turn" });
    toEscalation();
    assert.equal(count("interrupt"), 0);
    assert.match(sendsTo("t2k")[0][2], /hc interrupt t7 stops the running tool call/);
  });
  test("pi run, option on: interrupts once, tells the child and the parent", () => {
    mk("t2k", T0, { type: "turn" });
    toEscalation({ HERDR_STUCK_INTERRUPT: "1" });
    assert.equal(count("interrupt"), 1);
    assert.ok(sendsTo("t7").some((c) => /interrupted by the stuck watcher/.test(c[2])));
    assert.match(sendsTo("t2k")[0][2], /watcher interrupted the run/);
  });
  test("non-pi task (monitor): never interrupted", () => {
    mk("t2k", T0);
    toEscalation({ HERDR_STUCK_INTERRUPT: "1" });
    assert.equal(count("interrupt"), 0);
  });
});

describe("allowlist", () => {
  test("HERDR_STUCK_ONLY excludes other terminals", () => {
    mk("t2k", T0);
    passAt(40, { HERDR_STUCK_ONLY: "t9,t3" });
    assert.equal(count("send"), 0);
  });
  test("HERDR_STUCK_ONLY includes a listed terminal", () => {
    mk("t2k", T0);
    passAt(40, { HERDR_STUCK_ONLY: "t9,t7" });
    assert.equal(count("send"), 1);
  });
});

describe("config file", () => {
  const conf = path.join(w.root, "stuck.env");
  const conf2 = path.join(w.root, "stuck2.env");
  fs.writeFileSync(conf, '# comment\nHERDR_STUCK_ONLY = "t9,t3"\nPATH=/evil\nHERDR_STUCK_AFTER_MIN=30\n');
  fs.writeFileSync(conf2, "HERDR_STUCK_AFTER_MIN=99\r\n");
  test("config file ONLY (quoted, spaced) is honoured", () => {
    mk("t2k", T0);
    passAt(40, { HERDR_STUCK_CONF: conf });
    assert.equal(count("send"), 0);
  });
  test("environment wins over the config file", () => {
    mk("t2k", T0);
    passAt(40, { HERDR_STUCK_CONF: conf, HERDR_STUCK_ONLY: "t7" });
    assert.equal(count("send"), 1);
  });
  test("config AFTER_MIN raises the threshold (CRLF line ends too)", () => {
    mk("t2k", T0);
    passAt(40, { HERDR_STUCK_CONF: conf2, HERDR_STUCK_AFTER_MIN: "" });
    assert.equal(count("send"), 0);
  });
  test("keys outside the allowlist are ignored and reported", () => {
    const r = run(HOOK, { args: ["config"], env: { ...BASE, HERDR_STUCK_CONF: conf } });
    const c = JSON.parse(r.stdout);
    assert.deepEqual(c.only, ["t9", "t3"]);
    assert.ok(c.conf_errors.some((e) => /PATH is not a setting/.test(e)));
    assert.ok(!r.stdout.includes("/evil\""), "PATH not taken");
  });
  test("the file is parsed, never run: a $(...) value is plain text", () => {
    const evil = path.join(w.root, "evil.env");
    const pwned = path.join(w.root, "pwned");
    fs.writeFileSync(evil, `HERDR_STUCK_SCOPE=$(touch ${pwned})\nHERDR_STUCK_AFTER_MIN=\`touch ${pwned}\`\n`);
    mk("t2k", T0);
    passAt(40, { HERDR_STUCK_CONF: evil, HERDR_STUCK_AFTER_MIN: "" });
    assert.ok(!fs.existsSync(pwned));
    assert.equal(count("send"), 1, "bad values: defaults");
  });
});

describe("sanitizing", () => {
  test("task text reaches the prompt with only plain characters", () => {
    mk("t2k", T0);
    patch((c) => {
      c.get.t7.name = "evil\nname$(x)";
      c.get.t7.labels.bg = JSON.stringify({ v: 1, at: 10000000500, tasks: [{ id: "a", type: "shell", desc: "rm -rf /; `id` \u001b[31m", since: 10000000000 }], crons: [] });
    });
    passAt(40);
    const s = sendsTo("t7");
    assert.equal(s.length, 1);
    assert.ok(!s[0][2].includes("`") && !s[0][2].includes("$") && !s[0][2].includes("rm -rf /;"));
  });
  test("unsafe terminal address is skipped", () => {
    mk("t2k", T0);
    patch((c) => (c.ls = { terminals: [{ address: "t7;x", name: "w", state: "live", parent: "t2k" }] }));
    passAt(40);
    assert.equal(count("send"), 0);
  });
  test("an address that looks like an option is skipped", () => {
    mk("t2k", T0);
    patch((c) => (c.ls = { terminals: [{ address: "-x", name: "w", state: "live", parent: "t2k" }] }));
    passAt(40);
    assert.deepEqual(w.calls().filter((c) => c.includes("-x")), []);
  });
});

describe("plain shells", () => {
  test("agent gone (no status, plain shell): no poke", () => {
    mk("t2k", T0);
    patch((c) => (c.get.t7.status = null));
    passAt(40);
    assert.equal(count("send"), 0);
  });
  test("parent is a plain shell: no escalation typed into it", () => {
    mk("t2k", T0);
    patch((c) => (c.get.t2k = PARENT_SHELL));
    toEscalation();
    assert.equal(sendsTo("t2k").length, 0);
    assert.equal(count("notify"), 1);
  });
});

describe("identity and addresses", () => {
  test("same task id, new start (a new pi run-1): counts from 1 again", () => {
    mk("t2k", T0);
    toEscalation();
    mk("t2k", T0 + 200 * MIN);
    passAt(240);
    passAt(260);
    assert.equal(sendsTo("t7").length, 4);
    assert.match(sendsTo("t7")[3][2], /stuck-check 1\/3.*\(40m\)/);
  });
  test("IP-named machine address poked; hc reading stdin does not eat the next address", () => {
    mk("t2k", T0);
    patch((c) => {
      c.ls = { terminals: [{ address: "10.0.0.5/t7", name: "w", state: "live", parent: "t2k" }, { address: "t8", name: "w2", state: "live", parent: "t2k" }] };
      c.get["*"] = c.get.t7;
    });
    passAt(40);
    assert.equal(sendsTo("10.0.0.5/t7").length, 1);
    assert.equal(sendsTo("t8").length, 1);
  });
});

describe("settings are numbers, never code", () => {
  test("non-numeric settings: defaults, nothing evaluated", () => {
    const pwned = path.join(w.root, "pwned");
    mk("t2k", T0);
    passAt(40, { HERDR_STUCK_AFTER_MIN: `a[$(touch ${pwned})]`, HERDR_STUCK_MAX_POKES: "x" });
    assert.ok(!fs.existsSync(pwned));
    assert.equal(count("send"), 1);
    assert.match(sendsTo("t7")[0][2], /stuck-check 1\/3/);
  });
  test("odd state file values: nothing evaluated, treated as zero", () => {
    const pwned = path.join(w.root, "pwned2");
    mk("t2k", T0);
    fs.writeFileSync(STATE, JSON.stringify({ t7: { ids: ["a1@10000000000"], pokes: `a[$(touch ${pwned})]`, last_ms: "x", escalated: "yes" } }));
    passAt(40);
    assert.ok(!fs.existsSync(pwned));
    assert.equal(count("send"), 1);
  });
  test("poll interval has a floor of 5 s (R-W5)", () => {
    for (const [v, want] of [["1", 5], ["0", 5], ["abc", 60], ["7", 7]]) {
      const r = run(HOOK, { args: ["config"], env: { ...BASE, HERDR_STUCK_POLL_S: v } });
      assert.equal(JSON.parse(r.stdout).poll_s, want, `POLL_S=${v}`);
    }
  });
});

describe("hung and failing hc (R-W1, R-W4)", () => {
  test("a hung hc send is killed by the watcher's own timeout and the poke is not counted", () => {
    mk("t2k", T0);
    patch((c) => (c.hang = { send: true }));
    const t0 = Date.now();
    const r = passAt(40, { HERDR_TEST_TIME_DIV: "40" }); // hc send killed after 75 s / 40
    assert.equal(r.status, 0);
    assert.ok(Date.now() - t0 < 15000, "returned");
    assert.match(r.stdout, /not delivered \(hc timed out\)/);
    assert.ok(!fs.existsSync(STATE) || !(state().t7?.pokes > 0));
  });
  test("a failed hc get keeps the record: no count reset, no stuck label cleared", () => {
    mk("t2k", T0);
    toEscalation();
    const before = state().t7;
    assert.equal(before.escalated, true);
    w.clearLog();
    patch((c) => (c.get.t7 = null));
    passAt(130);
    assert.deepEqual(state().t7, before);
    assert.equal(w.calls().filter((c) => c[0] === "label").length, 0);
  });
});

describe("start / status", () => {
  const stable = path.join(w.dirs.data, "herdr-kit", "watcher", "scripts", "herdr-stuck-watch.mjs");
  test("start runs a stable copy of the .mjs and its lib under node, not the versioned plugin path (R-W7)", () => {
    mk("t2k", T0);
    run(HOOK, { args: ["start"], env: BASE });
    const r = w.of("run")[0];
    assert.ok(r, "hc run called");
    assert.deepEqual(r.slice(0, 6), ["--bg", "--no-notify", "--outlive-parent", "--name", "stuck-watch", "--cwd"]);
    assert.deepEqual(r.slice(7), ["--", process.execPath, stable, "run"]);
    assert.ok(!r.includes("--keep"));
    assert.ok(fs.readFileSync(stable).equals(fs.readFileSync(HOOK)));
    assert.ok(fs.readFileSync(path.join(path.dirname(stable), "..", "lib", "herdr-lib.mjs")).equals(fs.readFileSync(path.join(REPO, "plugins", "herdr", "lib", "herdr-lib.mjs"))));
  });
  test("the stable copy runs on its own", () => {
    const r = run(stable, { args: ["config"], env: BASE });
    assert.equal(r.status, 0, r.stderr);
  });
  test("a shell that holds the name is not a running watcher", () => {
    patch((c) => (c.get["stuck-watch"] = { state: "live", argv: ["/usr/bin/zsh"] }));
    assert.equal(run(HOOK, { args: ["status"], env: BASE }).status, 1);
  });
  test("the watcher itself is running", () => {
    patch((c) => (c.get["stuck-watch"] = { state: "live", argv: ["node", "/x/herdr-kit/watcher/scripts/herdr-stuck-watch.mjs", "run"] }));
    assert.equal(run(HOOK, { args: ["status"], env: BASE }).status, 0);
  });
  test("start when already running: no second terminal", () => {
    patch((c) => (c.get["stuck-watch"] = { state: "live", argv: ["node", "/x/herdr-stuck-watch.mjs", "run"] }));
    w.clearLog();
    run(HOOK, { args: ["start"], env: BASE });
    assert.equal(count("run"), 0);
  });
  test("start stops an old bash watcher first, then starts the .mjs (R-W6)", () => {
    patch((c) => (c.get["stuck-watch"] = { state: "live", argv: ["bash", "/x/herdr-stuck-watch.sh", "run"] }));
    w.clearLog();
    const r = run(HOOK, { args: ["start"], env: BASE });
    assert.match(r.stdout, /stopped the old bash stuck-watch/);
    const order = w.calls().map((c) => c[0]).filter((c) => ["kill", "rm", "run"].includes(c));
    assert.deepEqual(order, ["kill", "rm", "run"]);
    assert.equal(run(HOOK, { args: ["status"], env: BASE }).status, 1, "the old watcher does not count as running");
  });
});
