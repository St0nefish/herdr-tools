// The sidebar-all mod's pure logic (logic.js: agents under their spaces, the machine status roll-up, the unplaced group,
// the displayed order) and its agent rows class (agents.js, a clone of agents-bg: loaded with Herdr's imports stubbed).
// Rendering is not covered (herdr-app check does that).
import assert from "node:assert/strict";
import { copyFileSync, mkdtempSync, readFileSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import path from "node:path";
import { test } from "node:test";
import { script } from "./lib/harness.mjs";

const DIR = script("sidebar-all", "mods", "sidebar-all");
const { rollup, machineOf, groupAgents, displayOrder } = await import(script("sidebar-all", "mods", "sidebar-all", "logic.js"));

const sp = [
  { id: "s1", machine: null, tabs: [{ id: "tab1" }] },
  { id: "s2", machine: null, tabs: [{ id: "tab2" }, { id: "tab3" }] },
  { id: "vps/s1", machine: "vps", tabs: [{ id: "vps/tab1" }] },
];
const ag = (address, space, tab, extra = {}) => ({ address, space, tab, status: "idle", pinned: false, ...extra });

test("agents are grouped under their space by id", () => {
  const g = groupAgents([ag("t1", "s1", "tab1"), ag("t2", "s2", "tab2"), ag("t3", "s1", "tab1"), ag("vps/t7", "vps/s1", "vps/tab1")], sp);
  assert.deepEqual(g.bySpace.get("s1").map((a) => a.address), ["t1", "t3"]);
  assert.deepEqual(g.bySpace.get("s2").map((a) => a.address), ["t2"]);
  assert.deepEqual(g.bySpace.get("vps/s1").map((a) => a.address), ["vps/t7"]);
  assert.equal(g.other.length, 0);
});

test("a space id that matches nothing falls back to the agent's tab", () => {
  const g = groupAgents([ag("t2", "gone", "tab3")], sp);
  assert.deepEqual(g.bySpace.get("s2").map((a) => a.address), ["t2"]);
  assert.equal(g.other.length, 0);
});

test("an agent with no listed space nor tab goes to other, never dropped", () => {
  const list = [ag("t1", "s1", "tab1"), ag("t9", "nowhere", "nope"), ag("vps/t8", "vps/s9", "vps/tab9")];
  const g = groupAgents(list, sp);
  assert.deepEqual(g.other.map((a) => a.address), ["t9", "vps/t8"]);
  const total = [...g.bySpace.values()].flat().length + g.other.length;
  assert.equal(total, list.length);
});

test("pinned agents come first inside their space", () => {
  const g = groupAgents([ag("a", "s1", "tab1"), ag("b", "s1", "tab1", { pinned: true }), ag("c", "s1", "tab1")], sp);
  assert.deepEqual(g.bySpace.get("s1").map((a) => a.address), ["b", "a", "c"]);
});

test("machine status is the most urgent: blocked > done > working > idle", () => {
  assert.equal(rollup(["idle", "working", "done", "blocked"]), "blocked");
  assert.equal(rollup(["idle", "working", "done"]), "done");
  assert.equal(rollup(["idle", "working"]), "working");
  assert.equal(rollup(["idle", "idle"]), "idle");
  assert.equal(rollup([]), null);
  assert.equal(rollup(["bogus"]), null);
});

test("an agent's machine: its space's, else its address prefix, else this computer", () => {
  const byId = new Map(sp.map((s) => [s.id, s]));
  assert.equal(machineOf(ag("vps/t7", "vps/s1", "x"), byId), "vps");
  assert.equal(machineOf(ag("t1", "s1", "x"), byId), null);
  assert.equal(machineOf(ag("vps/t7", "unlisted", "x"), byId), "vps");
  assert.equal(machineOf(ag("t7", "unlisted", "x"), byId), null);
});

test("agent order follows the drawn spaces, then other, then undrawn ones", () => {
  const g = groupAgents([ag("t1", "s1", "tab1"), ag("t2", "s2", "tab2"), ag("v", "vps/s1", "vps/tab1"), ag("o", "x", "y")], sp);
  // s2 is drawn before s1; the vps space is folded away (not drawn).
  assert.deepEqual(displayOrder(g, ["s2", "s1"]).map((a) => a.address), ["t2", "t1", "o", "v"]);
});

// The agent rows class: loaded with Herdr's modules stubbed, as tests/agents-bg.test.mjs does.
const src = readFileSync(`${DIR}/agents.js`, "utf8").replace(/^import .*$/gm, "");
const stubs = `
  const H = globalThis.__herdr;
  const div = () => null, image = () => null, svg = () => null, h_flex = () => null;
  const agents = () => H.agents, terminals = () => H.terminals, panes = () => [], focused = () => null, spaces = () => [];
  const run = () => null, hc = () => null, window = () => ({ visible: true }), checking = () => true;
  const localStorage = { getItem: () => null, setItem() {}, removeItem() {} };
`;
globalThis.__herdr = { agents: [], terminals: [] };
const { AgentRows, parseBg } = await import("data:text/javascript," + encodeURIComponent(stubs + src));

test("agent rows: waiting / orbit rules still hold in the clone", () => {
  const rows = new AgentRows({ timer: { every() {} } });
  rows.bgs = new Map([["t1", parseBg({ labels: { bg: JSON.stringify({ v: 1, at: 1000, tasks: [{ id: "m", type: "monitor", since: 1 }] }) } })]]);
  rows.need = new Set(); rows.sm = new Map();
  assert.equal(rows.effOf("t1", "idle", 500), "waiting");
  assert.equal(rows.effOf("t1", "working", 1000), "bgwork");
  assert.equal(rows.effOf("t1", "working", 1001), "working");
  assert.equal(rows.effOf("t1", "blocked", 1), "blocked");
});

test("the space id wins; a tab that the spaces do not list does not unplace the agent", () => {
  const g = groupAgents([ag("t1", "s1", "tab-not-listed")], sp);
  assert.deepEqual(g.bySpace.get("s1").map((a) => a.address), ["t1"]);
  assert.equal(g.other.length, 0);
});

test("done with background work counts as waiting, like idle", () => {
  const rows = new AgentRows({ timer: { every() {} } });
  rows.bgs = new Map([["t1", parseBg({ labels: { bg: JSON.stringify({ v: 1, at: 1000, tasks: [{ id: "m", type: "monitor", since: 1 }] }) } })]]);
  rows.need = new Set(); rows.sm = new Map();
  assert.equal(rows.effOf("t1", "done", 500), "waiting");
  assert.equal(rows.effOf("t2", "done", 500), "done"); // no background work: unchanged
});

test("pinned agents come first in the other group too", () => {
  const g = groupAgents([ag("a", "x", "y"), ag("b", "x", "y", { pinned: true }), ag("c", "x", "y")], sp);
  assert.deepEqual(g.other.map((a) => a.address), ["b", "a", "c"]);
});

// Render level: the mod's own files copied next to the recording stub (tests/lib/sidebar-all-stub.mjs), imports rewritten.
const work = mkdtempSync(path.join(tmpdir(), "sidebar-all-"));
for (const f of ["main.js", "spaces.js", "agents.js", "logic.js", "sidebar.js"]) {
  const text = readFileSync(`${DIR}/${f}`, "utf8").replace(/from "(gpui-kit|gpui-base|herdr)"/g, 'from "./stub.mjs"');
  writeFileSync(path.join(work, f), text);
}
copyFileSync(script("tests", "lib", "sidebar-all-stub.mjs"), path.join(work, "stub.mjs"));
globalThis.localStorage = { getItem: () => null, setItem() {}, removeItem() {} };
globalThis.__H = {};
globalThis.__runs = [];
globalThis.__scrolls = [];
const { default: SidebarAll } = await import(path.join(work, "main.js"));
const RAIL = 32;
const cx = { timer: { every() {} }, spawn() {}, notify() {} };

const agent = (address, space, tab, status = "idle", extra = {}) => ({
  address, pane: `p${address}`, space, space_name: space, tab, status, since: 1, title: "x",
  program: { name: "claude" }, seq: 1, pinned: false, focused: false, ...extra,
});
const space = (id, machine, active, tabs) => ({ id, name: id, machine, active, status: "idle", folder: `/${id}`, tabs: tabs.map((t) => ({ id: t })) });
const world = (extra = {}) => ({
  spaces: [space("s1", null, false, ["tab1"]), space("s2", null, true, ["tab2"]), space("vps/s1", "vps", false, ["vps/tab1"])],
  machines: [{ name: null, layout: "ready" }, { name: "vps", layout: "ready" }],
  agents: [agent("t1", "s1", "tab1", "working"), agent("t2", "s1", "tab1"), agent("t3", "s2", "tab2"), agent("vps/t7", "vps/s1", "vps/tab1"), agent("t9", "gone", "nope")],
  terminals: [], layout: { id: "root", children: [{ id: "sidebar", size: { px: 268 } }] }, ...extra,
});
const mount = (h = world()) => {
  globalThis.__H = h;
  globalThis.__runs = [];
  globalThis.__scrolls = [];
  const v = new SidebarAll();
  v.init(null, cx);
  return v;
};
const setWidth = (px) => (globalThis.__H.layout.children[0].size.px = px);
const walk = (n, out = []) => {
  if (n?.$kids) { out.push(n); n.$kids.forEach((k) => walk(k, out)); }
  return out;
};
const byId = (root, id) => walk(root).find((n) => n.$id === id);
const listOf = (root) => byId(root, "sidebar-all-list").$kids;
const called = (n, name) => n.$calls.filter(([p]) => p === name);

test("render: the active space's place counts agent blocks; activeSpaceAt counts headers and spaces only", () => {
  const v = mount();
  const root = v.render(cx);
  const list = listOf(root);
  // local header, s1, [s1 agents], s2 (active), [s2 agents], vps header, ...
  assert.equal(v.spaces.activeAt, 3);
  assert.equal(v.spaces.activeSpaceAt, 2);
  assert.equal(list[v.spaces.activeAt].$id, "space-s2");
  assert.equal(list[1].$id, "space-s1");
  assert.equal(list[2].$id, "space-agents-s1");
  assert.deepEqual(globalThis.__scrolls, [3]); // scrolls to the full place
});

test("render: hooks.after (agent blocks) only for spaces on an unfolded machine", () => {
  const v = mount();
  v.spaces.folded.add("vps");
  const root = v.render(cx);
  assert.ok(byId(root, "space-agents-s1"));
  assert.equal(byId(root, "space-agents-vps/s1"), undefined);
  assert.equal(byId(root, "space-vps/s1"), undefined);
  // the folded machine's agent is still in the order, after Other
  assert.deepEqual(globalThis.__order, ["t1", "t2", "t3", "t9", "vps/t7"]);
});

test("reveal: agent rows changing above the active space do not scroll again; the active space moving does", () => {
  const h = world();
  h.agents = h.agents.filter((a) => a.space !== "s1"); // s1, above the active s2, has no agents yet
  const v = mount(h);
  v.render(cx);
  assert.equal(globalThis.__scrolls.length, 1);
  const at = v.spaces.activeAt;
  globalThis.__H.agents = [...globalThis.__H.agents, agent("t5", "s1", "tab1")]; // its first agent: a block appears above s2
  v.render(cx);
  assert.equal(v.spaces.activeAt, at + 1); // the full place moved ...
  assert.equal(globalThis.__scrolls.length, 1); // ... and the list did not scroll back
  const [s1, s2, ...rest] = globalThis.__H.spaces; // s2 moves above s1: its place among headers and spaces changes
  globalThis.__H.spaces = [s2, s1, ...rest];
  v.render(cx);
  assert.equal(globalThis.__scrolls.length, 2);
  setWidth(44); // narrow
  v.render(cx);
  assert.equal(globalThis.__scrolls.length, 3);
});

test("rail numbers match setAgentOrder, with a folded machine and an Other group", () => {
  const v = mount();
  v.spaces.folded.add("vps");
  setWidth(44);
  const seen = [];
  const rows = v.agents.rows.bind(v.agents);
  v.agents.rows = (a, i) => (seen.push([a.address, i]), rows(a, i));
  v.render(cx);
  assert.ok(seen.length > 0);
  for (const [address, i] of seen) assert.equal(globalThis.__order[i], address);
  assert.equal(globalThis.__order.at(-1), "vps/t7");
});

test("rail: the Other group is one rail-sized cell with the tooltip Other and no fold click", () => {
  const v = mount();
  setWidth(44);
  const root = v.render(cx);
  const cell = byId(root, "sidebar-all-other");
  assert.ok(cell);
  assert.deepEqual(called(cell, "tooltip").map(([, a]) => a[0]), ["Other"]);
  assert.deepEqual(called(cell, "w").map(([, a]) => a[0]), [RAIL]);
  assert.equal(cell.$handlers.on_click, undefined);
  setWidth(268);
  const open = byId(v.render(cx), "sidebar-all-other");
  assert.equal(typeof open.$handlers.on_click, "function");
});

test("drag-reorder: a space's agent rows are part of the space (feedback, drop, line after the agents)", () => {
  const v = mount();
  let root = v.render(cx);
  byId(root, "space-s1").$handlers["on_mouse_down:left"](); // press s1
  assert.equal(v.spaces.pressed, "s1");
  const block = byId(root, "space-agents-s2");
  block.$handlers.on_mouse_move({}, cx); // over s2's agent rows
  assert.equal(v.spaces.over, "s2");
  root = v.render(cx);
  const row = byId(root, "space-s2");
  const line = (n) => n.$kids.filter((k) => k.$calls.some(([p]) => p === "bottom"));
  assert.equal(line(byId(root, "space-agents-s2")).length, 1); // after the agents
  assert.equal(line(row).length, 0); // not between the row and its agents
  byId(root, "space-agents-s2").$handlers["on_mouse_up:left"]({}, cx); // released over the agents
  assert.deepEqual(globalThis.__runs.at(-1), ["space.move", { id: "s1", index: 2 }]);
  assert.equal(v.spaces.pressed, null);
});

test("drag-reorder: over another machine's agent rows is no drop", () => {
  const v = mount();
  const root = v.render(cx);
  byId(root, "space-s1").$handlers["on_mouse_down:left"]();
  byId(root, "space-agents-vps/s1").$handlers.on_mouse_move({}, cx);
  assert.equal(v.spaces.over, null);
  byId(root, "space-agents-vps/s1").$handlers["on_mouse_up:left"]({}, cx);
  assert.equal(globalThis.__runs.length, 0);
});
