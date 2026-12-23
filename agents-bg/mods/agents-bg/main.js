// Modified from main.js of Herdr's shipped `agents` mod (Apache-2.0, https://github.com/herdrdev/herdr-app). See THIRD-PARTY-NOTICES.md.
// Agents-bg: the shipped Agents list plus background work. A terminal's hc label `bg`
// (JSON, written by a Claude Code hook) lists its shell/monitor/subagent tasks and crons.
// An idle or done agent that has some is "waiting", not idle; a "working" one whose turn is over
// (only background tasks running) gets an orbit icon and the Waiting section too. Clone of mods/agents.

import { View, div, image, svg } from "gpui-kit";
import { v_flex, h_flex } from "gpui-base";
import { agents, terminals, panes, focused, spaces, run, theme, shared, setShared, setAgentOrder, hc, openOverlay, closeOverlay, props, window, layout, checking } from "herdr";

function find(node, id) {
  if (node?.id === id) return node;
  for (const child of node?.children ?? []) {
    const found = find(child, id);
    if (found) return found;
  }
  return null;
}

// The sidebar's rail goes by its width, not a flag: dragging its edge narrows it too.
const narrow = () => (find(layout(), "sidebar")?.size?.px ?? Infinity) < 160;

// To the rail (on macOS wide enough for the traffic lights), or back to the width it had.
function toggleSidebar() {
  const width = find(layout(), "sidebar")?.size?.px;
  if (!narrow()) setShared("sidebar.width", width);
  // Mods edited before the rail went by width still read the flag.
  setShared("sidebar.collapsed", !narrow());
  run("layout.resize", { id: "sidebar", px: narrow() ? (shared("sidebar.width") ?? 268) : window()?.platform === "macos" ? 76 : 44 });
}

