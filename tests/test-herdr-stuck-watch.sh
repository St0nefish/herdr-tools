#!/usr/bin/env bash
# test-herdr-stuck-watch.sh — herdr-stuck-watch.sh pokes, escalation and quiet cases, with a stub hc.
set -euo pipefail
SCRIPT_DIR="$(cd "$(dirname "$0")" && pwd)"
HOOK="$SCRIPT_DIR/../plugins/herdr/scripts/herdr-stuck-watch.sh"
PASS=0
FAIL=0
TMP=$(mktemp -d)
trap 'rm -rf "$TMP"' EXIT

cat >"$TMP/hc" <<'STUB'
#!/usr/bin/env bash
case "$1" in
  ls) cat "$STUB_LS" ;;
  get)
    case "$2" in
      t2k) cat "${STUB_PARENT_GET:-$STUB_PARENT_AGENT}" ;;
      stuck-watch) [[ -n "${STUB_WATCH_GET:-}" ]] && cat "$STUB_WATCH_GET" || exit 1 ;;
      *) cat "$STUB_GET" ;;
    esac ;;
  # A real hc may read stdin; this one drains it, so a loop that feeds addresses on stdin would lose them.
  send) shift; cat >/dev/null; printf 'send %s\n' "$*" >>"$STUB_LOG"; [[ -z "${STUB_SEND_FAIL:-}" ]] ;;
  run) shift; printf 'run %s\n' "$*" >>"$STUB_LOG" ;;
  label) shift; printf 'label %s\n' "$*" >>"$STUB_LOG" ;;
  interrupt) shift; printf "interrupt %s\n" "$*" >>"$STUB_LOG" ;;
esac
STUB
cat >"$TMP/notify" <<'STUB'
#!/usr/bin/env bash
printf 'notify %s\n' "$*" >>"$STUB_LOG"
STUB
chmod +x "$TMP/hc" "$TMP/notify"
export HERDR_BG_HC="$TMP/hc" HERDR_STUCK_NOTIFY_CMD="$TMP/notify" HERDR_STUCK_STATE="$TMP/state.json"
export STUB_LOG="$TMP/log" STUB_LS="$TMP/ls.json" STUB_GET="$TMP/get.json" STUB_PARENT_AGENT="$TMP/parent.json"
echo '{"address":"t2k","state":"live","status":{"app":"claude-code","state":"working"}}' >"$STUB_PARENT_AGENT"
echo '{"address":"t2k","state":"live","status":null}' >"$TMP/parent-shell.json"
export HERDR_STUCK_AFTER_MIN=30 HERDR_STUCK_EVERY_MIN=30 HERDR_STUCK_MAX_POKES=3

MIN=60000
T0=10000000000

rc=0
check() {
  if [[ "$rc" == 0 ]]; then
    printf "  \033[32m✓\033[0m %s\n" "$1"; PASS=$((PASS + 1))
  else
    printf "  \033[31m✗\033[0m %s\n" "$1" >&2; FAIL=$((FAIL + 1))
  fi
  rc=0
}

