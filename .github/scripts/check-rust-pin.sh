#!/usr/bin/env bash
# Fails if any tracked file other than rust-toolchain.toml hard-codes a Rust version.
# rust-toolchain.toml is the only place it appears: rustup reads it for every cargo command,
# and CI reads its channel (rust-toolchain.sh). Cargo.toml's rust-version must name its major.minor.
# Usage: check-rust-pin.sh   (from the repo root)
set -euo pipefail

# rust:1.x image tags, dtolnay/rust-toolchain@1.x, RUST_VERSION=1.x defaults, and a
# `toolchain: 1.x` action input.
pattern='rust:1\.[0-9]|rust-toolchain@1\.[0-9]|RUST_VERSION[:=] *"?1\.[0-9]|toolchain: *"?1\.[0-9]'

hits=$(git ls-files -z | grep -zv '^rust-toolchain\.toml$' | xargs -0 grep -nE "$pattern" -- || true)
if [[ -n "$hits" ]]; then
  echo "::error::a Rust version is hard-coded outside rust-toolchain.toml:"
  echo "$hits"
  exit 1
fi
# Cargo.toml's rust-version (the MSRV `cargo install` users see) names the pin's major.minor.
channel=$(sed -nE 's/^channel *= *"([0-9]+\.[0-9]+)(\.[0-9]+)?".*/\1/p' rust-toolchain.toml | head -n1)
msrv=$(sed -nE 's/^rust-version *= *"([^"]+)".*/\1/p' Cargo.toml | head -n1)
if [[ -n "$msrv" && "$msrv" != "$channel" ]]; then
  echo "::error::Cargo.toml rust-version ${msrv} is not rust-toolchain.toml's ${channel}"
  exit 1
fi
echo "ok: the Rust version appears only in rust-toolchain.toml"
