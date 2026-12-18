# agents-bg: Agents sidebar with background work

A clone of Herdr's shipped `agents` mod. It reads the hc label `bg` that the `herdr` Claude Code plugin
(plugins/herdr in this repo) puts on each terminal, and shows shells, monitors, subagents and crons under their agent.
See `RECIPE.md` for the full behavior.

A terminal carrying the hc label `stuck` (set by the stuck-session watcher in the `herdr` plugin) shows an amber `stuck?`
chip next to its status icon, in the rail an amber dot, and its items' ages turn amber; stuck rows sort first within Waiting.

## Install

    cp -r mods/agents-bg ~/.config/herdr-app/mods/
    herdr-app check ~/.config/herdr-app/mods/agents-bg

Shipped mods are overwritten at app start; this one is a separate folder so it survives.
Point a cloned layout at it, never the shipped `main`:

    herdr-app do layout.clone '{"name":"main","as":"main-bg"}'   # clones AND switches to it

In `~/.config/herdr-app/layouts/main-bg.json` set the Agents block's content to `{"mod":"agents-bg"}`
(shipped `main` uses `sheet-side` with `part: agents` there).

## Verified (live window, as an overlay via `mod.open agents-bg`, fabricated labels, grouped-by-space sort)

- `herdr-app check` passes. `tests/agents-bg.test.mjs` covers label parsing, the status rules and the drift probes in node.
- Waiting icon (idle/done agent with items), orbit icon (working, `agent.since <= bg.at`), normal spinner when `since > at`.
- Recursion: a child terminal (working, label `bg`, `status_ms <= at`) shows the orbit and its own items nested under it, followed by the parent's own items (live window, real hc child with a real label).
- Tree rows under the agent with connectors, type glyphs, ages, fold chevron, stale dimming; real child terminal trees unchanged.

## Not verified

- `stuck?` marker: `herdr-app check` passes, and a fabricated `stuck` label (a number on a real agent, a non-numeric string on a real child)
  caused no errors in `herdr-app status` and was removed again. It was NOT looked at: no screenshots were taken, so the chip's placement,
  color, the rail dot, the amber ages and the Waiting sort order are unseen.
- Priority sort "Waiting" section (the shared sort was left alone).
- Rail mode, pins with bg items, `setAgentOrder` navigation, the 6-row cap with "+N more" and `truncated`.
- Use inside a cloned layout (no layout switch).
- Child terminals' change time comes from `hc get` (polled every 4 s, a remote one every 16 s, re-read each tick), because `terminals()` has `status_ms` null; spinner until the first answer, and a remote child costs an `hc get` per poll. The per-tick re-read and the merged timer passed `herdr-app check` only, not a live window. Not tested: a done/idle child with items, deeper than one level, folded counts with nested items, parent-Waiting-from-child in priority sort.
- Real hook output: the window saw only fabricated labels. A real cron-only session (live, hook capture) is `done` with a
  label `{"v":1,"at":…,"tasks":[],"crons":[{"id":…,"schedule":"53 12 18 12 *","recurring":false}]}`, which `parseBg` reads as
  one cron item, so the row should read waiting; not looked at in the window. The orbit rule uses `agents()[].since` as `status_ms`; not checked against a real session that is running only background tasks.
- No preview.png for either mod.
