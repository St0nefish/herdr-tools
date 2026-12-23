# herdr-copilot

The `herdr` plugin for GitHub Copilot CLI: it writes the same `bg` label on the session's hc (herdr-core) terminal, so
the `agents-bg` sidebar shows Copilot's background shells and subagents, and it tells a parent terminal when a child
Copilot session has really finished. The label schema, the parent alert rules and the stuck watcher are described in
`plugins/herdr/README.md`; this file covers what differs for Copilot.

```bash
copilot plugin marketplace add St0nefish/herdr-tools     # not yet tried from GitHub; the local-clone form below is verified
copilot plugin install herdr-copilot@herdr-tools
```

From a clone: `copilot plugin marketplace add <path to the clone>` (verified on Copilot CLI 1.0.124). A plugin from a
local marketplace folder is loaded live from that folder, not copied: `git pull` updates it, and deleting the clone
breaks it. Or run `herdr-tools install` (README.md at the repo root). The plugin holds no code: needs the `herdr-tools`
binary on the PATH Copilot starts with. Copilot runs the hook's `bash` command on Linux and macOS and its `powershell`
command on Windows; both are just `herdr-tools hook copilot <event>`, so neither shell does any work. Without `herdr-tools`
on the PATH nothing happens: Copilot CLI 1.0.129 shows nothing and logs nothing (checked live); `herdr-tools doctor`
fails in that case.

## How it works

`sessionStart` also prints `{"additionalContext": "..."}` for the main session (not a subagent) inside herdr: the same
Herdr context the Claude plugin's `session-context` hook gives (terminal address, `hc --skill`, `herdr-app --skill`, the
`agent` skill, named `herdr:agent` in Claude). Copilot consumes `additionalContext` from a `sessionStart` hook's output
(<https://docs.github.com/en/copilot/reference/hooks-configuration>). Every other event prints nothing.

Copilot's `agentStop` payload has no list of running work (Claude Code's `Stop` has one), so the hooks keep a small
ledger per hc terminal (`$COPILOT_PLUGIN_DATA`, else the herdr-tools state folder) from the events that start and end
work, and write the label from it:

