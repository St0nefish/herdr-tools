#!/usr/bin/env bash
# Tests for the CI scripts that decide which release archives count, against a stub `gh` that serves canned API
# answers (no network, no token):
#
#   artifact.sh find    herdr-tools-tree-<tree> only from a run in ARTIFACT_RUNS; herdr-tools-sha-<commit> only from
#                       a master.yml run for that commit (push with that head_sha, or a dispatch)
#   status-lib.sh       tested_run reads the slow.yml run id from a github-actions[bot] `ci-slow` success naming the
#                       tree, and nothing else
#   slow.yml            keeps `cache-mode: read` (it runs unmerged PR code in master's cache scope)
#
# Usage: test-ci-scripts.sh (from the repository root). Needs bash, jq.
set -euo pipefail
shopt -s inherit_errexit 2>/dev/null || true # bash >= 4.4 only

here=$(cd "$(dirname "$0")" && pwd)
root=$(cd "${here}/../.." && pwd)
work=$(mktemp -d)
trap 'rm -rf "$work"' EXIT
mkdir -p "${work}/bin" "${work}/api"

# The stub: `gh api [--paginate] [--silent] <path> [--jq <expr>]` prints ${work}/api/<path with / ? & = as _>,
# filtered through `jq -r <expr>` when given. An unknown path fails, like a 404.
cat >"${work}/bin/gh" <<'STUB'
#!/usr/bin/env bash
set -euo pipefail
[[ "$1" == api ]] || { echo "stub gh: only api" >&2; exit 1; }
shift
path="" expr=""
while (($#)); do
  case "$1" in
    --jq) expr=$2; shift 2 ;;
    --paginate | --silent) shift ;;
    *) path=$1; shift ;;
  esac
done
f="${GH_STUB_DIR}/$(printf '%s' "$path" | tr '/?&=' '____')"
[[ -f "$f" ]] || { echo "stub gh: no answer for ${path}" >&2; exit 1; }
if [[ -n "$expr" ]]; then jq -r "$expr" "$f"; else cat "$f"; fi
STUB
chmod +x "${work}/bin/gh"
export PATH="${work}/bin:${PATH}" GH_STUB_DIR="${work}/api" GITHUB_REPOSITORY=acme/tools

answer() { cat >"${work}/api/$(printf '%s' "$1" | tr '/?&=' '____')"; }
run() { # run <id> <path> <event>
  printf '{"id": %s, "path": "%s", "event": "%s"}\n' "$1" "$2" "$3" | answer "repos/acme/tools/actions/runs/$1"
}
# artifacts <name> <rows...>: each row "<artifact id> <run id> <head sha> <created_at>"
artifacts() {
  local name=$1 row id rid sha at
  shift
  for row in "$@"; do
    read -r id rid sha at <<<"$row"
    jq -n --arg n "$name" --argjson id "$id" --argjson rid "$rid" --arg sha "$sha" --arg at "$at" \
      '{id: $id, name: $n, expired: false, created_at: $at,
        workflow_run: {id: $rid, repository_id: 1, head_repository_id: 1, head_branch: "master", head_sha: $sha}}'
  done | jq -s '{artifacts: .}' | answer "repos/acme/tools/actions/artifacts?name=${name}&per_page=100"
}

fails=0
check() { # check <description> <expected> <actual>
  if [[ "$2" == "$3" ]]; then
    echo "ok: $1"
  else
    echo "FAIL: $1: expected '$2', got '$3'" >&2
    fails=$((fails + 1))
  fi
}

T=$(printf 'a%.0s' {1..40})
C=$(printf 'c%.0s' {1..40})
OTHER=$(printf 'd%.0s' {1..40})
run 101 .github/workflows/slow.yml workflow_dispatch # the slow run that tested T
run 102 .github/workflows/slow.yml workflow_dispatch # another PR's slow run (could run planted code)
run 201 .github/workflows/master.yml push
run 202 .github/workflows/master.yml workflow_dispatch
run 301 .github/workflows/ci-fast.yml pull_request

