#!/usr/bin/env bash
# Run every node:test suite (tests/*.test.mjs), shellcheck on the remaining shell wrappers, and JSON validation.
# Exit nonzero on any failure. Also reports (without failing) when a shipped Herdr mod that a clone was cut from has
# changed: tools/check-upstream.mjs. Needs node >= 20; shellcheck is skipped with a warning when missing.
set -u
cd "$(dirname "$0")" || exit 1
rc=0
command -v node >/dev/null || { echo "missing: node" >&2; exit 1; }
node --test tests/*.test.mjs || rc=1
if command -v shellcheck >/dev/null; then
  shellcheck ./*.sh || rc=1
else
  echo "warning: shellcheck not installed; shell wrappers not linted" >&2
fi
node tools/check-json.mjs || rc=1
node tools/check-upstream.mjs || echo "warning: a shipped mod changed; re-merge the clone (see above)" >&2
exit "$rc"
