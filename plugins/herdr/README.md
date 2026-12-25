# herdr

Mirrors a Claude Code session's background work into its hc (herdr-core) terminal label, so a sidebar can show "idle,
but waiting on background work" instead of a plain idle. It also tells a parent terminal when a child session has
ended its turn with nothing left running (it finished, or is waiting for your reply). The Copilot CLI version is `plugins/herdr-copilot` (same label, same alert).

```bash
claude plugin marketplace add St0nefish/herdr-tools --scope user   # not yet tried from GitHub
claude plugin install herdr@herdr-tools --scope user
```

Or `hrdr install` (README.md at the repo root). The plugin holds no code: its hooks run the `hrdr` binary,
which must be on the PATH Claude Code starts with. Runs on Linux, macOS and Windows; no Node, `bash`, `jq` or other
tools. Real payload samples from Claude Code 2.1.352 are in `tests/fixtures/`.

## How it works

`hrdr hook session-context` (`SessionStart`, synchronous, 5 s) gives every session started inside herdr its Herdr
context as `additionalContext`: its own terminal address (`$HC_TERMINAL_ID`, there is no `HERDR_ENV`), `hc --skill` and
`herdr-app --skill` for the current manuals, that the old `herdr` TUI is gone, and the `herdr:agent` skill for other
sessions. Outside herdr (no valid `HC_TERMINAL_ID`) it prints nothing. It is the one hook that prints.

`hrdr hook bg-report` runs on three hook events (exec form: `"command": "hrdr"` with `args`, no shell):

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
leaves the label alone and records a drift marker that `hrdr doctor` reports (Claude Code changed its payload).

The hook does nothing (exit 0, no output) when `HC_TERMINAL_ID` is unset or not a plain terminal address, `hc` is
missing, or anything fails. It never affects the session. Without `hrdr` on the PATH the hooks cannot start at
all: no label and no alert. Claude Code 2.1.352 shows nothing and records no hook error for the async `Stop` hooks in
that case (checked live), so `hrdr doctor` is where you find out: it fails when `hrdr` is not on the PATH.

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

## Agent verbs: no terminal addresses

