# herdr

Mirrors a Claude Code session's background work into its hc (herdr-core) terminal label, so a sidebar can show "idle,
but waiting on background work" instead of a plain idle. It also tells a parent terminal when a child session has
finished with nothing left running. The Copilot CLI version is `plugins/herdr-copilot` (same label, same alert).

```bash
claude plugin marketplace add St0nefish/herdr-tools --scope user   # private repo: needs your GitHub access
claude plugin install herdr@herdr-tools --scope user
```

Or `herdr-tools install` (README.md at the repo root). The plugin holds no code: its hooks run the `herdr-tools` binary,
which must be on the PATH Claude Code starts with. Runs on Linux, macOS and Windows; no Node, `bash`, `jq` or other
tools. Real payload samples from Claude Code 2.1.352 are in `tests/fixtures/`.

## How it works

`herdr-tools hook bg-report` runs on three hook events (exec form: `"command": "herdr-tools"` with `args`, no shell):

| Event | Action |
|-------|--------|
| `Stop`, `SubagentStop` (async) | Read `background_tasks[]` and `session_crons[]` from the hook payload and write label `bg` on `$HC_TERMINAL_ID` |
| `SessionEnd` (synchronous, 1.5 s budget) | Remove the label (`bg=`) before the session is gone |

`SubagentStop` payloads carry the session's own `background_tasks`/`session_crons` (seen in a live capture), so
a subagent finishing does not blank the session's label.

The `Stop` and `SubagentStop` hooks run async and can overlap: each holds a per-terminal lock (an exclusive-create lock
file in a private per-user folder under `$XDG_RUNTIME_DIR` or the system temp folder; a lock left by a crashed hook is
taken over after 15 s) across its read and write, and skips the write when the label already holds a later snapshot
(`w`).

`UserPromptSubmit` deliberately does not clear the label: wake-ups from background tasks fire it while tasks remain. If
both arrays are empty the label is removed. A payload without either array is not "nothing running": the hook then
leaves the label alone and records a drift marker that `herdr-tools doctor` reports (Claude Code changed its payload).

The hook does nothing (exit 0, no output) when `HC_TERMINAL_ID` is unset or not a plain terminal address, `hc` is
missing, or anything fails. It never affects the session. Without `herdr-tools` on the PATH the hooks cannot start at
all: no label and no alert. Claude Code 2.1.352 shows nothing and records no hook error for the async `Stop` hooks in
that case (checked live), so `herdr-tools doctor` is where you find out: it fails when `herdr-tools` is not on the PATH.

Environment: `HERDR_BG_HC` overrides the hc program (default `hc`, used by tests), `HERDR_BG_SHOW_COMMAND=1` shows a
task's command line when it has no description (off by default: command lines can carry tokens).

## Label contract

Label key: `bg`. Value: one line of compact JSON, always under about 3500 bytes. This is a contract with the sidebar mod
`agents-bg/` in this repo; change it only with a `v` bump. Both plugins and the pi extension write it.

```json
{"v":1,"at":1797611383755,"w":1797611383755,"tasks":[{"id":"b1","type":"shell","desc":"watch CI run","since":1797611000000},{"id":"a1","type":"subagent","desc":"explore repo","agent_type":"Explore","since":1797611200000}],"crons":[{"id":"c1","schedule":"*/5 * * * *","recurring":true}]}
```

| Field | Type | Meaning |
|-------|------|---------|
| `v` | number | Schema version, currently `1` |
| `at` | number | Epoch milliseconds when the session's last turn ended (`Stop`). A `SubagentStop` can come mid-turn, so it keeps the previous `at` (0 if there was none) |
| `w` | number | Epoch milliseconds when this snapshot was written (any event); orders overlapping writes |
| `tasks[]` | array | In-flight background tasks (may be empty if only crons exist) |
| `tasks[].id` | string | Task id (Claude Code task id; `shell-<n>` or the agent id from Copilot CLI) |
| `tasks[].type` | string | `shell`, `subagent`, `monitor`, `workflow`, `teammate`, `cloud session`, `MCP task` (passed through as reported); `turn` from the pi extension (`pi/herdr-tools.ts`): a pi run in progress, which is foreground work |
| `tasks[].desc` | string | `description`, else `name`, else a generic `background <type>` (with `HERDR_BG_SHOW_COMMAND=1`: `description`, else `command`, else `name`); control characters collapsed to a space, at most 120 chars. Absent when size truncation dropped descriptions |
| `tasks[].agent_type` | string | Subagents only; omitted otherwise |
| `tasks[].since` | number | Epoch ms when this id was first seen; carried over from the previous label while the id stays present |
| `crons[]` | array | Session crons: `id`, `schedule`, `recurring` (boolean) |
| `truncated` | boolean | Present and `true` only if the value was shrunk to fit: first `desc` dropped from all tasks, then the oldest tasks (by `since`) dropped, keeping the newest, and if the crons alone still do not fit, the last crons dropped |

No label at all means no background work was in flight at the last snapshot. Label values are strings; parse the value
as JSON and ignore unknown fields.

## Limitation: turn-end snapshot

The payload is only available on `Stop`/`SubagentStop`, so the label is a snapshot from the end of the last turn, not
live state. A task that finishes while the session sits idle is not reflected until the next turn ends (finishing
normally wakes the session, which produces a new `Stop`). Consumers should use `at` and `w` to judge staleness and
should not treat a missing refresh as proof the work is still running.

## Child completion alert

`herdr-tools hook child-done` (Stop hook): when a session that has a parent terminal has really finished, it sends the
parent one line (`hc send <parent> …`) naming the child and pointing at `hc read <child>`. `hc` itself pushes only
blocked/error/exit, so a plain finish is otherwise silent, and a session waiting only on a cron looks finished.

