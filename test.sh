#!/usr/bin/env bash
# Run shellcheck, every tests/test-*.sh (hooks, watcher, pi extension) and JSON validation. Exit nonzero on any failure.
# Also reports (without failing) when a shipped Herdr mod that a clone was cut from has changed: tools/check-upstream.mjs.
set -u
cd "$(dirname "$0")" || exit 1
rc=0
for tool in shellcheck jq node; do command -v "$tool" >/dev/null || { echo "missing: $tool" >&2; rc=1; }; done
shellcheck plugins/*/scripts/*.sh tests/*.sh || rc=1
for t in tests/test-*.sh; do bash "$t" || rc=1; done
jq -e . .claude-plugin/marketplace.json plugins/*/.claude-plugin/plugin.json plugins/*/hooks/hooks.json \
  */upstream/origin.json >/dev/null || rc=1
node tools/check-upstream.mjs || echo "warning: a shipped mod changed; re-merge the clone (see above)" >&2
exit "$rc"
