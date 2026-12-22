# New menu (keys)

The + menu (terminal, agents, new space, worktrees) with keyboard selection. A clone of Herdr's shipped `new-menu` mod.
No preview.png: capturing one means opening the popup over the live window.

## How it behaves

- The selection starts on Terminal. Up/down moves over every enabled row and wraps; rows marked "not installed" are skipped.
- Enter runs the selected row. `1` to `9` still start the installed agents, clicking still works, Esc closes.

## Binding it

The installer adds no key: both keys below are usually bound or a matter of taste. In `keys.json`, under `global`:

    "ctrl-shift-t": "mod.open:new-menu-keys",
    "ctrl-shift-enter": "tab.new",

The second line keeps a direct shortcut for a plain terminal. The tab bar's + button still opens the shipped `new-menu`.

## Built from

- `mods/new-menu-keys/main.js`, `mod.json`. The change against `upstream/main.js`: `row()` records the enabled rows in
  `this.rows`, and `on_key_down` handles up, down and enter.
- Start from `herdr-app do mod.clone '{"name":"new-menu","as":"new-menu-keys"}'`, then redo that change.

## Watch out

- Shipped mods are overwritten at app start; never edit `new-menu`. Keep this clone.
- Opening it as an overlay in the live window interrupts typing in the focused terminal.

## Done when

- `herdr-app check mods/new-menu-keys` passes.
- The bound key opens the menu; up/down moves the highlight and Enter starts the highlighted row.
