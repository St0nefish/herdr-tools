# Agents (background work)

The Agents sidebar list with background work shown. A Claude Code session that stopped its turn but still has a
CI monitor, shell or subagent running no longer reads "idle": it gets its own icon and "Waiting" section, and its
background items hang under it as tree rows. A clone of Herdr's shipped `agents` mod. No preview.png: a capture shows
the whole window, including private session text, and the popup can only be opened over the live window.

## What you see

The shipped Agents list (priority or grouped by space, pins, rail mode, sort menu), plus:

- A **waiting** icon for an idle or done agent with background items: a 9 px ring with a dot, pulsing slowly, in the theme accent.
- An **orbit** icon for an agent that reads `working` but only runs background tasks: a faint ring with a dot orbiting
  every 2.6 s, in the accent color. It is not the working spinner (900 ms arc, working color) and not the idle ring.
- Under an agent, after its real child terminals, one tree row per background task or cron, joined to the same
  connector lines. Every child terminal, at any depth, shows its own items directly beneath it (one level deeper),
  after its own children and before its next sibling. Each has a 14 px type glyph (shell, monitor, subagent, clock for crons, dot for others),
  muted text (desc, or the schedule, or "wakeup"), and its age on the right (tasks only: crons have no `since`). No program
  icon, no hover highlight, no click; a tooltip shows the type and the full description.
  Real child terminals keep their icon, brighter text and click-to-peek.
- At most 6 items, then a last row "+N more". The label's `truncated: true` adds an ellipsis.
- Items dim to 55% with a "stale?" marker when the label's `at` is over 12 h old.
- In priority sort a **Waiting** section sits between Working and Idle (header in the accent color).

## How it behaves

- Data: each terminal's hc label `bg`, JSON `{"v":1,"at":<ms>,"tasks":[{id,type,desc,agent_type?,since}],"crons":[{id,schedule,recurring}],"truncated"?}`,
  written by a Claude Code hook. Missing or invalid JSON means no background work; parsing never throws in render.
- Status per agent: blocked ignores the label. idle or done with items: waiting. `working` with items and
  `agent.since <= bg.at`: orbit, in Waiting (the hook writes the label after the turn ends; a live turn moves `since` past `at`).
  Otherwise the normal state, with bg rows still shown. (`since` from `agents()` is the core's `status_ms`;
  `terminals()` leaves `status_ms` null.) Child terminals follow the same rules; unless they are agents too they have no
  `since`, so the mod reads their `status_ms` with `hc get <addr> --json` every 4 s (only for working terminals carrying a
  label and no `since`, top-level agents included; at most one request per terminal at a time, so an unreachable
  machine holds up only its own terminals; skipped while the window is hidden; a `machine/t7` address works as is, read every 16 s instead) and shows the plain
  spinner until the first answer. It re-reads on every tick, since a new turn moves `status_ms`, and forgets terminals
  that no longer need it.
- A top-level row's section counts its descendants: a child that is waiting or orbiting makes an idle parent read Waiting.
- The chevron folds helpers and background rows together; folded it shows the count (hc children plus bg items, including children's), colored by the most urgent.
- `setAgentOrder` still gets the displayed order; rail mode shows only the status glyphs.
- Sort menu popup opens `agents-bg`, not `agents`.
- **stuck?**: a terminal (agent row or child-terminal row) whose hc label `stuck` is any non-empty string (the stuck-session watcher
  sets `stuck=<epoch ms>` after poking N times without the work ending, and removes it when the work ends) gets a small amber
  `stuck?` chip (theme `ansi3`, ansi3 border; its text, the ages and the rail dot use the foreground color instead where ansi3 is
  under 3:1 against the chrome, e.g. bright yellow on a light theme) just before its status icon, and its items' age text turns amber. It does not change the row's section,
  but within Waiting (priority sort only) stuck rows sort first. In rail mode a 5 px amber dot replaces the chip.

## Built from

- `mods/agents-bg/main.js`, `mod.json` (`place: none`), SVGs `orbit.svg`, `shell.svg`, `monitor.svg`, `subagent.svg`, `cron.svg`, `other.svg`
  (referenced as `svg("mods/agents-bg/<name>.svg")`, tinted by text color).
- `herdr`: `agents`, `terminals` (labels), `panes`, `spaces`, `focused`, `run`, `theme`, `shared`, `setShared`, `setAgentOrder`, `openOverlay`, `closeOverlay`, `props`, `window`, `layout`, and `hc` (for `hc get`: the mod
  runs `hc`).
- Animation natively: `.spin(2600)` on the orbit svg, `.loop("opacity", ...)` on the waiting ring.
- One timer, like the shipped mod: every 4 s it polls `status_ms` (when needed) and every 8th tick redraws for the ages
  (32 s; the shipped mod redraws every 30 s).
- Reuses `mods/workspace-chrome/*.svg` (spinner, chevrons, pin) from the shipped app.
- Needs the `bg` label producer (the `herdr` Claude Code plugin, `plugins/herdr` in this repo); without it the mod looks like the shipped Agents.

## Watch out

- Shipped `main` draws agents with `sheet-side` (`part: agents`), not the `agents` mod. Point a cloned layout's block at `{"mod":"agents-bg"}`;
  `layout.clone` switches to the clone at once.
- Sort (`agents.sort`) is shared with the shipped sidebar.
- Background rows are not interactive; click-through goes nowhere.
- The orbit rule needs the status word and the label written in that order by the hook; clock skew or a hook that
  writes the label before the status changes shows a spinner instead. A wake-up turn that keeps the status word
  `working` does not move `since`, so the orbit stays until that turn's `Stop` writes a new `at`.
- A pi `turn` item (a long pi run, `pi/herdr-tools.ts`) is foreground work: it never makes the orbit, the pi keeps its spinner.
- Labels with a `v` other than 1 are ignored; a `v` above 1 also puts a one-line amber note at the top of the list
  ("agents-bg needs an update"). The same note appears when `terminals()` stops carrying a `labels` object on agent
  terminals, or `hc get --json` stops carrying `status_ms`: both are undocumented fields this mod depends on.
- `herdr-tools check-upstream` tells when the shipped `agents` mod (base copy in `upstream/`) has changed: re-merge then.
- Tree connectors for items are drawn like helpers' (a `├`/`└` cell per row); they are not dashed, because dashed borders drew nothing.
- `init()` starts no timer under `herdr-app check` (`checking()`), so the check prints no stranded-timer warning.

## Done when

- `herdr-app check mods/agents-bg` passes.
- Idle agent with a labelled monitor shows the waiting icon, in Waiting under priority sort, with a tree row for the monitor.
- Working agent with a label and `since <= at` shows the orbit icon; with `since > at` shows the spinner and still its rows.
- Label older than 12 h dims its rows with "stale?". An agent with hc children and items shows children first, then items, joined by connectors.
- Removing the label returns the row to plain idle/working.