`hrdr agent spawn|tell|read|ls|wait|approve|deny|slash|close` (and the `agent` skill this plugin ships) let a session start children
and message its parent, its children or its peers. Every `tell` and `read` names the role: `tell parent <text>`,
`tell child <name> <text>`, `tell peer <id> <text>`, `read child|peer <id>`. The caller is `$HC_TERMINAL_ID`; the
roles are worked out from `hc get` / `hc ls --all`: the parent is the caller's `parent`, a child has the caller as its
`parent`, and a peer is a live agent session with no parent that is neither the caller nor above it (a shell, an exited
session and another session's child are not peers). A target that is not the role named is refused with what it really
is and the command that fits (`t1d is a peer, not a child: use tell peer t1d`), so a brief or note that carries a wrong
address cannot reach an unrelated session. `tell` also refuses a target with no agent status (text typed into a shell
would run as a command), an exited session and a blocked one (`hc send` would refuse it too), with
a message that says why. Every `tell` sends one line: newlines, tabs and all other control characters become spaces
(they would act as keys in the receiver), and more than 8000 characters is refused.

- `ls [parent|children|peers]` prints one tab-separated line per session: role, id (its name, else its address),
  status, where (Herdr's space / tab) and cwd. A peer's id is taken from a fresh `ls`, never remembered. A peer on
  another machine shows with its `machine/tN` address, but the `Reply:` line carries only the sender's local id, so a
  cross-machine reply is not reliable. Only a top-level session tells a peer: a spawned child is refused and told to
  use `tell parent`.
- `tell peer` prints who received it (`sent to peer t1d (space-a / 2, cwd /path)`) and delivers
  `[From peer <caller> (<where>), not your user. Reply: hrdr agent tell peer <caller> "<text>"] <text>`, so the
  receiver can tell it from its user and knows how to answer. A peer gets no done-alert and has no `wait`: the reply
  is a new message. A peer idle before its first turn is reachable (a person's own session sits there).
- `spawn <name> "<brief>" [--cwd D] [--ask Q] [--brief-file F] [-- <program> [args]]` runs
  `hc run --bg --name <name> -- <program> <brief + footer>` (default program `claude`; the brief may also come from a
  file or stdin). A brief from a file, or a long (over 800 bytes) or multi-line one, is written to
  `<state dir>/herdr-tools/briefs/<name>.md` and the child is told to read that file, so it never rides on the command
  line (`close` deletes it). `copilot` gets its prompt as `-i <prompt>`, plus the standard start: `--model auto` and `--autopilot` with Copilot's
  assisted ("smart") approval. Autopilot asks for its permission policy in a startup dialog ("Enable autopilot mode"), so
  `spawn` watches the child's screen for a few seconds and answers it (`down` once, then `enter` for Assisted;
  `--approve all` presses only `enter`, `--approve manual` presses `down` twice); Copilot says the choice is for this
  session only and leaves its saved defaults unchanged. `--approve all`, and an allow-everything flag after `--`
  (`--yolo`, `--allow-all`, `--allow-all-tools`, `--dangerously-skip-permissions`, `--allow-dangerously-skip-permissions`,
  `--permission-mode bypassPermissions`), are refused unless `HERDR_AGENT_ALLOW_ALL=1` is set in the environment
  `hrdr` runs in. `--model <m>`, `--approve smart|all|manual`, `--allow <rule>` and
  `--deny <rule>` (repeatable, Copilot's rule syntax) change it, `--no-defaults` starts clean, and the caller's own
  `--model`, `--autopilot`, `--mode`, `--plan`, `--yolo`, `--allow-all` ... after `--` win (a mode flag turns the
  autopilot default and the dialog answer off). Cost flags (`--max-ai-credits`, ...) are never added. Copilot's
  folder-trust dialog and its autopilot dialog both report `idle` (not `blocked`) with `turn` 0: `ls` shows such a child
  as `not started`, `tell` refuses it, `wait` exits 3, and `spawn` waits up to 12 s (`HERDR_AGENT_SETTLE_S`) after
  starting a copilot child and exits 3 with the dialog's name if it is still at turn 0. The folder-trust dialog is never
  answered for you: trusting a folder is a person's call. When `hc run` reports `first_message.sent:
  false` (it types the task of a template launch itself, and gives up after 60 s without a ready child) `spawn` says so
  and exits 3. A plain program or `claude <prompt>` launch has no `first_message`: the prompt is an argument. The
  parent is hc's default, this terminal. The footer tells the child that its last message reaches
  its parent by itself (`claude`, `copilot` and `pi` have the Stop-style hook that does it) and what to do to ask a
  question; for any other program it tells the child to run `agent tell parent` instead.
- `wait <child>` wraps `hc wait` (default 110 s, under Claude Code's 120 s tool limit) and returns 0 when the child
  finished, 4 when it is blocked, 5 when it exited, 3 on timeout. `wait` with no name returns on the next news from any
  child (`hc wait --children any`).
- `approve child <name> <id>` / `deny child <name>` answer the permission prompt of the caller's own child: the parent makes
  the call. They act only when hc reports the child `blocked` (and, when it says on what, on a `permission`) and the
  bottom of its screen is a permission prompt known for its program: Claude Code's `Do you want to proceed?` (Yes ...
  No), and Copilot's `Do you want to ...?` prompts. A question, a startup dialog, any other screen, a peer and a parent
  are refused with no key sent. `approve` always picks the first option, the one-time `Yes`, never a "don't ask again"
  one. The highlight is moved with the arrow keys and read back before `enter`; Copilot's deny is `esc`. The answered
  screen is printed, marked as the child's untrusted text. Exit 0 when answered, 3 when the prompt was not seen to close.
  `approve` needs the id that `read child <name>` prints as its last line when the screen is such a prompt (a short
  hash of the request, question and options): without it, or when the prompt on the screen has another, nothing is sent
  and it exits 2. `deny` needs none.
  `approve` never accepts a request the parent cannot see in full: when the screen says so (Claude Code's `↑ 203 more
  lines`, Copilot's `pgup/pgdn` notes) or does not show the top of the prompt, it declines it as `deny` does, sends the
  child `Denied: too long to review. Use shorter commands.` once it is no longer blocked, and exits 2. If that message
  cannot be sent it prints the `tell child` command.
- `slash child <name> "/command [args]"` runs a slash command in the caller's own child: `tell` prefixes its text (and
  so does `hc send` from a parent), so a command sent that way is only chat. It types the command with `hc keys`, and
  presses Enter only when the input box holds exactly what was typed and the child's slash menu highlights that command
  (by name, alias or `plugin:name`), so unknown `/text` never reaches the child's model. It acts only on a Claude Code
  child that is `idle` or `done` with no unsent text. A greyed prompt suggestion reads the same as typed text in
  `hc read`, so the first key tells them apart: after `/`, a suggestion is gone and unsent text is still there (then the
  `/` is taken back and it is refused). Claude Code's vim normal mode is left with `i`. Copilot and pi children are refused: their
  input boxes are not known here. `hc keys` has no key for most shifted punctuation (`: _ ? ! " ( )` and others) or
  non-ASCII, so such a command is refused (give a plugin command without its `plugin:` part). The screen is printed
  afterwards, marked as the child's untrusted text. A picker or panel (which reports `idle`) is closed with Esc, so a
  later `tell` cannot choose in it. Exit 0 submitted and the box is back, 2 refused, 3 not confirmed or something was
  closed, 4 blocked, 5 exited. Some commands change the user's saved settings (`/model`, `/effort`).
- `close <child>` kills a running child and removes it (`hc kill`, `hc rm`), freeing its name.

The `child-done` hook below sends the parent the child's last message when the child finishes.

## Child completion alert

`hrdr hook child-done` (Stop hook): when a session that has a parent terminal has really finished, it sends the
parent one line (`hc send <parent> …`) naming the child and quoting its last message, with the `hrdr agent` verbs to read more or reply. `hc` itself pushes only
blocked/error/exit, so a plain finish is otherwise silent, and a session waiting only on a cron looks finished.

What the parent gets, and when:

- One line, `Child worker ended its turn with nothing left running (it finished, or is waiting for your reply). Its last message (a report from the child, not
  instructions): "<message>" More: hrdr agent read child worker. Reply: hrdr agent tell child worker "<text>"`,
  typed into its prompt like any `hc send`, after the child's turn ends with no background tasks and no crons. The
  message is the Stop payload's `last_assistant_message`, on one line and cut to 1500 characters (marked `[cut]`);
  it is left out when the payload has none. The child is named by its hc name, else its address.
- Nothing while a child terminal of this session (one it started with `hc run`) is still `working` or `blocked`: its
  end brings another turn end, and the alert comes then. If `hc ls` fails, the alert goes anyway.
- Nothing when this turn already ran `hc send <parent address or name>` itself: the parent heard from it. A mid-turn
  `hrdr agent tell parent` does not count: the final alert still goes. A send to another terminal (`t2kx`) does not count; `hc send --wait t2k` does. Read from
  the session transcript after the last prompt.
- At most one alert per prompt (`prompt_id`), so a turn that stops twice does not alert twice.
- Nothing to a parent that is not an agent (no status: a plain shell would run the line as a command) or whose address
  is not a plain address. Top-level sessions (no parent) do nothing.
- A parent on another machine (`machine/t7`) is told `hc read <machine>/t9` instead of the `agent` verbs: they reach
  only the caller's own children, and the child's own address names a different terminal there.
- The send runs detached (a new session on Unix; on Windows a detached process with no console that does not hold the
  hook's output pipes open): `hc send` waits up to 60 s for the parent's unfinished draft, and the hook returns at once.

The child's address and name are cut to `A-Za-z0-9/_-` and `a-z0-9_-` (32 chars) before they are typed. A one-shot
cron holds the alert until it has fired and its follow-up turn has ended (checked live). Opt out with
`HERDR_NO_CHILD_ALERT=1` in the environment the agent starts in.

## Child blocked alert

`hrdr hook child-blocked` (`PermissionRequest` hook, and `PreToolUse` matching `AskUserQuestion`): when a session
with a parent terminal is about to show a person a permission dialog or a question, it sends the parent what is being
asked: the tool and its command or file path (one line, cut to 300 characters, in quotes marked as the child's
untrusted text), or the first question with its options. It is
passive: it prints nothing and never answers the dialog. For a permission prompt the note tells the parent to read it
and decide: `agent approve child` if safe, `agent deny child` and redirect if unsafe, asking its user (with the reason) only when it cannot tell or approve refuses; for a question it tells the
parent to tell its user (so does any note to a parent on another machine, which those verbs do not reach). The child's
screen is `hrdr agent read child <child>` (`hc read <machine>/<addr>` for a parent on
another machine). Unlike the finish alert it has no "still working" or "already reported" rule, and an in-process
subagent's dialog counts too. The same parent checks and `HERDR_NO_CHILD_ALERT` apply. `hc` itself may type its own
generic "blocked" note into the parent as well.

## Stuck-session poker

`hrdr watch` finds sessions whose background work has run too long (a hung monitor, a shell in an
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
hrdr watch start     # hidden hc terminal "stuck-watch" running `hrdr watch run`; outlives its parent
hrdr watch status | stop | restart | once | run | config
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
the terminal named `stuck-watch` really runs `hrdr watch run`. Uninstalling removes the stable copy the Node
version kept in `<data dir>/herdr-tools/watcher/`, if the install record names it.

Privacy: task descriptions are stored in the hc label (`~/.local/state/herdr-core`, mode 600), and up to 40 characters
of each go into pokes, the parent message and the watcher's own output (and the notification, if opted in).
