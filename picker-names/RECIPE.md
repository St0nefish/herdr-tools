# Picker (names)

The ctrl-p "go to a tab" popup, with every row named like the tab bar: a tab you never named shows
its agent's live title instead of "Claude Code" or a number. A clone of Herdr's shipped `picker` mod.
No preview.png: capturing one means opening the popup over the live window, and the window holds private session text.

## What you see

A popup at the top of the window, 640 px wide, 80% of the window high. At the top a text field
("Go to a tab, space or agent…"). Below it, rows grouped by space: a small header per space (colored mark,
space name), then one 32 px row per tab. Spaces with something that needs you come first. Quiet spaces (no agent
running) fold into one "earlier" row with their count. The last rows are "new": a new tab here, a new space on
this computer, and one new space per connected machine.

## How it behaves

- Typing filters tabs, spaces and agents. The selection starts at the first tab row.
- Up/down moves, Enter goes (`tab.select {id}`), clicking a row does the same.
- The "new" rows run `tab.new`, or `space.new {machine}` (empty string for this computer).
- ctrl+d closes the selected tab (`tab.close {id}`). Esc closes the popup.
- Row text is `tabLabel(tab)`, copied from the tabs mod: the tab's own name if the person named it, else
  the lead pane's program name (or "Terminal"), but when the tab is unnamed (or named after its program) and the lead pane is an agent
  whose title says something (not a path, not `user@host`, not the program name) the title wins.
  Status glyphs, emoji and separators before the title are stripped.
- Each space gets a stable color picked from a palette, kept in shared `space.colors`.

## Built from

- `mods/picker-names/main.js`, `mod.json` (`place: none`, overlay popup `at: top`, offset 40, width 640, height 0.8).
- `keys.json`: `{"global":{"ctrl-p":"mod.open:picker-names"}}`. Merge it into the person's `keys.json`; ask before replacing a key they use.
- `herdr` functions: `agents`, `spaces`, `terminals`, `panes`, `run`, `hc` (machine list via `hc machine ls --json`),
  `theme`, `settings`, `props`, `closeOverlay`, `shared`, `setShared`. `gpui-base` `InputState`/`Input`.
- Start from `herdr-app do mod.clone '{"name":"picker","as":"picker-names"}'`, then replace the row label with `tabLabel`.

## Watch out

- Shipped mods are overwritten at app start; never edit `picker`. Keep this clone.
- `tabLabel` is a copy of the tabs mod's logic. If the tab bar changes how it names tabs, this drifts.
- The popup reads `props().overlay` to close itself.
- Anything that opens it as an overlay in the live window interrupts typing in the focused terminal.

## Done when

- `herdr-app check mods/picker-names` passes.
- ctrl-p opens the popup and a tab running an unnamed agent reads like the tab bar.
- Typing filters, Enter switches tab, ctrl+d closes the selected tab, Esc leaves.
