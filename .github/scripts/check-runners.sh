#!/usr/bin/env bash
# Fails if a workflow job would run on a GitHub-hosted runner it is not allowed to: those minutes are paid (the
# owner's GitHub Pro allowance; macOS bills ~10x, Windows ~2x). Every job runs on `self-hosted` (the atlas runners,
# shared with other repos) or calls a reusable workflow, except:
#
#   build-binaries.yml  native    macos-latest, windows-latest (`runs-on: ${{ matrix.os }}`): the macOS and Windows
#                                 test suites and release builds, which need a real macOS or Windows
#   release.yml         attest    ubuntu-latest: the jobs that obtain a publish credential (the attestation's OIDC
#   release.yml         binaries  ubuntu-latest   token; contents: write on the release) stay GitHub-hosted
#   release.yml         notes     ubuntu-latest   (contents: write on the release, to fill its notes)
#   release.yml         roll      ubuntu-latest   mints the stonefish-ci App token: its private key works on every
#                                                 repo the App is installed on, so it never reaches the shared
#                                                 self-hosted runners
#
# auto-merge.yml also mints that token, but runs self-hosted by the owner's decision (a private repo, so hosted
# minutes are paid); it runs only for the owner's same-repo PRs.
#
# A hosted label (ubuntu-*, macos-*, windows-*) anywhere else in a workflow, outside comments, fails too, so one
# cannot be smuggled in through a matrix, an env var or an input. Usage: check-runners.sh [workflow dir]
set -euo pipefail
shopt -s inherit_errexit 2>/dev/null || true # bash >= 4.4 only

dir=${1:-.github/workflows}
rc=0
for f in "$dir"/*.yml "$dir"/*.yaml; do
  [[ -f "$f" ]] || continue
  awk -v file="$(basename "$f")" '
    function allowed(job, label) {
      if (file == "build-binaries.yml" && job == "native") return label == "macos-latest" || label == "windows-latest"
      if (file == "release.yml" && (job == "attest" || job == "binaries" || job == "notes" || job == "roll")) return label == "ubuntu-latest"
      return 0
    }
    function fail(msg, ln) { printf "::error file=.github/workflows/%s,line=%d::%s\n", file, ln ? ln : NR, msg; bad = 1 }
    function finish(   ok) {
      if (job == "") return
      if (!has_uses && runs_on == "") fail("job " job " has no runs-on", job_line)
      if (runs_on == "" || runs_on == "self-hosted") return
      if (runs_on == "${{ matrix.os }}") ok = (file == "build-binaries.yml" && job == "native")
      else ok = allowed(job, runs_on)
      if (!ok) fail("job " job " runs on \"" runs_on "\": only self-hosted is allowed here (see check-runners.sh)", runs_on_line)
    }
    {
      line = $0
      sub(/(^|[ \t])#.*$/, "", line)          # comments
      if (line ~ /^[^ \t]/) { finish(); job = ""; in_jobs = (line ~ /^jobs:/); next }
      if (in_jobs && line ~ /^  [A-Za-z0-9_-]+:[ \t]*$/) {
        finish()
        job = line; sub(/^  /, "", job); sub(/:.*/, "", job)
        runs_on = ""; has_uses = 0; job_line = NR
        next
      }
      if (job != "" && line ~ /^    uses:/) has_uses = 1
      if (job != "" && line ~ /^    runs-on:/) {
        runs_on_line = NR; runs_on = line; sub(/^    runs-on:[ \t]*/, "", runs_on); sub(/[ \t]+$/, "", runs_on)
        gsub(/["\047]/, "", runs_on)
      }
      # Any hosted runner label, wherever it appears (not part of a target triple such as
      # x86_64-pc-windows-msvc: the label must not follow a "-" or a word character).
      rest = line
      while (match(rest, /(^|[^-A-Za-z0-9_.])(ubuntu|macos|windows)-[A-Za-z0-9.-]*[A-Za-z0-9]/)) {
        label = substr(rest, RSTART, RLENGTH); sub(/^[^a-z]/, "", label)
        if (!allowed(job, label)) fail("GitHub-hosted runner label \"" label "\" in job \"" job "\": not allowed here (see check-runners.sh)")
        rest = substr(rest, RSTART + RLENGTH)
      }
    }
    END { finish(); exit bad }
  ' "$f" || rc=1
done
if ((rc == 0)); then echo "ok: every workflow job runs self-hosted or on an allowed GitHub-hosted runner"; fi
exit "$rc"
