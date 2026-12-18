#!/usr/bin/env bash
# herdr-child-done.sh — tell the parent terminal when this session has actually finished.
# Hook event: Stop. hc itself pushes only blocked/error/exit, not a plain finish, and a session
# waiting on background work looks finished to it. Here "finished" means the Stop payload lists
# no background tasks and no scheduled crons. No parent (top-level session) => does nothing.
# Never fails the session: always exits 0, prints nothing.
# Env: HC_TERMINAL_ID (required), HERDR_BG_HC (hc binary, default hc),
#      HERDR_NO_CHILD_ALERT=1 (opt out), HERDR_CHILD_DONE_SYNC=1 (tests: send in the foreground).

set -u
exec >/dev/null 2>&1

HC="${HERDR_BG_HC:-hc}"

main() {
  [[ -z "${HERDR_NO_CHILD_ALERT:-}" ]] || return 0
  [[ -n "${HC_TERMINAL_ID:-}" ]] || return 0
  command -v "$HC" >/dev/null 2>&1 || return 0
  command -v jq >/dev/null 2>&1 || return 0

  local input pending parent name msg
  input=$(cat)
  [[ "$(jq -r '.hook_event_name // empty' <<<"$input" 2>/dev/null)" == "Stop" ]] || return 0

  # Pending work, or a payload without the arrays (registry unreachable): stay quiet.
  pending=$(jq -r 'if (.background_tasks | type) == "array" and (.session_crons | type) == "array"
                   then ((.background_tasks | length) + (.session_crons | length)) else "unknown" end' <<<"$input" 2>/dev/null) || return 0
  [[ "$pending" == "0" ]] || return 0

  local self
  self=$("$HC" get "$HC_TERMINAL_ID" 2>/dev/null) || return 0
  parent=$(jq -r '.parent // empty' <<<"$self" 2>/dev/null) || return 0
  [[ -n "$parent" ]] || return 0
  name=$(jq -r '.name // empty' <<<"$self" 2>/dev/null)

  msg="finished with nothing left running. Result: hc read ${HC_TERMINAL_ID}${name:+ (name: $name)}"
  if [[ -n "${HERDR_CHILD_DONE_SYNC:-}" ]]; then
    "$HC" send "$parent" "$msg" || true
  else
    # hc send waits for the parent's unfinished draft (up to 60s): detach so the hook returns now.
    setsid nohup "$HC" send "$parent" "$msg" >/dev/null 2>&1 </dev/null &
  fi
}

main || true
exit 0
