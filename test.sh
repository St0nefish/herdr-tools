#!/usr/bin/env bash
# Run shellcheck, every tests/test-*.sh (hooks, watcher, pi extension) and JSON validation. Exit nonzero on any failure.
set -u
cd "$(dirname "$0")" || exit 1
rc=0
shellcheck plugins/*/scripts/*.sh tests/*.sh || rc=1
for t in tests/test-*.sh; do bash "$t" || rc=1; done
jq -e . .claude-plugin/marketplace.json plugins/*/.claude-plugin/plugin.json plugins/*/hooks/hooks.json >/dev/null || rc=1
exit "$rc"