// Drops what an agent puts before its title: a status glyph or spinner and the separator
// after it ("✦  Working", "⠋ - Thinking"), and Codex's blinking "[ ! ] " / "[ . ] " mark.
// Stops at an opening bracket or quote, so a title that starts with one ("[web] login") keeps it,
// and at an emoji ("🔴 login", "❤️ deploy"), except for known status marks.
const clean = (s) => (s ?? "").replace(/^(?:\[ [!.] \] |[✋⏳]\uFE0F?(?=\s)|(?!(?:\p{Emoji}\uFE0F|[#*]\u20E3))[^\p{L}\p{N}\p{Ps}\p{Pi}\p{Emoji_Presentation}])+/u, "").trim();

function leadPanes(all) {
  const leads = new Map();
  for (const p of all) {
    if (!p.terminal) continue;
    const current = leads.get(p.tab);
    // First agent, else first focused terminal, else first terminal in the tab.
    if (!current || (!current.program?.agent && (p.program?.agent || (!current.focused && p.focused)))) leads.set(p.tab, p);
  }
  return leads;
}

function title(tab, l) {
  const prog = l?.program?.name;
  const live = clean(l?.title);
  // clean() would strip a path's leading ~ or /: test the title with only its status glyph gone.
  const path = /^[~/]|^[A-Za-z]:\\/.test((l?.title ?? "").replace(/^[^\p{L}\p{N}~/]+/u, ""));
  const telling = live && live !== (l?.terminal ?? l?.address) && live !== prog && !path && !live.includes("@") && live.toLowerCase() !== l?.program?.key;
  return (tab.name === prog || !tab.named) && telling ? live : tab.name;
}
const RANK = { blocked: 4, done: 3, working: 2, waiting: 1.5, bgwork: 1.5, idle: 1 };
// A sub-agent without a pane isn't in agents(): its raw word, error counting as
// blocked. It's never done: it reports to its parent, and the parent's done is the news.
// A kept sub-agent (one with a pane) is in agents() too: it keeps its own status, done included.
const kidStatus = (k, listed) => {
  if (listed.has(k.address)) return listed.get(k.address);
  const s = k.status;
  return s === "error" ? "blocked" : s === "done" ? "idle" : s;
};
const SORTS = [
  { id: "priority", label: "Priority", icon: "clock" },
  { id: "grouped", label: "Grouped by space", icon: "layers" },
];
const sortOf = () => SORTS.find((s) => s.id === shared("agents.sort")) ?? SORTS[0];
const SECTION = { 4: "Needs you", 3: "Done", 2: "Working", 1.5: "Waiting", 1: "Idle" };
const SECTION_STATUS = { 4: "blocked", 3: "done", 2: "working", 1.5: "waiting" };

function duration(ms) {
  const m = Math.floor(ms / 60000);
  if (m < 1) return "<1m";
  if (m < 60) return `${m}m`;
  const h = Math.floor(m / 60);
  return h < 24 ? `${h}h` : `${Math.floor(h / 24)}d`;
}

const STALE_MS = 12 * 3600000;
const MAX_BG_ROWS = 6;
// Small type glyphs under mods/agents-bg/: anything else gets a plain dot.
const TYPE_GLYPH = { shell: "shell", monitor: "monitor", subagent: "subagent", workflow: "subagent", teammate: "subagent", cron: "cron" };

// The label schema this mod understands (plugins/herdr/README.md, "Label contract").
const BG_SCHEMA = 1;

// The terminal's `bg` label as {at, items, truncated}, or null: absent, invalid or empty means no background work.
// A label from a newer schema gives {newer: v} instead, so the sidebar can say the mod needs an update.
function parseBg(term) {
  try {
    const raw = term?.labels?.bg;
    if (typeof raw !== "string" || !raw) return null;
    const v = JSON.parse(raw);
    if (!v || typeof v !== "object" || Array.isArray(v)) return null;
    if (Number.isFinite(v.v) && v.v > BG_SCHEMA) return { newer: v.v };
    if (v.v !== BG_SCHEMA) return null;
    const str = (x) => (typeof x === "string" ? x : x == null ? "" : String(x));
    const num = (x) => (Number.isFinite(x) ? x : 0);
    const items = [];
    for (const k of Array.isArray(v.tasks) ? v.tasks : []) {
      if (!k || typeof k !== "object") continue;
      items.push({ id: str(k.id), kind: str(k.type), desc: str(k.desc) || str(k.agent_type) || str(k.id), since: num(k.since) });
    }
    for (const k of Array.isArray(v.crons) ? v.crons : []) {
      if (!k || typeof k !== "object") continue;
      const sched = str(k.schedule);
      items.push({ id: str(k.id), kind: "cron", desc: sched ? (k.recurring === false ? `${sched} (once)` : sched) : "wakeup", since: 0 });
    }
    if (!items.length) return null;
    return { at: num(v.at), items, truncated: v.truncated === true };
  } catch {
    return null;
  }
}

// The stuck amber (theme ansi3), or the foreground where ansi3 is too faint on the chrome to read (under 3:1, e.g.
// a bright yellow on a light theme). Colors that are not #rrggbb are used as they are.
function lum(hex) {
  const m = /^#([0-9a-f]{6})/i.exec(hex ?? "");
  if (!m) return null;
  const c = [0, 2, 4].map((i) => parseInt(m[1].slice(i, i + 2), 16) / 255).map((v) => (v <= 0.03928 ? v / 12.92 : ((v + 0.055) / 1.055) ** 2.4));
  return 0.2126 * c[0] + 0.7152 * c[1] + 0.0722 * c[2];
}
function amber(t) {
  const c = t.ansi3 ?? t.blocked;
  const a = lum(c), b = lum(t.chrome);
  if (a == null || b == null) return c;
  return (Math.max(a, b) + 0.05) / (Math.min(a, b) + 0.05) >= 3 ? c : t.foreground;
}

// The agent's icon from the app's program table: a one-color glyph or a picture.
function icon(p, size, color) {
  if (!p?.icon) return null;
  return p.tint ? svg(p.icon).size(size).flex_none().text_color(color) : image(p.icon).w(size).h(size).flex_none();
}

export default class Agents extends View {
  init(_props, cx) {
    if (props()?.sortMenu) return;
    this.folded = new Set();
    // Each agent's last state and when it changed (ms), kept across restarts.
    try { this.changed = JSON.parse(localStorage.getItem("changed") ?? "{}"); } catch { this.changed = {}; }
    if (!this.changed || typeof this.changed !== "object" || Array.isArray(this.changed)) this.changed = {};
    try { this.pendingPins = JSON.parse(localStorage.getItem("pins") ?? "[]"); } catch { this.pendingPins = []; }
    if (!Array.isArray(this.pendingPins)) this.pendingPins = [];
    if (!this.pendingPins.length) localStorage.removeItem("pins");
    this.migratingPins = new Set();
    // terminals() leaves status_ms null, so a child terminal's status change time comes from `hc get`.
    this.sm = new Map();
    this.need = new Set();
    this.inflight = new Set();
    // One timer: the shipped 30 s redraw (ages), and the 4 s status_ms poll in between.
    this.ticks = 0;
    // Things this mod relies on that Herdr does not document; each shows a line at the top when it stops holding.
    this.drift = new Set();
    // herdr-app check runs init() for real: no timer there (it would be stranded when the check tears down).
    if (checking()) return;
    cx.timer.every(4000, (cx) => {
      this.refreshSm(cx);
      if (++this.ticks % 8 === 0) cx.notify();
    });
  }

  // Stamps agents whose state changed. Done and idle count as one: looking at a
  // finished agent turns done into idle, and looking isn't the agent doing anything.
  track(list, now) {
    let dirty = false;
    for (const a of list) {
      const s = a.status === "done" ? "idle" : a.status;
      if (this.changed[a.address]?.s === s) continue;
      this.changed[a.address] = { s, at: now };
      dirty = true;
    }
    if (!dirty) return;
    // Gone and old: the list alone is empty right after a start.
    const listed = new Set(list.map((a) => a.address));
    for (const [k, c] of Object.entries(this.changed)) if (!listed.has(k) && now - c.at > 30 * 86400000) delete this.changed[k];
    localStorage.setItem("changed", JSON.stringify(this.changed));
  }

  // Keep offline pins until their terminal returns, and keep each pending until
  // core echoes the label so a failed write doesn't erase the old pin.
  migratePins(all) {
    const listed = new Map(all.filter((t) => t.state === "live").map((t) => [t.address, t]));
    const pending = this.pendingPins.filter((address) => {
      const terminal = listed.get(address);
      if (!terminal) return true;
      if (terminal.labels?.["herdr.pinned"]) return false;
      if (!this.migratingPins.has(address)) {
        this.migratingPins.add(address);
        run("terminal.pin", { terminal: address, pinned: true });
      }
      return true;
    });
    if (pending.length === this.pendingPins.length) return;
    this.pendingPins = pending;
    if (pending.length) localStorage.setItem("pins", JSON.stringify(pending));
    else localStorage.removeItem("pins");
  }

  since(a) {
    return this.changed[a.address]?.at ?? 0;
  }

  // status_ms of working terminals that carry a bg label, read with `hc get` (render() fills `need`).
  // Re-read on every tick while needed: a new turn moves status_ms, and a cached value would keep the orbit.
  // Entries no longer needed are dropped, so the cache holds only what is on screen.
  refreshSm(cx) {
    for (const addr of this.sm.keys()) if (!this.need.has(addr)) this.sm.delete(addr);
    if (!this.need.size || window()?.visible === false) return;
    // One request per terminal at a time; an unreachable machine holds up only its own terminals.
    // A terminal on another machine is read every 4th tick (16 s): each read crosses the network.
    for (const addr of this.need) {
      if (this.inflight.has(addr)) continue;
      if (addr.includes("/") && this.ticks % 4 !== 0) continue;
      this.inflight.add(addr);
      cx.spawn(async (cx) => {
        try {
          const got = JSON.parse((await hc(["get", addr, "--json"])).stdout);
          // hc get always carries status_ms (null before the first report): a missing key means hc renamed it.
          if (got && typeof got === "object" && !("status_ms" in got) && !this.drift.has("status_ms")) {
            this.drift.add("status_ms");
            cx.notify();
          }
          const ms = got?.status_ms;
          if (Number.isFinite(ms) && this.need.has(addr) && this.sm.get(addr) !== ms) { this.sm.set(addr, ms); cx.notify(); }
        } catch {} finally { this.inflight.delete(addr); }
      });
    }
  }

  // Idle or done with background work is "waiting". Working with the status word unchanged since
  // the hook wrote the label (agent.since <= at; since is the core status_ms, which terminals() leaves null)
  // means only background tasks run: "bgwork".
  // A live turn moves it past `at`; blocked ignores the label.
  eff(a) {
    return this.effOf(a.address, a.status, a.since);
  }

  // A child terminal's state by the same rules; its change time is a.since if it is an agent too, else status_ms from hc get.
  kidEff(k) {
    return this.effOf(k.address, kidStatus(k, this.listed), this.agentSince?.get(k.address));
  }

  effOf(addr, status, since) {
    const bg = this.bgOf(addr);
    if (!bg) return status;
    if (status === "idle" || status === "done") return "waiting";
    // A pi `turn` item is the foreground run itself, not background work: keep the spinner.
    if (status === "working" && !bg.items.some((k) => k.kind === "turn")) {
      if (since == null) this.need.add(addr);
      const ms = since ?? this.sm.get(addr);
      if (ms != null && ms <= bg.at) return "bgwork";
    }
    return status;
  }

  bgOf(addr) {
    return this.bgs?.get(addr) ?? null;
  }

  rank(a) {
    return RANK[this.eff(a)] ?? 0;
  }

  // A background task or cron as a tree row under its agent (connector in the border color). No program icon,
  // a type glyph and muted text; not clickable. Dimmed with "stale?" when the label is old.
  // The "stuck?" chip: the watcher's `stuck` label is on the terminal. Amber, softer than "Needs you".
  stuckChip(t) {
    const c = amber(t);
    return div().flex_none().px(5).h(16).rounded(5).bg((t.ansi3 ?? t.blocked) + "1a").border(1).border_color(t.ansi3 ?? t.blocked).text_size(10).text_color(c).flex().items_center().tooltip("The stuck-session watcher poked this session and the background work is still running").child("stuck?");
  }

  bgRow(t, a, k, n, bg, now, lines) {
    const stale = bg.at > 0 && now - bg.at > STALE_MS;
    return h_flex()
      .id(`bg-${a.address}-${n}-${k.kind}-${k.id}`)
      .pl(39)
      .pr(8)
      .h(26)
      .flex_none()
      .gap(0)
      .items_center()
      .text_size(12.5)
      .tooltip(`${k.kind}: ${k.desc}${stale ? " (stale?)" : ""}`)
      .when(stale, (el) => el.opacity(0.55))
      .children(this.connectors(t, lines, true))
      .child(div().mr(8).flex_none().child(svg(`mods/agents-bg/${TYPE_GLYPH[k.kind] ?? "other"}.svg`).size(14).text_color(t.dim)))
      .child(div().flex_1().min_w(0).truncate().text_color(t.dim).child(k.desc))
      .when(stale, (el) => el.child(div().flex_none().mr(6).text_size(10).text_color(t.dim).child("stale?")))
      .when(k.since > 0, (el) => el.child(div().flex_none().text_size(11).text_color(this.stuck.has(a.address) ? amber(t) : t.dim).child(duration(now - k.since))));
  }

  // The tree connector cells in front of a row; a background item's own cell takes the border color.
  connectors(t, lines, dashed = false) {
    return lines.map((l, i) => div().self_start().mt(-4).w(9).h(17).mr(4).flex_none()
      .when(Boolean(l), (el) => el.border_l(1.5).border_color(t.input))
      .when(l === "└" || l === "├", (el) => el.border_b(1.5).rounded_bl(6))
      .when(dashed && Boolean(l) && i === lines.length - 1, (el) => el.border_color(t.border)));
  }


  sortMenu(t) {
    const on = sortOf().id;
    return v_flex()
      .w_full()
      .p(5)
      .bg(t.popover)
      .text_size(12.8)
      .child(div().px(8).pt(4).pb(6).text_size(11).text_color(t.dim).child("Sort agents"))
      .children(SORTS.map((s) => h_flex()
        .id(`sort-${s.id}`)
        .h(31)
        .px(8)
        .gap(9)
        .rounded(7)
        .items_center()
        .text_color(t.foreground)
        .hover((el) => el.bg(t.hover))
        .on_click(() => {
          setShared("agents.sort", s.id);
          closeOverlay(props().overlay);
        })
        .child(svg(`mods/workspace-chrome/${s.icon}.svg`).size(14).flex_none().text_color(t.muted))
        .child(div().flex_1().child(s.label))
        .when(s.id === on, (el) => el.child(svg("mods/workspace-chrome/check.svg").size(14).flex_none().text_color(t.foreground)))));
  }

  peek(addr) {
    run("terminal.peek", { terminal: addr });
  }

  // Live sub-agents of `addr`, depth first, each with the tree lines in front of it.
  tree(all, addr, lead = []) {
    const kids = all.filter((k) => k.parent === addr && k.state === "live");
    return kids.flatMap((k, i) => {
      const last = i === kids.length - 1;
      return [
        { t: k, lines: [...lead, last ? "└" : "├"] },
        ...this.tree(all, k.address, [...lead, last ? "" : "│"]),
      ];
    });
  }

  subRow(t, s, shown, compact) {
    const k = s.t;
    const st = this.kidEff(k);
    const pic = icon(k.program, 14, t.foreground);
    const on = k.address === shown;
    return h_flex()
      .id(`sub-${k.address}`)
      .pl(39)
      .pr(8)
      .rounded(8)
      .h(26)
      .flex_none()
      .gap(0)
      .items_center()
      .text_size(12.5)
      .when(on, (el) => el.bg(t.raised))
      .hover((s) => s.bg(t.hover))
      .on_click(() => (this.listed.has(k.address) ? run("pane.focus", { terminal: k.address }) : this.peek(k.address)))
      .children(this.connectors(t, s.lines))
      .when(Boolean(pic), el => el.child(div().mr(8).child(pic)))
      .child(div().flex_1().truncate().text_color(on ? t.foreground : t.muted).child(k.name || k.template || k.program?.name || k.address))
      .when(this.stuck.has(k.address), (el) => el.child(div().mr(6).child(this.stuckChip(t))))
      .child(this.status(t, { status: st }, compact));
  }

  // compact: a ! for blocked where a header already says "Needs you".
  status(t, a, compact = false) {
    const color = (a.status === "waiting" || a.status === "bgwork" ? t.accent : t[a.status]) ?? t.dim;
    if (a.status === "working") return svg("mods/workspace-chrome/spinner.svg").size(12).mx(1).flex_none().text_color(t.working).spin(900);
    if (a.status === "blocked" && compact) return div().size(14).flex_none().rounded(4).bg(t.blocked + "26").text_size(10.5).font_bold().text_color(t.blocked).flex().items_center().justify_center().child("!");
    if (a.status === "blocked") return div().flex_none().px(6).h(18).rounded(5).bg(t.blocked + "26").text_size(10.5).font_semibold().text_color(t.blocked).flex().items_center().child("Needs you");
    // Waiting: idle, but background work is running. A ring with a dot, slowly pulsing.
    if (a.status === "bgwork") return svg("mods/agents-bg/orbit.svg").size(13).mx(0).flex_none().text_color(t.accent ?? t.dim).spin(2600);
    if (a.status === "waiting") return div().size(9).mx(2).flex_none().rounded(5).border(1.5).border_color(t.accent ?? t.dim).flex().items_center().justify_center().loop("opacity", { from: 0.4, to: 1, period: 2600 }).child(div().size(3).rounded(2).bg(t.accent ?? t.dim));
    // Idle: a ring; done: a dot.
    if (a.status === "idle") return div().size(7).mx(3).flex_none().rounded(4).border(1.5).border_color(t.idle ?? t.dim);
    return div().size(7).mx(3).flex_none().rounded(4).bg(a.status === "done" ? color : t.dim + "00");
  }

  render(cx) {
    const t = theme();
    if (props()?.sortMenu) return this.sortMenu(t);
    const collapsed = narrow();
    const sort = sortOf();
    let list = agents();
    this.listed = new Map(list.map((a) => [a.address, a.status]));
    const all = terminals();
    this.bgs = new Map();
    this.stuck = new Set();
    this.need = new Set();
    this.agentSince = new Map(list.map((a) => [a.address, a.since]));
    let newer = 0;
    for (const term of all) {
      const sv = term?.labels?.stuck;
      if (sv != null && String(sv) !== "") this.stuck.add(term.address);
      const bg = parseBg(term);
      if (bg?.newer) newer = Math.max(newer, bg.newer);
      else if (bg) this.bgs.set(term.address, bg);
    }
    // An agent shown in a pane is a terminal Herdr placed, so it carries labels (herdr.space, herdr.tab): agents on
    // screen but no labels object on any of their terminals means the field moved, and no background work would show.
    const notes = [];
    const agentTerms = all.filter((x) => this.listed.has(x?.address));
    if (agentTerms.length > 0 && !agentTerms.some((x) => x?.labels && typeof x.labels === "object")) notes.push("terminals() has no labels field any more: background work cannot show");
    if (newer) notes.push(`a bg label uses schema v${newer}, this mod reads v${BG_SCHEMA}: those rows are hidden`);
    if (this.drift?.has("status_ms")) notes.push("hc get --json has no status_ms: the orbit icon cannot show");
    this.migratePins(all);
    const shown = focused()?.agent;
    const now = Date.now();
    this.track(list, now);
    // A kept sub-agent (one with a pane) is in agents() too: where a tree shows
    // it, it gets no row of its own, unless it's pinned.
    const nested = new Set(collapsed ? [] : list.flatMap((a) => this.tree(all, a.address).map((s) => s.t.address)));
    list = list.filter((a) => a.pinned || !nested.has(a.address));
    const tabCounts = new Map();
    for (const a of list) tabCounts.set(a.tab, (tabCounts.get(a.tab) ?? 0) + 1);
    const byPriority = sort.id === "priority";
    // A helper's done is its own row's news: it doesn't pull a working parent out of Working.
    const kidRank = (k) => { const s = this.kidEff(k); return RANK[s === "done" ? "idle" : s] ?? 0; };
    const urgency = new Map(list.map((a) => [a.address, Math.max(this.rank(a), ...this.tree(all, a.address).map((s) => kidRank(s.t)))]));
    const rankOf = (a) => urgency.get(a.address);
    if (byPriority) list = [...list].sort((x, y) => rankOf(y) - rankOf(x) || (rankOf(x) === 1.5 ? Number(this.stuck.has(y.address)) - Number(this.stuck.has(x.address)) : 0) || this.since(y) - this.since(x) || y.seq - x.seq);
    const pinned = list.filter((a) => a.pinned);
    const rest = list.filter((a) => !a.pinned);
    list = [...pinned, ...rest];
    setAgentOrder(list.map((a) => a.address));

    // Rows under `addr`: its live child terminals (each followed by its own subtree), then its own
    // background items, all on one set of connector lines. `lead` is the connector cells above.
    const under = (addr, lead) => {
      const kids = all.filter((k) => k.parent === addr && k.state === "live");
      const bg = this.bgOf(addr);
      const shownItems = bg ? bg.items.slice(0, MAX_BG_ROWS) : [];
      const hidden = bg ? bg.items.length - shownItems.length : 0;
      const moreRow = bg && (hidden > 0 || bg.truncated);
      const nBg = shownItems.length + (moreRow ? 1 : 0);
      const out = kids.flatMap((k, i) => {
        const last = i === kids.length - 1 && nBg === 0;
        return [this.subRow(t, { t: k, lines: [...lead, last ? "└" : "├"] }, shown, byPriority), ...under(k.address, [...lead, last ? "" : "│"])];
      });
      const owner = { address: addr };
      shownItems.forEach((k, n) => out.push(this.bgRow(t, owner, k, n, bg, now, [...lead, n === nBg - 1 ? "└" : "├"])));
      if (moreRow) {
        out.push(h_flex().pl(39).pr(8).h(26).flex_none().items_center().text_size(11.5).text_color(t.dim)
          .children(this.connectors(t, [...lead, "└"], true))
          .child(hidden > 0 ? `+${hidden} more${bg.truncated ? "…" : ""}` : "more…"));
      }
      return out;
    };

    const withKids = (a, i) => {
      const subs = collapsed ? [] : this.tree(all, a.address);
      const r = row(a, i, subs);
      if (collapsed || this.folded.has(a.address)) return [r];
      return [r, ...under(a.address, [])];
    };

    // The fold chevron; folded, the count too, colored by the most urgent one.
    const fold = (a, subs) => {
      const nbg = (this.bgOf(a.address)?.items.length ?? 0) + subs.reduce((n, s) => n + (this.bgOf(s.t.address)?.items.length ?? 0), 0);
      const sts = subs.map((s) => this.kidEff(s.t));
      if (nbg) sts.push("waiting");
      const top = sts.reduce((m, s) => ((RANK[s] ?? 0) > (RANK[m] ?? 0) ? s : m), null);
      const open = !this.folded.has(a.address);
      return div()
        .id(`fold-${a.address}`)
        .h(18)
        .px(3)
        .gap(3)
        .flex()
        .items_center()
        .rounded(4)
        .text_size(11)
        .text_color(open ? t.dim : ((top === "waiting" || top === "bgwork" ? t.accent : t[top]) ?? t.dim))
        .cursor_pointer()
        .hover((s) => s.bg(t.hover).text_color(t.foreground))
        .on_click((_e, cx) => {
          cx.stop_propagation();
          open ? this.folded.add(a.address) : this.folded.delete(a.address);
          cx.notify();
        })
        .child(svg(`mods/workspace-chrome/chevron-${open ? "down" : "right"}.svg`).size(11).flex_none())
        .when(!open, (el) => el.child(String(subs.length + nbg)));
    };

    // A row reads "space \u00b7 detail": the detail is a tab someone named or the
    // agent's own title, never an automatic tab number unless two rows would
    // otherwise read the same.
    // Read the pane snapshot once: every host read copies the whole list into JS.
    const leads = leadPanes(panes());
    const tabs = new Map(spaces().flatMap(s => s.tabs).map(tab => [tab.id, tab]));
    const labels = new Map(list.map(a => {
      const tab = tabs.get(a.tab);
      const many = tabCounts.get(a.tab) > 1;
      return [a.address, tab ? title(many ? { ...tab, named: false } : tab, many ? a : leads.get(a.tab)) : (a.title || a.program?.name || "")];
    }));
    const label = (a) => labels.get(a.address);
    const detail = new Map(list.map(a => [a.address, /^\d+$/.test(label(a)) ? null : label(a)]));
    const seen = {};
    for (const a of list) { const k = `${a.space_name}\u0000${detail.get(a.address) ?? ""}`; seen[k] = (seen[k] ?? 0) + 1; }
    for (const a of list) {
      if (detail.get(a.address) == null && seen[`${a.space_name}\u0000`] > 1) detail.set(a.address, label(a));
    }

    const row = (a, i, subs = []) => {
      const pic = icon(a.program, 16, t.foreground);
      const more = detail.get(a.address);
      // An agent on another machine (`vps/t7`) says which.
      const machine = a.address.includes("/") ? a.address.split("/")[0] : null;
      if (collapsed) {
        return h_flex()
          .id(`ag-${a.address}`)
          .h(26)
          .mx(6)
          .px(2)
          .rounded(6)
          .flex_none()
          .items_center()
          .gap(4)
          .when(a.focused, (el) => el.bg(t.selected))
          .hover((s) => s.bg(t.hover))
          .on_click(() => run("pane.focus", { pane: a.pane }))
          .child(div().flex_1().min_w(0).whitespace_nowrap().text_right().text_color(a.focused ? t.foreground : t.muted).child(String(i + 1)))
          .when(this.stuck.has(a.address), (el) => el.child(div().size(5).flex_none().rounded(3).bg(amber(t))))
          .child(h_flex().w(14).flex_none().items_center().justify_center().child(this.status(t, { ...a, status: this.eff(a) }, true)));
      }
      const when = this.since(a);
      const idle = this.eff(a) === "idle" && !a.focused;
      const isPinned = a.pinned;
      const pin = div()
        .id(`pin-${a.address}`)
        .flex_none()
        .p(2)
        .rounded(4)
        .text_color(t.dim)
        .cursor_pointer()
        .hover((s) => s.bg(t.hover).text_color(t.foreground))
        .tooltip(isPinned ? "Unpin" : "Pin to the top")
        .on_click((_e, cx) => {
          cx.stop_propagation();
          run("terminal.pin", { terminal: a.address, pinned: !isPinned });
          // The row moves away from under the pointer, and no hover-out comes.
          this.hovered = null;
          cx.notify();
        })
        .child(svg(`mods/workspace-chrome/${isPinned ? "pin-off" : "pin"}.svg`).size(13));
      // Under a space header the space goes without saying; an automatic tab number says nothing.
      // Without a space header above (priority, pinned) the row names its space.
      const full = byPriority || isPinned;
      const name = full ? a.space_name || label(a) : more ?? (/^\d+$/.test(label(a)) ? a.program?.name || label(a) : label(a));
      return h_flex()
        .id(`ag-${a.address}`)
        .px(8)
        .h(30)
        .flex_none()
        .rounded(8)
        .items_center()
        .gap(9)
        .when(a.focused, (el) => el.bg(t.selected))
        .cursor_pointer()
        .hover((s) => s.bg(t.hover))
        .on_hover((on, cx) => {
          if (on) this.hovered = a.address;
          else if (this.hovered === a.address) this.hovered = null;
          cx.notify();
        })
        .on_click(() => run("pane.focus", { pane: a.pane }))
        .when(Boolean(pic), el => el.child(div().id(`agent-fold-${a.address}`)
          .when(subs.length > 0 || Boolean(this.bgOf(a.address)), el => el.on_click((_e, cx) => {
            cx.stop_propagation();
            this.folded.has(a.address) ? this.folded.delete(a.address) : this.folded.add(a.address);
            cx.notify();
          })).child(pic)))
        .child(h_flex().flex_1().min_w(0).gap(5).items_center()
          .child(div().min_w(0).max_w(full && more ? 120 : 200).truncate().text_color(idle ? t.muted : t.foreground).child(name))
          .when(full && Boolean(more), el => el.child(div().flex_1().min_w(0).truncate().text_color(t.dim).child(`\u00b7 ${more}`))))
        .when(Boolean(machine), el => el.child(div().text_size(10).text_color(t.dim).child(machine)))
        .when(subs.length > 0 || Boolean(this.bgOf(a.address)), el => el.child(fold(a, subs)))
        .when(this.hovered === a.address, el => el.child(pin))
        .when(this.hovered !== a.address && Boolean(when), el => el.child(div().flex_none().text_size(11).text_color(t.dim).child(duration(now - when))))
        .when(this.stuck.has(a.address), (el) => el.child(this.stuckChip(t)))
        .child(this.status(t, { ...a, status: this.eff(a) }, byPriority && !isPinned));
    };

    // Groups in list order: spaces (grouped) or priority sections. Agents of a
    // space are next to each other in agents(), so neighbours make a group.
    const groups = pinned.length ? [{ id: "pinned", label: "Pinned", status: null, members: pinned }] : [];
    for (const a of rest) {
      const r = rankOf(a) || RANK.idle;
      const id = byPriority ? `sec-${r}` : `sp-${a.space}`;
      if (groups.at(-1)?.id === id) groups.at(-1).members.push(a);
      else groups.push({ id, label: byPriority ? SECTION[r] : a.space_name || "", status: byPriority ? SECTION_STATUS[r] : null, members: [a] });
    }

    // A group's header; it folds the group. Folded, it says how many and the most urgent state.
    const header = (g) => {
      const open = !this.folded.has(g.id);
      const top = g.members.reduce((m, a) => { const e = this.eff(a); return (RANK[e] ?? 0) > (RANK[m] ?? 0) ? e : m; }, null);
      return h_flex()
        .id(g.id)
        .px(8)
        .pt(8)
        .h(30)
        .flex_none()
        .gap(6)
        .items_center()
        .text_size(11)
        .font_medium()
        .cursor_pointer()
        .hover((s) => s.text_color(t.foreground))
        .on_click((_e, cx) => {
          open ? this.folded.add(g.id) : this.folded.delete(g.id);
          cx.notify();
        })
        .child(div().truncate().text_color((g.status === "waiting" ? t.accent : t[g.status]) ?? t.dim).child(g.label))
        .when(byPriority || !open, (el) => el.child(div().text_color(t.dim).child(String(g.members.length))))
        .child(div().flex_1())
        .when(!open, (el) => el
          .when(!byPriority && top && top !== "idle", (el) => el.child(this.status(t, { status: top }, true)))
          .child(svg("mods/workspace-chrome/chevron-right.svg").size(11).flex_none().text_color(t.dim)));
    };
    const rows = collapsed
      ? list.flatMap(withKids)
      : groups.flatMap((g) => [header(g), ...(this.folded.has(g.id) ? [] : g.members.flatMap(withKids))]);

    return v_flex()
      .size_full()
      .min_h(0)
      .bg(t.chrome)
      .border_t(1)
      .border_color(t.border)
      .text_size(13)
      .when(!collapsed, (el) =>
        el.child(
          h_flex()
            .px(16)
            .h(41)
            .pt(14)
            .pb(5)
            .flex_none()
            .items_center()
            .justify_between()
            .child(div().text_size(11.5).font_medium().text_color(t.dim).child("Agents"))
            .child(
              div()
                .id("ag-sort")
                .text_size(11)
                .text_color(t.dim)
                .hover((s) => s.text_color(t.foreground))
                .on_click(() => openOverlay({ mod: "agents-bg", kind: "popup", width: 200, height: 140, props: { sortMenu: true } }))
                .tooltip(`Sort agents: ${sort.label}`)
                .child(svg(`mods/workspace-chrome/${sort.icon}.svg`).size(14)),
            ),
        ),
      )
      .when(notes.length > 0 && !collapsed, (el) =>
        el.child(div().id("ag-drift").mx(12).mb(6).px(8).py(4).rounded(6).bg((t.ansi3 ?? t.blocked) + "1a").text_size(11).text_color(t.foreground)
          .child(`agents-bg needs an update (herdr-tools): ${notes.join("; ")}.`)),
      )
      .when(list.length === 0 && !collapsed, (el) =>
        el.child(div().px(12).text_size(12).text_color(t.dim).child("No agent status yet. Agents show up here when they report their status. Older versions and agents inside tmux may not.")),
      )
      .child(v_flex().id("ag-list").flex_1().min_h(0).px(collapsed ? 0 : 8).overflow_y_scrollbar().mode("always").children(rows))
      .when(collapsed, (el) =>
        el.child(
          h_flex()
            .h(28)
            .items_center()
            .justify_center()
            .child(
              div()
                .id("collapse")
                .text_size(13)
                .text_color(t.dim)
                .hover((s) => s.text_color(t.foreground))
                .on_click(toggleSidebar)
                .child("»"),
            ),
        ),
      );
  }
}