# --- herdr-tools-tree-<tree>: the newest upload is a planted one from another run; only the trusted run's counts.
artifacts "herdr-tools-tree-${T}" \
  "12 102 ${OTHER} 2026-01-02T00:00:00Z" \
  "11 101 ${OTHER} 2026-01-01T00:00:00Z"
art() { "${here}/artifact.sh" find "$1" 2>/dev/null; }
check "tree: the trusted run's upload, not a newer one from another run" 11 "$(ARTIFACT_RUNS="201 101" art "herdr-tools-tree-${T}")"
check "tree: no ARTIFACT_RUNS, nothing counts" "" "$(ARTIFACT_RUNS="" art "herdr-tools-tree-${T}")"
check "tree: a run list without the producer, nothing counts" "" "$(ARTIFACT_RUNS="201" art "herdr-tools-tree-${T}")"
artifacts "herdr-tools-tree-${T}" "13 301 ${OTHER} 2026-01-03T00:00:00Z"
check "tree: never from a workflow other than slow.yml/master.yml" "" "$(ARTIFACT_RUNS="301" art "herdr-tools-tree-${T}")"

# --- herdr-tools-sha-<commit>
artifacts "herdr-tools-sha-${C}" \
  "23 102 ${OTHER} 2026-01-03T00:00:00Z" \
  "22 201 ${OTHER} 2026-01-02T00:00:00Z" \
  "21 201 ${C} 2026-01-01T00:00:00Z"
check "sha: the push run for that commit, not slow.yml or a run for another commit" 21 "$(art "herdr-tools-sha-${C}")"
artifacts "herdr-tools-sha-${C}" \
  "32 102 ${C} 2026-01-02T00:00:00Z" \
  "31 202 ${OTHER} 2026-01-01T00:00:00Z"
check "sha: a master.yml dispatch counts, slow.yml never does" 31 "$(art "herdr-tools-sha-${C}")"
artifacts "herdr-tools-sha-${C}" "41 102 ${C} 2026-01-01T00:00:00Z"
check "sha: slow.yml alone, nothing counts" "" "$(art "herdr-tools-sha-${C}")"
check "bad name refused" "" "$(art "herdr-tools-tree-xyz" || true)"

# --- status-lib.sh tested_run
statuses() { # statuses <sha> <json array>
  printf '%s\n' "$2" | answer "repos/acme/tools/commits/$1/statuses?per_page=100"
}
st() { # st <state> <description> [creator]
  jq -n --arg s "$1" --arg d "$2" --arg who "${3:-github-actions[bot]}" \
    '{context: "ci-slow", state: $s, description: $d, creator: {login: $who}}'
}
# shellcheck source=/dev/null
. "${here}/status-lib.sh"
tr_out() { tested_run "$1" "$T" || echo "none"; }
H=$(printf 'e%.0s' {1..40})
statuses "$H" "[$(st success "passed: merge of eeeeeee onto bbbbbbb; tree ${T}; run 101")]"
check "tested_run: the run id of a success naming the tree" 101 "$(tr_out "$H")"
statuses "$H" "[$(st success "passed: merge of eeeeeee onto bbbbbbb; tree ${T}")]"
check "tested_run: an old description without a run id is untested" none "$(tr_out "$H")"
statuses "$H" "[$(st success "passed: merge of eeeeeee onto bbbbbbb; tree ${OTHER}; run 101")]"
check "tested_run: another tree is untested" none "$(tr_out "$H")"
statuses "$H" "[$(st failure "failed: binaries (failure)"), $(st success "passed: tree ${T}; run 101")]"
check "tested_run: only the newest ci-slow counts" none "$(tr_out "$H")"
statuses "$H" "[$(st success "passed: tree ${T}; run 102" someone), $(st success "passed: tree ${T}; run 101")]"
check "tested_run: a status by anyone but github-actions[bot] is ignored" 101 "$(tr_out "$H")"

# --- slow.yml keeps cache-mode: read at the top level
check "slow.yml: cache-mode: read" "cache-mode: read" "$(grep -x 'cache-mode: read' "${root}/.github/workflows/slow.yml" || true)"

if ((fails)); then
  echo "${fails} CI script test(s) failed" >&2
  exit 1
fi
echo "ok: CI script tests"
