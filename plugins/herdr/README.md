# herdr

Mirrors a Claude Code session's background work into its hc (herdr-core) terminal
label, so a sidebar can show "idle, but waiting on background work" instead of a
plain idle. It also tells a parent terminal when a child session has finished with nothing left running.

```bash
claude plugin marketplace add St0nefish/herdr-kit   # private repo: needs your GitHub access
claude plugin install herdr@herdr-kit
```

Linux and macOS (bash, `jq`). Real payload samples from Claude Code 2.1.352 are in `tests/fixtures/`.

## How it works

`scripts/herdr-bg-report.sh` runs asynchronously on three hook events:

| Event | Action |
|-------|--------|
| `Stop`, `SubagentStop` | Read `background_tasks[]` and `session_crons[]` from the hook payload and write label `bg` on `$HC_TERMINAL_ID` |
| `SessionEnd` | Remove the label (`bg=`) |

`SubagentStop` payloads carry the session's own `background_tasks`/`session_crons` (seen in a live capture), so
a subagent finishing does not blank the session's label.

The hooks run async, so a `SubagentStop` and a `Stop` can overlap: each holds a per-terminal `flock` (in
`$XDG_RUNTIME_DIR`, when there is one) across its read and write, and skips the write when the label already holds a
later snapshot (`w`).

`UserPromptSubmit` deliberately does not clear the label: wake-ups from background
tasks fire it while tasks remain. If both arrays are empty the label is removed.

The hook does nothing (exit 0, no output) when `HC_TERMINAL_ID` is unset, `hc` or
`jq` is missing, or anything fails. It never affects the session.

Environment: `HERDR_BG_HC` overrides the hc binary (default `hc`, used by tests).

## Label contract

Label key: `bg`. Value: one line of compact JSON, always under about 3500 bytes.
This is a contract with the sidebar mod `agents-bg/` in this repo; change it only with a `v` bump.

```json
{"v":1,"at":1797611383755,"w":1797611383755,"tasks":[{"id":"b1","type":"shell","desc":"watch CI run","since":1797611000000},{"id":"a1","type":"subagent","desc":"explore repo","agent_type":"Explore","since":1797611200000}],"crons":[{"id":"c1","schedule":"*/5 * * * *","recurring":true}]}
```

| Field | Type | Meaning |
|-------|------|---------|
| `v` | number | Schema version, currently `1` |
| `at` | number | Epoch milliseconds when the session's last turn ended (`Stop`). A `SubagentStop` can come mid-turn, so it keeps the previous `at` (0 if there was none) |
| `w` | number | Epoch milliseconds when this snapshot was written (any event); orders overlapping writes |
| `tasks[]` | array | In-flight background tasks (may be empty if only crons exist) |
| `tasks[].id` | string | Claude Code task id |
| `tasks[].type` | string | `shell`, `subagent`, `monitor`, `workflow`, `teammate`, `cloud session`, `MCP task` (passed through as reported); `turn` from the pi extension (`pi/herdr-kit.ts`): a pi run in progress, which is foreground work |
| `tasks[].desc` | string | `description`, else `command`, else `name`; control characters (newlines, tabs, escapes) collapsed to a space, at most 120 chars. Absent when size truncation dropped descriptions |
| `tasks[].agent_type` | string | Subagents only; omitted otherwise |
| `tasks[].since` | number | Epoch ms when this id was first seen; carried over from the previous label while the id stays present |
| `crons[]` | array | Session crons: `id`, `schedule`, `recurring` (boolean) |
| `truncated` | boolean | Present and `true` only if the value was shrunk to fit: first `desc` dropped from all tasks, then oldest tasks (by `since`) dropped, and if the crons alone still do not fit, the last crons dropped |

No label at all means no background work was in flight at the last snapshot. Label
values are strings; parse the value as JSON and ignore unknown fields.

## Limitation: turn-end snapshot

The payload is only available on `Stop`/`SubagentStop`, so the label is a snapshot
from the end of the last turn, not live state. A task that finishes while the
session sits idle is not reflected until the next turn ends (finishing normally
wakes the session, which produces a new `Stop`). Consumers should use `at` and `w` to judge
staleness and should not treat a missing refresh as proof the work is still running.

