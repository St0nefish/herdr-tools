// tools/install.mjs and tools/lib/kit.mjs: plans, idempotence, uninstall by record, conflicts, Windows program rules.
import assert from "node:assert/strict";
import { spawnSync } from "node:child_process";
import fs from "node:fs";
import path from "node:path";
import { after, afterEach, beforeEach, describe, test } from "node:test";
import { REPO, run, script } from "./lib/harness.mjs";
import { kitWorld } from "./lib/stub-world.mjs";
import { cmpVersion, expandTilde, findTool, invocation, parseVersion, treeHashes } from "../tools/lib/kit.mjs";
import { parseArgs } from "../tools/install.mjs";
import { which } from "../plugins/herdr/lib/herdr-lib.mjs";

const INSTALL = script("tools", "install.mjs");
const worlds = [];
after(() => worlds.forEach((w) => w.cleanup()));
let w;
beforeEach(() => {
  w = kitWorld("inst");
  worlds.push(w);
});
afterEach(() => {});

const inst = (args, extraEnv = {}) => run(INSTALL, { env: { ...w.env, ...extraEnv }, args });
const json = (args, extraEnv) => {
  const r = inst([...args, "--json"], extraEnv);
  return { ...r, j: JSON.parse(r.stdout) };
};
const modDir = (n) => path.join(w.dirs.app, "mods", n);
const keysFile = () => path.join(w.dirs.app, "keys.json");
const recFile = () => path.join(w.dirs.state, "herdr-kit", "install.json");
const record = () => JSON.parse(fs.readFileSync(recFile(), "utf8"));
const piFile = () => path.join(w.dirs.pi, "extensions", "herdr-kit.ts");
const status = (j, component) => j.results.filter((r) => r.component === component).map((r) => r.status);

describe("plan and confirmation", () => {
  test("--dry-run prints the plan and changes nothing", () => {
    const before = w.snapshot();
    const r = inst(["--dry-run", "--yes"]);
    assert.equal(r.status, 0, r.stderr);
    assert.deepEqual(w.snapshot(), before);
    assert.match(r.stdout, /Dry run/);
    assert.match(r.stdout, /claude plugin marketplace add St0nefish\/herdr-kit --scope user/);
    assert.match(r.stdout, /claude plugin install herdr@herdr-kit --scope user/);
    assert.match(r.stdout, /copilot plugin install herdr-copilot@herdr-kit/);
    assert.equal(w.cliCount("claude", "plugin", "install"), 0);
    assert.equal(w.cliCount("claude", "plugin", "marketplace", "add"), 0);
    assert.equal(w.cliCount("copilot", "plugin", "install"), 0);
  });

  test("no terminal and no --yes: plan only, says to re-run with --yes", () => {
    const before = w.snapshot();
    const r = inst([]);
    assert.equal(r.status, 0);
    assert.match(r.stdout, /re-run with --yes/);
    assert.deepEqual(w.snapshot(), before);
    assert.equal(w.cliCount("claude", "plugin", "install"), 0);
  });

  test("default selection never includes the watcher; --only watcher does", () => {
    const l = json(["list"]).j;
    const ids = Object.fromEntries(l.components.map((c) => [c.id, c.default]));
    assert.deepEqual(ids, { "claude-plugin": true, "copilot-plugin": true, "mod-agents-bg": true, "mod-picker-names": true, "pi-extension": true, watcher: false });
    const r = inst(["--yes"]);
    assert.equal(r.status, 0, r.stdout + r.stderr);
    assert.equal(record().components.watcher, undefined);
    assert.equal(w.of("run").length, 0);
    const d = inst(["--only", "watcher", "--dry-run"]);
    assert.match(d.stdout, /\[watcher\] run: node .*herdr-stuck-watch\.mjs start/);
  });

  test("a bad component name or option is an error (exit 2)", () => {
    assert.equal(inst(["--only", "nope"]).status, 2);
    assert.equal(inst(["--bogus"]).status, 2);
    assert.equal(inst(["--clone-layout", "a b"]).status, 2);
    assert.equal(inst(["--source", "not a source"]).status, 2);
  });

  test("parseArgs", () => {
    const o = parseArgs(["uninstall", "--only=pi-extension,watcher", "--skip", "watcher", "-y", "--update"]);
    assert.equal(o.command, "uninstall");
    assert.deepEqual(o.only, ["pi-extension", "watcher"]);
    assert.ok(o.skip.has("watcher") && o.yes && o.update);
    assert.equal(parseArgs(["--list"]).command, "list");
  });
});

