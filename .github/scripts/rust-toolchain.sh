#!/usr/bin/env bash
# Installs the Rust toolchain rust-toolchain.toml pins, with only the components and targets a CI job needs, and names
# the folder it lands in so .github/actions/rust can cache it. Runs on the self-hosted Linux runners (no Rust at all:
# rustup-init is downloaded, pinned and checksum-verified) and on the GitHub-hosted macOS and Windows runners (rustup
# preinstalled).
#
# The channel is read from rust-toolchain.toml (the only place it is written) and exported as RUSTUP_TOOLCHAIN, which
# overrides the file for the rest of the job: rustup then installs neither the file's extra components (rust-analyzer,
# and clippy/rustfmt where a job does not lint) nor anything else on first use.
#
#   rust-toolchain.sh plan      ensure rustup; print (and add to $GITHUB_OUTPUT) dir=<toolchain folder> and
#                               key=<cache key>; export RUSTUP_TOOLCHAIN (and rustup's bin folder) to later steps
#   rust-toolchain.sh install   install that toolchain (profile minimal) with COMPONENTS and TARGETS
#
# Env: COMPONENTS, TARGETS (space-separated, may be empty). Run from the repo root.
set -euo pipefail
shopt -s inherit_errexit 2>/dev/null || true # bash >= 4.4 only; macOS runners have 3.2

RUSTUP_VERSION=1.29.4
RUSTUP_INIT_SHA256=dd881cd289f588cae10e098b675fe77e2dc66cba7246a2ef2381f33a0f363c13 # x86_64-unknown-linux-gnu

channel=$(sed -nE 's/^channel *= *"([^"]+)".*/\1/p' rust-toolchain.toml | head -n1)
[[ -n "$channel" ]] || {
  echo "::error::could not read channel from rust-toolchain.toml"
  exit 1
}

host_triple() {
  local arch os
  arch=$(uname -m)
  case "$arch" in
    x86_64 | amd64) arch=x86_64 ;;
    arm64 | aarch64) arch=aarch64 ;;
    *) echo "::error::unsupported CPU ${arch}" >&2 && return 1 ;;
  esac
  os=$(uname -s)
  case "$os" in
    Linux) echo "${arch}-unknown-linux-gnu" ;;
    Darwin) echo "${arch}-apple-darwin" ;;
    MINGW* | MSYS* | CYGWIN*) echo "${arch}-pc-windows-msvc" ;;
    *) echo "::error::unsupported OS ${os}" >&2 && return 1 ;;
  esac
}

# The space-separated list $1, sorted and joined with "+" (empty for an empty list).
# shellcheck disable=SC2086 # $1 is split on purpose
sorted() { printf '%s\n' $1 | sed '/^$/d' | sort | paste -sd+ -; }

host=$(host_triple)
cargo_bin="${CARGO_HOME:-$HOME/.cargo}/bin"

ensure_rustup() {
  command -v rustup >/dev/null 2>&1 && return 0
  if [[ -x "${cargo_bin}/rustup" ]]; then
    PATH="${cargo_bin}:${PATH}"
    return 0
  fi
  [[ "$host" == x86_64-unknown-linux-gnu ]] || {
    echo "::error::no rustup on this ${host} runner"
    exit 1
  }
  local tmp
  tmp=$(mktemp -d)
  curl -fsSL --retry 3 -o "${tmp}/rustup-init" \
    "https://static.rust-lang.org/rustup/archive/${RUSTUP_VERSION}/${host}/rustup-init"
  echo "${RUSTUP_INIT_SHA256}  ${tmp}/rustup-init" | sha256sum -c - >&2
  chmod +x "${tmp}/rustup-init"
  "${tmp}/rustup-init" -y --quiet --no-modify-path --profile minimal --default-toolchain none >&2
  rm -rf "$tmp"
  PATH="${cargo_bin}:${PATH}"
}

case "${1:-}" in
  plan)
    ensure_rustup
    home=$(rustup show home)
    command -v cygpath >/dev/null 2>&1 && home=$(cygpath -m "$home") # Windows: C:/Users/... for actions/cache
    out=${GITHUB_OUTPUT:-/dev/null}
    {
      echo "dir=${home}/toolchains/${channel}-${host}"
      echo "key=rustup-v1-${host}-${channel}-c:$(sorted "${COMPONENTS:-}")-t:$(sorted "${TARGETS:-}")"
    } | tee -a "$out"
    echo "RUSTUP_TOOLCHAIN=${channel}" >>"${GITHUB_ENV:-/dev/null}"
    if [[ -n "${GITHUB_PATH:-}" ]]; then dirname "$(command -v rustup)" >>"$GITHUB_PATH"; fi
    ;;
  install)
    ensure_rustup
    args=(toolchain install "$channel" --profile minimal --no-self-update)
    for c in ${COMPONENTS:-}; do args+=(--component "$c"); done
    for t in ${TARGETS:-}; do args+=(--target "$t"); done
    rustup "${args[@]}"
    home=$(rustup show home)
    [[ -d "${home}/toolchains/${channel}-${host}" ]] || {
      echo "::error::rustup did not install ${home}/toolchains/${channel}-${host}; the cache path would be wrong"
      exit 1
    }
    ;;
  *)
    echo "usage: rust-toolchain.sh plan | install" >&2
    exit 2
    ;;
esac
