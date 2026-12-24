#!/bin/sh
# herdr-tools installer for Linux and macOS: downloads the `hrdr` binary for this machine from a GitHub release,
# checks it against the release's SHA256SUMS, puts it in ~/.local/bin, then sets up the plugins and mods with
# `hrdr install` (it shows its plan and asks first). Re-run it to upgrade.
#
#   curl -fsSL https://raw.githubusercontent.com/St0nefish/herdr-tools/master/install.sh | sh
#   sh -c "$(curl -fsSL https://raw.githubusercontent.com/St0nefish/herdr-tools/master/install.sh)"
#   curl -fsSL .../install.sh | sh -s -- --yes --components claude-plugin,watcher
#
# A private fork or mirror (HERDR_TOOLS_REPO): fetch the script with gh (log in to gh, or set GH_TOKEN):
#   gh api repos/<owner>/<repo>/contents/install.sh -H 'Accept: application/vnd.github.raw' | sh
#
# Options (or the environment variable beside each):
#   --version <vX.Y.Z>        HERDR_TOOLS_VERSION       a release (default: the latest)
#   --install-dir <dir>       HERDR_TOOLS_INSTALL_DIR   where the binary goes (default: ~/.local/bin)
#   --no-install              HERDR_TOOLS_NO_INSTALL=1  the binary only; do not run `hrdr install`
#   --components <a,b>        HERDR_TOOLS_COMPONENTS    passed to `hrdr install --only`
#   --yes                     HERDR_TOOLS_YES=1         install the components without asking
#   --add-to-path             HERDR_TOOLS_ADD_TO_PATH=1 append the folder to PATH in your shell's startup file
#   anything else             passed to `hrdr install` (e.g. --dry-run, --force, --source <path>)
# Without --add-to-path nothing outside the install folder is changed: when the folder is not on PATH it says what to
# add. Without --yes and without a terminal to ask on (no /dev/tty), it shows the plan and prints the command to run.
#
# Downloads, first that applies: HERDR_TOOLS_BASE_URL (a mirror: <base>/latest holds the tag, <base>/download/<tag>/
# the files); gh, when it is logged in (also reads a private repo); GH_TOKEN or GITHUB_TOKEN with curl (the
# token is passed on curl's stdin, never in its arguments); anonymous curl or wget (a public repo).
# HERDR_TOOLS_REPO names another owner/repo. Needs: uname, tar, gzip, curl or wget (or gh), sha256sum or shasum.
#
# Everything is in main(), called on the last line: a download cut short runs nothing.
set -eu

say() { printf 'herdr-tools: %s\n' "$*"; }
die() {
  printf 'herdr-tools: %s\n' "$*" >&2
  exit 1
}
have() { command -v "$1" >/dev/null 2>&1; }
# quote <word>: as is when plain, else in single quotes, ready to paste into a shell.
quote() {
  case $1 in
    '' | *[!A-Za-z0-9_./:=,+@%-]*) printf "'%s'" "$(printf '%s' "$1" | sed "s/'/'\\\\''/g")" ;;
    *) printf '%s' "$1" ;;
  esac
}

usage() {
  cat <<'EOF'
usage: install.sh [options] [hrdr install options]
  (piped: curl -fsSL <url>/install.sh | sh -s -- [options])
  --version <vX.Y.Z>    a release (default: the latest)               HERDR_TOOLS_VERSION
  --install-dir <dir>   where the binary goes (default ~/.local/bin)   HERDR_TOOLS_INSTALL_DIR
  --no-install          the binary only, no `hrdr install`               HERDR_TOOLS_NO_INSTALL=1
  --components <a,b>    `hrdr install --only a,b`                        HERDR_TOOLS_COMPONENTS
  --yes                 install the components without asking          HERDR_TOOLS_YES=1
  --add-to-path         add the folder to PATH in your shell's rc file HERDR_TOOLS_ADD_TO_PATH=1
  anything else goes to `hrdr install` (--dry-run, --force, --source <path>, ...)
EOF
}

# ---- downloads ------------------------------------------------------------------------------------------------------