describe("install, idempotence, uninstall", () => {
  test("full install, then a second run is up to date and calls nothing", () => {
    const r = inst(["--yes"]);
    assert.equal(r.status, 0, r.stdout + r.stderr);
    assert.equal(w.cliCount("claude", "plugin", "marketplace", "add"), 1);
    assert.deepEqual(w.cli("claude").find((a) => a[1] === "marketplace" && a[2] === "add"), ["plugin", "marketplace", "add", "St0nefish/herdr-kit", "--scope", "user"]);
    assert.ok(w.cli("claude").some((a) => a.join(" ") === "plugin install herdr@herdr-kit --scope user"));
    assert.ok(w.cli("copilot").some((a) => a.join(" ") === "plugin install herdr-copilot@herdr-kit"));
    for (const [id, name] of [["mod-agents-bg", "agents-bg"], ["mod-picker-names", "picker-names"]]) {
      const src = path.join(REPO, id === "mod-agents-bg" ? "agents-bg" : "picker-names", "mods", name);
      assert.deepEqual(treeHashes(modDir(name)), treeHashes(src));
      assert.ok(record().components[id].files["main.js"]);
      assert.ok(w.cli("herdr-app").some((a) => a[0] === "check" && a[1] === modDir(name)));
    }
    assert.deepEqual(JSON.parse(fs.readFileSync(keysFile(), "utf8")), { global: { "ctrl-p": "mod.open:picker-names" } });
    assert.equal(fs.readFileSync(piFile(), "utf8"), fs.readFileSync(path.join(REPO, "pi", "herdr-kit.ts"), "utf8"));
    const rec = record();
    assert.equal(rec.v, 1);
    assert.equal(rec.components["claude-plugin"].marketplace_added, true);
    assert.match(rec.repo_version, /^\d+\.\d+\.\d+$/);

    const before = w.snapshot();
    const mutating = () => w.calls().filter((c) => (c[0] === "claude" || c[0] === "copilot") && ["install", "uninstall", "update"].includes(c[2]) || (c[0] === "claude" || c[0] === "copilot") && c[2] === "marketplace" && c[3] !== "list").length;
    const nBefore = mutating();
    const again = json(["--yes"]);
    assert.equal(again.status, 0, again.stdout);
    assert.deepEqual(w.snapshot(), before);
    assert.equal(mutating(), nBefore);
    assert.deepEqual(again.j.plan, again.j.plan.filter((p) => p.note));
    for (const id of ["claude-plugin", "copilot-plugin", "mod-agents-bg", "mod-picker-names", "pi-extension"]) assert.deepEqual(status(again.j, id).filter((s) => s !== "up-to-date"), [], id);
  });

  test("uninstall removes only what the record lists", () => {
    inst(["--yes"]);
    fs.writeFileSync(path.join(modDir("agents-bg"), "my-notes.txt"), "mine");
    fs.writeFileSync(path.join(modDir("agents-bg"), "main.js.error"), "generated");
    fs.mkdirSync(modDir("other-mod"));
    fs.writeFileSync(path.join(modDir("other-mod"), "main.js"), "x");
    const k = JSON.parse(fs.readFileSync(keysFile(), "utf8"));
    k.global["alt-9"] = "space.select:9";
    fs.writeFileSync(keysFile(), JSON.stringify(k));
    fs.writeFileSync(path.join(w.dirs.pi, "extensions", "other.ts"), "// other");

    const r = inst(["uninstall", "--yes"]);
    assert.equal(r.status, 0, r.stdout + r.stderr);
    assert.deepEqual(fs.readdirSync(modDir("agents-bg")).sort(), ["main.js.error", "my-notes.txt"]);
    assert.equal(fs.existsSync(modDir("picker-names")), false);
    assert.ok(fs.existsSync(path.join(modDir("other-mod"), "main.js")));
    assert.deepEqual(JSON.parse(fs.readFileSync(keysFile(), "utf8")), { global: { "alt-9": "space.select:9" } });
    assert.equal(fs.existsSync(piFile()), false);
    assert.ok(fs.existsSync(path.join(w.dirs.pi, "extensions", "other.ts")));
    assert.ok(w.cli("claude").some((a) => a.join(" ") === "plugin uninstall herdr@herdr-kit --scope user"));
    assert.ok(w.cli("claude").some((a) => a.join(" ") === "plugin marketplace remove herdr-kit"));
    assert.ok(w.cli("copilot").some((a) => a.join(" ") === "plugin uninstall herdr-copilot@herdr-kit"));
    assert.equal(fs.existsSync(recFile()), false);
  });

  test("a marketplace that was already there is not removed", () => {
    w.set({ claude: { initial: { plugins: [], marketplaces: ["herdr-kit"] } } });
    inst(["--yes", "--only", "claude-plugin"]);
    assert.equal(w.cliCount("claude", "plugin", "marketplace", "add"), 0);
    assert.equal(record().components["claude-plugin"].marketplace_added, false);
    inst(["uninstall", "--yes", "--only", "claude-plugin"]);
    assert.equal(w.cliCount("claude", "plugin", "uninstall"), 1);
    assert.equal(w.cliCount("claude", "plugin", "marketplace", "remove"), 0);
  });

  test("uninstall keeps a mod file the user edited, and --force removes it", () => {
    inst(["--yes", "--only", "mod-agents-bg"]);
    fs.appendFileSync(path.join(modDir("agents-bg"), "main.js"), "\n// mine\n");
    const r = inst(["uninstall", "--yes"]);
    assert.equal(r.status, 0, r.stdout);
    assert.match(r.stdout, /kept 1 edited file/);
    assert.ok(fs.existsSync(path.join(modDir("agents-bg"), "main.js")));
    assert.equal(fs.existsSync(path.join(modDir("agents-bg"), "mod.json")), false);
    assert.ok(record().components["mod-agents-bg"]);
    inst(["uninstall", "--yes", "--force"]);
    assert.equal(fs.existsSync(modDir("agents-bg")), false);
    assert.equal(fs.existsSync(recFile()), false);
  });

  test("uninstall never touches what the record does not list", () => {
    fs.mkdirSync(path.join(w.dirs.pi, "extensions"), { recursive: true });
    fs.copyFileSync(path.join(REPO, "pi", "herdr-kit.ts"), piFile());
    w.set({ claude: { initial: { plugins: [{ id: "herdr@herdr-kit", version: "0.5.0", enabled: true }], marketplaces: ["herdr-kit"] } } });
    const r = inst(["uninstall", "--yes", "--only", "claude-plugin,pi-extension"]);
    assert.equal(r.status, 0, r.stdout);
    assert.match(r.stdout, /not by this tool|not installed by this tool/);
    assert.ok(fs.existsSync(piFile()));
    assert.equal(w.cliCount("claude", "plugin", "uninstall"), 0);
  });

  test("update: a recorded mod whose repo copy changed is copied only with --update", () => {
    inst(["--yes", "--only", "mod-agents-bg"]);
    const f = path.join(modDir("agents-bg"), "main.js");
    const repoJs = fs.readFileSync(f, "utf8");
    fs.writeFileSync(f, "// older version\n");
    const rec = record();
    rec.components["mod-agents-bg"].files["main.js"] = treeHashes(modDir("agents-bg"))["main.js"];
    fs.writeFileSync(recFile(), JSON.stringify(rec));
    const r = inst(["--yes", "--only", "mod-agents-bg"]);
    assert.match(r.stdout, /update available.*--update/);
    assert.equal(fs.readFileSync(f, "utf8"), "// older version\n");
    assert.equal(inst(["--yes", "--update", "--only", "mod-agents-bg"]).status, 0);
    assert.equal(fs.readFileSync(f, "utf8"), repoJs);
  });

  test("--update runs the update commands for an installed plugin", () => {
    w.set({ claude: { initial: { plugins: [{ id: "herdr@herdr-kit", version: "0.4.0", enabled: true }], marketplaces: ["herdr-kit"] } } });
    const r1 = inst(["--yes", "--only", "claude-plugin"]);
    assert.match(r1.stdout, /re-run with --update/);
    assert.equal(w.cliCount("claude", "plugin", "update"), 0);
    inst(["--yes", "--update", "--only", "claude-plugin"]);
    assert.ok(w.cli("claude").some((a) => a.join(" ") === "plugin marketplace update herdr-kit"));
    assert.ok(w.cli("claude").some((a) => a.join(" ") === "plugin update herdr@herdr-kit --scope user"));
  });

  test("a failing CLI call is an error (exit 1) and stops that component", () => {
    w.set({ claude: { fail: { "plugin install": true } } });
    const r = json(["--yes", "--only", "claude-plugin"]);
    assert.equal(r.status, 1);
    assert.ok(r.j.results.some((x) => x.status === "error" && /plugin install/.test(x.message)));
  });

  test("--source: a path is made absolute and must be a herdr-kit clone", () => {
    const r = inst(["--yes", "--only", "claude-plugin", "--source", REPO]);
    assert.equal(r.status, 0, r.stdout);
    assert.ok(w.cli("claude").some((a) => a[2] === "add" && a[3] === REPO));
    const empty = path.join(w.root, "empty");
    fs.mkdirSync(empty);
    const bad = inst(["--yes", "--only", "copilot-plugin", "--source", empty]);
    assert.equal(bad.status, 1);
    assert.match(bad.stdout, /not a herdr-kit clone/);
  });
});

