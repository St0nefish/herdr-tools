// sidebar-all: one sidebar block for machines > spaces > agents, in place of the two stacked blocks of the cloned
// layout (sheet-side `part: spaces` and agents-bg). The spaces list is spaces.js (a clone of sheet-side/spaces.js: machine
// headers with "+" and a status icon, drag-reorder, marks, git labels, the shipped context menus); every space row is
// followed by the rows of its agents, from agents.js (a clone of agents-bg, which clones the shipped agents mod).
// Agents that belong to no listed space come last under "Other". Top and foot of the sidebar stay the layout's own
// sheet-side blocks (part top / foot).

import { View, div, image } from "gpui-kit";
import { h_flex, v_flex, ScrollHandle } from "gpui-base";
import {
  agents,
  checking,
  layout,
  props,
  run,
  setAgentOrder,
  spaces,
  theme,
  window,
} from "herdr";
import { AgentRows } from "./agents.js";
import { RAIL_CELL, SpaceList, railCell } from "./spaces.js";
import {
  DEFAULT_SIDEBAR_WIDTH,
  expanded,
  findNode,
  toggleSidebar,
} from "./sidebar.js";
import { displayOrder, groupAgents, machineOf, rollup } from "./logic.js";

const INDENT = 14;

export default class SidebarAll extends View {
  init(_props, cx) {
    this.spaces = new SpaceList(cx, !checking());
    this.agents = new AgentRows(cx);
    this.scroll = ScrollHandle.new();
    this.folded = new Set(); // "other", for the session
  }

  revealSpace() {
    if (this.spaces.activeAt >= 0)
      this.scroll.scroll_to_item(this.spaces.activeAt);
  }

  cancelSpaceDrag(cx) {
    if (this.spaces.pressed === null) return;
    this.spaces.pressed = this.spaces.over = null;
    cx.notify();
  }

  // The shipped search field, shortened: no shortcut hint (that is sheet-side's menus.js). Shown on macOS only, where
  // the layout's top block holds just the sidebar toggle under the window buttons.
  search(t) {
    return h_flex()
      .id("sidebar-all-search")
      .h(28)
      .flex_1()
      .min_w(0)
      .items_center()
      .px(9)
      .gap(8)
      .rounded(7)
      .bg(t.hover)
      .text_color(t.dim)
      .hover((s) => s.bg(t.selected).text_color(t.foreground))
      .cursor_pointer()
      .on_mouse_down("left", (_e, cx) => cx.stop_propagation())
      .on_click(() => run("app.palette"))
      .child(image("frame/welcome/herdr.png").size(16).rounded(4).flex_none())
      .child(
        div()
          .flex_1()
          .min_w(0)
          .truncate()
          .text_size(12.5)
          .child("Search or run"),
      );
  }

  // "Spaces", then how many agents there are and how many need you.
  heading(t, list) {
    const needs = list.filter((a) => a.status === "blocked").length;
    return h_flex()
      .h(30)
      .flex_none()
      .mt(1)
      .mx(8)
      .px(8)
      .items_center()
      .gap(6)
      .text_size(11.5)
      .font_medium()
      .text_color(t.dim)
      .child("Spaces")
      .when(list.length > 0, (el) =>
        el.child(div().opacity(0.8).child(String(list.length))),
      )
      .when(needs > 0, (el) =>
        el.child(
          div()
            .text_color(t.blocked)
            .child(`${needs} ${needs === 1 ? "needs" : "need"} you`),
        ),
      );
  }

  // The "Other" group's header: agents whose space is not in the list (yet).
  otherHeader(t, n, narrow) {
    // On the rail: one cell like the machine headers' there, no fold (the group is always drawn).
    if (narrow)
      return railCell(
        h_flex()
          .id("sidebar-all-other")
          .h(26)
          .mt(4)
          .w(RAIL_CELL)
          .flex_none()
          .justify_center()
          .items_center()
          .rounded(6)
          .text_size(11)
          .text_color(t.dim)
          .tooltip("Other")
          .child("…"),
      );
    const open = !this.folded.has("other");
    return h_flex()
      .id("sidebar-all-other")
      .h(26)
      .flex_none()
      .px(8)
      .mt(4)
      .gap(7)
      .items_center()
      .text_size(11)
      .text_color(t.dim)
      .cursor_pointer()
      .hover((s) => s.bg(t.hover))
      .rounded(6)
      .tooltip("Agents whose space is not in the list")
      .on_click((_e, cx) => {
        open ? this.folded.add("other") : this.folded.delete("other");
        cx.notify();
      })
      .child(div().flex_1().truncate().child("Other"))
      .child(div().child(String(n)))
      .child(
        div()
          .text_size(11)
          .child(open ? "▾" : "▸"),
      );
  }

