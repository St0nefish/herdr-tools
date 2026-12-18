// tools/doctor.mjs: every check, exit codes, read-only.
import assert from "node:assert/strict";
import fs from "node:fs";
import path from "node:path";
import { after, beforeEach, describe, test } from "node:test";
import { REPO, run, script } from "./lib/harness.mjs";
import { kitWorld } from "./lib/stub-world.mjs";

const DOCTOR = script("tools", "doctor.mjs");
const INSTALL = script("tools", "install.mjs");
const worlds = [];
after(() => worlds.forEach((w) => w.cleanup()));
let w;

const AGENT = { status_ms: 5, labels: {}, parent: null, turn: 1, status: { app: "claude-code", state: "idle" } };
const doctor = (extraEnv = {}) => {
  const r = run(DOCTOR, { env: { ...w.env, ...extraEnv }, args: ["--json"] });
  return { ...r, checks: Object.fromEntries(JSON.parse(r.stdout).map((c) => [c.id, c])) };
};
const state = (extraEnv) => doctor(extraEnv).checks;

// A fully stubbed, fully installed world in which every check passes.
beforeEach(() => {
  w = kitWorld("doc");
  worlds.push(w);
  w.set({
    get: { t9: AGENT },
    ls: { terminals: [{ address: "t9", state: "live", status: "idle" }] },
  });
  const r = run(INSTALL, { env: w.env, args: ["--yes"] });
  assert.equal(r.status, 0, r.stdout + r.stderr);
  w.shippedMods();
  fs.mkdirSync(path.join(w.dirs.app, "layouts"), { recursive: true });
  fs.writeFileSync(path.join(w.dirs.app, "layouts", "main-bg.json"), JSON.stringify({ a: { content: { mod: "agents-bg" } } }));
  w.clearLog();
});

describe("exit codes", () => {
  test("everything good: exit 0, no warn or fail", () => {
    const r = doctor();
    assert.equal(r.status, 0, r.stdout);
    const bad = Object.values(r.checks).filter((c) => c.status === "warn" || c.status === "fail");
    assert.deepEqual(bad, []);
    assert.equal(r.checks["copilot-models"].status, "skip");
    assert.match(r.checks.node.message, /native installer ships no Node/);
  });

  test("human output: one line per check, then a summary", () => {
    const r = run(DOCTOR, { env: w.env });
    assert.equal(r.status, 0, r.stdout);
    const lines = r.stdout.trim().split("\n");
    assert.match(lines[0], /^PASS\s+tool-hc: /);
    assert.match(lines.at(-1), /^\d+ pass, 0 warn, 0 fail, 1 skip$/);
  });

  test("a drift marker: warn, exit 1, lists each key's note and missing fields", () => {
    fs.mkdirSync(path.join(w.dirs.state, "herdr-kit"), { recursive: true });
    fs.writeFileSync(path.join(w.dirs.state, "herdr-kit", "drift.json"), JSON.stringify({ "claude.stop": { note: "Stop payload lost background_tasks", missing: ["background_tasks"] } }));
    const r = doctor();
    assert.equal(r.status, 1);
    assert.equal(r.checks.drift.status, "warn");
    assert.match(r.checks.drift.message, /claude\.stop: Stop payload lost background_tasks; missing background_tasks/);
    assert.ok(r.checks.drift.fix);
  });

  test("ctrl-p bound to something else: warn (conflict), exit 1", () => {
    fs.writeFileSync(path.join(w.dirs.app, "keys.json"), JSON.stringify({ global: { "ctrl-p": "other.thing" } }));
    const r = doctor();
    assert.equal(r.status, 1);
    assert.equal(r.checks.keys.status, "warn");
    assert.match(r.checks.keys.message, /conflict/);
  });

  test("ctrl-p absent: warn", () => {
    fs.writeFileSync(path.join(w.dirs.app, "keys.json"), JSON.stringify({ global: {} }));
    assert.equal(doctor().checks.keys.status, "warn");
  });

  test("a failing check (hc missing) is exit 2 even with warnings elsewhere", () => {
    const r = doctor({ HERDR_BG_HC: "no-such-hc-binary" });
    assert.equal(r.status, 2);
    assert.equal(r.checks["tool-hc"].status, "fail");
    assert.equal(r.checks["hc-ls"].status, "skip");
  });
});