# fetch <url> <file> [auth] [accept]: GET into <file>; sets $http. 0 on success.
fetch() {
  f_url=$1
  f_out=$2
  f_auth=${3:-}
  f_accept=${4:-}
  http=000
  if [ "$dl" = curl ]; then
    set -- -sSL --retry 2 --connect-timeout 20 -o "$f_out" -w '%{http_code}'
    case $f_url in https://*) set -- "$@" --proto '=https' --proto-redir '=https' --tlsv1.2 ;; esac
    if [ -n "$f_accept" ]; then set -- "$@" -H "Accept: $f_accept"; fi
    if [ -n "$f_auth" ]; then
      # The token reaches curl on stdin: it never shows in the process list.
      if ! http=$(printf 'header = "Authorization: Bearer %s"\n' "$token" | curl "$@" --config - "$f_url"); then
        http=000
        return 1
      fi
    else
      f_rc=0
      http=$(curl "$@" "$f_url") || f_rc=$?
      case $f_url in
        file:*)
          [ "$f_rc" -eq 0 ] && http=200
          [ "$f_rc" -eq 37 ] && http=404
          ;;
      esac
      [ "$f_rc" -eq 0 ] || return 1
    fi
  else
    f_rc=0
    wget -q -O "$f_out" "$f_url" || f_rc=$?
    case $f_rc in 0) http=200 ;; 8) http=404 ;; *) return 1 ;; esac # 8: the server answered with an error
  fi
  [ "$http" = 200 ]
}

private_hint() {
  cat >&2 <<EOF
herdr-tools: GitHub has no release of $repo for an anonymous download (HTTP $http).
  Either $repo has no release yet, or it is private (a fork or mirror), and then downloads need a GitHub login:
    gh auth login                    then re-run (gh is used when it is logged in), or
    export GH_TOKEN=<a token that can read $repo>   then re-run.
  To fetch this script itself from a private repo:
    gh api repos/$repo/contents/install.sh -H 'Accept: application/vnd.github.raw' | sh
  A public repo with a release needs neither.
EOF
  exit 1
}

# resolve_tag: sets $tag (the requested or the latest release) and, for the API, keeps the release JSON in $tmp.
resolve_tag() {
  case $via in
    base)
      if [ -n "$want" ]; then
        tag=$want
      else
        fetch "$base/latest" "$tmp/latest" || die "could not read $base/latest (HTTP $http)"
        tag=$(tr -d ' \r\n' <"$tmp/latest")
      fi
      ;;
    gh)
      if [ -n "$want" ]; then set -- "$want"; else set --; fi
      tag=$(gh release view "$@" --repo "$repo" --json tagName --jq .tagName) ||
        die "gh could not find ${want:-a release} of $repo (is your gh login allowed to read it?)"
      ;;
    token | anon)
      if [ -n "$want" ]; then r_url="$api/repos/$repo/releases/tags/$want"; else r_url="$api/repos/$repo/releases/latest"; fi
      r_auth=
      [ "$via" = token ] && r_auth=1
      if ! fetch "$r_url" "$tmp/release.json" "$r_auth" application/vnd.github+json; then
        case $http in
          404)
            [ "$via" = anon ] && [ -z "$want" ] && private_hint
            [ "$via" = anon ] && die "release $want of $repo not found (HTTP 404); if $repo is private, see: gh auth login"
            die "release ${want:-latest} of $repo not found, or the token cannot read $repo (HTTP 404)"
            ;;
          401 | 403) die "GitHub refused the request (HTTP $http): a bad or expired token, or the API rate limit; try gh auth login" ;;
          *) die "could not reach $r_url (HTTP $http)" ;;
        esac
      fi
      tag=$(tr -d '\n' <"$tmp/release.json" | sed -n 's/.*"tag_name"[[:space:]]*:[[:space:]]*"\([^"]*\)".*/\1/p')
      ;;
  esac
  case $tag in v[0-9]*.[0-9]*.[0-9]*) ;; *) die "the release tag '$tag' is not vX.Y.Z" ;; esac
  case ${tag#v} in *[!0-9.]* | *.*.*.* | *..*) die "the release tag '$tag' is not vX.Y.Z" ;; esac
}

# asset_api_url <name>: the REST API URL of a release asset, from the release JSON.
asset_api_url() {
  tr ',' '\n' <"$tmp/release.json" | awk -v n="$1" '
    /"url"[[:space:]]*:[[:space:]]*"[^"]*\/releases\/assets\/[0-9]+"/ {
      u = $0; sub(/^.*"url"[[:space:]]*:[[:space:]]*"/, "", u); sub(/".*$/, "", u)
    }
    $0 ~ "\"name\"[[:space:]]*:[[:space:]]*\"" n "\"" { if (u != "") { print u; exit } }'
}

