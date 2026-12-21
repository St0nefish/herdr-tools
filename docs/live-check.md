# Live check before a release

`cargo test` runs against a stub `hc` and fake agents; this is the cheap end-to-end pass against the real programs.
About 15 minutes. Run it from an agent or shell inside Herdr (`$HC_TERMINAL_ID` set), in a folder the agents already
trust. Start children only with names prefixed `lc-`, and remove them at the end. Do not take screenshots: look at the
sidebar yourself. Nothing here changes your installed plugins or mods: the children load this checkout with
`--plugin-dir` (Copilot: `COPILOT_PLUGIN_DIR_ONLY=true` so installed plugins stay out; Claude: the installed `herdr`
plugin switched off for that session with `--settings`), and find the freshly built binary first on their `PATH`.
`jq` is used to read labels here; herdr-tools itself does not need it.

## 1. Static

```bash
./test.sh                                   # ALL CHECKS PASSED; note any upstream DRIFT line
cargo build --release
export TOOLS="$PWD/target/release"            # the children get PATH="$TOOLS:$PATH"
"$TOOLS/herdr-tools" install --dry-run          # plan names the right folders, changes nothing
"$TOOLS/herdr-tools" doctor
```

## 2. A stand-in parent

Alerts go to the parent terminal. Use a stand-in agent that logs what it is sent instead of a real session (it reports
an agent status, so herdr-tools will type into it):

```bash
cat > /tmp/lc-parent.sh <<'EOF'
#!/bin/sh
( while :; do printf '\033]7501;state=idle:app=lc-parent\007'; sleep 20; done ) &
while IFS= read -r l; do [ -n "$l" ] && printf '%s %s\n' "$(date +%s)" "$l" >>"$1"; done
EOF
hc run --bg --no-notify --name lc-parent -- sh /tmp/lc-parent.sh /tmp/lc-parent.log
```

## 3. Copilot CLI

```bash
hc run --bg --no-notify --name lc-cp --parent lc-parent -- env PATH="$TOOLS:$PATH" COPILOT_PLUGIN_DIR_ONLY=true \
  copilot --allow-tool 'shell(sleep:*)' --plugin-dir "$PWD/plugins/herdr-copilot"
hc keys lc-cp / e n v enter                  # "Hooks" lists 9 events from herdr-copilot
hc send lc-cp 'Run `sleep 20` in async (background) mode, then reply "done". Do nothing else.'
hc get lc-cp --json | jq -r .labels.bg      # one shell task
```

About 25 s later the label is gone and `/tmp/lc-parent.log` has exactly one `ended its turn with nothing left running` line
from `lc-cp`, none earlier. Pick a model your account has (`--model`, or `/model` typed with `hc keys`); a slash command
sent with `hc send` arrives wrapped in `<hc from=...>` and is not a command.

Copilot `sessionStart` context (the hook prints `{"additionalContext": ...}`; the shape follows the GitHub docs and has
not been run live). With the plugin installed (not only `--plugin-dir`), start a session and ask "what is your herdr
terminal address and which skill do you use to message other sessions?": it must answer `$HC_TERMINAL_ID` and the
`agent` skill. Repeat after `--resume` (is the hook run and consumed?), and spawn a subagent (`task` tool): the
subagent's `sessionStart` must print nothing. Check the camelCase `sessionStart` registration really fires
(`HERDR_COPILOT_CAPTURE=<file>` records each payload).

## 4. Claude Code

```bash
hc run --bg --no-notify --name lc-cl --parent lc-parent -- env PATH="$TOOLS:$PATH" claude --model haiku \
  --settings '{"enabledPlugins":{"herdr@herdr-tools":false}}' --plugin-dir "$PWD/plugins/herdr" \
  --allowedTools 'Bash(sleep:*)' -- 'Start `sleep 20` as a background Bash command, then end your turn. Do nothing else.'
hc get lc-cl --json | jq -r .labels.bg      # one shell task
```