describe("missing tools and app home", () => {
  test("a missing tool skips its component with a reason", () => {
    const r = json(["--yes"], { HERDR_KIT_CLAUDE: "no-such-claude-binary", HERDR_KIT_PI: "no-such-pi-binary" });
    assert.equal(r.status, 0, r.stdout);
    assert.deepEqual(status(r.j, "claude-plugin"), ["skipped"]);
    assert.match(r.j.results.find((x) => x.component === "claude-plugin").message, /claude not found/);
    assert.deepEqual(status(r.j, "pi-extension"), ["skipped"]);
    assert.equal(fs.existsSync(piFile()), false);
    assert.ok(fs.existsSync(modDir("agents-bg")));
  });

  test("app home from the Home line of herdr-app --help (tilde expanded)", () => {
    w.set({ "herdr-app": { home_line: "Home: ~/.config/herdr-app (HERDR_APP_HOME picks another)." } });
    const env = { HERDR_APP_HOME: "" };
    const r = json(["list"], env);
    assert.equal(r.j.app_home, path.join(w.dirs.home, ".config", "herdr-app"));
    w.set({ "herdr-app": { home_line: `Home: ${w.dirs.app} (HERDR_APP_HOME picks another).` } });
    assert.equal(json(["list"], env).j.app_home, w.dirs.app);
  });

  test("the default ~/.config/herdr-app is used only when it exists", () => {
    const env = { HERDR_APP_HOME: "" };
    assert.equal(json(["list"], env).j.app_home, null);
    fs.mkdirSync(path.join(w.dirs.home, ".config", "herdr-app"), { recursive: true });
    assert.equal(json(["list"], env).j.app_home, path.join(w.dirs.home, ".config", "herdr-app"));
  });

  test("app home not found: mods skipped with how to set HERDR_APP_HOME, never guessed", () => {
    const r = json(["--yes", "--only", "mod-agents-bg,mod-picker-names"], { HERDR_APP_HOME: "" });
    assert.equal(r.status, 0);
    assert.deepEqual(status(r.j, "mod-agents-bg"), ["skipped"]);
    assert.match(r.j.results[0].message, /HERDR_APP_HOME/);
    assert.equal(fs.existsSync(path.join(w.dirs.home, ".config")), false);
  });

  test("expandTilde and version helpers", () => {
    assert.equal(expandTilde("~/x", "/h"), path.join("/h", "x"));
    assert.equal(expandTilde("/a/~b", "/h"), "/a/~b");
    assert.deepEqual(parseVersion("herdr-app 0.1.21"), [0, 1, 21]);
    assert.equal(cmpVersion("0.1.9", "0.1.21"), -1);
    assert.equal(cmpVersion("1.0.0", "0.9.9"), 1);
    assert.equal(cmpVersion("x", "1.0.0"), null);
  });
});

