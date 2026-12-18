#!/usr/bin/env bash
# Prints the crate's name, version and tag from Cargo.toml's [package] table, without
# needing a Rust toolchain.
#
# `initialised` is false when Cargo.toml's `repository` does not name the repo this runs in
# (a fork or a copy): master.yml then attaches nothing and release.yml's `check` refuses.
#
# Outputs (stdout, and $GITHUB_OUTPUT when set): crate, version, tag, rust_version,
# initialised.
set -euo pipefail

pkg_field() {
  awk -v key="$1" '
    /^\[/ { in_package = ($0 == "[package]") }
    in_package && $0 ~ "^" key " *=" { sub(/^[^=]*= *"/, ""); sub(/".*$/, ""); print; exit }
  ' Cargo.toml
}

crate=$(pkg_field name)
version=$(pkg_field version)
repository=$(pkg_field repository)
rust_version=$(sed -nE 's/^channel *= *"([^"]+)".*/\1/p' rust-toolchain.toml | head -n1)

if [[ ! "$crate" =~ ^[a-z0-9_-]+$ ]]; then
  echo "::error::could not read a valid [package] name from Cargo.toml (got '${crate}')"
  exit 1
fi
if [[ ! "$version" =~ ^[0-9]+\.[0-9]+\.[0-9]+$ ]]; then
  echo "::error::Cargo.toml's [package] version '${version}' is not <major>.<minor>.<patch>"
  exit 1
fi
if [[ -z "$rust_version" ]]; then
  echo "::error::could not read channel from rust-toolchain.toml"
  exit 1
fi
initialised=true
if [[ -n "${GITHUB_REPOSITORY:-}" ]]; then
  here_url="${GITHUB_SERVER_URL:-https://github.com}/${GITHUB_REPOSITORY}"
  lc() { printf "%s" "$1" | tr "[:upper:]" "[:lower:]"; }  # macOS runners ship bash 3.2: no case-conversion expansion
  if [[ "$(lc "$repository")" != "$(lc "$here_url")" ]]; then
    initialised=false
    echo "::warning::Cargo.toml's repository '${repository}' is not ${here_url}: a fork or copy; nothing is attached or released here." >&2
  fi
fi

{
  echo "crate=${crate}"
  echo "version=${version}"
  echo "tag=v${version}"
  echo "rust_version=${rust_version}"
  echo "initialised=${initialised}"
} | tee -a "${GITHUB_OUTPUT:-/dev/null}"