# get <file>: download one file of the release into $tmp.
get() {
  g_name=$1
  case $via in
    base) fetch "$base/download/$tag/$g_name" "$tmp/$g_name" || return 1 ;;
    gh) gh release download "$tag" --repo "$repo" --pattern "$g_name" --dir "$tmp" --clobber >/dev/null 2>&1 || return 1 ;;
    token)
      g_url=$(asset_api_url "$g_name")
      [ -n "$g_url" ] || return 1
      fetch "$g_url" "$tmp/$g_name" 1 application/octet-stream || return 1
      ;;
    anon) fetch "$gh_web/$repo/releases/download/$tag/$g_name" "$tmp/$g_name" || return 1 ;;
  esac
  [ -s "$tmp/$g_name" ]
}

sha256_of() {
  if have sha256sum; then
    sha256sum "$1" | cut -d ' ' -f 1
  elif have shasum; then
    shasum -a 256 "$1" | cut -d ' ' -f 1
  else
    die "need sha256sum or shasum to check the download"
  fi
}

# ---- PATH -----------------------------------------------------------------------------------------------------------

on_path() {
  case ":$PATH:" in *":$1:"* | *":$1/:"*) return 0 ;; esac
  return 1
}

add_to_path() {
  case $1 in *[\"\$\`\\]*)
    say "not adding $1 to PATH automatically (it holds a quote, \$, \` or \\); add it by hand"
    return 0
    ;;
  esac
  mark="# added by herdr-tools install.sh"
  case $(basename "${SHELL:-sh}") in
    zsh) rc=${ZDOTDIR:-$HOME}/.zshrc line="export PATH=\"$1:\$PATH\" $mark" ;;
    bash)
      if [ "$(uname -s)" = Darwin ]; then rc=$HOME/.bash_profile; else rc=$HOME/.bashrc; fi
      line="export PATH=\"$1:\$PATH\" $mark"
      ;;
    fish)
      rc=${XDG_CONFIG_HOME:-$HOME/.config}/fish/conf.d/herdr-tools.fish
      line="fish_add_path -g \"$1\" $mark"
      ;;
    *) rc=$HOME/.profile line="export PATH=\"$1:\$PATH\" $mark" ;;
  esac
  if [ -f "$rc" ] && grep -F "$mark" "$rc" >/dev/null 2>&1; then
    say "$rc already adds a herdr-tools folder to PATH; left alone"
    return 0
  fi
  mkdir -p "$(dirname "$rc")"
  printf '\n%s\n' "$line" >>"$rc"
  say "added $1 to PATH in $rc; open a new terminal (and restart your agents) to pick it up"
}

path_hint() {
  say "$1 is not on your PATH. The agents' hooks run $name from PATH: add this line to your shell's startup file"
  say "(~/.zshrc, ~/.bashrc or ~/.profile; ~/.zprofile on macOS), then restart your terminals and agents:"
  # shellcheck disable=SC2016 # $PATH is printed for the user to paste, not expanded
  printf '    export PATH="%s:$PATH"\n' "$1"
  say "(or re-run this installer with --add-to-path)"
}

# ---- main -----------------------------------------------------------------------------------------------------------

