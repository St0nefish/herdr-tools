#!/usr/bin/env bash
# Packs the release archives from built binaries, the only place their names and contents are decided (install.sh,
# install.ps1 and `hrdr self-update` download these names):
#
#   herdr-tools-<version>-<target>.tar.gz   Linux and macOS: hrdr, README.md and the licence files (below)
#   herdr-tools-<version>-<target>.zip      Windows: hrdr.exe, README.md and the licence files
#   SHA256SUMS                             `sha256sum` format, one line per archive
#
# Each archive also holds the same program as herdr-tools[.exe] (a hard link in the tar), its name up to v0.6.4: the
# `herdr-tools self-update` of those releases takes that file from an archive of exactly this name (src/legacy.rs), so
# neither the archive names nor that entry may change while such installs are around.
#
# Each binary's machine type is checked against its target (ELF e_machine, Mach-O cputype, PE machine), so a binary
# built for the wrong CPU is never packed under another target's name.
#
# Usage: package.sh <bins dir> <version> <out dir>
#   <bins dir>/<target>/hrdr[.exe] for every target in TARGETS (default: the six release targets)
# The licence files: LICENSE (MIT), and THIRD-PARTY-NOTICES.md with LICENSE-APACHE for the Herdr-derived mods the binary
# embeds (Apache-2.0 asks for both with every copy); each is packed if the repo has it, and the two notice files must
# come together.
# Run from the repo root (README.md, LICENSE). Needs: tar, gzip, zip (or bsdtar), od, sha256sum or shasum.
set -euo pipefail
shopt -s inherit_errexit 2>/dev/null || true  # bash >= 4.4 only; macOS runners have 3.2

bins=${1:?usage: package.sh <bins dir> <version> <out dir>}
version=${2:?usage: package.sh <bins dir> <version> <out dir>}
out=${3:?usage: package.sh <bins dir> <version> <out dir>}
[[ "$version" =~ ^[0-9]+\.[0-9]+\.[0-9]+$ ]] || {
  echo "::error::version '${version}' is not x.y.z" >&2
  exit 1
}
read -r -a targets <<<"${TARGETS:-x86_64-unknown-linux-musl aarch64-unknown-linux-musl x86_64-apple-darwin aarch64-apple-darwin x86_64-pc-windows-msvc aarch64-pc-windows-msvc}"

u16() { od -An -tu2 -j "$2" -N2 "$1" | tr -d ' '; }
u32() { od -An -tu4 -j "$2" -N4 "$1" | tr -d ' '; }
hex4() { od -An -tx1 -N4 "$1" | tr -d ' '; }

# machine <file>: elf-x86_64 | elf-aarch64 | macho-x86_64 | macho-aarch64 | pe-x86_64 | pe-aarch64 | unknown
machine() {
  local f=$1 magic off
  magic=$(hex4 "$f")
  case "$magic" in
    7f454c46)
      case "$(u16 "$f" 18)" in 62) echo elf-x86_64 ;; 183) echo elf-aarch64 ;; *) echo unknown ;; esac
      ;;
    cffaedfe)
      case "$(u32 "$f" 4)" in 16777223) echo macho-x86_64 ;; 16777228) echo macho-aarch64 ;; *) echo unknown ;; esac
      ;;
    4d5a*)
      off=$(u32 "$f" 60)
      if [[ "$(od -An -tx1 -j "$off" -N4 "$f" | tr -d ' ')" != 50450000 ]]; then
        echo unknown
        return
      fi
      case "$(u16 "$f" $((off + 4)))" in 34404) echo pe-x86_64 ;; 43620) echo pe-aarch64 ;; *) echo unknown ;; esac
      ;;
    *) echo unknown ;;
  esac
}

expect() {
  case "$1" in
    *-linux-*) echo "elf-${1%%-*}" ;;
    *-apple-darwin) echo "macho-${1%%-*}" ;;
    *-windows-*) echo "pe-${1%%-*}" ;;
    *) echo "::error::unknown target $1" >&2 && return 1 ;;
  esac
}

sha256() {
  if command -v sha256sum >/dev/null 2>&1; then sha256sum "$@"; else shasum -a 256 "$@"; fi
}

root=$(pwd)
extras=(README.md)
for f in LICENSE LICENSE-APACHE THIRD-PARTY-NOTICES.md; do
  if [[ -f "$f" ]]; then extras+=("$f"); fi
done
if [[ -f THIRD-PARTY-NOTICES.md && ! -f LICENSE-APACHE ]] || [[ -f LICENSE-APACHE && ! -f THIRD-PARTY-NOTICES.md ]]; then
  echo "::error::THIRD-PARTY-NOTICES.md and LICENSE-APACHE go together: one is missing" >&2
  exit 1
fi
mkdir -p "$out"
out=$(cd "$out" && pwd)
stage=$(mktemp -d)
trap 'rm -rf "$stage"' EXIT
archives=()
for t in "${targets[@]}"; do
  exe=hrdr old=herdr-tools
  [[ "$t" == *-windows-* ]] && exe=hrdr.exe old=herdr-tools.exe
  bin="${bins}/${t}/${exe}"
  [[ -f "$bin" ]] || {
    echo "::error::no binary for ${t} at ${bin}" >&2
    exit 1
  }
  got=$(machine "$bin")
  want=$(expect "$t")
  [[ "$got" == "$want" ]] || {
    echo "::error::${bin} is ${got}, expected ${want} for ${t}" >&2
    exit 1
  }
  dir="${stage}/${t}"
  mkdir -p "$dir"
  cp "$bin" "${dir}/${exe}"
  chmod 755 "${dir}/${exe}"
  ln "${dir}/${exe}" "${dir}/${old}"
  for f in "${extras[@]}"; do cp "${root}/${f}" "${dir}/${f}"; done
  name="herdr-tools-${version}-${t}"
  if [[ "$t" == *-windows-* ]]; then
    archive="${name}.zip"
    rm -f "${out}/${archive}"
    if command -v zip >/dev/null 2>&1; then
      (cd "$dir" && zip -q -X "${out}/${archive}" "$exe" "$old" "${extras[@]}")
    else
      bsdtar -C "$dir" --format zip -cf "${out}/${archive}" "$exe" "$old" "${extras[@]}"
    fi
  else
    archive="${name}.tar.gz"
    tar -C "$dir" -cf - "$exe" "$old" "${extras[@]}" | gzip -n -9 >"${out}/${archive}"
  fi
  archives+=("$archive")
  echo "packed ${archive} (${got})"
done
(cd "$out" && sha256 "${archives[@]}" >SHA256SUMS && cat SHA256SUMS)
