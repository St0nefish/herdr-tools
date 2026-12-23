# sidebar-all: one sidebar for machines, spaces and agents

An alternative to the two stacked list blocks of the `main-bg` sidebar (spaces on top, agents below). One block lists
**machines** (a header each, with a `+` that makes a space on that machine, a connection badge and the most urgent agent status
of the machine: blocked > done > working > idle), **spaces** under each machine (the shipped rows: marks, colors, git labels,
drag-reorder inside a machine, the shipped right-click menu), and **agents** under their space (the agents-bg rows:
waiting and orbit icons, helper / shell / monitor / subagent / cron tree rows, `stuck?` chip, folds, pins). Agents whose space
is not in the list (a machine whose layout has not loaded yet) sit in a trailing **Other** group; none is dropped.

It is a mode, not a replacement: the two-block layouts keep working unchanged. Pick the mode by the layout.

## Install

    herdr-tools install --only mod-sidebar-all --all-layout main --yes

copies the mod (and runs `herdr-app check` on it) and makes the layout `main-all`: it runs `herdr-app do layout.clone`
(which switches the window to the clone at once) and rewrites the clone as below. Any layout whose `sidebar-lists`
column holds the `spaces` and `agents` blocks works (`main`, `main-bg`). A layout without that column (`terminals`,
`win98`) is refused with an error and nothing is cloned, but only when that layout exists as a file in
`~/.config/herdr-app/layouts/`; a shipped layout that is not a file there cannot be checked first, so it is cloned and
then, when it cannot be rewritten, the run ends in an error that says the window is on the unpatched clone and gives the
`layout.switch` command back (the clone is recorded in `install.json`, `patched: false`). Without `--all-layout` only the
mod is copied and the layout is left alone (the installer prints the command to use); re-running is safe (`up-to-date`; an
existing `main-all` that does not use the mod is reported, never overwritten). `herdr-tools doctor` shows `layout-all` (PASS
when a layout uses it; a skip otherwise: this mode is optional).

By hand instead, from a checkout of this repo (the jq patch is not built into the binary):

    cp -r sidebar-all/mods/sidebar-all ~/.config/herdr-app/mods/
    herdr-app check ~/.config/herdr-app/mods/sidebar-all
    cd ~/.config/herdr-app
    jq -f /path/to/herdr-tools/sidebar-all/layout.patch.jq layouts/main.json > layouts/main-all.json
    herdr-app do layout.switch '{"name":"main-all"}'

The patch reads the source layout (`main`, or `main-bg`) and writes the new name: never the same file for both (the shell
would truncate it first). It refuses a layout whose `sidebar-lists` column does not hold exactly the `spaces` and
`agents` blocks. Whether Herdr picks up a layout file written this way without `layout.clone` is not tested; if it does
not, run `herdr-app do layout.clone '{"name":"main","as":"main-all"}'` first and edit the clone's `sidebar-lists` column
by hand: replace its two children by this one block.

    {"id":"lists","type":"block","content":{"mod":"sidebar-all"},"size":{"weight":1},"min":90}

The top (search, sidebar toggle) and foot (machine picker, settings) blocks stay the layout's own `sheet-side` ones.

Switch modes with `layout.switch {name:"main-bg"}` / `{name:"main-all"}` or `ctrl-shift-l` (cycles through all layouts).
`sidebar-all` and `agents-bg` can be installed side by side; each layout points at the one it wants.

## Behaviour

- Machine header: always drawn, this computer included. Click folds it (kept in the mod's own `machines.folded` storage: the
  fold state of the shipped sidebar is not shared). The status icon is shown when the machine has agents; a `!` badge for blocked.
- Space rows are the shipped `SpaceList` rows, worktrees nested under their checkout, unchanged. Their agents follow, indented.
- Agents of a space: shipped agents order (tab, pane) with pinned agents first; folds, pins and ages as in agents-bg.
  There is no sort menu and no Priority/Grouped choice: agents are always under their space.
- `setAgentOrder` gets the displayed order (spaces as drawn, then Other, then the agents of folded machines), so
  `agent.next` / `agent.prev` follow the sidebar and the rail's numbers match it.
- State kept in this mod's own storage, not shared with the other layout (`agents-bg` / sheet-side): fold state
  (`machines.folded`), the agents' "changed" times that give the ages, and `machines.reconnecting`. The first run therefore
  shows every age from zero and starts with nothing folded; switching layouts does not carry them over.
- Rail (sidebar under 160 px): machine icon cells, space marks with their status glyph, and under each space its agents as
  numbered status-glyph rows (no helper rows, as in agents-bg's rail); `»` at the bottom expands.
- An agent belongs to a space by its `AgentInfo.space` (the space id, the same string as `SpaceInfo.id`), falling back to
  the space that lists the agent's `tab`.

## Files

- `mods/sidebar-all/main.js`: the view: heading, scroll, agents-per-space interleave, Other group, rail, agent order.
- `mods/sidebar-all/spaces.js`: clone of `sheet-side/spaces.js` (changes marked `sidebar-all:` in the file).
- `mods/sidebar-all/agents.js`: clone of agents-bg's list, as a class returning the rows of one agent.
- `mods/sidebar-all/sidebar.js`: unmodified copy of `sheet-side/sidebar.js` (rail width, toggle).
- `mods/sidebar-all/logic.js`: the pure parts (grouping, roll-up), tested by `tests/sidebar-all.test.mjs`.
- `layout.patch.jq`, `RECIPE.md`, `upstream/` (the shipped bases for `check-upstream`).

## Not done / watch out

- Registered in `build.rs` (embedded), `install.rs` (`mod-sidebar-all`, `--all-layout`), the doctor and `check-upstream`
  (`upstream/origin.json` lists the extra bases under `also`; `docs/live-check.md` section 6b).
- Checked live by the maintainer, on a hand-made `main-all` layout: it renders, dragging spaces to reorder them within a machine
  works, and the active-space highlight was removed at their request. Machines cannot be reordered: Herdr offers no way
  to, by design.
- Not tried live: `--all-layout` itself (`layout.clone` plus the Rust rewrite; it is tested against a stub `herdr-app` and
  compared with the jq patch's output), the rail mode, agents of remote machines landing under their space, and whether
  Herdr reloads a layout file rewritten after the switch.
- The space context menu opens `sheet-side`'s popup, so it needs the shipped `sheet-side` mod (always installed).
- Spaces cannot be folded (only machines and single agents), the shipped list has no space fold either.