main() {
  repo=${HERDR_TOOLS_REPO:-St0nefish/herdr-tools}
  want=${HERDR_TOOLS_VERSION:-}
  dir=${HERDR_TOOLS_INSTALL_DIR:-${HERDR_TOOLS_BIN_DIR:-$HOME/.local/bin}}
  no_install=${HERDR_TOOLS_NO_INSTALL:-}
  components=${HERDR_TOOLS_COMPONENTS:-}
  yes=${HERDR_TOOLS_YES:-}
  add_path=${HERDR_TOOLS_ADD_TO_PATH:-}
  api=${HERDR_TOOLS_API_URL:-https://api.github.com}
  gh_web=${HERDR_TOOLS_GITHUB_URL:-https://github.com}
  tty=${HERDR_TOOLS_TTY:-/dev/tty}

  # Our options are taken out; everything else is kept, in order, for `hrdr install`.
  n=$#
  while [ "$n" -gt 0 ]; do
    a=$1
    shift
    n=$((n - 1))
    case $a in
      --version | --install-dir | --components)
        [ "$n" -gt 0 ] || die "$a needs a value"
        v=$1
        shift
        n=$((n - 1))
        case $a in --version) want=$v ;; --install-dir) dir=$v ;; --components) components=$v ;; esac
        ;;
      --version=*) want=${a#*=} ;;
      --install-dir=*) dir=${a#*=} ;;
      --components=*) components=${a#*=} ;;
      --no-install) no_install=1 ;;
      --yes | -y) yes=1 ;;
      --add-to-path) add_path=1 ;;
      --help | -h)
        usage
        exit 0
        ;;
      --)
        while [ "$n" -gt 0 ]; do
          set -- "$@" "$1"
          shift
          n=$((n - 1))
        done
        ;;
      *) set -- "$@" "$a" ;;
    esac
  done
  case $repo in */*) ;; *) die "HERDR_TOOLS_REPO=$repo is not owner/repo" ;; esac
  case $repo in *[!A-Za-z0-9._/-]* | */*/*) die "HERDR_TOOLS_REPO=$repo is not owner/repo" ;; esac
  if [ -n "$want" ]; then
    want=v${want#v}
    case ${want#v} in *[!0-9.]* | *..* | .* | *.) die "--version $want is not vX.Y.Z" ;; esac
  fi
  case $dir in /*) ;; *) die "the install folder must be an absolute path (got '$dir')" ;; esac

  case $(uname -s) in
    Linux) os=unknown-linux-musl ;;
    Darwin) os=apple-darwin ;;
    MINGW* | MSYS* | CYGWIN*) die "this is Windows: use install.ps1 (irm https://raw.githubusercontent.com/$repo/master/install.ps1 | iex)" ;;
    *) die "no release build for $(uname -s); build it with cargo: cargo install --git https://github.com/$repo" ;;
  esac
  case $(uname -m) in
    x86_64 | amd64) arch=x86_64 ;;
    aarch64 | arm64) arch=aarch64 ;;
    *) die "no release build for $(uname -m); build it with cargo: cargo install --git https://github.com/$repo" ;;
  esac
  # An x86_64 shell under Rosetta on Apple silicon: take the native build.
  if [ "$os" = apple-darwin ] && [ "$arch" = x86_64 ] && [ "$(sysctl -n sysctl.proc_translated 2>/dev/null || true)" = 1 ]; then
    arch=aarch64
  fi
  target=$arch-$os

  token=${GH_TOKEN:-${GITHUB_TOKEN:-}}
  dl=
  if have curl; then dl=curl; elif have wget; then dl=wget; fi
  if [ -n "${HERDR_TOOLS_BASE_URL:-}" ]; then
    via=base
    base=${HERDR_TOOLS_BASE_URL%/}
  elif have gh && gh auth status >/dev/null 2>&1; then
    via=gh
  elif [ -n "$token" ]; then
    via=token
    [ "$dl" = curl ] || die "downloading with GH_TOKEN needs curl (or log in to gh: gh auth login)"
  else
    via=anon
  fi
  [ "$via" = gh ] || [ -n "$dl" ] || die "need curl or wget (or gh) to download"
  have tar || die "need tar to unpack the download"

  tmp=$(mktemp -d "${TMPDIR:-/tmp}/herdr-tools.XXXXXX") || die "cannot create a temporary folder in ${TMPDIR:-/tmp}"
  trap 'rm -rf "$tmp"' EXIT
  trap 'rm -rf "$tmp"; exit 130' INT TERM

  resolve_tag
  version=${tag#v}
  asset=herdr-tools-$version-$target.tar.gz
  say "installing herdr-tools $version ($target) into $dir"

  get SHA256SUMS || die "release $tag has no SHA256SUMS yet (published moments ago? retry in a few minutes)"
  get "$asset" || die "release $tag has no $asset (no build for this machine, or still being published; retry in a few minutes)"
  wanted=$(awk -v n="$asset" '$2 == n || $2 == "*" n { print $1; exit }' "$tmp/SHA256SUMS")
  [ -n "$wanted" ] || die "SHA256SUMS of $tag does not list $asset"
  got=$(sha256_of "$tmp/$asset")
  [ "$got" = "$wanted" ] || die "sha256 mismatch for $asset (expected $wanted, got $got); nothing installed"

  mkdir "$tmp/x"
  tar -xzf "$tmp/$asset" -C "$tmp/x" || die "could not unpack $asset"
  # The program is hrdr; releases up to v0.6.4 have it as herdr-tools (later archives hold both, see package.sh).
  name=hrdr
  [ -f "$tmp/x/hrdr" ] || name=herdr-tools
  [ -f "$tmp/x/$name" ] || die "$asset holds no hrdr"
  chmod 755 "$tmp/x/$name"
  says=$("$tmp/x/$name" version 2>/dev/null || true)
  [ "$says" = "$name $version" ] || die "the downloaded $name does not run here or is not $version (it said '$says'); nothing installed"

  mkdir -p "$dir" || die "cannot create $dir"
  bin=$dir/$name
  before=
  if [ -x "$bin" ]; then before=$("$bin" version 2>/dev/null || true); fi
  # An install from before the rename: an upgrade too. Its file stays, sessions that run now still call it.
  old=
  if [ "$name" = hrdr ]; then
    old=$dir/herdr-tools
    [ -x "$old" ] || old=$(command -v herdr-tools 2>/dev/null || true)
    if [ -z "$before" ] && [ -n "$old" ]; then before=$("$old" version 2>/dev/null || true); fi
  elif [ -e "$dir/hrdr" ] || [ -L "$dir/hrdr" ]; then
    say "warning: $version is from before herdr-tools became hrdr: it is installed as $bin, and $dir/hrdr stays"
  else
    # The plugins come from master, and their hooks run hrdr: without that name they would all do nothing.
    cp "$tmp/x/$name" "$dir/.hrdr.new.$$" || die "cannot write in $dir"
    chmod 755 "$dir/.hrdr.new.$$"
    mv -f "$dir/.hrdr.new.$$" "$dir/hrdr" || die "cannot write $dir/hrdr"
    say "$version is from before herdr-tools became hrdr: also installed as $dir/hrdr, the name the plugins' hooks run"
  fi
  # Replace by rename: a running watcher keeps its old copy until it is restarted.
  cp "$tmp/x/$name" "$dir/.hrdr.new.$$" || die "cannot write in $dir"
  chmod 755 "$dir/.hrdr.new.$$"
  mv -f "$dir/.hrdr.new.$$" "$bin" || die "cannot replace $bin"
  if [ -z "$before" ]; then
    say "installed $name $version at $bin"
  elif [ "$before" = "$name $version" ]; then
    say "$name $version was already at $bin (reinstalled)"
  else
    say "updated ${before##* } -> $version at $bin"
  fi
  if [ -n "$old" ]; then
    say "herdr-tools is now called hrdr. $old stays for sessions that still run it: restart your agents, then delete it"
  fi

  if on_path "$dir"; then
    first=$(command -v "$name" 2>/dev/null || true)
    if [ -n "$first" ] && [ "$first" != "$bin" ]; then
      say "warning: PATH finds $first before $bin; remove it or put $dir first"
    fi
  elif [ "$add_path" = 1 ]; then
    add_to_path "$dir"
  else
    path_hint "$dir"
  fi

  rm -rf "$tmp"
  trap - EXIT INT TERM

  if [ "$no_install" = 1 ]; then
    say "binary only (--no-install). Set up the plugins and mods later with: $name install"
    exit 0
  fi
  # `hrdr install` arguments: --only, the passed-through options, --update on an upgrade.
  if [ -n "$components" ]; then set -- --only "$components" "$@"; fi
  if [ -n "$before" ]; then set -- "$@" --update; fi
  dry=
  for a in "$@"; do
    case $a in --dry-run) dry=1 ;; esac
  done
  # Never the caller's stdin: piped from curl, it is this script.
  if [ "$yes" = 1 ]; then
    exec "$bin" install --yes "$@" </dev/null
  elif [ -n "$dry" ]; then
    exec "$bin" install "$@" </dev/null
  elif (: <"$tty") 2>/dev/null; then
    exec "$bin" install "$@" <"$tty"
  else
    "$bin" install --dry-run "$@" </dev/null || true
    say "no terminal to ask on, so nothing above was installed. To install it, run:"
    printf '    %s install --yes' "$(quote "$bin")"
    for a in "$@"; do printf ' %s' "$(quote "$a")"; done
    printf '\n'
  fi
}

main "$@"
