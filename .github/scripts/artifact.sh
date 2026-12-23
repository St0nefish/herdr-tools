#!/usr/bin/env bash
# Finds and fetches the tested release archives that slow.yml and master.yml keep as Actions artifacts. They play the
# part the template's image tags play (this repo ships binaries, not an image):
#
#   herdr-tools-tree-<tree>    the archives + SHA256SUMS built from a tree that passed its tests (build-binaries.yml,
#                            from slow.yml or master.yml's fallback); never downloaded by users
#   herdr-tools-sha-<commit>   the same archives, attached by master.yml to the master commit with that tree (or, for a
#                            docs-only commit, its parent's); what release.yml promotes to the GitHub release
#
# Which upload counts (the newest unexpired one that passes; anything else is ignored with a warning). Every run on
# master can upload an artifact under any name, slow.yml's included, and slow.yml runs a PR's unmerged code (from its
# tests and build), which can upload through the run's own Actions runtime token. So a name alone proves nothing; the
# producing run does:
#
#   herdr-tools-tree-<tree>    only from a run listed in ARTIFACT_RUNS (space-separated run ids): the caller's own
#                            run, and for master.yml the slow.yml run that the PR head's `ci-slow` names for this
#                            exact tree. Such a run executed no code but that tree's (and master's workflows), so a PR
#                            cannot plant archives for another PR's tree. No ARTIFACT_RUNS: nothing counts.
#   herdr-tools-sha-<commit>   only from a master.yml run (it alone uploads these) for that commit: a push run whose
#                            head_sha is <commit>, or a workflow_dispatch re-run (`-f sha=<commit>`).
#
# Either way the run must be of .github/workflows/slow.yml or master.yml, on master, in this repository.
#
#   artifact.sh find <name>          print the id of the newest unexpired accepted artifact; nothing when there is none
#   artifact.sh get <name> <dir>     download and unpack it into <dir> and check SHA256SUMS; exit 3 when there is none
#   artifact.sh wait-sha <commit> <dir>
#                                    `get herdr-tools-sha-<commit>`, waiting (bounded, WAIT_TIMEOUT s, default 1200)
#                                    while a master.yml run for <commit> is still running; exit 3 when there is none
#
# Env: GH_TOKEN (actions: read), GITHUB_REPOSITORY, ARTIFACT_RUNS (tree names). Needs gh, jq, unzip, sha256sum.
set -euo pipefail
shopt -s inherit_errexit 2>/dev/null || true  # bash >= 4.4 only; macOS runners have 3.2

: "${GITHUB_REPOSITORY:?}"
runs=${ARTIFACT_RUNS:-}

# accept <name> <run id> <run head sha>: may this run's upload named <name> be used? Reads the run (path, event).
accept() {
  local name=$1 run=$2 head_sha=$3 info path event r
  info=$(gh api "repos/${GITHUB_REPOSITORY}/actions/runs/${run}" --jq '"\(.path) \(.event)"')
  read -r path event <<<"$info"
  case "$name" in
    herdr-tools-tree-*)
      [[ "$path" == .github/workflows/slow.yml || "$path" == .github/workflows/master.yml ]] || return 1
      for r in $runs; do
        [[ "$r" == "$run" ]] && return 0
      done
      return 1
      ;;
    herdr-tools-sha-*)
      [[ "$path" == .github/workflows/master.yml ]] || return 1
      [[ "$event" == workflow_dispatch || "$head_sha" == "${name#herdr-tools-sha-}" ]]
      ;;
    *) return 1 ;;
  esac
}

find_id() {
  local name=$1 rows id run head_sha
  [[ "$name" =~ ^herdr-tools-(tree|sha)-[0-9a-f]{40}$ ]] || {
    echo "::error::bad artifact name '${name}'" >&2
    return 1
  }
  rows=$(gh api "repos/${GITHUB_REPOSITORY}/actions/artifacts?name=${name}&per_page=100" | jq -r --arg n "$name" '
    [.artifacts[]
      | select(.name == $n and (.expired | not))
      | select(.workflow_run.head_branch == "master")
      | select(.workflow_run.head_repository_id == .workflow_run.repository_id)]
    | sort_by(.created_at) | reverse | .[] | "\(.id) \(.workflow_run.id) \(.workflow_run.head_sha)"')
  while read -r id run head_sha; do
    [[ -n "$id" ]] || continue
    if accept "$name" "$run" "$head_sha"; then
      echo "$id"
      return 0
    fi
    echo "::warning::ignoring artifact ${name} (${id}) from run ${run}: not a run trusted for that name" >&2
  done <<<"$rows"
}

get() {
  local name=$1 dir=$2 id tmp
  id=$(find_id "$name")
  if [[ -z "$id" ]]; then
    echo "no artifact ${name}" >&2
    return 3
  fi
  tmp=$(mktemp -d)
  gh api "repos/${GITHUB_REPOSITORY}/actions/artifacts/${id}/zip" >"${tmp}/a.zip"
  mkdir -p "$dir"
  unzip -q -o "${tmp}/a.zip" -d "$dir"
  rm -rf "$tmp"
  (cd "$dir" && sha256sum -c --strict SHA256SUMS) >&2
  echo "fetched ${name} (artifact ${id}) into ${dir}" >&2
}

wait_sha() {
  local commit=$1 dir=$2 deadline n rc
  deadline=$((SECONDS + ${WAIT_TIMEOUT:-1200}))
  while :; do
    rc=0
    get "herdr-tools-sha-${commit}" "$dir" || rc=$?
    ((rc != 3)) && return "$rc"
    n=$(gh run list --repo "$GITHUB_REPOSITORY" --workflow master.yml --commit "$commit" \
      --json status --jq '[.[] | select(.status != "completed")] | length')
    if [[ "$n" == 0 ]]; then
      echo "no herdr-tools-sha-${commit}, and no master.yml run for ${commit} is still running." >&2
      return 3
    fi
    if ((SECONDS >= deadline)); then
      echo "::error::timed out waiting for master.yml to finish on ${commit}." >&2
      return 1
    fi
    echo "waiting for master.yml on ${commit} to attach herdr-tools-sha-${commit}" >&2
    sleep 20
  done
}

case "${1:-}" in
  find) find_id "${2:?usage: artifact.sh find <name>}" ;;
  get) get "${2:?usage: artifact.sh get <name> <dir>}" "${3:?usage: artifact.sh get <name> <dir>}" ;;
  wait-sha) wait_sha "${2:?usage: artifact.sh wait-sha <commit> <dir>}" "${3:?usage: artifact.sh wait-sha <commit> <dir>}" ;;
  *)
    echo "usage: artifact.sh find <name> | get <name> <dir> | wait-sha <commit> <dir>" >&2
    exit 2
    ;;
esac
