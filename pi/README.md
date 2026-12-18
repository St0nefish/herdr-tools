# herdr-kit for pi

`herdr-kit.ts` is a [pi](https://www.npmjs.com/package/@earendil-works/pi-coding-agent) extension that gives pi the parts of
the `herdr` Claude plugin that make sense for it. pi already reports its own status to herdr (OSC 7501; launch with
`PI_PROGRAM_STATUS=1` if herdr does not answer pi's support query), and it has no background shells, monitors, crons or
subagents, so there is no `bg` inventory to mirror.

- **Parent alert.** When pi has really stopped (`agent_settled`, not aborted) and the terminal has a parent hc terminal, it
  sends the parent one line: `finished with nothing left running. Result: hc read <t> (name: <n>)`. Same message and the
  same sanitizing and the same rules as `plugins/herdr/scripts/herdr-child-done.sh` (only an agent parent; a parent on
  another machine is told `hc read <machine>/<t>`). `HERDR_NO_CHILD_ALERT=1` silences it.
- **Long-run label.** A run that lasts longer than `HERDR_PI_LONG_MIN` minutes (default 10) is mirrored into the `bg` label
  (one task, type `turn`, `since` = when the run began). The `agents-bg` sidebar shows it and
  `plugins/herdr/scripts/herdr-stuck-watch.sh` can poke it. The label is removed when the run ends (label writes are
  queued, so a write and the clear after it cannot land out of order). A non-numeric `HERDR_PI_LONG_MIN` means 10.

Both do nothing outside an hc terminal. `pi-worker` clears the environment and hides `hc`, so they are inert there.

## Install

```bash
ln -s /data/workspace/herdr-kit/pi/herdr-kit.ts ~/.pi/agent/extensions/herdr-kit.ts   # auto-loaded; /reload in a running pi
pi -e /data/workspace/herdr-kit/pi/herdr-kit.ts "task"                                 # one run only
```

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
- Not tested live: pi inside `pi-worker` (inert by design), remote machines, `session_shutdown` while a label is set.
- The `agents-bg` sidebar treats a `turn` item like background work, so a long pi run shows the orbit and sits in
  Waiting while it is really in its foreground run (fix proposed for the mod, not applied).