The label shows the sleep while it runs and is gone after the session wakes and stops; `/tmp/lc-parent.log` gets one
alert from `lc-cl`. With `agents-bg` in your layout the sidebar shows the waiting ring and a `sleep` row meanwhile.
Compare a Stop payload with `tests/fixtures/claude-code-*-stop-tasks.json` if anything looks off; a renamed or missing
`background_tasks`/`session_crons` field shows up in `herdr-tools doctor` as drift.

The `SessionStart` hook (`herdr-tools hook session-context`): in that session ask "what is your herdr terminal address
and which skill do you use to message other sessions?": the model must answer `$HC_TERMINAL_ID` and `herdr:agent`
without having read anything. Repeat for each start source: a fresh start, `--resume`, `/clear` and after `/compact`
(the context must be there each time). Outside herdr (no `HC_TERMINAL_ID`) the session must show no extra context.

## 5. pi

```bash
hc run --bg --no-notify --name lc-pi --parent lc-parent -- env HERDR_PI_LONG_MIN=0.05 pi -ne -e "$PWD/pi/herdr-tools.ts" \
  "Without using any tools, write a 500-word story about a lighthouse."
hc get lc-pi --json | jq -r .labels.bg      # one "turn" task
```

After it finishes: no `bg` label, one alert in `/tmp/lc-parent.log`, and `hc read lc-pi` shows no `herdr-tools:` warning.

## 6. Stuck watcher (one pass, private state, a stand-in child)

```bash
hc run --bg --no-notify --name lc-child --parent lc-parent -- sh /tmp/lc-parent.sh /tmp/lc-child.log
now=$(($(date +%s) * 1000))
hc label lc-child "bg={\"v\":1,\"at\":$now,\"tasks\":[{\"id\":\"x\",\"type\":\"shell\",\"desc\":\"lc\",\"since\":$((now-3600000))}],\"crons\":[]}"
addr=$(hc get lc-child --json | jq -r .address)
export HERDR_STUCK_STATE=/tmp/lc-stuck.json HERDR_STUCK_ONLY=$addr HERDR_STUCK_NOTIFY_CMD=none HERDR_STUCK_MAX_POKES=1 HERDR_STUCK_EVERY_MIN=0
"$TOOLS/herdr-tools" watch once    # a stuck-check in /tmp/lc-child.log
"$TOOLS/herdr-tools" watch once    # escalation: a line in /tmp/lc-parent.log, label stuck on lc-child
hc label lc-child bg= && "$TOOLS/herdr-tools" watch once   # stuck label removed
```

## 6b. All-in-one sidebar (opt-in; skip if you do not use it)

Switches your window to a cloned layout (`layout.clone` does), so ask before running it and switch back after
(`layout.switch`). Nothing else of yours changes. Use a layout name you do not already have: a hand-made `main-all` would
make the run `up-to-date` and test nothing. Here the clone is `lc-all`, cut from `main`.

```bash
herdr-app do layout.clone '{"name":"main","as":"lc-src"}' && herdr-app do layout.switch '{"name":"main"}'   # a throwaway source
"$TOOLS/herdr-tools" install --only mod-sidebar-all --all-layout lc-src --yes   # makes layouts/lc-src-all.json
herdr-app check ~/.config/herdr-app/mods/sidebar-all
"$TOOLS/herdr-tools" doctor | grep layout-all                                  # PASS: a layout uses sidebar-all
```

Check, in this order: the window switched to `lc-src-all` and the file has one `sidebar-all` block under `sidebar-lists`
(does Herdr reload a layout file that was rewritten after the switch, or does the window show the plain clone until
you switch away and back?); the list shows a header per machine (fold, `+`, status icon), spaces under it, agents under
their space (with the `lc-` children and their `sleep` row), agents of a remote machine under their space, the rail under
160 px, and drag-reorder of spaces with agent rows between. Of these the owner has seen the rendering and the space drag
on a hand-made layout; the clone/rewrite, the rail and remote machines were never tried. Switch back to your own layout and
delete `lc-src` and `lc-src-all` in Herdr when done.

## 7. Clean up

```bash
for t in lc-cp lc-cl lc-pi lc-child lc-parent; do hc kill "$t"; hc rm "$t"; done
rm -f /tmp/lc-parent.sh /tmp/lc-*.log /tmp/lc-stuck.json
```

`hc ls` should show nothing of yours left.