describe("mods and keys.json", () => {
  test("a different mod folder that is not ours is refused without --force", () => {
    fs.mkdirSync(modDir("agents-bg"), { recursive: true });
    fs.writeFileSync(path.join(modDir("agents-bg"), "main.js"), "// somebody else's");
    const before = w.snapshot();
    const r = json(["--yes", "--only", "mod-agents-bg"]);
    assert.equal(r.status, 1);
    assert.deepEqual(status(r.j, "mod-agents-bg"), ["conflict"]);
    assert.deepEqual(w.snapshot(), before);
    const f = json(["--yes", "--only", "mod-agents-bg", "--force"]);
    assert.equal(f.status, 0, f.stdout);
    assert.deepEqual(treeHashes(modDir("agents-bg")), treeHashes(path.join(REPO, "agents-bg", "mods", "agents-bg")));
  });

  test("an identical mod already there is up to date (and adopted into the record)", () => {
    fs.cpSync(path.join(REPO, "picker-names", "mods", "picker-names"), modDir("picker-names"), { recursive: true });
    const r = json(["--yes", "--only", "mod-picker-names"]);
    assert.equal(r.status, 0, r.stdout);
    assert.ok(status(r.j, "mod-picker-names").includes("up-to-date"));
    assert.ok(record().components["mod-picker-names"].files["main.js"]);
  });

  test("generated files in the installed mod do not count as a difference", () => {
    inst(["--yes", "--only", "mod-picker-names"]);
    fs.writeFileSync(path.join(modDir("picker-names"), "herdr.d.ts"), "x");
    fs.writeFileSync(path.join(modDir("picker-names"), "main.js.error"), "x");
    const r = json(["--yes", "--only", "mod-picker-names"]);
    assert.deepEqual(r.j.plan, []);
  });

  test("keys.json: merge keeps every other binding and their order; 2-space JSON with a newline", () => {
    fs.writeFileSync(keysFile(), JSON.stringify({ global: { "alt-1": "a", "ctrl-1": "b" }, mod: { z: "1", a: "2" } }));
    const r = inst(["--yes", "--only", "mod-picker-names"]);
    assert.equal(r.status, 0, r.stdout);
    const text = fs.readFileSync(keysFile(), "utf8");
    assert.equal(text, JSON.stringify({ global: { "alt-1": "a", "ctrl-1": "b", "ctrl-p": "mod.open:picker-names" }, mod: { z: "1", a: "2" } }, null, 2) + "\n");
    assert.deepEqual(Object.keys(JSON.parse(text).global), ["alt-1", "ctrl-1", "ctrl-p"]);
  });

  test("keys.json: ctrl-p bound elsewhere is never changed (not even with --force); conflict, exit 1, exact line", () => {
    const orig = JSON.stringify({ global: { "ctrl-p": "something.else" } });
    fs.writeFileSync(keysFile(), orig);
    for (const extra of [[], ["--force"]]) {
      const r = json(["--yes", "--only", "mod-picker-names", ...extra]);
      assert.equal(r.status, 1, r.stdout);
      assert.ok(status(r.j, "mod-picker-names").includes("conflict"));
      assert.match(r.j.results.find((x) => x.status === "conflict").message, /"ctrl-p": "mod\.open:picker-names"/);
      assert.equal(fs.readFileSync(keysFile(), "utf8"), orig);
    }
    assert.ok(fs.existsSync(path.join(modDir("picker-names"), "main.js")), "the mod itself is still installed");
  });

  test("keys.json that does not parse is left alone", () => {
    fs.writeFileSync(keysFile(), "{ not json");
    const r = inst(["--yes", "--only", "mod-picker-names"]);
    assert.equal(r.status, 1);
    assert.equal(fs.readFileSync(keysFile(), "utf8"), "{ not json");
  });

  test("uninstall removes the binding only while it is still what we added", () => {
    inst(["--yes", "--only", "mod-picker-names"]);
    const k = JSON.parse(fs.readFileSync(keysFile(), "utf8"));
    k.global["ctrl-p"] = "my.own";
    fs.writeFileSync(keysFile(), JSON.stringify(k));
    inst(["uninstall", "--yes"]);
    assert.equal(JSON.parse(fs.readFileSync(keysFile(), "utf8")).global["ctrl-p"], "my.own");
  });

  test("uninstall of a keys.json this tool created removes the file", () => {
    inst(["--yes", "--only", "mod-picker-names"]);
    inst(["uninstall", "--yes"]);
    assert.equal(fs.existsSync(keysFile()), false);
  });

  test("an already-bound picker key is not recorded as ours (uninstall leaves it)", () => {
    fs.writeFileSync(keysFile(), JSON.stringify({ global: { "ctrl-p": "mod.open:picker-names" } }));
    inst(["--yes", "--only", "mod-picker-names"]);
    inst(["uninstall", "--yes"]);
    assert.equal(JSON.parse(fs.readFileSync(keysFile(), "utf8")).global["ctrl-p"], "mod.open:picker-names");
  });
});

