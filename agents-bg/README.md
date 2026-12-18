# agents-bg: Agents sidebar with background work

A clone of Herdr's shipped `agents` mod. Reads the hc label `bg` that a Claude Code hook
puts on each terminal (JSON: `{"v":1,"at":ms,"tasks":[{id,type,desc,agent_type?,since}],"crons":[{id,schedule,recurring}],"truncated"?}`).

- Idle or done agent with tasks/crons = **waiting**: a pulsing accent ring-with-dot, own
  "Waiting" section between Working and Idle (priority sort). Working/blocked agents ignore the label for status.
- One sub-row per task/cron (type chip, desc, age; crons show schedule or "wakeup"), after any hc child-terminal rows.
  Same chevron folds them; folded shows the count. Max 6 rows, then "+N more".
- Label older than 12h: rows dimmed with "stale?".
- Absent/invalid label = no background work. Pins, sort menu, rail mode, setAgentOrder are unchanged from the shipped mod.

## Install

    cp -r agents-bg ~/.config/herdr-app/mods/agents-bg
    herdr-app check ~/.config/herdr-app/mods/agents-bg

Shipped mods are overwritten at app start; this one is a separate folder so it survives.
Point a cloned layout at it (never edit the shipped `main`):

    herdr-app do layout.clone '{"name":"main","as":"main-bg"}'   # clones AND switches to it

Then in `~/.config/herdr-app/layouts/main-bg.json` change the Agents block's `content.mod`
to `agents-bg`. Caveat: shipped `main` shows agents through `sheet-side` (`"part": "agents"`),
not the `agents` mod, so on a clone of `main` replace that block's content with
`{"mod":"agents-bg"}` (the `agents` mod is what the personal-layout docs reference).

## Verified

- `herdr-app check` passes.
- Rendered in the live window as an overlay (`mod.open agents-bg`) with fabricated `bg` labels on real agent
  terminals (set, then removed): waiting indicator, task/cron rows, type chips, age, fold chevron, "stale?" dimming,
  working agent with sub-rows, existing hc child trees, in grouped-by-space sort.

## Not verified

- Priority sort "Waiting" section placement (the live shared sort was grouped; not changed).
- Rail/collapsed mode with the waiting glyph, pins with bg, agent navigation order.
- Use inside a cloned layout (no layout switch was done).
- Real hook output (only fabricated labels).