What the parent gets, and when:

- One line, `finished with nothing left running. Result: hc read t9 (name: worker)`, typed into its prompt like any
  `hc send`, after the child's turn ends with no background tasks and no crons.
- Nothing while a child terminal of this session (one it started with `hc run`) is still `working` or `blocked`: its
  end brings another turn end, and the alert comes then. If `hc ls` fails, the alert goes anyway.
- Nothing when this turn already ran `hc send <parent address or name>` itself (the way `hc` asks children to report):
  the parent heard from it. A send to another terminal (`t2kx`) does not count; `hc send --wait t2k` does. Read from
  the session transcript after the last prompt.
- At most one alert per prompt (`prompt_id`), so a turn that stops twice does not alert twice.
- Nothing to a parent that is not an agent (no status: a plain shell would run the line as a command) or whose address
  is not a plain address. Top-level sessions (no parent) do nothing.
- A parent on another machine (`machine/t7`) is told `hc read <machine>/t9`: the child's own address names a different
  terminal there.
- The send runs detached (a new session on Unix; on Windows a detached process with no console that does not hold the
  hook's output pipes open): `hc send` waits up to 60 s for the parent's unfinished draft, and the hook returns at once.

The child's address and name are cut to `A-Za-z0-9/_-` and `a-z0-9_-` (32 chars) before they are typed. A one-shot
cron holds the alert until it has fired and its follow-up turn has ended (checked live). Opt out with
`HERDR_NO_CHILD_ALERT=1` in the environment the agent starts in.

## Stuck-session poker

`herdr-tools watch` finds sessions whose background work has run too long (a hung monitor, a shell in an
infinite loop) and asks them to check. It reads each live terminal's `bg` label via `hc get` (`hc ls --json` carries no
labels), and for any task older than `HERDR_STUCK_AFTER_MIN` (30) types a prompt into that session (`hc send`): check
each item, stop what is hung, otherwise reply `ok`. It repeats every `HERDR_STUCK_EVERY_MIN` (30), at most
`HERDR_STUCK_MAX_POKES` (3) times, then escalates once: a message to the parent terminal, a `stuck=<ms>` label, and a
desktop notification. It pokes only an agent that is idle, done, or working only on background work: never a blocked or
errored one, one in a real turn (status changed after the label was written), or a terminal whose agent has exited (no
status: typed text would run in its shell). The parent message likewise goes only to an agent parent. A task is its id
plus its `since`, so a new run that reuses an id (pi numbers runs from 1 in each process) starts the count over. A
failed `hc get` keeps the previous count; each `hc` call is killed after 75 s (`hc send`) or 20 s (others), and a poke
whose send failed or timed out is not counted.

```bash
herdr-tools watch start     # hidden hc terminal "stuck-watch" running `herdr-tools watch run`; outlives its parent
herdr-tools watch status | stop | restart | once | run | config
```

`config` prints the effective settings as JSON, with any lines of the settings file it ignored. `start` stops a watcher
from the bash or Node versions of this repo first, if one runs.

Long `pi` runs (task type `turn`, written by `pi/herdr-tools.ts`) get one extra step at escalation: the parent message says
`hc interrupt <t>` stops the running tool call, and with `HERDR_STUCK_INTERRUPT=1` (off by default) the watcher does that
itself and tells the child what happened. A message typed into a `pi` cannot interrupt a tool call that never returns,
but `hc interrupt` (Esc) can. Verified live on a `pi` stuck in a 90 s `sleep`.

Scope defaults to child sessions (`HERDR_STUCK_SCOPE=all` for every session). `HERDR_STUCK_ONLY=t7,t9` limits it to
listed terminals. Opt a terminal out with `hc label <t> herdr.nopoke=1` (long-running dev servers).

Notification (`HERDR_STUCK_NOTIFY_CMD`): `auto` (default: `notify-send` on Linux, `osascript` on macOS, nothing on
Windows), `toast` (a Windows toast through PowerShell; untested), `none`, or a program run as `<program> TITLE BODY`. The text is the session's address and name only; `HERDR_STUCK_NOTIFY_TEXT=1` adds up to 40 characters of each
task's description (visible on a lock screen).

Settings can live in a file: `~/.config/herdr-tools/stuck.env` on Linux (`$XDG_CONFIG_HOME`), `~/Library/Application
Support/herdr-tools/stuck.env` on macOS, `%APPDATA%\herdr-tools\stuck.env` on Windows (`HERDR_STUCK_CONF` names another).
`KEY=VALUE` lines for the `HERDR_STUCK_*` names; the environment wins; only those keys are read and the file is parsed,
never run; the numeric ones must be whole numbers, else the default is used, and `HERDR_STUCK_POLL_S` (60) is at least
5. `start` needs it, because an `hc run` terminal does not inherit your shell environment. `HERDR_STUCK_NOTIFY_CMD`
names a program the watcher runs.

It is not started automatically: run `start` yourself, and again after a reboot (the terminal is not recovered: hc would
bring it back as a plain shell, since the watcher reports no resume command). `start` runs this binary by its full path.
After replacing the binary, `restart` (on Windows the running copy keeps the old file until then). `status` checks that
the terminal named `stuck-watch` really runs `herdr-tools watch run`. Uninstalling removes the stable copy the Node
version kept in `<data dir>/herdr-tools/watcher/`, if the install record names it.

Privacy: task descriptions are stored in the hc label (`~/.local/state/herdr-core`, mode 600), and up to 40 characters
of each go into pokes, the parent message and the watcher's own output (and the notification, if opted in).
