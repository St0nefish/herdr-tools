// The new-menu-keys mod's keyboard selection, with Herdr's modules stubbed. Layout is not covered (herdr-app check does that).
import assert from "node:assert/strict";
import { mkdtempSync, readFileSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import path from "node:path";
import { test } from "node:test";
import { pathToFileURL } from "node:url";
import { script } from "./lib/harness.mjs";

const src = readFileSync(script("new-menu-keys", "mods", "new-menu-keys", "main.js"), "utf8");
// An element that accepts any builder call and remembers its id, children and key handler.
const stubs = `
  const H = globalThis.__menu;
  const el = () => {
    const node = { kids: [] };
    const proxy = new Proxy(node, { get: (n, k) => k in n ? n[k] : (...a) => {
      if (k === "id") n.name = a[0];
      else if (k === "child") n.kids.push(a[0]);
      else if (k === "children") n.kids.push(...a[0]);
      else if (k === "on_key_down") n.key = a[0];
      else if (k === "when" && a[0]) a[1](proxy);
      else if (k === "bg") n.bg = a[0];
      return proxy;
    } });
    return proxy;
  };
  class View {}
  const div = el, svg = el, image = el, h_flex = el, v_flex = el;
  const theme = () => ({ selected: "SEL", popover: "POP" });
  const spaces = () => H.spaces, panes = () => [], knownAgents = async () => H.agents, keys = () => [];
  const run = (...a) => H.ran.push(a), openOverlay = (o) => H.ran.push(["overlay", o.props.action]);
  const closeOverlay = () => H.closed++, props = () => ({}), window = () => ({});
  const shared = () => ({ "": H.agents }), setShared = () => {};
`;
const file = path.join(mkdtempSync(path.join(tmpdir(), "new-menu-")), "main.mjs");
writeFileSync(file, stubs + src.replace(/^import .*$/gm, ""));

const agent = (key, installed) => ({ key, installed, run: [key], name: key, icon: "i" });
globalThis.__menu = { spaces: [], agents: [], ran: [], closed: 0 };
const { default: NewMenu } = await import(pathToFileURL(file));

function open(space = true) {
  Object.assign(globalThis.__menu, {
    spaces: space ? [{ id: "s1", active: true }] : [],
    agents: [agent("claude", true), agent("codex", false), agent("hermes", true)],
    ran: [],
    closed: 0,
  });
  const view = new NewMenu();
  view.init({}, { focus_handle: () => ({ focus() {} }), spawn() {} });
  let tree = view.render();
  const rows = (n, out = []) => {
    if (n?.kids) {
      if (n.kids.length === 3) out.push(n);
      n.kids.forEach((k) => rows(k, out));
    }
    return out;
  };
  return {
    press(key, modifiers = {}) {
      tree.key({ key, modifiers }, { notify: () => (tree = view.render()) });
    },
    selected: () => rows(tree).filter((r) => r.bg === "SEL").map((r) => r.name),
    ran: () => globalThis.__menu.ran,
    closed: () => globalThis.__menu.closed,
  };
}

test("the selection starts on Terminal and Enter opens one", () => {
  const m = open();
  assert.deepEqual(m.selected(), ["terminal"]);
  m.press("enter");
  assert.deepEqual(m.ran(), [["tab.new", { space: "s1" }]]);
  assert.equal(m.closed(), 1);
});

test("down skips agents that are not installed; Enter starts the selected one", () => {
  const m = open();
  m.press("down");
  m.press("down");
  assert.deepEqual(m.selected(), ["hermes"]);
  m.press("enter");
  assert.deepEqual(m.ran(), [["tab.new", { space: "s1", argv: ["hermes"] }]]);
});

test("up and down wrap around", () => {
  const m = open();
  m.press("up");
  assert.deepEqual(m.selected(), ["worktree-open"]);
  m.press("down");
  assert.deepEqual(m.selected(), ["terminal"]);
});

test("without a space the worktree rows cannot be selected", () => {
  const m = open(false);
  m.press("up");
  assert.deepEqual(m.selected(), ["space"]);
});

test("number keys still start installed agents, and modified keys do nothing", () => {
  const m = open();
  m.press("down", { control: true });
  assert.deepEqual(m.selected(), ["terminal"]);
  m.press("2");
  assert.deepEqual(m.ran(), [["tab.new", { space: "s1", argv: ["hermes"] }]]);
});