describe("layout clone", () => {
  const LAYOUT = {
    nodes: [
      { content: { mod: "sheet-side", props: { part: "top" } } },
      { content: { mod: "sheet-side", props: { part: "agents" } } },
      { children: [{ content: { mod: "agents" } }, { content: { mod: "files" } }] },
    ],
  };
  beforeEach(() => w.set({ "herdr-app": { layout: LAYOUT } }));
  const doCalls = () => w.cli("herdr-app").filter((a) => a[0] === "do");
  const layoutFile = () => path.join(w.dirs.app, "layouts", "main-bg.json");

  test("by default the layout is not touched; the manual step is printed", () => {
    const r = inst(["--yes", "--only", "mod-agents-bg"]);
    assert.match(r.stdout, /herdr-app do layout\.clone/);
    assert.equal(doCalls().length, 0);
  });

  test("--clone-layout without --yes does nothing", () => {
    inst(["--yes", "--only", "mod-agents-bg"]);
    const r = inst(["--only", "mod-agents-bg", "--clone-layout", "main"]);
    assert.match(r.stdout, /needs --yes/);
    assert.equal(doCalls().length, 0);
    assert.equal(fs.existsSync(layoutFile()), false);
  });

  test("--clone-layout with --dry-run does nothing", () => {
    inst(["--dry-run", "--yes", "--only", "mod-agents-bg", "--clone-layout", "main"]);
    assert.equal(doCalls().length, 0);
  });

  test("--clone-layout with --yes clones as <name>-bg and rewrites the Agents nodes", () => {
    const r = inst(["--yes", "--only", "mod-agents-bg", "--clone-layout", "main"]);
    assert.equal(r.status, 0, r.stdout);
    assert.match(r.stdout, /switches the window/);
    assert.deepEqual(doCalls(), [["do", "layout.clone", JSON.stringify({ name: "main", as: "main-bg" })]]);
    assert.deepEqual(JSON.parse(fs.readFileSync(layoutFile(), "utf8")), {
      nodes: [
        { content: { mod: "sheet-side", props: { part: "top" } } },
        { content: { mod: "agents-bg" } },
        { children: [{ content: { mod: "agents-bg" } }, { content: { mod: "files" } }] },
      ],
    });
    assert.equal(record().components["mod-agents-bg"].layout.replaced, 2);
    const again = inst(["--yes", "--only", "mod-agents-bg", "--clone-layout", "main"]);
    assert.equal(doCalls().length, 1);
    assert.match(again.stdout, /already uses agents-bg/);
  });
});

