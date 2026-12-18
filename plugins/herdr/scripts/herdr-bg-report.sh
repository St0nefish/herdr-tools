#!/usr/bin/env bash
# herdr-bg-report.sh — mirror Claude Code background work into an hc terminal label.
# Hook events: Stop, SubagentStop (write label `bg`), SessionEnd (remove it).
# Never fails the session: always exits 0, prints nothing.
# Env: HC_TERMINAL_ID (required), HERDR_BG_HC (hc binary, default hc),
#      HERDR_BG_NOW_MS (override clock, tests only).

set -u
exec >/dev/null 2>&1

HC="${HERDR_BG_HC:-hc}"
MAX_BYTES=3500

main() {
  [[ -n "${HC_TERMINAL_ID:-}" ]] || return 0
  command -v "$HC" >/dev/null 2>&1 || return 0
  command -v jq >/dev/null 2>&1 || return 0

  local input event now existing prev value
  input=$(cat)
  event=$(jq -r '.hook_event_name // empty' <<<"$input" 2>/dev/null) || return 0

  if [[ "$event" == "SessionEnd" ]]; then
    "$HC" label "$HC_TERMINAL_ID" "bg=" || true
    return 0
  fi
  [[ "$event" == "Stop" || "$event" == "SubagentStop" ]] || return 0

  now="${HERDR_BG_NOW_MS:-$(date +%s%3N)}"
  # date without %N (BSD/macOS) prints a literal "3N": fall back to whole seconds.
  [[ "$now" =~ ^[0-9]+$ ]] || now=$(($(date +%s) * 1000))

  # Stop and SubagentStop hooks run async and can overlap: hold a per-terminal lock across read and write,
  # and never replace a snapshot taken later than this one (`w` up to a minute ahead; more is clock trouble).
  if [[ -n "${XDG_RUNTIME_DIR:-}" && -d "$XDG_RUNTIME_DIR" ]] && command -v flock >/dev/null 2>&1; then
    exec 9>>"$XDG_RUNTIME_DIR/herdr-bg.${HC_TERMINAL_ID//[^A-Za-z0-9_-]/_}.lock" && flock -w 5 9
  fi

  # Previous label value (JSON string inside .labels.bg) for `since` carry-over.
  existing=$("$HC" get "$HC_TERMINAL_ID" --json 2>/dev/null) || existing=""
  prev=$(jq -c '(.labels.bg // "") | (fromjson? // {}) | if type == "object" then . else {} end' <<<"$existing" 2>/dev/null) || prev="{}"
  [[ -n "$prev" ]] || prev="{}"
  jq -e --argjson now "$now" '((.w // .at) | numbers) as $w | $w > $now and $w - $now < 60000' <<<"$prev" >/dev/null 2>&1 && return 0

  # `at` means "the last turn ended here". A SubagentStop can come in the middle of a turn, so it keeps the
  # previous `at` (0 when there is none): a fresh `at` would make that live turn look like background-only work.
  local at="$now"
  [[ "$event" == "SubagentStop" ]] && at=$(jq -r '(.at | numbers | floor) // 0' <<<"$prev" 2>/dev/null)
  [[ "$at" =~ ^[0-9]+$ ]] || at=0

  # The payload goes on stdin, not --argjson: it carries last_assistant_message, and one argv
  # string over 128 KiB makes exec fail (E2BIG), which would leave a stale label behind.
  value=$(jq -c --argjson prev "$prev" --argjson now "$now" --argjson at "$at" --argjson max "$MAX_BYTES" '
    def clip: gsub("[[:cntrl:]]+"; " ") | .[0:120];
    def objs: if type == "array" then .[] | select(type == "object") else empty end;
    . as $in
    | ([$prev.tasks | objs | select(.id != null) | {key: (.id | tostring), value: .since}] | from_entries) as $seen
    | [ $in.background_tasks | objs
        | {id: (.id | tostring),
           type: ((.type // "unknown") | tostring),
           desc: ((.description // .command // .name // "") | tostring | clip),
           agent_type: .agent_type,
           since: ($seen[(.id | tostring)] | if type == "number" then . else $now end)}
        | with_entries(select(.value != null)) ] as $tasks
    | [ $in.session_crons | objs
        | {id: (.id | tostring), schedule: .schedule, recurring: (.recurring // false)} ] as $crons
    | def build($t; $c; $trunc):
        {v: 1, at: $at, w: $now, tasks: $t, crons: $c}
        + (if $trunc then {truncated: true} else {} end);
      def size: tojson | utf8bytelength;
      if ($tasks | length) == 0 and ($crons | length) == 0 then empty
      else
        build($tasks; $crons; false) as $full
        | if ($full | size) <= $max then $full
          else
            ($tasks | map(del(.desc))) as $nodesc
            | build($nodesc; $crons; true) as $b
            | if ($b | size) <= $max then $b
              else
                # Keep the newest tasks that fit; if not even the crons fit alone, keep the first crons that do.
                ($nodesc | sort_by(.since) | reverse) as $newest
                | first(
                    (range($newest | length; -1; -1) | build($newest[0:.]; $crons; true) | select(size <= $max)),
                    (range($crons | length; -1; -1) | build([]; $crons[0:.]; true) | select(size <= $max)))
              end
          end
      end' <<<"$input" 2>/dev/null) || return 0

  if [[ -z "$value" ]]; then
    "$HC" label "$HC_TERMINAL_ID" "bg=" || true
  else
    "$HC" label "$HC_TERMINAL_ID" "bg=$value" || true
  fi
}

main || true
exit 0