# mk_ls <parent|null> <since_ms> [extra label json]: a live terminal t7 with one monitor task. `hc ls` is a summary
# without labels; labels and status come from `hc get`. Defaults to status done, last changed before the label.
mk_ls() {
  jq -nc --arg p "$1" '{terminals: [{address: "t7", name: "worker", state: "live", parent: (if $p == "null" then null else $p end)}]}' >"$STUB_LS"
  jq -nc --arg p "$1" --argjson since "$2" --argjson extra "${3:-{\}}" '
    {address: "t7", name: "worker", state: "live", parent: (if $p == "null" then null else $p end),
     status: {state: "done"}, status_ms: 10000000400,
     labels: ({bg: ({v: 1, at: 10000000500, tasks: [{id: "a1", type: ($ENV.STUB_TYPE // "monitor"), desc: "gh run watch 9", since: $since}], crons: []} | tojson)} + $extra)}' >"$STUB_GET"
}
mk_get() { jq -c --arg s "$1" --argjson m "$2" '.status = {state: $s} | .status_ms = $m' "$STUB_GET" >"$STUB_GET.n" && mv "$STUB_GET.n" "$STUB_GET"; }
reset() { : >"$STUB_LOG"; rm -f "$HERDR_STUCK_STATE"; }
pass_at() { HERDR_BG_NOW_MS=$((T0 + $1 * MIN)) bash "$HOOK" once; }
count() { grep -c "^$1" "$STUB_LOG" || true; }
plain_prompt() { local l; l=$(grep "^send" "$STUB_LOG"); [[ "$l" != *'`'* && "$l" != *'$'* && "$l" != *"rm -rf /;"* ]]; }
poke_not_counted() { [[ ! -s "$HERDR_STUCK_STATE" ]] || [[ "$(jq -r '.t7.pokes // 0' "$HERDR_STUCK_STATE")" == 0 ]]; }

echo "cadence"
reset; mk_ls t2k "$T0"
pass_at 29; [[ "$(count send)" == 0 ]] || rc=1; check "task younger than 30m: no poke"
pass_at 31; [[ "$(count 'send t7 ')" == 1 ]] && grep -q 'stuck-check 1/3' "$STUB_LOG" && grep -q "monitor: gh run watch 9" "$STUB_LOG" || rc=1; check "30m+: first poke names the task"
pass_at 40; [[ "$(count send)" == 1 ]] || rc=1; check "10m later: no second poke yet"
pass_at 62; [[ "$(count send)" == 2 ]] && grep -q 'stuck-check 2/3' "$STUB_LOG" || rc=1; check "30m after first: second poke"
pass_at 93; [[ "$(count send)" == 3 ]] || rc=1; check "third poke"
pass_at 100; [[ "$(count send)" == 3 && "$(count label)" == 0 ]] || rc=1; check "before the next interval: nothing"
pass_at 124
[[ "$(count 'send t2k')" == 1 ]] && grep -q 'send t2k t7 (worker) still has long-running' "$STUB_LOG" && grep -q 'label t7 stuck=' "$STUB_LOG" && [[ "$(count notify)" == 1 ]] || rc=1
check "after max pokes: escalates once to parent, label, desktop notice"
pass_at 160; pass_at 200; [[ "$(count 'send t2k')" == 1 && "$(count notify)" == 1 && "$(count 'send t7')" == 3 ]] || rc=1; check "escalation is one-shot"

echo "cleanup"
mk_ls t2k $((T0 + 500 * MIN)); pass_at 230
grep -q 'label t7 stuck=$' "$STUB_LOG" && [[ "$(jq -c . "$HERDR_STUCK_STATE")" == "{}" ]] || rc=1; check "work ended: stuck label cleared, state forgotten"

echo "quiet"
reset; mk_ls t2k "$T0"; mk_get blocked 10000000400; pass_at 40; [[ "$(count send)" == 0 ]] || rc=1; check "blocked terminal: no poke"
reset; mk_ls t2k "$T0"; mk_get working 10000000900; pass_at 40; [[ "$(count send)" == 0 ]] || rc=1; check "real turn running (status newer than label): no poke"
reset; mk_ls t2k "$T0"; mk_get working 10000000300; pass_at 40; [[ "$(count send)" == 1 ]] || rc=1; check "working only on background work: poked"
reset; mk_ls t2k "$T0" '{"herdr.nopoke":"1"}'; pass_at 40; [[ "$(count send)" == 0 ]] || rc=1; check "herdr.nopoke label: no poke"
reset; mk_ls null "$T0"; pass_at 40; [[ "$(count send)" == 0 ]] || rc=1; check "top-level session, scope children: no poke"
reset; mk_ls null "$T0"; HERDR_STUCK_SCOPE=all pass_at 40; [[ "$(count send)" == 1 ]] || rc=1; check "scope all: top-level session poked"
reset; mk_ls t2k "$T0"; STUB_SEND_FAIL=1 pass_at 40; poke_not_counted || rc=1; check "undelivered poke is not counted"
reset; echo 'not json' >"$STUB_LS"; pass_at 40; [[ "$(count send)" == 0 ]] || rc=1; check "bad hc ls output: quiet, exit 0"

echo "escalation without a parent"
reset; mk_ls null "$T0"
export HERDR_STUCK_SCOPE=all
pass_at 31; pass_at 62; pass_at 93; pass_at 124
[[ "$(count send)" == 3 && "$(count notify)" == 1 ]] && grep -q 'label t7 stuck=' "$STUB_LOG" || rc=1; check "no parent: label and desktop notice only"
unset HERDR_STUCK_SCOPE

echo "pi interrupt"
run_to_escalation() { pass_at 31; pass_at 62; pass_at 93; pass_at 124; }
reset; STUB_TYPE=turn mk_ls t2k "$T0"; run_to_escalation
[[ "$(count interrupt)" == 0 ]] && grep -q "^send t2k .*hc interrupt t7 stops the running tool call" "$STUB_LOG" || rc=1; check "pi run, option off: parent told how to interrupt, no interrupt sent"
reset; STUB_TYPE=turn mk_ls t2k "$T0"; HERDR_STUCK_INTERRUPT=1 run_to_escalation
[[ "$(count interrupt)" == 1 ]] && grep -q "^send t7 .*interrupted by the stuck watcher" "$STUB_LOG" && grep -q "^send t2k .*watcher interrupted the run" "$STUB_LOG" || rc=1; check "pi run, option on: interrupts once, tells the child and the parent"
reset; mk_ls t2k "$T0"; HERDR_STUCK_INTERRUPT=1 run_to_escalation; [[ "$(count interrupt)" == 0 ]] || rc=1; check "non-pi task (monitor): never interrupted"

echo "allowlist"
reset; mk_ls t2k "$T0"; HERDR_STUCK_ONLY=t9,t3 pass_at 40; [[ "$(count send)" == 0 ]] || rc=1; check "HERDR_STUCK_ONLY excludes other terminals"
reset; mk_ls t2k "$T0"; HERDR_STUCK_ONLY=t9,t7 pass_at 40; [[ "$(count send)" == 1 ]] || rc=1; check "HERDR_STUCK_ONLY includes a listed terminal"

echo "config file"
reset; mk_ls t2k "$T0"; printf '# comment\nHERDR_STUCK_ONLY = "t9,t3"\nPATH=/evil\nHERDR_STUCK_AFTER_MIN=30\n' >"$TMP/stuck.env"
HERDR_STUCK_CONF="$TMP/stuck.env" pass_at 40; [[ "$(count send)" == 0 ]] || rc=1; check "config file ONLY (quoted, spaced) is honoured"
reset; mk_ls t2k "$T0"; HERDR_STUCK_ONLY=t7 HERDR_STUCK_CONF="$TMP/stuck.env" pass_at 40; [[ "$(count send)" == 1 ]] || rc=1; check "environment wins over the config file"
reset; mk_ls t2k "$T0"; printf 'HERDR_STUCK_AFTER_MIN=99\n' >"$TMP/stuck2.env"
HERDR_STUCK_AFTER_MIN='' HERDR_STUCK_CONF="$TMP/stuck2.env" pass_at 40; [[ "$(count send)" == 0 ]] || rc=1; check "config AFTER_MIN raises the threshold"
( HERDR_STUCK_CONF="$TMP/stuck.env" bash -c 'source "$0" once >/dev/null 2>&1; [[ "$PATH" != /evil ]]' "$HOOK" ) || rc=1; check "keys outside the allowlist are ignored"

echo "sanitizing"
reset; mk_ls t2k "$T0"
jq -c '.name = "evil\nname$(x)" | .labels.bg = ({v: 1, at: 10000000500, tasks: [{id: "a", type: "shell", desc: "rm -rf /; `id` \u001b[31m", since: 10000000000}], crons: []} | tojson)' "$STUB_GET" >"$STUB_GET.n" && mv "$STUB_GET.n" "$STUB_GET"
pass_at 40; plain_prompt && [[ "$(count send)" == 1 ]] || rc=1; check "task text reaches the prompt with only plain characters"
reset; mk_ls t2k "$T0"
jq -nc '{terminals: [{address: "t7;x", name: "w", state: "live", parent: "t2k"}]}' >"$STUB_LS"
pass_at 40; [[ "$(count send)" == 0 ]] || rc=1; check "unsafe terminal address is skipped"

echo "plain shells"
reset; mk_ls t2k "$T0"; jq -c '.status = null' "$STUB_GET" >"$STUB_GET.n" && mv "$STUB_GET.n" "$STUB_GET"
pass_at 40; [[ "$(count send)" == 0 ]] || rc=1; check "agent gone (no status, plain shell): no poke"
reset; mk_ls t2k "$T0"; export STUB_PARENT_GET="$TMP/parent-shell.json"; run_to_escalation
[[ "$(count 'send t2k')" == 0 && "$(count notify)" == 1 ]] || rc=1; check "parent is a plain shell: no escalation typed into it"
unset STUB_PARENT_GET

echo "identity and addresses"
reset; mk_ls t2k "$T0"; run_to_escalation
mk_ls t2k $((T0 + 200 * MIN)); pass_at 240; pass_at 260
[[ "$(count 'send t7')" == 4 ]] && grep -q 'stuck-check 1/3.*(40m)' "$STUB_LOG" || rc=1; check "same task id, new start (a new pi run-1): counts from 1 again"
reset; mk_ls t2k "$T0"
jq -nc '{terminals: [{address: "10.0.0.5/t7", name: "w", state: "live", parent: "t2k"}, {address: "t8", name: "w2", state: "live", parent: "t2k"}]}' >"$STUB_LS"
pass_at 40; [[ "$(count 'send 10.0.0.5/t7 ')" == 1 && "$(count 'send t8 ')" == 1 ]] || rc=1; check "IP-named machine address poked; hc reading stdin does not eat the next address"

echo "settings are numbers, never code"
reset; mk_ls t2k "$T0"
# shellcheck disable=SC2016 # literal $(...) on purpose: it must never run
HERDR_STUCK_AFTER_MIN='a[$(touch '"$TMP"'/pwned)]' HERDR_STUCK_MAX_POKES='x' pass_at 40
[[ ! -e "$TMP/pwned" && "$(count send)" == 1 ]] && grep -q 'stuck-check 1/3' "$STUB_LOG" || rc=1; check "non-numeric settings: defaults, nothing evaluated"
reset; mk_ls t2k "$T0"
# shellcheck disable=SC2016 # literal $(...) on purpose: it must never run
echo '{"t7":{"ids":["a1@10000000000"],"pokes":"a[$(touch '"$TMP"'/pwned2)]","last_ms":"x","escalated":"yes"}}' >"$HERDR_STUCK_STATE"
pass_at 40; [[ ! -e "$TMP/pwned2" ]] || rc=1; check "odd state file values: nothing evaluated"

echo "start / status"
reset; export XDG_DATA_HOME="$TMP/data"
bash "$HOOK" start >/dev/null
grep -q "^run --bg --no-notify --outlive-parent --name stuck-watch .* -- bash $TMP/data/herdr-kit/herdr-stuck-watch.sh run$" "$STUB_LOG" && cmp -s "$HOOK" "$TMP/data/herdr-kit/herdr-stuck-watch.sh" && ! grep -q -- '--keep' "$STUB_LOG" || rc=1
check "start runs a stable copy, not the versioned plugin path"
echo '{"state":"live","argv":["/usr/bin/zsh"]}' >"$TMP/watch.json"
STUB_WATCH_GET="$TMP/watch.json" bash "$HOOK" status >/dev/null && rc=1; check "a shell that holds the name is not a running watcher"
echo '{"state":"live","argv":["bash","/x/herdr-stuck-watch.sh","run"]}' >"$TMP/watch.json"
STUB_WATCH_GET="$TMP/watch.json" bash "$HOOK" status >/dev/null || rc=1; check "the watcher itself is running"
unset XDG_DATA_HOME

echo "Results: $PASS passed, $FAIL failed"
[[ "$FAIL" -eq 0 ]]
