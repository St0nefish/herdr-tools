# agents-bg: Agents sidebar with background work

A clone of Herdr's shipped `agents` mod. It reads the hc label `bg` that the `herdr` Claude Code plugin
(plugins/herdr in this repo) puts on each terminal, and shows shells, monitors, subagents and crons under their agent.
See `RECIPE.md` for the full behavior.

## Install

    cp -r mods/agents-bg ~/.config/herdr-app/mods/
    herdr-app check ~/.config/herdr-app/mods/agents-bg

Shipped mods are overwritten at app start; this one is a separate folder so it survives.
Point a cloned layout at it, never the shipped `main`:

    herdr-app do layout.clone '{"name":"main","as":"main-bg"}'   # clones AND switches to it

In `~/.config/herdr-app/layouts/main-bg.json` set the Agents block's content to `{"mod":"agents-bg"}`
(shipped `main` uses `sheet-side` with `part: agents` there).

## Verified (live window, as an overlay via `mod.open agents-bg`, fabricated labels, grouped-by-space sort)

- `herdr-app check` passes; the stranded-timer warning is inherited from the shipped mods.
- Waiting icon (idle/done agent with items), orbit icon (working, `agent.since <= bg.at`), normal spinner when `since > at`.
- Tree rows under the agent with connectors, type glyphs, ages, fold chevron, stale dimming; real child terminal trees unchanged.

## Not verified

- Priority sort "Waiting" section (the shared sort was left alone).
- Rail mode, pins with bg items, `setAgentOrder` navigation, the 6-row cap with "+N more" and `truncated`.
- Use inside a cloned layout (no layout switch).
- Real hook output: only fabricated labels. The orbit rule uses `agents()[].since` as `status_ms`; not checked against a real session that is running only background tasks.
- No preview.png for either mod.
