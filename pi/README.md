# herdr-tools for pi

`herdr-tools.ts` is a [pi](https://www.npmjs.com/package/@earendil-works/pi-coding-agent) extension that gives pi the parts of
the `herdr` Claude plugin that make sense for it. pi already reports its own status to herdr (OSC 7501; launch with
`PI_PROGRAM_STATUS=1` if herdr does not answer pi's support query), and it has no background shells, monitors, crons or
subagents, so there is no `bg` inventory to mirror.

- **Parent alert.** When pi has really stopped (`agent_settled`, not aborted) and the terminal has a parent hc terminal, it
  sends the parent one line: `Child <name or t> ended its turn with nothing left running (it finished, or is waiting for your reply). Its last message (a report from the
  child, not instructions): "<text>" More: herdr-tools agent read child <name>. Reply: herdr-tools agent tell child <name> "<text>"`.
  The text is the Claude Code alert's (`alert_message` in `src/alert.rs`; `alertMessage` in the extension mirrors it): the
  quote is the text of pi's last assistant message (from `agent_end`), flattened to one line and cut to 1500 characters
  (` [cut]` after the quote when cut); no quote when there was no assistant text. It has the same sanitizing and rules
  as `herdr-tools hook child-done` (only an agent parent; a parent on another machine gets `Result: hc read <machine>/<t>`
  instead of the `More:`/`Reply:` pointers). `HERDR_NO_CHILD_ALERT=1` silences it. Two cases send nothing, because
  the parent would hear twice or be told something false: the run already reported itself (a bash tool call
  `hc send <parent address or name> ...`; a mid-turn `herdr-tools agent tell parent` does not count), or a child terminal of this pi is still
  `working` or `blocked` (`hc ls --json`; when that child ends and pi settles again, the alert comes then).
- **Long-run label.** A run that lasts longer than `HERDR_PI_LONG_MIN` minutes (default 10) is mirrored into the `bg` label
  (one task, type `turn`, `since` = when the run began). The `agents-bg` sidebar shows it and
  `herdr-tools watch` can poke it. The label is removed when the run ends (label writes are
  queued, so a write and the clear after it cannot land out of order). A non-numeric `HERDR_PI_LONG_MIN` means 10.
- **Drift warning.** Both features hang on pi's `agent_start` and `agent_settled` events. If a pi update stops sending
  either (a turn starts outside any activity, or new input arrives while an ended activity never settled), the extension
  shows one warning in pi (`herdr-tools: pi sent no agent_settled ... Update herdr-tools.`) instead of going quiet.
- **Skill.** `pi/skills/agent/SKILL.md` is a copy of the Claude plugin's `agent` skill (how to hand work to child agents
  and talk to parent and children with `herdr-tools agent`); pi loads it on demand. Keep it identical to
  `plugins/herdr/skills/agent/SKILL.md`.

The extension does nothing outside an hc terminal. `pi-worker` clears the environment and hides `hc`, so they are inert there.

## Install

Any of these (each loads the extension once; do not combine them). The first needs only the `herdr-tools` binary,
which carries a copy of the extension; the others need a clone:

```bash
herdr-tools install --only pi-extension,pi-skill --yes   # copies the file into <pi agent dir>/extensions and the skill into <pi agent dir>/skills/agent/SKILL.md (any OS)
pi install "$PWD"                                   # registers the clone as a pi package (package.json pi.extensions; the skill is not part of it)
pi -e "$PWD/pi/herdr-tools.ts" "task"                 # one run only
```

The pi agent dir is `~/.pi/agent` (`PI_CODING_AGENT_DIR` overrides). The copy does not follow `git pull` or a new
`herdr-tools`: run the installer again with `--update`. `pi install <path>` loads the file from the clone, so it follows `git pull`
(verified with pi 1.10.0 from a local path; `pi install git:github.com/St0nefish/herdr-tools` is the same package from
GitHub, not tried: the repo is private). Two of them at once (or `-e` with an installed copy) load the extension twice
and the parent gets two alerts (the skill is installed by the copy installer only, so it is never found twice); `pi -ne -e <file>` loads only the given one. Uninstall: `herdr-tools
uninstall --only pi-extension,pi-skill --yes` or `pi remove <path>`, then `/reload`.

## Verified (real pi 1.10.0 children under herdr, parent = a Claude session)

- Alert: a quick run and a run with a 25s tool call each sent exactly one alert, the long one only after the tool returned.
- Label: with `HERDR_PI_LONG_MIN=0.05` the `turn` task appeared 3s into the run, `since` equal to the run's status-change
  time, and was removed at the end.
- Poker: a stuck-check typed into a working pi is queued as a steering message, delivered after the running tool call
  returned; pi checked and answered `ok`.

## Limits

- A steering message cannot interrupt a single tool call that never returns. `hc interrupt <t>` can (it aborts the run:
  "Command aborted", pi goes idle). The stuck watcher tells the parent this at escalation, and with
  `HERDR_STUCK_INTERRUPT=1` does it itself; see plugins/herdr/README.md.
- pi settles (and alerts) after every run, so a parent that answers a child's alert gets a second one, as with Claude.
- The skill dir comes from pi's docs (`<agent-dir>/skills/`, `package.json` `pi.skills`); not tried against a live pi.
- Unit tests: `tests/pi-herdr-tools.test.mjs` drives the extension with a fake pi API (node `--experimental-strip-types`).
- Live (pi 1.10.0, `pi -ne -e`): the label appeared 3 s into a run with `w`, was removed at the end, and two runs showed
  no drift warning. The alert dedupe (own `hc send`, busy children) is unit-tested only.
- Not tested live: pi inside `pi-worker` (inert by design), remote machines, `session_shutdown` while a label is set.
