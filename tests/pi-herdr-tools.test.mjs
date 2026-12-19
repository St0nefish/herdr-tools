// pi/herdr-tools.ts with a fake pi ExtensionAPI and a fake hc (node strips the TypeScript types).
import assert from "node:assert/strict";
import { spawnSync } from "node:child_process";
import { describe, test } from "node:test";
import { script } from "./lib/harness.mjs";

const EXT = script("pi", "herdr-tools.ts");
const DRIVER = script("tests", "lib", "pi-driver.mjs");
const canStrip = spawnSync(process.execPath, ["--experimental-strip-types", "-e", ""]).status === 0;
const BASE = {
  PATH: process.env.PATH ?? "",
  HC_TERMINAL_ID: "t9",
  SELF: '{"parent":"t2k","name":"pi-x"}',
  PARENT: '{"status":{"app":"claude-code","state":"working"}}',
};

// drive(scenario, env): the hc calls and warnings, one per line, in order.
function drive(scenario, env = {}) {
  const r = spawnSync(process.execPath, ["--experimental-strip-types", "--no-warnings", DRIVER, EXT, scenario], {
    env: { ...BASE, ...env },
    encoding: "utf8",
    timeout: 30000,
  });
  assert.equal(r.status, 0, r.stderr);
  return r.stdout.replace(/\n$/, "");
}
const lines = (s) => (s ? s.split("\n") : []);
const t = (name, fn) => test(name, { skip: !canStrip && "node without --experimental-strip-types" }, fn);

describe("parent alert", () => {
  t("settled: one send to the parent", () =>
    assert.equal(drive("quick"), "send t2k finished with nothing left running. Result: hc read t9 (name: pi-x)"));
  t("aborted: no send", () => assert.equal(drive("aborted"), ""));
  t("opt-out: no send", () => assert.equal(drive("quick", { HERDR_NO_CHILD_ALERT: "1" }), ""));
  t("parent is a plain shell: no send", () => assert.equal(drive("quick", { PARENT: '{"status":null}' }), ""));
  t("parent that looks like an option: no send", () => assert.equal(drive("quick", { SELF: '{"parent":"--force","name":"x"}' }), ""));
  t("remote parent: address marked as on another machine, name sanitized", () =>
    assert.equal(
      drive("quick", { SELF: '{"parent":"ares/t2k","name":"Evil\\nName $(x)"}' }),
      "send ares/t2k finished with nothing left running. Result: hc read <machine>/t9 (name: vilamex), <machine> as hc ls shows it",
    ));
  t("unsafe own address: inert", () => assert.equal(drive("quick", { HC_TERMINAL_ID: "t9;x" }), ""));
});

describe("alert dedupe", () => {
  t("the run already ran hc send <parent>: no alert", () => assert.equal(drive("reported"), ""));
  t("hc send to another terminal (t2kx), parent only read: alert", () => assert.match(drive("reported-other"), /^send t2k /));
  t("a child terminal still working: no alert", () =>
    assert.equal(drive("quick", { LS: '{"terminals":[{"address":"t3","parent":"t9","state":"live","status":"working"}]}' }), ""));
  t("own child done, someone else's working: alert", () =>
    assert.match(
      drive("quick", { LS: '{"terminals":[{"address":"t3","parent":"t9","state":"live","status":"done"},{"address":"t4","parent":"t1","state":"live","status":"working"}]}' }),
      /^send t2k /,
    ));
});

describe("pi event drift", () => {
  t("no agent_settled: one warning, not repeated", () =>
    assert.equal(lines(drive("no-settled")).filter((l) => /^warn .*agent_settled/.test(l)).length, 1));
  t("steering input mid-run is not mistaken for a missing settle", () => {
    const out = lines(drive("steer"));
    assert.ok(!out.some((l) => l.startsWith("warn")));
    assert.ok(out.some((l) => l.startsWith("send")));
  });
  t("turns without agent_start: one warning", () =>
    assert.equal(lines(drive("no-start")).filter((l) => /^warn .*agent_start/.test(l)).length, 1));
  t("normal run: no warning", () => assert.ok(!lines(drive("quick")).some((l) => l.startsWith("warn"))));
});

describe("long-run label", () => {
  t("long run: turn label written, then cleared, then the alert", () => {
    const out = lines(drive("long", { HERDR_PI_LONG_MIN: "0.0003" }));
    assert.match(out[0], /^label t9 bg=\{"v":1,.*"type":"turn"/);
    assert.equal(out[1], "label t9 bg=");
    assert.match(out[2], /^send/);
  });
  t("short run: no label at all", () => assert.ok(!lines(drive("long")).some((l) => l.startsWith("label"))));
  t("non-numeric HERDR_PI_LONG_MIN: default (no label on a short run)", () =>
    assert.ok(!lines(drive("long", { HERDR_PI_LONG_MIN: "abc" })).some((l) => l.startsWith("label"))));
  t("slow label write then the clear: the clear lands last", () =>
    assert.equal(lines(drive("race", { HERDR_PI_LONG_MIN: "0", LABEL_DELAY_MS: "80" })).filter((l) => l.startsWith("label")).at(-1), "label t9 bg="));
  t("a repeated agent_start (retry) keeps the first start time", () =>
    assert.ok(lines(drive("repeat-start", { HERDR_PI_LONG_MIN: "0.0005" })).some((l) => l.startsWith("label t9 bg={"))));
  t("label carries w (write time)", () => {
    const v = JSON.parse(lines(drive("long", { HERDR_PI_LONG_MIN: "0.0003" }))[0].replace(/^label t9 bg=/, ""));
    assert.ok(v.w === v.at && v.w > 0);
  });
  t("session_shutdown mid-run clears the label, no alert", () => {
    const out = lines(drive("shutdown", { HERDR_PI_LONG_MIN: "0.0003" }));
    assert.equal(out.at(-1), "label t9 bg=");
    assert.ok(!out.some((l) => l.startsWith("send")));
  });
});