describe("pi extension", () => {
  const src = path.join(REPO, "pi", "herdr-kit.ts");
  const ext = () => path.join(w.dirs.pi, "extensions");

  test("copied into PI_CODING_AGENT_DIR/extensions; identical is up to date", () => {
    assert.equal(inst(["--yes", "--only", "pi-extension"]).status, 0);
    assert.equal(fs.lstatSync(piFile()).isSymbolicLink(), false);
    assert.match(inst(["--yes", "--only", "pi-extension"]).stdout, /up to date/);
  });

  test("a different file or a foreign symlink is refused without --force", () => {
    fs.mkdirSync(ext(), { recursive: true });
    fs.writeFileSync(piFile(), "// mine");
    const r = json(["--yes", "--only", "pi-extension"]);
    assert.equal(r.status, 1);
    assert.equal(fs.readFileSync(piFile(), "utf8"), "// mine");
    fs.rmSync(piFile());
    const other = path.join(w.root, "elsewhere.ts");
    fs.writeFileSync(other, "// elsewhere");
    fs.symlinkSync(other, piFile());
    const s = json(["--yes", "--only", "pi-extension"]);
    assert.equal(s.status, 1);
    assert.match(s.j.results[0].message, /symlink/);
    assert.equal(fs.readFileSync(other, "utf8"), "// elsewhere");
    assert.equal(json(["--yes", "--only", "pi-extension", "--force"]).status, 0);
    assert.equal(fs.lstatSync(piFile()).isSymbolicLink(), false);
    assert.equal(fs.readFileSync(other, "utf8"), "// elsewhere", "the link target is not written through");
  });

  test("a symlink to this repo's file counts as installed", () => {
    fs.mkdirSync(ext(), { recursive: true });
    fs.symlinkSync(src, piFile());
    const r = inst(["--yes", "--only", "pi-extension"]);
    assert.equal(r.status, 0);
    assert.match(r.stdout, /linked to the repo/);
    assert.equal(fs.lstatSync(piFile()).isSymbolicLink(), true);
  });

  test("warns when another extension also contains the kit's marker (double load)", () => {
    fs.mkdirSync(ext(), { recursive: true });
    fs.writeFileSync(path.join(ext(), "old-copy.ts"), "// herdr-kit for pi\n");
    const r = inst(["--yes", "--only", "pi-extension"]);
    assert.match(r.stdout, /warning: .*old-copy\.ts.*twice/);
  });

  test("uninstall keeps a copy that was edited", () => {
    inst(["--yes", "--only", "pi-extension"]);
    fs.appendFileSync(piFile(), "// edit");
    inst(["uninstall", "--yes"]);
    assert.ok(fs.existsSync(piFile()));
  });
});

