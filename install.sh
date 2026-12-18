#!/usr/bin/env sh
# Bootstrap for Linux and macOS: download the herdr-kit binary for this machine from a GitHub release, check its
# sha256, put it in ~/.local/bin, then run `herdr-kit install` with the arguments given here (try --dry-run first).
# It never edits PATH or a shell profile: when the folder is not on PATH it says what to add.
#
#   sh install.sh [herdr-kit install options]       e.g.  sh install.sh --dry-run    sh install.sh --yes
#
# Settings: HERDR_KIT_VERSION (a tag like v0.6.0; default: the latest release), HERDR_KIT_REPO (default
# St0nefish/herdr-kit), HERDR_KIT_BIN_DIR (default ~/.local/bin), HERDR_KIT_BASE_URL (a mirror or a file:// folder
# holding the release files; skips gh).
# Download: with `gh` installed and logged in, `gh release download` (works for a private repo); otherwise curl or
# wget from the public release URL (works once the repo or its releases are public).
set -eu
repo=${HERDR_KIT_REPO:-St0nefish/herdr-kit}
version=${HERDR_KIT_VERSION:-latest}
bin_dir=${HERDR_KIT_BIN_DIR:-$HOME/.local/bin}

case "$(uname -s)" in
  Linux) os=unknown-linux-musl ;;
  Darwin) os=apple-darwin ;;
  *)
    echo "herdr-kit: $(uname -s) is not supported by this script (Windows: install.ps1)" >&2
    exit 1
    ;;
esac
case "$(uname -m)" in
  x86_64 | amd64) arch=x86_64 ;;
  aarch64 | arm64) arch=aarch64 ;;
  *)
    echo "herdr-kit: no release build for $(uname -m); build it with cargo (README.md)" >&2
    exit 1
    ;;
esac
asset=herdr-kit-$arch-$os.tar.gz

tmp=$(mktemp -d)
trap 'rm -rf "$tmp"' EXIT INT TERM

if [ -z "${HERDR_KIT_BASE_URL:-}" ] && command -v gh >/dev/null 2>&1 && gh auth status >/dev/null 2>&1; then
  if [ "$version" = latest ]; then
    gh release download --repo "$repo" --pattern "$asset" --pattern "$asset.sha256" --dir "$tmp"
  else
    gh release download "$version" --repo "$repo" --pattern "$asset" --pattern "$asset.sha256" --dir "$tmp"
  fi
else
  if [ -n "${HERDR_KIT_BASE_URL:-}" ]; then
    base=$HERDR_KIT_BASE_URL
  elif [ "$version" = latest ]; then
    base=https://github.com/$repo/releases/latest/download
  else
    base=https://github.com/$repo/releases/download/$version
  fi
  for f in "$asset" "$asset.sha256"; do
    if command -v curl >/dev/null 2>&1; then
      curl -fsSL -o "$tmp/$f" "$base/$f"
    elif command -v wget >/dev/null 2>&1; then
      wget -q -O "$tmp/$f" "$base/$f"
    else
      echo "herdr-kit: need gh, curl or wget to download $base/$f" >&2
      exit 1
    fi
  done
fi

want=$(cut -d ' ' -f 1 <"$tmp/$asset.sha256")
if command -v sha256sum >/dev/null 2>&1; then
  got=$(sha256sum "$tmp/$asset" | cut -d ' ' -f 1)
else
  got=$(shasum -a 256 "$tmp/$asset" | cut -d ' ' -f 1)
fi
if [ "$want" != "$got" ]; then
  echo "herdr-kit: sha256 mismatch for $asset (expected $want, got $got); nothing installed" >&2
  exit 1
fi

tar -xzf "$tmp/$asset" -C "$tmp"
mkdir -p "$bin_dir"
# Replace by rename, so a running watcher keeps its old copy until it is restarted.
cp "$tmp/herdr-kit" "$bin_dir/.herdr-kit.new"
chmod 755 "$bin_dir/.herdr-kit.new"
mv -f "$bin_dir/.herdr-kit.new" "$bin_dir/herdr-kit"
echo "herdr-kit: installed $("$bin_dir/herdr-kit" version) to $bin_dir/herdr-kit"

case ":$PATH:" in
  *":$bin_dir:"*) ;;
  *)
    echo "herdr-kit: $bin_dir is not on your PATH. The agents' hooks run herdr-kit from PATH: add this line to"
    echo "  ~/.profile (and ~/.zprofile on macOS), then restart your terminals and agents:"
    echo "    export PATH=\"$bin_dir:\$PATH\""
    ;;
esac

exec "$bin_dir/herdr-kit" install "$@"