| Event | Action |
|-------|--------|
| `postToolUse` `bash`/`powershell` with `mode: async` | Add the shell (id from `shellId: N` in the tool result) |
| `notification` `shell_completed`/`shell_detached_completed` | Remove that shell (`(shellId: N)` in the message) |
| `postToolUse` `stop_bash`/`stop_powershell`/`stop_agent` | Remove the shell or agent it stopped |
| `subagentStart` / `subagentStop` | Add / remove the subagent (`agentId`, `agentType`); a stop also drops that subagent's own async shells |
| `postToolUseFailure` `task` | A failed subagent sends no `subagentStop`: remove the newest one |
| `agentStop` (main agent only) | Write the label; with nothing left, alert the parent (detached) |
| `userPromptSubmitted` | A new turn: forget this turn's `hc send` commands |
| `sessionStart` / `sessionEnd` | Start a clean ledger and clear the label (and drop other terminals' ledgers untouched for a week) / remove both |

A finished shell or subagent while the session is idle rewrites the label at once. Shells become tasks of type `shell`
(id `shell-<N>`, desc from the tool call's description, else the command with `HERDR_BG_SHOW_COMMAND=1`, else `background shell`, or `detached shell` for a detached one), subagents type `subagent` with
`agent_type`. A subagent's own turns arrive as `agentStop`/`userPromptSubmitted` with its id as `sessionId`; they are
ignored. Copilot hooks block the session, so each hook is one `herdr-tools` start (well under 1 ms on Linux), one lock
and at most one `hc label`; the parent alert (several `hc` calls and an `hc send` that can wait a minute) runs in a detached
process. Tool hooks are limited to the tools above by a `matcher`.

The parent alert follows the Claude rules (`plugins/herdr/README.md`, "Child completion alert"): only to an agent parent,
not while a child terminal of ours works, not when this turn already ran `hc send <parent>` (a mid-turn `herdr-tools agent tell parent` does not count), once per turn. The alert quotes
the child's last message (up to 1500 characters, then `[cut]`): at `agentStop` the hook stores the payload's
`transcriptPath` (Copilot's `events.jsonl`) in the ledger, and the detached worker reads the end of that file for the
last `assistant.message` with `phase: final_answer` (else the last one of any phase). A missing or unreadable file gives
the alert without a quote.

## Blocked alert

`herdr-tools hook copilot notification` (a `notification_type` of `permission_prompt`) and `... preToolUse` (the plugin
registers the second only for the `ask_user` tool) tell the parent terminal what a person is being asked, like the Claude
plugin's `child-blocked` hook: the notification's `message` (for example `Run command: touch /tmp/x`) for a permission
prompt, or the question and its choices for the `ask_user` form (`toolArgs.message`, an `enum` in
`toolArgs.requestedSchema`). Both are passive (no output, exit 0); the `preToolUse` command ends in `|| true` (`; exit 0`
on PowerShell) because Copilot denies a tool call when a `preToolUse` hook fails. The `permissionRequest` hook is not
used: Copilot fires it before its rules engine runs, so it also fires for a tool that `--allow-tool` or a session
approval already allowed, and an alert from it would call the parent for nothing. The `permission_prompt` notification
comes only when a person is really asked (captured live with Copilot 1.0.129: it follows the `permissionRequest` by a few
milliseconds for `touch /tmp/x`, and never comes for `sleep 20` under `--allow-tool 'shell(sleep:*)'`). Seen live with Copilot 1.0.129: a permission prompt reports hc status `blocked` (kind `permission`) and a question
form `blocked` (kind `question`), so hc's own generic note arrives too. Copilot's folder-trust dialog is not like that: it
reports `idle`, so nothing says the child is stuck on it.

## Skill

The plugin ships the `agent` skill (`skills/agent/SKILL.md`, a copy of the Claude plugin's): how a parent starts,
messages and reads child sessions with `herdr-tools agent`, and how a child reports back. Copilot loads `skills/` from an
installed plugin by convention; `plugin.json` declares no path (see GitHub's
[Copilot CLI plugin reference](https://docs.github.com/en/copilot/reference/cli-plugin-reference)). Not verified live
that Copilot lists this skill.

## Not tracked

- Copilot has no crons: `crons` is always empty.
- A shell that ends without a completion notification (killed outside Copilot) stays in the ledger until
  `HERDR_COPILOT_TTL_H` (6) hours have passed. Same for a subagent that never stops.
- A failed subagent is matched by age, not id (the failure payload has none): with two running, the newer is removed.
- Claude Code event names (`Stop`, `PostToolUse`) also work in Copilot but carry Claude field names; the plugin uses
  Copilot's own names only.
- An async shell result without a `shellId` (a Copilot change) is not tracked and records a drift marker that
  `herdr-tools doctor` reports.

## Settings

`HERDR_NO_CHILD_ALERT=1` (no parent alert), `HERDR_BG_SHOW_COMMAND=1` (a shell with no description shows its command
line), `HERDR_COPILOT_TTL_H` (6), `HERDR_COPILOT_CAPTURE=<file>` (append every hook payload to that file, for
debugging; payloads hold your prompts and tool output, so leave it off).

## Verified (Copilot CLI 1.0.124 with the Node hooks; 1.0.129 with `herdr-tools`; model Copilot Fusion, Linux, `--plugin-dir`)

With `herdr-tools` (1.0.129): `sleep 20` started async showed as `shell-0` in the label while it ran and was removed
when it finished; the agent's first "done" (shell still running) sent no alert, and the parent stand-in got exactly one
alert after the shell ended. With the Node hooks (1.0.124):

- `sleep 20` started async plus one subagent: the label showed the shell while it ran and was removed when it finished;
  the parent (an agent stand-in) got exactly one alert, after the shell ended, none while it ran.
- A turn that ran `hc send <parent> "report: all done"`: the parent got the report and no alert.
- `hc kill` of the session: `sessionEnd` (reason `user_exit`) removed the ledger.
- Hook environment: `HC_TERMINAL_ID`, `COPILOT_PLUGIN_ROOT` and `COPILOT_PLUGIN_DATA` are set.
- `sessionStart` fires lazily, with the first prompt.

Not verified: macOS, Windows (the `powershell` command), a failed subagent, `stop_bash`, detached shells, background
(async) subagents, install from GitHub.
