#!/usr/bin/env bash
# The CI tools the self-hosted Linux runners need and their image lacks, pinned and checksum-verified, in one place.
# .github/actions/ci-tools caches the folder under a key holding this file's hash, so a version bump here is a new
# cache and an unchanged file never downloads again.
#
#   ci-tools.sh install <set> <dir>   put every tool of <set> into <dir> (one present already is kept)
#
# Sets:   lint   actionlint (runs shellcheck on every workflow `run:`), shellcheck, rumdl, claude (plugin validate)
#         deny   cargo-deny
# Linux x86_64 only. Needs curl, tar, gzip, sha256sum (all in the runner image).
set -euo pipefail
shopt -s inherit_errexit 2>/dev/null || true # bash >= 4.4 only

ACTIONLINT_VERSION=1.7.12
ACTIONLINT_SHA256=8aca8db96f1b94770f1b0d72b6dddcb1ebb8123cb3712530b08cc387b349a3d8
SHELLCHECK_VERSION=0.12.0
SHELLCHECK_SHA256=11b3672390576d2dc9d7172d52d51a90f917100b07e0f840a1a96bcc6bc9294e
RUMDL_VERSION=0.4.0
RUMDL_SHA256=f88de483f2cf9c5938c4fae7193ee225f01bfa2d6e2e5d6de8ba20f04ac2b497
CARGO_DENY_VERSION=0.22.3
CARGO_DENY_SHA256=f035cdae94653ba549241b4ef9e442b35649e9f7f5c1ee462381571763a9ff8c
# The bare linux-x64 binary, not the install.sh pipe. Its sha256 is platforms["linux-x64"].checksum of that version's
# manifest.json, whose detached signature (manifest.json.sig) was checked against Anthropic's release key
# (https://downloads.claude.ai/keys/claude-code.asc, fingerprint 31DDDE24DDFAB679F42D7BD2BAA929FF1A7ECACE) when the pin
# was set. To bump: fetch the new manifest and its .sig, `gpg --verify` them, copy the checksum here.
CLAUDE_VERSION=2.1.353
CLAUDE_SHA256=6c8bbf41f69362e84ab62bfc261cd6d191de8c8c004fe4c4a93774e4c08df399

# fetch <url> <sha256> <tool>: download a .tar.gz, verify it, unpack it, copy the binary named <tool> into $dir.
fetch() {
  local url=$1 sum=$2 tool=$3 tmp bin
  tmp=$(mktemp -d)
  curl -fsSL --retry 3 -o "${tmp}/a.tar.gz" "$url"
  echo "${sum}  ${tmp}/a.tar.gz" | sha256sum -c -
  tar -xzf "${tmp}/a.tar.gz" -C "$tmp"
  bin=$(find "$tmp" -type f -name "$tool" | head -n1)
  [[ -n "$bin" ]] || {
    echo "::error::no ${tool} in ${url}"
    exit 1
  }
  install -m 755 "$bin" "${dir}/${tool}"
  rm -rf "$tmp"
}

get() {
  [[ -x "${dir}/$1" ]] && return 0
  case "$1" in
    actionlint)
      fetch "https://github.com/rhysd/actionlint/releases/download/v${ACTIONLINT_VERSION}/actionlint_${ACTIONLINT_VERSION}_linux_amd64.tar.gz" \
        "$ACTIONLINT_SHA256" actionlint
      ;;
    shellcheck)
      fetch "https://github.com/koalaman/shellcheck/releases/download/v${SHELLCHECK_VERSION}/shellcheck-v${SHELLCHECK_VERSION}.linux.x86_64.tar.gz" \
        "$SHELLCHECK_SHA256" shellcheck
      ;;
    rumdl)
      fetch "https://github.com/rvben/rumdl/releases/download/v${RUMDL_VERSION}/rumdl-v${RUMDL_VERSION}-x86_64-unknown-linux-musl.tar.gz" \
        "$RUMDL_SHA256" rumdl
      ;;
    cargo-deny)
      fetch "https://github.com/EmbarkStudios/cargo-deny/releases/download/${CARGO_DENY_VERSION}/cargo-deny-${CARGO_DENY_VERSION}-x86_64-unknown-linux-musl.tar.gz" \
        "$CARGO_DENY_SHA256" cargo-deny
      ;;
    claude)
      # A bare binary (no archive): verify it, then install it.
      local tmp
      tmp=$(mktemp -d)
      curl -fsSL --retry 3 -o "${tmp}/claude" \
        "https://downloads.claude.ai/claude-code-releases/${CLAUDE_VERSION}/linux-x64/claude"
      echo "${CLAUDE_SHA256}  ${tmp}/claude" | sha256sum -c -
      install -m 755 "${tmp}/claude" "${dir}/claude"
      rm -rf "$tmp"
      ;;
    *)
      echo "::error::unknown tool $1"
      exit 1
      ;;
  esac
}

[[ "${1:-}" == install && $# -eq 3 ]] || {
  echo "usage: ci-tools.sh install <lint|deny> <dir>" >&2
  exit 2
}
[[ "$(uname -sm)" == "Linux x86_64" ]] || {
  echo "::error::ci-tools.sh supports Linux x86_64 only"
  exit 1
}
case "$2" in
  lint) tools="actionlint shellcheck rumdl claude" ;;
  deny) tools="cargo-deny" ;;
  *)
    echo "::error::unknown set '$2' (lint, deny)"
    exit 1
    ;;
esac
dir=$3
mkdir -p "$dir"
for t in $tools; do get "$t"; done
for t in $tools; do "${dir}/${t}" --version >/dev/null || {
  echo "::error::${dir}/${t} does not run"
  exit 1
}; done
echo "ci tools (${2}) ready in ${dir}: ${tools}"
