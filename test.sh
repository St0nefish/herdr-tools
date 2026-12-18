#!/usr/bin/env bash
# The local check before a commit: cargo fmt --check, clippy (warnings are errors), cargo test, then whatever of
# these tools is installed: cargo deny, node (the JS tests of the agents-bg mod and the pi extension, which run inside Herdr and
# pi; optional), shellcheck, rumdl, claude plugin validate, herdr-app check on both mods. A missing optional tool is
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
  node --test tests/agents-bg.test.mjs tests/pi-herdr-kit.test.mjs || fail "node tests"
else
  skip "JS tests of the agents-bg mod and the pi extension (node is not installed; they are optional)"
fi

if have shellcheck; then
  echo "== shellcheck"
  shellcheck ./*.sh || fail "shellcheck"
else
  skip "shellcheck (not installed)"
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
  echo "== herdr-app check (both mods)"
  for m in agents-bg/mods/agents-bg picker-names/mods/picker-names; do
    herdr-app check "$m" || fail "herdr-app check $m"
  done
else
  skip "herdr-app check (herdr-app is not installed)"
fi

echo "== check-upstream"
cargo run --quiet -- check-upstream --source . || echo "warning: a shipped Herdr mod changed; re-merge the clone (see above)" >&2

if [ "$rc" -eq 0 ]; then echo "ALL CHECKS PASSED"; else echo "SOME CHECKS FAILED" >&2; fi
exit "$rc"