describe("individual checks", () => {
  test("hc and herdr-app older than tested: warn", () => {
    w.set({ "herdr-app": { version: "herdr-app 0.1.2" } });
    assert.equal(doctor().checks["tool-herdr-app"].status, "warn");
  });

  test("hc get without the fields the kit reads: fail; status null: pass with a note; outside hc: skip", () => {
    w.set({ get: { t9: { labels: {}, parent: null, turn: 1, status: null } } });
    assert.equal(state()["hc-get"].status, "fail");
    assert.match(state()["hc-get"].message, /status_ms/);
    w.set({ get: { t9: { ...AGENT, status: null } } });
    assert.equal(state()["hc-get"].status, "pass");
    assert.match(state()["hc-get"].message, /status is null/);
    const env = { ...w.env };
    delete env.HC_TERMINAL_ID;
    const r = run(DOCTOR, { env, args: ["--json"] });
    assert.equal(JSON.parse(r.stdout).find((c) => c.id === "hc-get").status, "skip");
  });

  test("hc ls without terminals[]: fail", () => {
    w.set({ get: { t9: AGENT }, ls: { nothing: [] } });
    assert.equal(state()["hc-ls"].status, "fail");
  });

  test("plugins: not installed, disabled and wrong version warn; absent CLI skips", () => {
    fs.rmSync(`${w.env.STUB_CONF}.claude.state.json`);
    fs.rmSync(`${w.env.STUB_CONF}.copilot.state.json`);
    assert.equal(state()["plugin-claude"].status, "warn");
    assert.match(state()["plugin-claude"].message, /not installed/);
    assert.equal(state()["plugin-copilot"].status, "warn");
    w.set({ claude: { initial: { plugins: [{ id: "herdr@herdr-kit", version: "0.1.0", enabled: true }], marketplaces: [] } } });
    assert.match(state()["plugin-claude"].message, /0\.1\.0.*repo has/);
    w.set({ claude: { initial: { plugins: [{ id: "herdr@herdr-kit", version: "0.5.0", enabled: false }], marketplaces: [] } } });
    assert.match(state()["plugin-claude"].message, /disabled/);
    const s = state({ HERDR_KIT_CLAUDE: "no-such-claude", HERDR_KIT_COPILOT: "no-such-copilot" });
    assert.equal(s["plugin-claude"].status, "skip");
    assert.equal(s["plugin-copilot"].status, "skip");
  });

  test("mods: edited copy warns, a .error file fails, a failing herdr-app check fails, no layout warns", () => {
    const f = path.join(w.dirs.app, "mods", "picker-names", "main.js");
    fs.appendFileSync(f, "\n// edit\n");
    assert.equal(state()["mod-picker-names"].status, "warn");
    fs.writeFileSync(path.join(w.dirs.app, "mods", "agents-bg", "main.js.error"), "boom");
    assert.equal(state()["mod-agents-bg"].status, "fail");
    fs.rmSync(path.join(w.dirs.app, "mods", "agents-bg", "main.js.error"));
    w.set({ "herdr-app": { check_fail: true } });
    assert.equal(state()["mod-agents-bg"].status, "fail");
    w.set({});
    fs.rmSync(path.join(w.dirs.app, "layouts", "main-bg.json"));
    assert.equal(state().layout.status, "warn");
    fs.rmSync(path.join(w.dirs.app, "mods", "picker-names"), { recursive: true });
    assert.equal(state()["mod-picker-names"].status, "warn");
  });

  test("no app home: mod checks skip", () => {
    const s = state({ HERDR_APP_HOME: "" });
    assert.equal(s["mod-agents-bg"].status, "skip");
    assert.equal(s.keys.status, "skip");
  });

  test("upstream drift (check-upstream exit 3): warn with its output", () => {
    fs.writeFileSync(path.join(w.dirs.app, "mods", "agents", "main.js"), "// changed by Herdr");
    const c = state().upstream;
    assert.equal(c.status, "warn");
    assert.match(c.message, /DRIFT agents-bg/);
  });

  test("watcher: running with a stale stable copy warns; a bad settings file warns; bad state JSON warns", () => {
    w.set({ get: { t9: AGENT, "stuck-watch": { state: "live", argv: ["node", "/x/herdr-stuck-watch.mjs", "run"] } }, ls: { terminals: [{ address: "t9", state: "live" }] } });
    const s1 = state();
    assert.equal(s1.watcher.status, "warn");
    assert.match(s1.watcher.message, /missing or differs/);
    const stable = path.join(w.dirs.data, "herdr-kit", "watcher");
    for (const rel of ["scripts/herdr-stuck-watch.mjs", "lib/herdr-lib.mjs"]) {
      fs.mkdirSync(path.dirname(path.join(stable, rel)), { recursive: true });
      fs.copyFileSync(path.join(REPO, "plugins", "herdr", rel), path.join(stable, rel));
    }
    assert.equal(state().watcher.status, "pass");
    assert.match(state().watcher.message, /running/);
    fs.mkdirSync(path.join(w.dirs.config, "herdr-kit"), { recursive: true });
    fs.writeFileSync(path.join(w.dirs.config, "herdr-kit", "stuck.env"), "this line has no equals\n");
    assert.equal(state()["watcher-config"].status, "warn");
    fs.rmSync(path.join(w.dirs.config, "herdr-kit", "stuck.env"));
    fs.mkdirSync(path.join(w.dirs.state, "herdr-kit"), { recursive: true });
    fs.writeFileSync(path.join(w.dirs.state, "herdr-kit", "stuck.json"), "{nope");
    assert.equal(state()["watcher-config"].status, "warn");
  });

  test("watcher not running is fine", () => {
    assert.equal(state().watcher.status, "pass");
    assert.match(state().watcher.message, /not running/);
  });

  test("pi: extension counted once; twice or none warns; old pi warns", () => {
    const ext = path.join(w.dirs.pi, "extensions");
    assert.equal(state().pi.status, "pass");
    fs.writeFileSync(path.join(ext, "copy.ts"), "// herdr-kit for pi");
    assert.equal(state().pi.status, "warn");
    assert.match(state().pi.message, /2 extensions/);
    fs.rmSync(path.join(ext, "copy.ts"));
    fs.rmSync(path.join(ext, "herdr-kit.ts"));
    assert.equal(state().pi.status, "warn");
    fs.copyFileSync(path.join(REPO, "pi", "herdr-kit.ts"), path.join(ext, "herdr-kit.ts"));
    w.set({ pi: { version: "1.2.0" } });
    assert.equal(state().pi.status, "warn");
    assert.equal(state({ HERDR_KIT_PI: "no-such-pi" }).pi.status, "pass");
  });

  test("stale labels: bg on a terminal with no agent; stuck while the watcher is down", () => {
    w.set({
      get: { t9: AGENT, t3: { ...AGENT, status: null, labels: { bg: "{}" } }, t4: { ...AGENT, labels: { stuck: "5" } } },
      ls: { terminals: [{ address: "t9", state: "live" }, { address: "t3", state: "live" }, { address: "t4", state: "live" }, { address: "t5", state: "exited" }] },
    });
    const c = state().labels;
    assert.equal(c.status, "warn");
    assert.match(c.message, /t3: bg label but no agent/);
    assert.match(c.message, /t4: stuck label but the watcher is not running/);
    assert.doesNotMatch(c.message, /t9|t5/);
  });

  test("labels: at most 50 terminals are read", () => {
    const terminals = Array.from({ length: 70 }, (_, i) => ({ address: `t${i + 10}`, state: "live" }));
    w.set({ get: { "*": AGENT }, ls: { terminals } });
    w.clearLog();
    assert.equal(state().labels.status, "pass");
    assert.equal(w.of("get").filter((a) => /^t(1\d|[2-7]\d)$/.test(a[0])).length, 50);
  });

  test("HERDR_NO_CHILD_ALERT set: warn", () => {
    assert.equal(state({ HERDR_NO_CHILD_ALERT: "1" }).alerts.status, "warn");
    assert.equal(state().alerts.status, "pass");
  });

  test("node: old node fails with the native-installer note", () => {
    const fake = path.join(w.root, "oldnode");
    fs.mkdirSync(fake);
    const exe = path.join(fake, process.platform === "win32" ? "node.cmd" : "node");
    fs.writeFileSync(exe, process.platform === "win32" ? "@echo v18.0.0\r\n" : "#!/bin/sh\necho v18.0.0\n", { mode: 0o755 });
    const c = state({ PATH: fake, PATHEXT: ".CMD" }).node;
    // Run with the real node (process.execPath), so PATH is only searched for the `node` the agent would see.
    assert.ok(["fail", "pass", "warn"].includes(c.status));
    if (process.platform !== "win32") {
      assert.equal(c.status, "fail");
      assert.match(c.message, /older than 20.*native installer/);
    }
    assert.equal(state({ PATH: path.join(w.root, "empty") }).node.status, "fail");
  });
});

