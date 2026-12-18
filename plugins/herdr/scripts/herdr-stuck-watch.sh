#!/usr/bin/env bash
# herdr-stuck-watch.sh — poke sessions whose background work has run suspiciously long.
#
# Reads the `bg` label (written by herdr-bg-report.sh) from every live hc terminal. A terminal with a
# task older than HERDR_STUCK_AFTER_MIN gets a prompt typed into it asking it to check that work (a hung
# monitor, a shell in an infinite loop) and stop it if stuck. Pokes repeat every HERDR_STUCK_EVERY_MIN, at
# most HERDR_STUCK_MAX_POKES times; after that it escalates once: a message to the parent terminal, a
# `stuck` label (for sidebars) and a desktop notification. It never types into a terminal that is blocked
# or in the middle of a real turn.
#
# Usage: herdr-stuck-watch.sh run|once|start|stop|restart|status
#   run      loop forever (this is what `start` runs inside an hc terminal)
#   once     one pass (cron, tests)
#   start    idempotent: copy this script to a stable path and run it in a hidden hc terminal named stuck-watch
#   stop     kill and remove that terminal;  restart = stop + start;  status = is it running
#
# Env (defaults): HERDR_STUCK_AFTER_MIN=30  HERDR_STUCK_EVERY_MIN=30  HERDR_STUCK_MAX_POKES=3
#   HERDR_STUCK_POLL_S=60  HERDR_STUCK_SCOPE=children (children | all)
#   HERDR_STUCK_ONLY=t7,t9 (only these terminals; empty = all in scope)
#   HERDR_STUCK_INTERRUPT=1 (off): at escalation, `hc interrupt` a pi run (task type turn) that never returned
#   HERDR_STUCK_STATE=${XDG_STATE_HOME:-~/.local/state}/herdr-kit/stuck.json
# Settings may also live in ${XDG_CONFIG_HOME:-~/.config}/herdr-kit/stuck.env (KEY=VALUE; env wins; needed for `start`).
#   HERDR_STUCK_NOTIFY_CMD=notify-send   HERDR_BG_HC=hc   HERDR_BG_NOW_MS (tests)
# Opt a terminal out with the label herdr.nopoke=1 (hc label <t> herdr.nopoke=1).

set -u

