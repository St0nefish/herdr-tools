# sidebar-all recipe

Rebuilds `mods/sidebar-all/` from the shipped Herdr mods and the agents-bg clone. Shipped mods are read-only and replaced on
every Herdr start: clone, mark the changes, keep the base under `upstream/` (see `upstream/origin.json`).

## Sources (Herdr 0.1.21, `~/.config/herdr-app/mods/`)

| Clone | Cloned from | Base copy | Kept as shipped |
|---|---|---|---|
| `spaces.js` | `sheet-side/spaces.js` | `upstream/spaces.js` | all but `grouped()` / `rows()` |
| `sidebar.js` | `sheet-side/sidebar.js` | `upstream/sidebar.js` | whole file, no change |
| `agents.js` | `agents-bg/mods/agents-bg/main.js`, itself a clone of shipped `agents/main.js` | `upstream/main.js` (the shipped `agents` base) | status rules, bg rows, trees, `stuck?`, pins |
| `main.js` | new; shape of `sheet-side/main.js` (`spaceList`, `search`, `agentsTitle`) | none | |
| `logic.js` | new | none | |

Assets: `orbit.svg shell.svg monitor.svg subagent.svg cron.svg other.svg` copied from agents-bg; the rest are the shipped
`mods/workspace-chrome/*.svg` (listed in `origin.json`).

## Changes against the clones

`spaces.js`

- `grouped(t, collapsed, sp, ms, colors, hooks)`: new `hooks` argument `{machineStatus(m), statusIcon(status), after(space)}`.
- The single-machine shortcut is gone: this computer always gets a header (with `+`, and the machine status).
- The header's connection dot became the icon's badge (rail style) so the status icon can take its place; `+` has a tooltip.
- Each space row is followed by `hooks.after(space)`; `activeAt` (scroll-to-active) counts those rows.
- `menu()` unchanged: it opens the `sheet-side` popup.

`agents.js`

- `export class AgentRows` (no `View`): constructor = the old `init`; `prepare(t, collapsed)` = the data half of `render()`;
  `rows(a, i)` = `withKids` (row, helpers, background items) for one agent.
- Gone: sort menu, `agents.sort`, priority sections, group headers, the "Agents" heading, the rail collapse button.
  The machine tag on a row and the space name on pinned rows are gone too (the headers above say them).
- SVG paths `mods/sidebar-all/*.svg`.

## Update procedure

`herdr-tools check-upstream` names a shipped file that moved. For each, in a worktree:
`git merge-file sidebar-all/mods/sidebar-all/<clone> sidebar-all/upstream/<base> <shipped file>`, resolve markers, then
`herdr-app check sidebar-all/mods/sidebar-all`, `node --test tests/sidebar-all.test.mjs`, copy the shipped file over its
base and bump `herdr_app` in `origin.json`. `agents.js` also follows agents-bg: merge its changes in by hand.

## Layout

`layout.patch.jq` (see README; run it from the source layout to a new file, never onto itself). The installer's `all_layout_rewrite` (`src/install.rs`) does the same, and `test.sh` compares the patch with `tests/fixtures/layouts/main-bg.all.json`. Any layout whose `sidebar-lists` column holds the `spaces` and `agents` blocks takes it.