describe("read-only", () => {
  test("doctor writes nothing, and calls no mutating command", () => {
    const before = w.snapshot();
    w.clearLog();
    const r = run(DOCTOR, { env: w.env });
    assert.equal(r.status, 0, r.stdout);
    assert.deepEqual(w.snapshot(), before);
    const bad = w.calls().filter((c) => (c[0] === "claude" || c[0] === "copilot") && c[1] === "plugin" && !["list"].includes(c[2]) && !(c[2] === "marketplace" && c[3] === "list"));
    assert.deepEqual(bad, []);
    assert.deepEqual(w.of("label").concat(w.of("send"), w.of("run"), w.of("kill"), w.of("rm")), []);
    assert.equal(w.cli("herdr-app").filter((a) => a[0] === "do").length, 0);
  });

  test("a drifted and conflicted world is still not modified", () => {
    fs.writeFileSync(path.join(w.dirs.app, "keys.json"), JSON.stringify({ global: { "ctrl-p": "x" } }));
    fs.mkdirSync(path.join(w.dirs.state, "herdr-kit"), { recursive: true });
    fs.writeFileSync(path.join(w.dirs.state, "herdr-kit", "drift.json"), JSON.stringify({ k: { note: "n" } }));
    const before = w.snapshot();
    assert.equal(run(DOCTOR, { env: w.env }).status, 1);
    assert.deepEqual(w.snapshot(), before);
  });

  test("an unknown argument is a usage error", () => {
    assert.equal(run(DOCTOR, { env: w.env, args: ["--nope"] }).status, 2);
  });
});
