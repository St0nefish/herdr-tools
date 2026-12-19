#!/usr/bin/env bash
# Smoke-tests a built herdr-tools binary on the machine it was built for, before it is packed:
#   `version` prints "herdr-tools <version>"; `doctor --json` exits 0, 1 or 2 and prints a JSON array of
#   {id, status, message, fix} with a known status; `self-update --help` exits 0.
# Runs in a scratch HOME so it reads no real config. Usage: smoke-binary.sh <binary> <version>
set -euo pipefail
shopt -s inherit_errexit 2>/dev/null || true  # bash >= 4.4 only; macOS runners have 3.2

bin=${1:?usage: smoke-binary.sh <binary> <version>}
version=${2:?usage: smoke-binary.sh <binary> <version>}
scratch=$(mktemp -d)
trap 'rm -rf "$scratch"' EXIT
export HOME="$scratch" USERPROFILE="$scratch" XDG_CONFIG_HOME="$scratch/.config" XDG_DATA_HOME="$scratch/.local/share"
unset HC_TERMINAL_ID

got=$("$bin" version | tr -d '\r')
[[ "$got" == "herdr-tools ${version}" ]] || {
  echo "::error::'${bin} version' printed '${got}', expected 'herdr-tools ${version}'"
  exit 1
}
echo "ok: version -> ${got}"

rc=0
json=$("$bin" doctor --json) || rc=$?
((rc <= 2)) || {
  echo "::error::doctor --json exited ${rc}"
  exit 1
}
jq -e 'type == "array" and length > 0 and all(.[];
  (keys | sort) == ["fix", "id", "message", "status"] and (.status | IN("pass", "warn", "fail", "skip")))' \
  <<<"$json" >/dev/null || {
  echo "::error::doctor --json printed an unexpected shape:"
  echo "$json"
  exit 1
}
echo "ok: doctor --json -> $(jq length <<<"$json") checks (exit ${rc})"

"$bin" self-update --help >/dev/null
echo "ok: self-update --help"
echo "smoke test passed: ${bin}"