describe("watcher", () => {
  test("install starts it and uninstall stops it and removes only its directory", () => {
    const r = inst(["--yes", "--only", "watcher"]);
    assert.equal(r.status, 0, r.stdout + r.stderr);
    assert.ok(w.of("run").length === 1, "hc run once");
    const dir = path.join(w.dirs.data, "herdr-kit", "watcher");
    assert.ok(fs.existsSync(path.join(dir, "scripts", "herdr-stuck-watch.mjs")));
    assert.ok(record().components.watcher);
    fs.writeFileSync(path.join(w.dirs.data, "herdr-kit", "keep.txt"), "x");
    const u = inst(["uninstall", "--yes"]);
    assert.equal(u.status, 0, u.stdout + u.stderr);
    assert.equal(fs.existsSync(dir), false);
    assert.ok(fs.existsSync(path.join(w.dirs.data, "herdr-kit", "keep.txt")));
    assert.ok(w.of("kill").length >= 1);
  });
});

describe("list and wrappers", () => {
  test("list --json: tool, default, installed and target for every component", () => {
    inst(["--yes", "--only", "mod-agents-bg,pi-extension"]);
    const l = json(["list"]).j;
    const by = Object.fromEntries(l.components.map((c) => [c.id, c]));
    assert.equal(by["mod-agents-bg"].installed, true);
    assert.equal(by["mod-agents-bg"].recorded, true);
    assert.equal(by["mod-picker-names"].installed, false);
    assert.equal(by["pi-extension"].target, piFile());
    assert.equal(by["claude-plugin"].installed, false);
    assert.match(inst(["--list"]).stdout, /claude-plugin/);
  });

  test("--json: one object with command, dry_run, plan, results", () => {
    const r = json(["--dry-run"]);
    assert.deepEqual(Object.keys(r.j), ["command", "dry_run", "plan", "results"]);
    assert.equal(r.j.dry_run, true);
    assert.ok(r.j.plan.some((p) => p.component === "claude-plugin" && /marketplace add/.test(p.action)));
  });

  test("install.sh hands over to tools/install.mjs", { skip: process.platform === "win32" }, () => {
    const r = spawnSync("sh", [path.join(REPO, "install.sh"), "--help"], { env: w.env, encoding: "utf8" });
    assert.equal(r.status, 0, r.stderr);
    assert.match(r.stdout, /usage: node tools\/install\.mjs/);
  });

  test("install.mjs doctor runs doctor.mjs", () => {
    const r = inst(["doctor", "--json"]);
    assert.ok(Array.isArray(JSON.parse(r.stdout)));
  });
});

