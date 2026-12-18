# herdr-kit for pi

`herdr-kit.ts` is a [pi](https://www.npmjs.com/package/@earendil-works/pi-coding-agent) extension that gives pi the parts of
the `herdr` Claude plugin that make sense for it. pi already reports its own status to herdr (OSC 7501; launch with
`PI_PROGRAM_STATUS=1` if herdr does not answer pi's support query), and it has no background shells, monitors, crons or
subagents, so there is no `bg` inventory to mirror.

- **Parent alert.** When pi has really stopped (`agent_settled`, not aborted) and the terminal has a parent hc terminal, it
  sends the parent one line: `finished with nothing left running. Result: hc read <t> (name: <n>)`. Same message and the
  same sanitizing and the same rules as `plugins/herdr/scripts/herdr-child-done.sh` (only an agent parent; a parent on
  another machine is told `hc read <machine>/<t>`). `HERDR_NO_CHILD_ALERT=1` silences it. Two cases send nothing, because
  the parent would hear twice or be told something false: the run already reported itself (a bash tool call
  `hc send <parent address or name> ...`, the way `hc` asks children to report), or a child terminal of this pi is still
  `working` or `blocked` (`hc ls --json`; when that child ends and pi settles again, the alert comes then).
- **Long-run label.** A run that lasts longer than `HERDR_PI_LONG_MIN` minutes (default 10) is mirrored into the `bg` label
  (one task, type `turn`, `since` = when the run began). The `agents-bg` sidebar shows it and
  `plugins/herdr/scripts/herdr-stuck-watch.sh` can poke it. The label is removed when the run ends (label writes are
  queued, so a write and the clear after it cannot land out of order). A non-numeric `HERDR_PI_LONG_MIN` means 10.

- **Drift warning.** Both features hang on pi's `agent_start` and `agent_settled` events. If a pi update stops sending
  either (a turn starts outside any activity, or new input arrives while an ended activity never settled), the extension
  shows one warning in pi (`herdr-kit: pi sent no agent_settled ... Update herdr-kit.`) instead of going quiet.

Both do nothing outside an hc terminal. `pi-worker` clears the environment and hides `hc`, so they are inert there.

## Install

```bash
ln -s "$PWD/pi/herdr-kit.ts" ~/.pi/agent/extensions/herdr-kit.ts   # from the repo clone; auto-loaded; /reload in a running pi
pi -e "$PWD/pi/herdr-kit.ts" "task"                                 # one run only
```

A symlink follows `git pull`; on Windows (no symlink without developer mode) copy the file instead and copy it again
after an update. Do not combine `-e` with the installed copy: pi then loads both and the parent gets two alerts
(`pi -ne -e <file>` loads only the given one). Uninstall: remove the link and `/reload`.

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
- Unit tests: `tests/test-pi-herdr-kit.sh` drives the extension with a fake pi API (node `--experimental-strip-types`).
- Live (pi 1.10.0, `pi -ne -e`): the label appeared 3 s into a run with `w`, was removed at the end, and two runs showed
  no drift warning. The alert dedupe (own `hc send`, busy children) is unit-tested only.
- Not tested live: pi inside `pi-worker` (inert by design), remote machines, `session_shutdown` while a label is set.
