# Live check before a release

The unit tests run against a stub `hc` and fake agents; this is the cheap end-to-end pass against the real programs.
About 15 minutes. Run it from an agent or shell inside Herdr (`$HC_TERMINAL_ID` set), in a folder the agents already
trust. Start children only with names prefixed `lc-`, and remove them at the end. Do not take screenshots: look at the
sidebar yourself. Nothing here changes your installed plugins or mods: the children load this checkout with
`--plugin-dir` (Copilot: `COPILOT_PLUGIN_DIR_ONLY=true` so installed plugins stay out; Claude: the installed `herdr`
plugin switched off for that session with `--settings`).

## 1. Static

```bash
./test.sh                                   # all pass; note any upstream DRIFT line
rumdl check .
claude plugin validate .
herdr-app check agents-bg/mods/agents-bg && herdr-app check picker-names/mods/picker-names
node tools/install.mjs --dry-run            # plan names the right folders, changes nothing
node tools/doctor.mjs
```

## 2. A stand-in parent

Alerts go to the parent terminal. Use a stand-in agent that logs what it is sent instead of a real session:

```bash
cat > /tmp/lc-parent.mjs <<'EOF'
import fs from "node:fs";
const log = process.argv[2];
const status = () => process.stdout.write("\x1b]7501;state=idle:app=lc-parent\x07");
status(); setInterval(status, 20000);
let buf = "";
process.stdin.on("data", (d) => { buf += d; let i; while ((i = buf.search(/[\r\n]/)) >= 0) {
  const l = buf.slice(0, i); buf = buf.slice(i + 1); if (l) fs.appendFileSync(log, `${Date.now()} ${l}\n`); } });
EOF
hc run --bg --no-notify --name lc-parent -- node /tmp/lc-parent.mjs /tmp/lc-parent.log
```

## 3. Copilot CLI

```bash
hc run --bg --no-notify --name lc-cp --parent lc-parent -- env COPILOT_PLUGIN_DIR_ONLY=true \
  copilot --allow-tool 'shell(sleep:*)' --plugin-dir "$PWD/plugins/herdr-copilot"
hc keys lc-cp / e n v enter                  # "Hooks" lists 9 events from herdr-copilot
hc send lc-cp 'Run `sleep 20` in async (background) mode, then reply "done". Do nothing else.'
hc get lc-cp --json | node -e 'console.log(JSON.parse(require("fs").readFileSync(0)).labels.bg)'   # one shell task
```

About 25 s later the label is gone and `/tmp/lc-parent.log` has exactly one `finished with nothing left running` line
from `lc-cp`, none earlier. Pick a model your account has (`--model`, or `/model` typed with `hc keys`); a slash command
sent with `hc send` arrives wrapped in `<hc from=...>` and is not a command.

## 4. Claude Code

```bash
hc run --bg --no-notify --name lc-cl --parent lc-parent -- claude --model haiku \
  --settings '{"enabledPlugins":{"herdr@herdr-kit":false}}' --plugin-dir "$PWD/plugins/herdr" \
  --allowedTools 'Bash(sleep:*)' -- 'Start `sleep 20` as a background Bash command, then end your turn. Do nothing else.'
hc get lc-cl --json | node -e 'console.log(JSON.parse(require("fs").readFileSync(0)).labels.bg)'   # one shell task
```

The label shows the sleep while it runs and is gone after the session wakes and stops; `/tmp/lc-parent.log` gets one
alert from `lc-cl`. With `agents-bg` in your layout the sidebar shows the waiting ring and a `sleep` row meanwhile.
Compare a Stop payload with `tests/fixtures/claude-code-*-stop-tasks.json` if anything looks off; a renamed or missing
`background_tasks`/`session_crons` field shows up in `node tools/doctor.mjs` as drift.

## 5. pi

```bash
hc run --bg --no-notify --name lc-pi --parent lc-parent -- env HERDR_PI_LONG_MIN=0.05 pi -ne -e "$PWD/pi/herdr-kit.ts" \
  "Without using any tools, write a 500-word story about a lighthouse."
hc get lc-pi --json | node -e 'console.log(JSON.parse(require("fs").readFileSync(0)).labels.bg)'   # one "turn" task
```

After it finishes: no `bg` label, one alert in `/tmp/lc-parent.log`, and `hc read lc-pi` shows no `herdr-kit:` warning.

## 6. Stuck watcher (one pass, private state, a stand-in child)

```bash
hc run --bg --no-notify --name lc-child --parent lc-parent -- node /tmp/lc-parent.mjs /tmp/lc-child.log
now=$(node -e 'console.log(Date.now())')
hc label lc-child "bg={\"v\":1,\"at\":$now,\"tasks\":[{\"id\":\"x\",\"type\":\"shell\",\"desc\":\"lc\",\"since\":$((now-3600000))}],\"crons\":[]}"
addr=$(hc get lc-child --json | node -e 'console.log(JSON.parse(require("fs").readFileSync(0)).address)')
export HERDR_STUCK_STATE=/tmp/lc-stuck.json HERDR_STUCK_ONLY=$addr HERDR_STUCK_NOTIFY_CMD=none HERDR_STUCK_MAX_POKES=1 HERDR_STUCK_EVERY_MIN=0
node plugins/herdr/scripts/herdr-stuck-watch.mjs once    # a stuck-check in /tmp/lc-child.log
node plugins/herdr/scripts/herdr-stuck-watch.mjs once    # escalation: a line in /tmp/lc-parent.log, label stuck on lc-child
hc label lc-child bg= && node plugins/herdr/scripts/herdr-stuck-watch.mjs once   # stuck label removed
```

## 7. Clean up

```bash
for t in lc-cp lc-cl lc-pi lc-child lc-parent; do hc kill "$t"; hc rm "$t"; done
rm -f /tmp/lc-parent.mjs /tmp/lc-*.log /tmp/lc-stuck.json
```

`hc ls` should show nothing of yours left.