describe("Windows program rules (platform injected, path.win32)", () => {
  const W = path.win32;
  const files = new Set(["C:\\npm\\claude.cmd", "C:\\bin\\copilot.exe", "C:\\ps\\pi.ps1", "C:\\Program Files (x86)\\x\\herdr app.cmd"]);
  const exists = (f) => files.has(f);
  const env = { Path: "C:\\nope;C:\\npm;C:\\bin;C:\\ps", PATHEXT: ".com;.exe;.bat;.cmd" };
  const opt = { platform: "win32", env, exists };

  test("which: PATH and PATHEXT, case-insensitive env keys, backslash paths", () => {
    assert.equal(which("claude", opt), "C:\\npm\\claude.cmd");
    assert.equal(which("copilot", opt), "C:\\bin\\copilot.exe");
    assert.equal(which("pi", opt), null, "pi.ps1 is not in PATHEXT");
    assert.equal(which("C:\\bin\\copilot", opt), "C:\\bin\\copilot.exe");
    assert.equal(W.basename(which("claude", opt)), "claude.cmd");
  });

  test("findTool: .cmd needs cmd.exe, .exe runs directly, .ps1 is refused with advice", () => {
    const c = findTool("claude", opt);
    assert.equal(c.kind, "cmd");
    assert.equal(findTool("copilot", opt).kind, "exe");
    const p = findTool("pi", opt);
    assert.equal(p.kind, "ps1");
    const inv = invocation(p, ["--version"], { platform: "win32" });
    assert.match(inv.error, /PowerShell/);
    assert.match(inv.error, /\.cmd/);
    assert.equal(findTool("nothing", opt), null);
  });

  test("a .exe is started directly with its args", () => {
    assert.deepEqual(invocation(findTool("copilot", opt), ["plugin", "list"], { platform: "win32" }), { file: "C:\\bin\\copilot.exe", args: ["plugin", "list"] });
  });

  test("a .cmd shim runs as cmd.exe /d /s /c with validated, quoted args", () => {
    const c = findTool("claude", opt);
    const inv = invocation(c, ["plugin", "marketplace", "add", "St0nefish/herdr-kit", "--scope", "user"], { platform: "win32" });
    assert.equal(inv.file, "cmd.exe");
    assert.deepEqual(inv.args.slice(0, 3), ["/d", "/s", "/c"]);
    assert.equal(inv.verbatim, true);
    assert.equal(inv.args[3], '""C:\\npm\\claude.cmd" plugin marketplace add St0nefish/herdr-kit --scope user"');
    const sp = invocation(c, ["plugin", "marketplace", "add", "C:\\my repos\\herdr-kit"], { platform: "win32" });
    assert.equal(sp.args[3], '""C:\\npm\\claude.cmd" plugin marketplace add "C:\\my repos\\herdr-kit""');
    const spaced = invocation(findTool("herdr-app", { ...opt, env: { ...env, HERDR_KIT_HERDR_APP: "C:\\Program Files (x86)\\x\\herdr app.cmd" } }), ["check", "D:\\mods\\a"], { platform: "win32" });
    assert.match(spaced.args[3], /^""C:\\Program Files \(x86\)\\x\\herdr app\.cmd" check D:\\mods\\a"$/);
  });

  test("an argument with a shell metacharacter is rejected, never passed to cmd.exe", () => {
    const c = findTool("claude", opt);
    for (const bad of ['a"b', "50%", "a^b", "a&b", "a|b", "a<b", "a>b", "a!b", "$(x)", "a;b", "a\nb", "`x`"]) {
      const inv = invocation(c, ["plugin", "install", bad], { platform: "win32" });
      assert.ok(inv.error, `${JSON.stringify(bad)} must be rejected`);
      assert.match(inv.error, /refusing to pass argument/);
      assert.equal(inv.file, undefined);
    }
    assert.ok(invocation({ ...c, path: 'C:\\x"&calc.cmd' }, [], { platform: "win32" }).error);
  });

  test("the same tool on linux needs no shim", () => {
    const t = findTool("sh", { platform: "linux", env: { PATH: "/bin:/usr/bin" }, exists: (f) => f === "/bin/sh" });
    assert.deepEqual(invocation(t, ["-c", "a b;c"], { platform: "linux" }), { file: "/bin/sh", args: ["-c", "a b;c"] });
  });

  test("an .mjs seam runs under node on every platform", () => {
    const t = findTool("claude", { platform: "win32", env: { HERDR_KIT_CLAUDE: "C:\\t\\stub-claude.mjs" }, exists });
    assert.equal(t.kind, "node");
    assert.deepEqual(invocation(t, ["x"], { platform: "win32" }), { file: process.execPath, args: ["C:\\t\\stub-claude.mjs", "x"] });
  });
});
