#!/usr/bin/env bash
# test-agents-bg.sh — the agents-bg mod's label parsing and status rules, outside Herdr.
# The mod imports Herdr's host modules; node loads it with those imports swapped for stubs. Rendering is not
# covered here (herdr-app check does that); this covers parseBg, the waiting/orbit/spinner rules and the drift probes.
set -euo pipefail
SCRIPT_DIR="$(cd "$(dirname "$0")" && pwd)"
MOD="$SCRIPT_DIR/../agents-bg/mods/agents-bg/main.js"

if ! command -v node >/dev/null 2>&1; then
  echo "  skip: node not available"
  exit 0
fi

node --input-type=module -e '
import { readFileSync } from "node:fs";
const src = readFileSync(process.argv[1], "utf8").replace(/^import .*$/gm, "");
const stubs = `
  const H = globalThis.__herdr;
  class View {}
  const div = () => null, image = () => null, svg = () => null, v_flex = () => null, h_flex = () => null;
  const agents = () => H.agents, terminals = () => H.terminals, panes = () => [], focused = () => null, spaces = () => [];
  const run = () => null, theme = () => ({}), shared = () => null, setShared = () => null, setAgentOrder = () => null;
  const hc = (args) => H.hc(args), openOverlay = () => null, closeOverlay = () => null, props = () => ({});
  const window = () => ({ visible: true }), layout = () => ({}), checking = () => false;
  const localStorage = { getItem: () => null, setItem() {}, removeItem() {} };
`;
globalThis.__herdr = { agents: [], terminals: [], hc: async () => ({ stdout: "{}" }) };
const mod = await import("data:text/javascript," + encodeURIComponent(stubs + src + "\nexport { parseBg, amber };"));
const { parseBg, amber } = mod;
const Agents = mod.default;
let pass = 0, fail = 0;
const check = (name, ok, info = "") => {
  if (ok) { pass++; console.log("  \x1b[32m✓\x1b[0m " + name); }
  else { fail++; console.error("  \x1b[31m✗\x1b[0m " + name + (info ? "\n    " + info : "")); }
};
const label = (o) => ({ labels: { bg: JSON.stringify(o) } });

console.log("parseBg");
const v1 = parseBg(label({ v: 1, at: 100, tasks: [{ id: "b1", type: "shell", desc: "x", since: 5 }], crons: [{ id: "c", schedule: "*/5 * * * *", recurring: false }] }));
check("v1: tasks and crons become items", v1?.items.length === 2 && v1.at === 100 && v1.items[1].desc === "*/5 * * * * (once)", JSON.stringify(v1));
check("newer schema: reported, not shown", parseBg(label({ v: 2, tasks: [{ id: "a" }] }))?.newer === 2);
check("older/unknown schema: ignored", parseBg(label({ v: 0, tasks: [{ id: "a" }] })) === null && parseBg(label({ v: "1", tasks: [{ id: "a" }] })) === null);
check("invalid JSON, array, empty: no work, no throw", [ { labels: { bg: "{" } }, { labels: { bg: "[1]" } }, label({ v: 1, tasks: [], crons: [] }), {}, null ].every((t) => parseBg(t) === null));
check("odd entries skipped, desc falls back to agent_type then id", (() => { const r = parseBg(label({ v: 1, tasks: [null, 3, { id: 7, agent_type: "Explore" }, { id: "z" }] })); return r?.items.length === 2 && r.items[0].desc === "Explore" && r.items[1].desc === "z"; })());

console.log("stuck color");
check("amber kept where it reads (win98 #aa5500 on white)", amber({ ansi3: "#aa5500", chrome: "#ffffff", foreground: "#000000" }) === "#aa5500");
check("faint yellow on a light theme falls back to the foreground", amber({ ansi3: "#cdcd00", chrome: "#ffffff", foreground: "#000000" }) === "#000000");
check("non-hex colors are used as given", amber({ ansi3: "rgb(1,2,3)", chrome: "#ffffff", foreground: "#000" }) === "rgb(1,2,3)");

console.log("status rules");
const a = new Agents();
a.init({}, { timer: { every() {} } });
const withBg = (addr, bg) => { a.bgs = new Map([[addr, parseBg(label(bg))]]); a.need = new Set(); a.sm = new Map(); };
withBg("t1", { v: 1, at: 1000, tasks: [{ id: "m", type: "monitor", since: 1 }] });
check("idle with items: waiting", a.effOf("t1", "idle", 500) === "waiting");
check("done with items: waiting", a.effOf("t1", "done", 500) === "waiting");
check("working, status unchanged since the label: orbit (bgwork)", a.effOf("t1", "working", 1000) === "bgwork");
check("working, status changed after the label: spinner", a.effOf("t1", "working", 1001) === "working");
check("blocked ignores the label", a.effOf("t1", "blocked", 1) === "blocked");
check("no label: plain status", a.effOf("t9", "idle", 1) === "idle");
check("working child without since: asks hc, spinner meanwhile", a.effOf("t1", "working", null) === "working" && a.need.has("t1"));
a.sm.set("t1", 900);
check("then uses the status_ms hc gave", a.effOf("t1", "working", null) === "bgwork");
withBg("t1", { v: 1, at: 1000, tasks: [{ id: "run-1", type: "turn", since: 1 }] });
check("pi turn item while working: spinner, never orbit", a.effOf("t1", "working", 1) === "working");

console.log("drift probes");
const spawned = [];
const cx = { spawn: (fn) => spawned.push(fn({ notify() {} })), notify() {} };
a.need = new Set(["t1"]); a.sm = new Map(); a.ticks = 1;
__herdr.hc = async () => ({ stdout: JSON.stringify({ address: "t1", status_ms: 5 }) });
a.refreshSm(cx); await Promise.all(spawned);
check("hc get with status_ms: read, no drift", a.sm.get("t1") === 5 && !a.drift.has("status_ms"));
spawned.length = 0; a.inflight.clear();
__herdr.hc = async () => ({ stdout: JSON.stringify({ address: "t1", statusMs: 5 }) });
a.refreshSm(cx); await Promise.all(spawned);
check("hc get without status_ms: drift noted", a.drift.has("status_ms"));
spawned.length = 0; a.inflight.clear(); a.need = new Set(["vps/t7"]); a.ticks = 1;
let asked = 0; __herdr.hc = async () => (asked++, { stdout: "{}" });
a.refreshSm(cx); await Promise.all(spawned);
const remoteSkipped = asked === 0;
a.ticks = 4; a.refreshSm(cx); await Promise.all(spawned);
check("remote terminal: read every 4th tick only", remoteSkipped && asked === 1, "asked=" + asked);

console.log("Results: " + pass + " passed, " + fail + " failed");
process.exit(fail ? 1 : 0);
' "$MOD"
