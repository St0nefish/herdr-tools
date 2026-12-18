#!/usr/bin/env sh
# Locate node (>= 20) and hand over to tools/install.mjs. All the logic lives there.
dir=$(cd "$(dirname "$0")" && pwd) || exit 1
if ! command -v node >/dev/null 2>&1; then
  echo "herdr-kit: node >= 20 is required and was not found on PATH. Install it from https://nodejs.org or your package manager, then re-run." >&2
  exit 1
fi
if ! node -e 'process.exit(Number(process.versions.node.split(".")[0]) >= 20 ? 0 : 1)'; then
  echo "herdr-kit: node $(node --version) is too old; node >= 20 is required." >&2
  exit 1
fi
exec node "$dir/tools/install.mjs" "$@"
