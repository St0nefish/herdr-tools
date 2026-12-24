#!/usr/bin/env bash
# The Windows test suites: cross-built here (x86_64-pc-windows-gnu, the mingw linker), run by Wine in a container.
# Never run wine on the host: it opens windows and dialogs on the desktop of whoever is logged in. The container has no
# display and no network, sees the repo read-only at its own path (the tests have that path compiled in), and keeps the
# Wine prefix and the tests' scratch folder in memory, so every run starts fresh and leaves nothing behind.
# Usage: scripts/test-windows.sh [cargo test selection, e.g. --test agent or --bin hrdr]   (default: every suite)
# Exit nonzero when a build, the container or any suite fails. Env: SUITE_TIMEOUT, seconds for each suite (default 900).
# Needs: cargo with the rustup target x86_64-pc-windows-gnu, x86_64-w64-mingw32-gcc, docker, jq.
set -euo pipefail

for t in cargo x86_64-w64-mingw32-gcc docker jq; do
  command -v "$t" >/dev/null 2>&1 || {
    echo "test-windows.sh: $t is not installed" >&2
    exit 1
  }
done
repo=$(cd "$(dirname "$0")/.." && pwd -P)
cd "$repo"
triple=x86_64-pc-windows-gnu
image=herdr-tools-windows-tests
export CARGO_TARGET_DIR="${repo}/target" CARGO_TARGET_X86_64_PC_WINDOWS_GNU_LINKER=x86_64-w64-mingw32-gcc

echo "== build (${triple})"
cargo build --locked --target "$triple" --example stub
built=$(cargo test --locked --target "$triple" --no-run --message-format=json "$@" |
  jq -r 'select(.reason == "compiler-artifact" and .profile.test and .executable != null) | .executable')
exes=()
while IFS= read -r exe; do
  if [[ -n "$exe" ]]; then exes+=("$exe"); fi
done <<<"$built"
if ((${#exes[@]} == 0)); then
  echo "test-windows.sh: cargo built no test program" >&2
  exit 1
fi

echo "== container image"
docker build -q -t "$image" - <scripts/windows-tests.Dockerfile

# The tests write to target/<triple>/tmp (cargo's CARGO_TARGET_TMPDIR) and target/tmp (unit tests). The mount points
# must exist, the repo being mounted read-only.
mkdir -p target/tmp "target/${triple}/tmp"
echo "== ${#exes[@]} test programs under Wine in the container"
# shellcheck disable=SC2016 # expanded by the shell in the container
docker run --rm --init --network none --cap-drop ALL --security-opt no-new-privileges \
  --user "$(id -u):$(id -g)" --env HOME=/tmp \
  --mount "type=bind,src=${repo},dst=${repo},readonly" \
  --tmpfs "${repo}/target/tmp:exec,mode=1777" --tmpfs "${repo}/target/${triple}/tmp:exec,mode=1777" \
  --tmpfs /tmp:exec,mode=1777 \
  --workdir "$repo" "$image" bash -c '
    limit=$1
    shift
    WINEPREFIX=$(mktemp -d) || exit 1
    export WINEPREFIX
    timeout 300 wineboot --init || { echo "FAILED: wineboot" >&2; exit 1; }
    failed=()
    for exe in "$@"; do
      echo "-- ${exe##*/}"
      rc=0
      timeout "$limit" wine "$exe" </dev/null || rc=$?
      if ((rc != 0)); then failed+=("${exe##*/} (exit ${rc})"); fi
    done
    if ((${#failed[@]} > 0)); then
      printf "FAILED: %s\n" "${failed[@]}" >&2
      exit 1
    fi
  ' run-suites "${SUITE_TIMEOUT:-900}" "${exes[@]}"
echo "ALL WINDOWS SUITES PASSED (${#exes[@]})"
