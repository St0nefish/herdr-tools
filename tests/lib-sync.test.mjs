// The shared hook library is copied into every plugin (no symlinks): the copies must match the source exactly.
import assert from "node:assert/strict";
import { spawnSync } from "node:child_process";
import fs from "node:fs";
import path from "node:path";
import { test } from "node:test";
import { REPO, script } from "./lib/harness.mjs";

test("plugins/herdr-copilot/lib is a byte-identical copy of plugins/herdr/lib (node tools/sync-lib.mjs)", () => {
  const src = path.join(REPO, "plugins", "herdr", "lib");
  for (const f of fs.readdirSync(src)) {
    const copy = path.join(REPO, "plugins", "herdr-copilot", "lib", f);
    assert.ok(fs.existsSync(copy), `missing ${copy}`);
    assert.ok(fs.readFileSync(copy).equals(fs.readFileSync(path.join(src, f))), `${copy} differs: run node tools/sync-lib.mjs`);
  }
  assert.equal(spawnSync(process.execPath, [script("tools", "sync-lib.mjs"), "--check"]).status, 0);
});

test("no symlinks anywhere in the plugins (Windows, and installers that drop them)", () => {
  const walk = (d) =>
    fs.readdirSync(d, { withFileTypes: true }).flatMap((e) => {
      const p = path.join(d, e.name);
      if (e.isSymbolicLink()) return [p];
      return e.isDirectory() ? walk(p) : [];
    });
  assert.deepEqual(walk(path.join(REPO, "plugins")), []);
});

test("every hook command in the manifests runs node on a script inside its own plugin", () => {
  const claude = JSON.parse(fs.readFileSync(path.join(REPO, "plugins", "herdr", "hooks", "hooks.json"), "utf8"));
  for (const groups of Object.values(claude.hooks)) for (const g of groups) for (const h of g.hooks) {
    assert.equal(h.command, "node");
    assert.equal(h.args.length, 1);
    assert.match(h.args[0], /^\$\{CLAUDE_PLUGIN_ROOT\}\/scripts\/[a-z-]+\.mjs$/);
    assert.ok(fs.existsSync(path.join(REPO, "plugins", "herdr", h.args[0].replace("${CLAUDE_PLUGIN_ROOT}/", ""))));
  }
  const cp = JSON.parse(fs.readFileSync(path.join(REPO, "plugins", "herdr-copilot", "hooks", "hooks.json"), "utf8"));
  assert.equal(cp.version, 1);
  for (const [event, list] of Object.entries(cp.hooks)) for (const h of list) {
    assert.equal(h.bash, `node "$COPILOT_PLUGIN_ROOT/scripts/herdr-copilot.mjs" ${event}`);
    assert.equal(h.powershell, `& node "$env:COPILOT_PLUGIN_ROOT/scripts/herdr-copilot.mjs" ${event}`);
  }
});

test("plugin versions agree between the Claude and Copilot plugins", () => {
  const a = JSON.parse(fs.readFileSync(path.join(REPO, "plugins", "herdr", ".claude-plugin", "plugin.json"), "utf8"));
  const b = JSON.parse(fs.readFileSync(path.join(REPO, "plugins", "herdr-copilot", "plugin.json"), "utf8"));
  assert.equal(a.version, b.version);
});