# Config file: KEY=VALUE lines for the HERDR_STUCK_* settings below (an `hc run` terminal does not inherit your shell env).
# The environment wins over the file; only these keys are read, and the file is never sourced.
CONF="${HERDR_STUCK_CONF:-${XDG_CONFIG_HOME:-$HOME/.config}/herdr-kit/stuck.env}"
load_conf() {
  local k v
  [[ -r "$CONF" ]] || return 0
  while IFS='=' read -r k v; do
    k=${k//[[:space:]]/}
    v=${v%%#*}
    v=$(printf '%s' "$v" | sed -e 's/^[[:space:]]*//' -e 's/[[:space:]]*$//')
    [[ "$v" == \"*\" && ${#v} -ge 2 ]] && v=${v:1:${#v}-2}
    case "$k" in
      HERDR_STUCK_AFTER_MIN | HERDR_STUCK_EVERY_MIN | HERDR_STUCK_MAX_POKES | HERDR_STUCK_POLL_S | HERDR_STUCK_SCOPE | HERDR_STUCK_ONLY | HERDR_STUCK_NOTIFY_CMD | HERDR_STUCK_STATE | HERDR_STUCK_INTERRUPT)
        [[ -n "${!k:-}" ]] || export "$k=$v" ;;
    esac
  done <"$CONF"
}
load_conf

# Whole numbers only, else the default: these reach $(( )) and [[ -lt ]], where bash evaluates text like
# a[$(cmd)] as code, and a bad POLL_S would turn the loop into a busy loop.
int() { if [[ "${1:-}" =~ ^[0-9]{1,9}$ ]]; then printf '%d' "$((10#$1))"; else printf '%s' "$2"; fi; }

HC="${HERDR_BG_HC:-hc}"
AFTER_MIN=$(int "${HERDR_STUCK_AFTER_MIN:-}" 30)
EVERY_MIN=$(int "${HERDR_STUCK_EVERY_MIN:-}" 30)
MAX_POKES=$(int "${HERDR_STUCK_MAX_POKES:-}" 3)
POLL_S=$(int "${HERDR_STUCK_POLL_S:-}" 60)
((POLL_S >= 5)) || POLL_S=5
SCOPE="${HERDR_STUCK_SCOPE:-children}"
STATE="${HERDR_STUCK_STATE:-${XDG_STATE_HOME:-$HOME/.local/state}/herdr-kit/stuck.json}"
NOTIFY="${HERDR_STUCK_NOTIFY_CMD:-notify-send}"
NAME=stuck-watch
SELF="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)/$(basename "${BASH_SOURCE[0]}")"
# `start` runs a copy from here, not from the versioned plugin cache path (old versions get deleted).
STABLE="${XDG_DATA_HOME:-$HOME/.local/share}/herdr-kit/herdr-stuck-watch.sh"
# A terminal address (t7, machine/t7, 10.0.0.5/t7) that cannot be read as an option.
ADDR_RE='^[A-Za-z0-9_][A-Za-z0-9/_.-]*$'

log() { printf '%s %s\n' "$(date +%H:%M:%S)" "$*"; }

now_ms() {
  if [[ -n "${HERDR_BG_NOW_MS:-}" ]]; then
    printf '%s' "$HERDR_BG_NOW_MS"
    return
  fi
  local n
  n=$(date +%s%3N 2>/dev/null)
  [[ "$n" =~ ^[0-9]+$ ]] || n="$(date +%s)000"
  printf '%s' "$n"
}

# Text that goes into another terminal's prompt: plain characters only, bounded.
clean() { printf '%s' "$1" | tr -c 'A-Za-z0-9 ._:/@+=,()-' '?' | cut -c1-"${2:-60}"; }

# One summary line per overdue task: "type: desc (Nm)".
summarize() {
  jq -r '. as $c | ([$c.tasks[:3][] | "\(.type): \(.desc[:40]) (\(.age_ms / 60000 | floor)m)"] | join("; "))
         + (if ($c.tasks | length) > 3 then "; +\(($c.tasks | length) - 3) more" else "" end)' <<<"$1"
}

save_state() {
  local dir tmp
  dir=$(dirname "$STATE")
  mkdir -p "$dir" 2>/dev/null || return 0
  tmp=$(mktemp "$dir/.stuck.XXXXXX") || return 0
  printf '%s\n' "$1" >"$tmp" && mv -f "$tmp" "$STATE"
}

pass() {
  command -v "$HC" >/dev/null 2>&1 || return 0
  command -v jq >/dev/null 2>&1 || return 0

  local ls now state addrs a get c addr name parent ids sstate sms bgat
  # `hc ls --json` is a summary without labels: list live terminals, then `hc get` each.
  ls=$("$HC" ls --json 2>/dev/null) || return 0
  addrs=$(jq -r --arg scope "$SCOPE" --arg only "${HERDR_STUCK_ONLY:-}" '
    (.terminals // [])[] | select(.state == "live" and ($scope == "all" or .parent != null))
    | select($only == "" or (.address as $ad | ($only | split(",")) | index($ad) != null)) | .address' <<<"$ls" 2>/dev/null) || return 0
  now=$(now_ms)
  state='{}'
  [[ -s "$STATE" ]] && state=$(jq -c 'if type == "object" then . else {} end' "$STATE" 2>/dev/null) || true
  [[ -n "$state" ]] || state='{}'

  local keep='[]'
  # fd 3, so nothing in the loop body can read the address list from stdin.
  while IFS= read -r a <&3; do
    # Safe terminal addresses only (they go on a command line).
    [[ "$a" =~ $ADDR_RE ]] || continue
    get=$("$HC" get "$a" --json 2>/dev/null </dev/null) || continue
    c=$(jq -c --arg a "$a" --argjson now "$now" --argjson after $((AFTER_MIN * 60000)) '
      select((.labels | type) == "object" and .labels["herdr.nopoke"] == null and .labels.bg != null)
      | . as $t
      | ($t.labels.bg | (fromjson? // null)) as $bg
      | select(($bg | type) == "object")
      | {address: $a, name: ($t.name // "" | tostring), parent: $t.parent, state: ($t.status.state // "" | tostring),
         sms: (($t.status_ms // 0) | tonumber? // 0 | floor), bgat: (($bg.at // 0) | tonumber? // 0 | floor),
         tasks: [($bg.tasks // [])[] | select(type == "object" and (.since | type) == "number" and ($now - .since) >= $after)
                 | {id: (.id | tostring), since: (.since | floor), type: (.type // "task" | tostring),
                    desc: ((.desc // "") | tostring), age_ms: ($now - .since)}]}
      | select(.tasks | length > 0)' <<<"$get" 2>/dev/null) || continue
    [[ -n "$c" ]] || continue
    addr="$a"
    keep=$(jq -c --arg a "$addr" '. + [$a]' <<<"$keep")
    name=$(clean "$(jq -r '.name' <<<"$c")" 32)
    parent=$(jq -r '.parent // empty' <<<"$c")
    # A task is its id plus its start: pi numbers its runs from 1 again in every new process.
    ids=$(jq -c '[.tasks[] | "\(.id)@\(.since)"] | sort' <<<"$c")
    bgat=$(jq -r '.bgat' <<<"$c")
    sstate=$(jq -r '.state' <<<"$c")
    sms=$(jq -r '.sms' <<<"$c")

    # Only an agent at rest or working only on background work: not blocked/errored, not in a real turn (status
    # changed after the label was written), and not a plain shell (the agent exited; typed text would run).
    [[ "$sstate" == "idle" || "$sstate" == "done" || "$sstate" == "working" ]] || continue
    [[ "$sstate" == "working" && "$sms" -gt "$bgat" ]] && continue

    # Per-terminal record; any newly overdue task id starts the count over.
    local rec pokes last escalated
    rec=$(jq -c --arg a "$addr" --argjson ids "$ids" '
      (.[$a] // {}) as $r
      | if ($ids - ($r.ids // [])) | length > 0 then {ids: ($ids + ($r.ids // []) | unique), pokes: 0, last_ms: 0, escalated: false} else $r end' <<<"$state")
    pokes=$(jq -r '(.pokes | numbers | floor) // 0' <<<"$rec")
    last=$(jq -r '(.last_ms | numbers | floor) // 0' <<<"$rec")
    escalated=$(jq -r 'if .escalated == true then true else false end' <<<"$rec")
    local every_ms=$((EVERY_MIN * 60000)) summary msg
    summary=$(clean "$(summarize "$c")" 160)

    if [[ "$pokes" -lt "$MAX_POKES" ]] && { [[ "$pokes" -eq 0 ]] || [[ $((now - last)) -ge "$every_ms" ]]; }; then
      msg="[herdr stuck-check $((pokes + 1))/$MAX_POKES] Background work has run a long time: ${summary}. Check whether each item is still making progress (read its output). Stop anything hung or looping and carry on; if all is fine reply 'ok' in one line."
      if timeout 75 "$HC" send "$addr" "$msg" >/dev/null 2>&1 </dev/null; then
        pokes=$((pokes + 1))
        last=$now
        log "poked $addr ($pokes/$MAX_POKES): $summary"
      else
        log "poke to $addr not delivered"
        continue
      fi
    elif [[ "$pokes" -ge "$MAX_POKES" && "$escalated" != "true" && $((now - last)) -ge "$every_ms" ]]; then
      "$HC" label "$addr" "stuck=$now" >/dev/null 2>&1 </dev/null || true
      # A long pi run (task type "turn"): a tool call that never returns cannot be steered, but hc interrupt stops it.
      local hint=""
      if [[ "$(jq -r '[.tasks[] | select(.type == "turn")] | length' <<<"$c")" -gt 0 ]]; then
        hint=" It is a pi run: hc interrupt ${addr} stops the running tool call."
        if [[ "${HERDR_STUCK_INTERRUPT:-}" == "1" ]] && timeout 20 "$HC" interrupt "$addr" >/dev/null 2>&1 </dev/null; then
          hint=" The stuck watcher interrupted the run."
          timeout 75 "$HC" send "$addr" "[herdr stuck-check] Your run was interrupted by the stuck watcher after ${MAX_POKES} stuck-checks: ${summary}. Decide what to do next: retry with a shorter limit, skip it, or report." >/dev/null 2>&1 </dev/null || true
          log "interrupted $addr"
        fi
      fi
      # Only to an agent parent: in a plain shell the text would run as a command.
      if [[ "$parent" =~ $ADDR_RE ]] && "$HC" get "$parent" --json 2>/dev/null </dev/null | jq -e '(.status.app // "") != ""' >/dev/null 2>&1; then
        timeout 75 "$HC" send "$parent" "${addr}${name:+ ($name)} still has long-running background work after ${MAX_POKES} stuck-checks: ${summary}.${hint} Look: hc read ${addr}" >/dev/null 2>&1 </dev/null || true
      fi
      command -v "$NOTIFY" >/dev/null 2>&1 && "$NOTIFY" "herdr: ${addr}${name:+ ($name)} may be stuck" "$summary" >/dev/null 2>&1 </dev/null || true
      escalated=true
      log "escalated $addr: $summary"
    fi
    state=$(jq -c --arg a "$addr" --argjson ids "$ids" --argjson p "$pokes" --argjson l "$last" --argjson e "$escalated" \
      '.[$a] = {ids: $ids, pokes: $p, last_ms: $l, escalated: $e}' <<<"$state")
  done 3<<<"$addrs"

  # Work that ended (or terminals that went away): forget them and clear their stuck label.
  local gone e
  gone=$(jq -r --argjson keep "$keep" 'to_entries[] | select(.key as $k | $keep | index($k) | not) | "\(.key) \(.value.escalated // false)"' <<<"$state")
  while read -r a e; do
    [[ -n "$a" ]] || continue
    [[ "$e" == "true" && "$a" =~ $ADDR_RE ]] && "$HC" label "$a" "stuck=" >/dev/null 2>&1 </dev/null
  done <<<"$gone"
  state=$(jq -c --argjson keep "$keep" 'with_entries(select(.key as $k | $keep | index($k)))' <<<"$state")
  save_state "$state"
}

# Running = a live terminal named stuck-watch whose program is this watcher (not, say, a shell that took the name).
running() { "$HC" get "$NAME" --json 2>/dev/null | jq -e '.state == "live" and ((.argv // []) | any(tostring | endswith("herdr-stuck-watch.sh")))' >/dev/null 2>&1; }

case "${1:-}" in
  once) pass ;;
  run)
    log "stuck-watch started: after=${AFTER_MIN}m every=${EVERY_MIN}m max=${MAX_POKES} scope=${SCOPE}"
    while :; do
      pass || true
      sleep "$POLL_S"
    done
    ;;
  start)
    if running; then echo "stuck-watch already running"; else
      # Copy to a stable path (atomic, so a watcher still reading the old copy is unaffected) and run that.
      mkdir -p "$(dirname "$STABLE")" && tmp=$(mktemp "$STABLE.XXXXXX") && cp "$SELF" "$tmp" && mv -f "$tmp" "$STABLE" || exit 1
      "$HC" run --bg --no-notify --outlive-parent --name "$NAME" --cwd "$HOME" -- bash "$STABLE" run >/dev/null && echo "stuck-watch started"
    fi
    ;;
  stop)
    "$HC" kill "$NAME" >/dev/null 2>&1 || true
    "$HC" rm "$NAME" >/dev/null 2>&1 || true
    echo "stuck-watch stopped"
    ;;
  restart) bash "$SELF" stop && bash "$SELF" start ;;
  status) if running; then echo "stuck-watch running (hc read $NAME)"; else
    echo "stuck-watch not running"
    exit 1
  fi ;;
  *)
    echo "usage: $(basename "$0") run|once|start|stop|restart|status" >&2
    exit 2
    ;;
esac