  render(cx) {
    const t = theme();
    const node = findNode(layout(), "sidebar");
    const narrow = !expanded(node?.size?.px ?? DEFAULT_SIDEBAR_WIDTH);
    const mac = window()?.platform === "macos";
    const sp = spaces();
    const all = agents();
    const { list, notes } = this.agents.prepare(t, narrow);
    const grouped = groupAgents(list, sp);
    const spaceById = new Map(sp.map((s) => [s.id, s]));

    // A machine's status is the most urgent of all its agents, sub-agents with their own pane included.
    const byMachine = new Map();
    for (const a of all) {
      const m = machineOf(a, spaceById);
      byMachine.set(m, [...(byMachine.get(m) ?? []), a.status]);
    }

    // The rail numbers its agents in the order they are drawn; the same order feeds agent.next/prev.
    let n = 0;
    const drawn = [];
    const place = (xs) =>
      xs.flatMap((a) => {
        const rows = this.agents.rows(a, n++);
        return narrow
          ? rows
          : rows.map((r) => v_flex().flex_none().pl(INDENT).child(r));
      });
    const rows = this.spaces.rows(t, narrow, sp, {
      machineStatus: (m) => rollup(byMachine.get(m) ?? []),
      statusIcon: (status) => this.agents.status(t, { status }, true),
      after: (w) => {
        drawn.push(w.id);
        return place(grouped.bySpace.get(w.id) ?? []);
      },
    });
    const other = grouped.other.length
      ? [
          this.otherHeader(t, grouped.other.length, narrow),
          ...(this.folded.has("other") && !narrow ? [] : place(grouped.other)),
        ]
      : [];
    setAgentOrder(displayOrder(grouped, drawn).map((a) => a.address));

    const active = sp.find((s) => s.active)?.id;
    if (
      active !== this.revealed ||
      this.spaces.activeSpaceAt !== this.revealedAt ||
      this.narrow !== narrow
    ) {
      this.revealed = active;
      // Counted over headers and spaces only: agent rows coming and going above must not scroll the list back.
      this.revealedAt = this.spaces.activeSpaceAt;
      this.narrow = narrow;
      this.revealSpace();
    }

    return v_flex()
      .size_full()
      .min_h(0)
      .bg(t.chrome)
      .text_size(13)
      .on_window_mouse_move((e, cx) => {
        if (e.pressed_button !== "left") this.cancelSpaceDrag(cx);
      })
      .when(mac && !narrow && !window()?.fullscreen, (el) =>
        el.child(h_flex().flex_none().px(8).child(this.search(t))),
      )
      .when(!narrow, (el) => el.child(this.heading(t, all)))
      .when(notes.length > 0 && !narrow, (el) =>
        el.child(
          div()
            .id("sidebar-all-drift")
            .mx(12)
            .mb(6)
            .px(8)
            .py(4)
            .rounded(6)
            .bg((t.ansi3 ?? t.blocked) + "1a")
            .text_size(11)
            .text_color(t.foreground)
            .child(
              `sidebar-all needs an update (herdr-tools): ${notes.join("; ")}.`,
            ),
        ),
      )
      .child(
        v_flex()
          .id("sidebar-all-list")
          .flex_1()
          .min_h(0)
          .px(narrow ? 0 : 8)
          .overflow_y_scrollbar()
          .mode("hover")
          .track_scroll(this.scroll)
          .on_size_change((_size, cx) => {
            if (this.spaces.activeAt < 0) return;
            this.revealSpace();
            cx.notify();
          })
          .on_mouse_up("left", (_e, cx) => this.cancelSpaceDrag(cx))
          .children([...rows, ...other]),
      )
      .when(narrow, (el) =>
        el.child(
          h_flex()
            .h(28)
            .flex_none()
            .items_center()
            .justify_center()
            .child(
              div()
                .id("sidebar-all-expand")
                .text_color(t.dim)
                .hover((s) => s.text_color(t.foreground))
                .tooltip("Expand sidebar")
                .on_click(toggleSidebar)
                .child("»"),
            ),
        ),
      );
  }
}
