#!/usr/bin/env bash
# Checks a folder of release archives before anything is uploaded: exactly one archive per release target, named
# herdr-tools-<version>-<target>.tar.gz (.zip on Windows), nothing else but SHA256SUMS, which lists exactly those
# archives and matches every one of them.
# Usage: check-dist.sh <dir> <version>   Env: TARGETS (default: the six release targets).
set -euo pipefail
shopt -s inherit_errexit 2>/dev/null || true  # bash >= 4.4 only; macOS runners have 3.2

dir=${1:?usage: check-dist.sh <dir> <version>}
version=${2:?usage: check-dist.sh <dir> <version>}
read -r -a targets <<<"${TARGETS:-x86_64-unknown-linux-musl aarch64-unknown-linux-musl x86_64-apple-darwin aarch64-apple-darwin x86_64-pc-windows-msvc aarch64-pc-windows-msvc}"

want=()
for t in "${targets[@]}"; do
  if [[ "$t" == *-windows-* ]]; then want+=("herdr-tools-${version}-${t}.zip"); else want+=("herdr-tools-${version}-${t}.tar.gz"); fi
done
want_sorted=$(printf '%s\n' "${want[@]}" | sort)
have=$(cd "$dir" && find . -maxdepth 1 -type f ! -name SHA256SUMS | sed 's#^\./##' | sort)
if [[ "$have" != "$want_sorted" ]]; then
  echo "::error::${dir} holds:" >&2
  echo "$have" >&2
  echo "expected:" >&2
  echo "$want_sorted" >&2
  exit 1
fi
[[ -f "${dir}/SHA256SUMS" ]] || {
  echo "::error::${dir}/SHA256SUMS is missing" >&2
  exit 1
}
listed=$(awk '{ sub(/^\*/, "", $2); print $2 }' "${dir}/SHA256SUMS" | sort)
if [[ "$listed" != "$want_sorted" ]]; then
  echo "::error::SHA256SUMS lists:" >&2
  echo "$listed" >&2
  exit 1
fi
if command -v sha256sum >/dev/null 2>&1; then
  (cd "$dir" && sha256sum -c --strict --quiet SHA256SUMS)
else
  (cd "$dir" && shasum -a 256 -c --strict --quiet SHA256SUMS)
fi
echo "ok: ${#want[@]} archives for ${version}, SHA256SUMS matches"
