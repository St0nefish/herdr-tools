#!/usr/bin/env bash
# The one way to change herdr-tools's version. It lives in Cargo.toml's [package] version, and every file that repeats
# it moves with it: Cargo.lock's own entry, package.json, the two plugin manifests, and a plugin entry's "version" in
# either marketplace manifest if one is ever added (tests/manifests.rs checks they agree).
# `cargo release version patch` alone would leave the JSON manifests behind.
#
#   scripts/set-version.sh patch|minor|major    bump from Cargo.toml's version
#   scripts/set-version.sh <x.y.z>              set exactly
#   scripts/set-version.sh --check              exit 1 unless every file names Cargo.toml's version
#   scripts/set-version.sh --print              print Cargo.toml's version
#
# The release workflow's roll job runs `patch`; a minor or major bump is made by hand in the PR that needs it.
# Needs: bash, awk, jq. Run from anywhere inside the repo.
set -euo pipefail
shopt -s inherit_errexit 2>/dev/null || true  # bash >= 4.4 only; macOS runners have 3.2

root=$(cd "$(dirname "$0")/.." && pwd)
cd "$root"

# Files holding the version as a top-level "version" key, two-space indented. Marketplace manifests hold a version
# only inside a plugin entry (six or more spaces): those are matched separately.
json_files=(package.json plugins/herdr/.claude-plugin/plugin.json plugins/herdr-copilot/plugin.json)
market_files=(.claude-plugin/marketplace.json .github/plugin/marketplace.json)

cargo_version() {
  awk '
    /^\[/ { in_package = ($0 == "[package]") }
    in_package && /^version *=/ { sub(/^version *= *"/, ""); sub(/".*$/, ""); print; exit }
  ' Cargo.toml
}
crate_name() {
  awk '
    /^\[/ { in_package = ($0 == "[package]") }
    in_package && /^name *=/ { sub(/^name *= *"/, ""); sub(/".*$/, ""); print; exit }
  ' Cargo.toml
}
lock_version() {
  awk -v crate="$(crate_name)" '
    own && /^version = / { sub(/^version = "/, ""); sub(/".*$/, ""); print; exit }
    { own = ($0 == "name = \"" crate "\"") }
  ' Cargo.lock
}

semver='^([0-9]+)\.([0-9]+)\.([0-9]+)$'

check() {
  local want bad=0 f got versions
  want=$(cargo_version)
  [[ "$want" =~ $semver ]] || {
    echo "Cargo.toml's [package] version '${want}' is not x.y.z" >&2
    return 1
  }
  got=$(lock_version)
  if [[ "$got" != "$want" ]]; then
    echo "Cargo.lock: herdr-tools ${got:-missing}, Cargo.toml ${want}" >&2
    bad=1
  fi
  for f in "${json_files[@]}"; do
    got=$(jq -r '.version // "missing"' "$f")
    if [[ "$got" != "$want" ]]; then
      echo "${f}: version ${got}, Cargo.toml ${want}" >&2
      bad=1
    fi
  done
  for f in "${market_files[@]}"; do
    # Not a process substitution: its exit status is lost, so a manifest jq cannot parse would pass the check.
    versions=$(jq -r '.plugins[]? | .version // empty' "$f") || {
      echo "${f}: not valid JSON" >&2
      bad=1
      continue
    }
    while IFS= read -r got; do
      [[ -n "$got" ]] || continue
      if [[ "$got" != "$want" ]]; then
        echo "${f}: a plugin entry names version ${got}, Cargo.toml ${want}" >&2
        bad=1
      fi
    done <<<"$versions"
  done
  if ((bad)); then
    echo "versions disagree: run scripts/set-version.sh ${want}" >&2
    return 1
  fi
  echo "ok: every manifest names ${want}"
}

# rewrite <file> <awk program> <new version>: replace in place, keeping the file's owner and mode.
rewrite() {
  local file=$1 prog=$2 new=$3 out
  out=$(awk -v new="$new" "$prog" "$file")
  printf '%s\n' "$out" >"$file"
}

case "${1:-}" in
  --check)
    check
    exit
    ;;
  --print)
    cargo_version
    exit
    ;;
  patch | minor | major)
    old=$(cargo_version)
    [[ "$old" =~ $semver ]] || {
      echo "Cargo.toml's version '${old}' is not x.y.z" >&2
      exit 1
    }
    M=${BASH_REMATCH[1]} m=${BASH_REMATCH[2]} p=${BASH_REMATCH[3]}
    case "$1" in
      patch) new="${M}.${m}.$((p + 1))" ;;
      minor) new="${M}.$((m + 1)).0" ;;
      major) new="$((M + 1)).0.0" ;;
    esac
    ;;
  *)
    if [[ ! "${1:-}" =~ $semver ]]; then
      echo "usage: scripts/set-version.sh patch|minor|major|<x.y.z>|--check|--print" >&2
      exit 2
    fi
    old=$(cargo_version)
    new=$1
    ;;
esac

# shellcheck disable=SC2016 # awk programs: $0 is awk's, not the shell's
rewrite Cargo.toml '
  /^\[/ { in_package = ($0 == "[package]") }
  in_package && !done && /^version *=/ { print "version = \"" new "\""; done = 1; next }
  { print }' "$new"
crate=$(crate_name)
out=$(awk -v crate="$crate" -v new="$new" '
  own && /^version = / { print "version = \"" new "\""; own = 0; next }
  { own = ($0 == "name = \"" crate "\""); print }' Cargo.lock)
printf '%s\n' "$out" >Cargo.lock
for f in "${json_files[@]}"; do
  rewrite "$f" '!done && /^  "version": "[^"]*",?$/ { sub(/"version": "[^"]*"/, "\"version\": \"" new "\""); done = 1 } { print }' "$new"
done
for f in "${market_files[@]}"; do
  rewrite "$f" '/^      +"version": "[^"]*",?$/ { sub(/"version": "[^"]*"/, "\"version\": \"" new "\"") } { print }' "$new"
done

check >/dev/null || {
  check || true
  echo "set-version: the files still disagree after the rewrite" >&2
  exit 1
}
echo "${old} -> ${new}"