## Child completion alert

`scripts/herdr-child-done.sh` (Stop hook): when a session that has a parent terminal ends a turn with no background
tasks and no scheduled crons, it sends the parent one line (`hc send <parent> …`) naming the child and pointing at
`hc read <child>`. `hc` itself pushes only blocked/error/exit, so a plain finish is otherwise silent, and a session
waiting only on a cron looks finished. Top-level sessions (no parent) do nothing. Opt out with `HERDR_NO_CHILD_ALERT=1`.
The line is typed into the parent's prompt, so the child's address and name are cut to `A-Za-z0-9/_-` and `a-z0-9_-`
(32 chars) first, and a parent that is not a plain address, or is not an agent (no status: a plain shell, where the
line would run as a command), gets nothing. A parent on another machine (`machine/t7`) is told `hc read <machine>/t9`:
the child's own address names a different terminal on the parent's machine. A one-shot cron holds the alert until it has
fired and its follow-up turn has ended (checked live).

## Stuck-session poker

`scripts/herdr-stuck-watch.sh` finds sessions whose background work has run too long (a hung monitor, a shell
in an infinite loop) and asks them to check. It reads each live terminal's `bg` label via `hc get` (`hc ls --json`
carries no labels), and for any task older than `HERDR_STUCK_AFTER_MIN` (30) types a prompt into that session
(`hc send`): check each item, stop what is hung, otherwise reply `ok`. It repeats every `HERDR_STUCK_EVERY_MIN` (30),
at most `HERDR_STUCK_MAX_POKES` (3) times, then escalates once: a message to the parent terminal, a `stuck=<ms>`
label, and a desktop notification (`HERDR_STUCK_NOTIFY_CMD`, default `notify-send`). It pokes only an agent that is
idle, done, or working only on background work: never a blocked or errored one, one in a real turn (status changed
after the label was written), or a terminal whose agent has exited (no status: typed text would run in its shell).
The parent message likewise goes only to an agent parent. A task is its id plus its `since`, so a new run that reuses
an id (pi numbers runs from 1 in each process) starts the count over.

```bash
herdr-stuck-watch.sh start     # hidden hc terminal "stuck-watch", outlives its parent; runs a copy in ~/.local/share/herdr-kit
herdr-stuck-watch.sh status | stop | restart | once | run
```

Long `pi` runs (task type `turn`, written by `pi/herdr-kit.ts`) get one extra step at escalation: the parent message says
`hc interrupt <t>` stops the running tool call, and with `HERDR_STUCK_INTERRUPT=1` (off by default) the watcher does that
itself and tells the child what happened. A message typed into a `pi` cannot interrupt a tool call that never returns,
but `hc interrupt` (Esc) can. Verified live on a `pi` stuck in a 90s `sleep`.

Scope defaults to child sessions (`HERDR_STUCK_SCOPE=all` for every session). `HERDR_STUCK_ONLY=t7,t9` limits it
to listed terminals. Opt a terminal out with `hc label <t> herdr.nopoke=1` (long-running dev servers). Settings can live
in `~/.config/herdr-kit/stuck.env` (`KEY=VALUE` lines for the `HERDR_STUCK_*` names; the environment wins; only those
keys are read and the file is never sourced; the numeric ones must be whole numbers, else the default is used, and
`HERDR_STUCK_POLL_S` is at least 5). `start` needs it, because an `hc run` terminal does not inherit your shell
environment. Note that `HERDR_STUCK_NOTIFY_CMD` names a program the watcher runs.

It is not started automatically: run `start` yourself, and again after a reboot (the terminal is not recovered: hc
would bring it back as a plain shell, since the watcher reports no resume command). `start` copies the script from
the plugin to `${XDG_DATA_HOME:-~/.local/share}/herdr-kit/herdr-stuck-watch.sh` and runs that copy, because the plugin
cache path is versioned and old versions are deleted; after a plugin update, `restart` picks up the new copy. `status`
checks that the terminal named `stuck-watch` really runs the watcher.

Privacy: task descriptions (which fall back to the shell command when a task has none) are stored in the hc label
(`~/.local/state/herdr-core`, mode 600), and up to 40 characters of each go into pokes, the parent message, the
watcher's own output and the desktop notification.
