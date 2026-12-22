#!/usr/bin/env bash
# Prints `true` when the change from <from> to <to> touches a code path, `false` when it
# does not. The ONE definition of "code path": ci-fast.yml (whether to run the cargo
# checks), slow.yml (whether to build and test) and master.yml (whether a merge needs an
# artifact of its own) all call it.
#
# Code paths — anything compiled into, tested against, or building the binary:
#   src/**  tests/**  examples/**  build.rs  Cargo.toml  Cargo.lock  rust-toolchain.toml
#   deny.toml  rustfmt.toml  the files build.rs embeds (agents-bg/**, picker-names/**, new-menu-keys/**, sidebar-all/**, pi/**)
#   plugins/**  .claude-plugin/**  .github/plugin/**  package.json (tests/manifests.rs reads them)
#   install.sh  install.ps1  scripts/**  test.sh  .github/workflows/**  .github/scripts/**  .github/actions/**
# Markdown never counts, except under plugins/ (tests/manifests.rs lists the plugin files).
#
# One exception: a change that ONLY moves this crate's own version (Cargo.toml's [package]
# version, Cargo.lock's own entry, the top-level "version" of package.json and the plugin
# manifests, a marketplace plugin entry's "version" — everything scripts/set-version.sh
# writes: the post-release roll PR, a hand-made minor/major bump) is not a code change: it
# lands with no build, and the next code change builds with the new version compiled in.
#
# Usage: code-paths.sh <from> <to>   (commit-ishes present in the local clone)
set -euo pipefail
shopt -s inherit_errexit 2>/dev/null || true  # bash >= 4.4 only; macOS runners have 3.2

from=${1:?usage: code-paths.sh <from> <to>}
to=${2:?usage: code-paths.sh <from> <to>}

code_re='^(src/|tests/|examples/|agents-bg/|picker-names/|new-menu-keys/|sidebar-all/|pi/|plugins/|scripts/|\.claude-plugin/|\.github/plugin/|\.github/workflows/|\.github/scripts/|\.github/actions/)|^(Cargo\.toml|Cargo\.lock|rust-toolchain\.toml|build\.rs|deny\.toml|rustfmt\.toml|package\.json|install\.sh|install\.ps1|test\.sh)$'

show() { git show "${1}:${2}" 2>/dev/null || true; }

crate=$(show "$to" Cargo.toml | awk '
  /^\[/ { in_package = ($0 == "[package]") }
  in_package && /^name *=/ { sub(/^name *= *"/, ""); sub(/".*$/, ""); print; exit }
')

# Cargo.toml with the [package] version value blanked.
normalize_manifest() {
  awk '
    /^\[/ { in_package = ($0 == "[package]") }
    in_package && /^version *=/ { print "version = \"<own version>\""; next }
    { print }
  '
}

# Cargo.lock with this crate's own version blanked (the line after its name line).
normalize_lock() {
  awk -v crate="$crate" '
    own && /^version = / { print "version = \"<own version>\""; own = 0; next }
    { own = ($0 == "name = \"" crate "\""); print }
  '
}

# A JSON manifest with every "version" value blanked (scripts/set-version.sh's lines).
normalize_json() {
  sed -E 's/^( +"version": )"[^"]*"/\1"<own version>"/'
}

version_only() {
  local path=$1 norm=$2
  [[ "$(show "$from" "$path" | "$norm")" == "$(show "$to" "$path" | "$norm")" ]]
}

changed=$(git diff --no-renames --name-only "$from" "$to")
code=false
while IFS= read -r path; do
  [[ -n "$path" && "$path" =~ $code_re ]] || continue
  [[ "$path" =~ \.md$ && "$path" != plugins/* ]] && continue
  case "$path" in
    Cargo.toml) version_only Cargo.toml normalize_manifest && continue ;;
    Cargo.lock) version_only Cargo.lock normalize_lock && continue ;;
    package.json | plugins/herdr/.claude-plugin/plugin.json | plugins/herdr-copilot/plugin.json | \
      .claude-plugin/marketplace.json | .github/plugin/marketplace.json)
      version_only "$path" normalize_json && continue
      ;;
  esac
  echo "code path changed: ${path}" >&2
  code=true
  break
done <<<"$changed"

echo "$code"
