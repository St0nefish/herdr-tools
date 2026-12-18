# Live check before a release

The unit tests run against a stub `hc` and a fake pi; this is the cheap end-to-end pass against the real programs.
About 10 minutes. Run it from an agent or shell inside Herdr (`$HC_TERMINAL_ID` set), in a folder Claude already trusts.
Start children only with names prefixed `lc-`, and remove them at the end. Do not take screenshots: look at the sidebar
yourself. Nothing here changes your installed plugin or mods.

## 1. Static

```bash
./test.sh                                   # all pass; note any upstream DRIFT line
claude plugin validate .
herdr-app check agents-bg/mods/agents-bg && herdr-app check picker-names/mods/picker-names
```

## 2. Field probes (what the kit assumes of hc and Claude Code)

```bash
hc --version; claude --version; pi --version
hc get "$HC_TERMINAL_ID" --json | jq -e 'has("status_ms") and has("labels") and has("parent") and has("turn") and (.status|type=="object")'
hc ls --json | jq -e '.terminals[0] | has("address") and has("state")'      # no labels here: that is expected
```

Claude Code's Stop payload: run a capture with a throwaway settings file (never the installed plugin):

```bash
d=$(mktemp -d); printf '#!/usr/bin/env bash\njq -c . >>%s/p.jsonl\n' "$d" >"$d/cap.sh"; chmod +x "$d/cap.sh"
jq -n --arg c "$d/cap.sh" '{hooks: ({Stop: [{hooks: [{type: "command", command: $c}]}]} | .SubagentStop = .Stop | .SessionEnd = .Stop)}' >"$d/s.json"
hc run --bg --name lc-cap -- env HERDR_NO_CHILD_ALERT=1 claude --model haiku --settings "$d/s.json" \
  "Start 'sleep 40' as a background Bash command, then end your turn. Do nothing else."
hc wait lc-cap; jq -c 'select(.hook_event_name=="Stop") | [has("background_tasks"), has("session_crons"), (.background_tasks[0] | keys)]' "$d/p.jsonl"
```

Expect `[true,true,["command","description","id","status","type"]]`. Compare a full line with
`tests/fixtures/claude-code-*-stop-tasks.json`; a renamed or missing field is drift (the label would silently go empty).

## 3. Label and sidebar (Claude)

With the plugin installed and `agents-bg` in your layout, `lc-cap` from step 2 (or a new one) is idle with a background
sleep: `hc get lc-cap --json | jq '.labels.bg | fromjson'` shows one `shell` task; the sidebar shows the waiting ring and a
`sleep` row under the child. After the sleep ends and the session wakes and stops, the label is gone and the row with it.
Without `HERDR_NO_CHILD_ALERT`, the parent receives exactly one "finished with nothing left running" line.

## 4. pi

```bash
hc run --bg --name lc-pi -- env HERDR_NO_CHILD_ALERT=1 HERDR_PI_LONG_MIN=0.05 pi -ne -e "$PWD/pi/herdr-kit.ts" \
  "Without using any tools, write a 500-word story about a lighthouse."
sleep 5; hc get lc-pi --json | jq -c '.labels.bg'     # one "turn" task with since and w
hc wait lc-pi; hc get lc-pi --json | jq -c '.labels.bg'   # null
hc read lc-pi | grep -c 'herdr-kit:'                  # 0: no drift warning
```

## 5. Stuck watcher (one pass, private state)

```bash
export HERDR_STUCK_STATE=$(mktemp -d)/s.json HERDR_STUCK_AFTER_MIN=0 HERDR_STUCK_ONLY=lc-cap-address
bash plugins/herdr/scripts/herdr-stuck-watch.sh once   # while lc-cap has its background sleep: one stuck-check 1/3 typed into it
```

`HERDR_STUCK_ONLY` takes the address (`hc get lc-cap --json | jq -r .address`). The child should answer `ok` or stop the
sleep. On macOS, confirm `timeout` exists first (`command -v timeout`).

## 6. Clean up

```bash
for t in lc-cap lc-pi; do hc kill "$t"; hc rm "$t"; done
hc ls --json | jq -r '.terminals[] | select(.parent=="'"$HC_TERMINAL_ID"'") | .address'   # nothing of yours left
rm -rf "$d"
```
