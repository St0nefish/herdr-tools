#!/usr/bin/env bash
# The local check before a commit: cargo fmt --check, clippy (warnings are errors), cargo test, then whatever of
# these tools is installed: cargo deny, node (the JS tests of the agents-bg mod and the pi extension, which run inside Herdr and
# pi; optional), shellcheck (install.sh, test.sh, scripts/, .github/scripts/), actionlint, rumdl, claude plugin validate,
# herdr-app check on all three mods. Always: every manifest names Cargo.toml's version, the Rust version only in
# rust-toolchain.toml, every workflow job on an allowed runner (.github/scripts/check-runners.sh). A missing optional tool is
# reported as SKIPPED. A shipped Herdr mod that changed (check-upstream) is a warning, not a failure.
# Exit nonzero on any failure.
set -u
cd "$(dirname "$0")" || exit 1
rc=0
fail() {
  echo "FAILED: $*" >&2
  rc=1
}
skip() { echo "SKIPPED: $*"; }
have() { command -v "$1" >/dev/null 2>&1; }

echo "== cargo fmt --check"
cargo fmt --check || fail "cargo fmt --check"
echo "== cargo clippy --all-targets -- -D warnings"
cargo clippy --quiet --all-targets -- -D warnings || fail "cargo clippy"
echo "== cargo test"
cargo test --quiet || fail "cargo test"

if cargo deny --version >/dev/null 2>&1; then
  echo "== cargo deny check"
  cargo deny check || fail "cargo deny"
else
  skip "cargo deny (not installed)"
fi

if have node; then
  echo "== node --test (agents-bg mod, pi extension)"
  node --test tests/agents-bg.test.mjs tests/sidebar-all.test.mjs tests/new-menu-keys.test.mjs tests/pi-herdr-tools.test.mjs || fail "node tests"
else
  skip "JS tests of the agents-bg mod and the pi extension (node is not installed; they are optional)"
fi

echo "== versions and the Rust pin"
scripts/set-version.sh --check || fail "scripts/set-version.sh --check"
.github/scripts/check-rust-pin.sh || fail "check-rust-pin"

echo "== runner labels (GitHub-hosted only where allowed)"
.github/scripts/check-runners.sh || fail "check-runners: a workflow job uses a GitHub-hosted runner it may not"

echo "== CI scripts (artifact selection, tested run, cache-mode)"
.github/scripts/test-ci-scripts.sh || fail "test-ci-scripts"

echo "== bash 3.2 portability (macOS runners and /bin/bash)"
# shellcheck disable=SC2016  # the patterns are literal text for grep
if grep -n -E '\$\{[A-Za-z_]+(,,|\^\^|,|\^)\}|declare -A|mapfile|readarray|\$\{![A-Za-z_]+\[|&>>|\|&|coproc|wait -n|^shopt -s inherit_errexit$' \
  scripts/*.sh .github/scripts/*.sh install.sh; then
  fail "bash-4-only syntax in a script that runs on macOS (bash 3.2)"
fi

if have shellcheck; then
  echo "== shellcheck"
  shellcheck -x ./*.sh scripts/*.sh .github/scripts/*.sh || fail "shellcheck"
else
  skip "shellcheck (not installed)"
fi

if have actionlint; then
  echo "== actionlint"
  actionlint || fail "actionlint"
else
  skip "actionlint (not installed; ci-fast runs it)"
fi

if have rumdl; then
  echo "== rumdl check ."
  rumdl check . || fail "rumdl"
else
  skip "rumdl (not installed)"
fi

if have claude; then
  echo "== claude plugin validate ."
  claude plugin validate . || fail "claude plugin validate"
else
  skip "claude plugin validate (claude is not installed)"
fi

if have herdr-app; then
  echo "== herdr-app check (all mods)"
  for m in agents-bg/mods/agents-bg picker-names/mods/picker-names new-menu-keys/mods/new-menu-keys sidebar-all/mods/sidebar-all; do
    herdr-app check "$m" || fail "herdr-app check $m"
  done
else
  skip "herdr-app check (herdr-app is not installed)"
fi

if have jq; then
  echo "== sidebar-all layout.patch.jq against its fixture"
  diff <(jq -f sidebar-all/layout.patch.jq tests/fixtures/layouts/main-bg.json) tests/fixtures/layouts/main-bg.all.json ||
    fail "sidebar-all/layout.patch.jq does not give tests/fixtures/layouts/main-bg.all.json"
else
  skip "sidebar-all layout.patch.jq check (jq is not installed)"
fi

echo "== check-upstream"
cargo run --quiet -- check-upstream --source . || echo "warning: a shipped Herdr mod changed; re-merge the clone (see above)" >&2

if [ "$rc" -eq 0 ]; then echo "ALL CHECKS PASSED"; else echo "SOME CHECKS FAILED" >&2; fi
exit "$rc"
