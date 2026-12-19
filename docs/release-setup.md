# Release pipeline: one-time GitHub setup, migration and proof

herdr-tools follows the owner's `pr-manual-release` pattern (KB `dev/tools/repo-workflow-patterns.md`, detailed spec
`dev/tools/merge-train-pattern.md`), copied from `St0nefish/template-pr-manual-release` with its image and crate
modules removed: the repo ships binaries only, and nothing is published to crates.io.

**This repo is direct-to-master today** (state read 2026-12-18: private, no rulesets, no environments, no Actions
variables or secrets, squash and rebase merges allowed, auto-merge off, no tags or releases). Adopting the pattern
**blocks direct pushes to `master`** from step 6 on: every change after that is a PR. Nothing below has been run; each
step is for the owner to run or authorise, in this order (the KB "Migrating a repo" table, GitHub column).

All commands assume `gh` logged in as the owner (`St0nefish`) with `repo` and `workflow` scopes.

```bash
R=St0nefish/herdr-tools
```

## 1. App credentials (before the migration PR)

`auto-merge.yml` and `release.yml`'s `roll` job mint a token for the `stonefish-ci` GitHub App. Without these,
`auto-merge` fails on every owner PR (nothing arms, so `ci-slow` never starts and nothing merges by itself) and `roll`
fails after a release (no roll PR, master keeps the released version).

```bash
KEY=$(op read "op://homelab/GitHub App stonefish-ci/credential")
printf '%s\n' "$KEY" | openssl rsa -check -noout        # must print "RSA key ok"
gh variable set APP_ID --body 3057899 --repo "$R"
printf '%s\n' "$KEY" | gh secret set APP_PRIVATE_KEY --repo "$R"
unset KEY
```

The App is installed on all repositories (KB, as of 2026-09-08). Check: Settings → GitHub Apps on the repo (or
github.com/settings/installations) lists `stonefish-ci`. A `Failed to create token … Not Found` in a run means it is not
installed on this repo; 401 means a bad key.

## 2. Repo settings (before the migration PR)

Merge commits only (`ci-slow` tests the tree a merge commit gets; a squash or rebase would land a different commit
shape), delete the branch on merge, allow auto-merge (without it `gh pr merge --auto` is refused and nothing merges by
itself):

```bash
gh api -X PATCH "repos/$R" \
  -F allow_merge_commit=true -F allow_squash_merge=false -F allow_rebase_merge=false \
  -F allow_auto_merge=true -F delete_branch_on_merge=true
```

UI: Settings → General → Pull Requests.

## 3. Release tags and the `release` environment (before the migration PR)

Only the owner may create, move or delete a `v*` tag. Without it any writer (or the workflow token, or the App)
could create a release tag; the workflow's sender check still refuses a release published by anyone else, but the
tag itself would be unprotected.

```bash
gh api -X POST "repos/$R/rulesets" --input - <<'EOF'
{"name":"release-tags","target":"tag","enforcement":"active",
 "conditions":{"ref_name":{"include":["refs/tags/v*"],"exclude":[]}},
 "rules":[{"type":"creation"},{"type":"update"},{"type":"deletion"},{"type":"non_fast_forward"}],
 "bypass_actors":[{"actor_id":5,"actor_type":"RepositoryRole","bypass_mode":"always"}]}
EOF
```

The `release` environment admits only `v*` tags, so the jobs that attach archives (`binaries`) and attest them
(`attest`) cannot run from a branch. Without the environment GitHub creates it on first use with no policy (any ref).

```bash
gh api -X PUT "repos/$R/environments/release" \
  -F 'deployment_branch_policy[protected_branches]=false' \
  -F 'deployment_branch_policy[custom_branch_policies]=true'
gh api -X POST "repos/$R/environments/release/deployment-branch-policies" -f name='v*' -f type=tag
gh api "repos/$R/environments/release/deployment-branch-policies"   # expect one policy: v*, type tag
```

UI: Settings → Rules → Rulesets (tag ruleset); Settings → Environments → New environment `release` → Deployment
branches and tags → Selected → Add tag rule `v*`.

## 4. Bootstrap ruleset: `master` requires `ci-fast` only (before the migration PR)

`ci-slow` is a status posted by `slow.yml` **run from master**, and master has no `slow.yml` until the migration PR
lands, so the migration PR can only be required to pass `ci-fast`. This ruleset also turns on "PR required": from here
on nobody pushes to master directly.

```bash
gh api -X POST "repos/$R/rulesets" --input - <<'EOF'
{"name":"master","target":"branch","enforcement":"active",
 "conditions":{"ref_name":{"include":["refs/heads/master"],"exclude":[]}},
 "rules":[
  {"type":"pull_request","parameters":{"required_approving_review_count":0,
    "dismiss_stale_reviews_on_push":false,"required_reviewers":[],
    "require_code_owner_review":false,"require_last_push_approval":false,
    "required_review_thread_resolution":false,"allowed_merge_methods":["merge"]}},
  {"type":"required_status_checks","parameters":{"strict_required_status_checks_policy":false,
    "do_not_enforce_on_create":false,
    "required_status_checks":[{"context":"ci-fast","integration_id":15368}]}},
  {"type":"deletion"},{"type":"non_fast_forward"}],
 "bypass_actors":[]}
EOF
```

`integration_id` 15368 is GitHub Actions: a `ci-fast` reported by anything else does not count.

## 5. The migration PR

```bash
git -C /data/workspace/worktrees/herdr-tools-release push -u origin release-pipeline
gh pr create --repo "$R" --base master --head release-pipeline --title "ci: pr-manual-release pipeline, installers, self-update"
```

Expect: `ci-fast` runs (the PR's own copy); `auto-merge.yml` (the PR's copy, as a `pull_request` workflow) arms it
with the App; there is no `ci-slow` yet; it merges once `ci-fast` is green. Its merge commit runs `master.yml` in mode
`fallback` (no `ci-slow` named its tree): both test tiers and all six builds on the commit, then the
`herdr-tools-sha-<commit>` artifact and a `verified` status.

## 6. Final ruleset: require both checks (right after the migration PR merged)

```bash
id=$(gh api "repos/$R/rulesets" --jq '.[] | select(.name == "master") | .id')
gh api -X PUT "repos/$R/rulesets/$id" --input - <<'EOF'
{"name":"master","target":"branch","enforcement":"active",
 "conditions":{"ref_name":{"include":["refs/heads/master"],"exclude":[]}},
 "rules":[
  {"type":"pull_request","parameters":{"required_approving_review_count":0,
    "dismiss_stale_reviews_on_push":false,"required_reviewers":[],
    "require_code_owner_review":false,"require_last_push_approval":false,
    "required_review_thread_resolution":false,"allowed_merge_methods":["merge"]}},
  {"type":"required_status_checks","parameters":{"strict_required_status_checks_policy":false,
    "do_not_enforce_on_create":false,
    "required_status_checks":[{"context":"ci-fast","integration_id":15368},{"context":"ci-slow","integration_id":15368}]}},
  {"type":"deletion"},{"type":"non_fast_forward"}],
 "bypass_actors":[]}
EOF
```

Without it a PR merges on `ci-fast` alone and its tree is only tested after the merge (the fallback).

## 7. Only if the repo goes public

- Set the fork-PR approval policy (KB `dev/tools/creating-a-new-repo.md`, playbook §1b) before anything else.
- Nothing else changes: `release.yml` reads the visibility on each release and starts attesting archives; the
  one-liners and `self-update` then work without a login. Releases made while private have no attestation, so
  `self-update` on a public repo refuses them unless `--skip-attestation` (the next release has one).

## How a release works, and recovery

```bash
gh release create vX.Y.Z --target <full master sha> --title vX.Y.Z --generate-notes --latest=false
```

- `X.Y.Z` = `Cargo.toml`'s version at that commit (master always names the next release; the first is `v0.6.0`).
  Target the full sha of a master commit that has `verified` (any code merge, or a docs-only commit on top of one).
  The roll commit (version-only) has no archives: releasing it fails at `check`.
- `--latest=false`: the release only becomes "latest" once `binaries` has attached every archive, so the installers
  and `self-update` never see a latest release without files. Forgetting the flag still works, with a window of a
  minute or two in which `releases/latest` names a release whose files are not there yet (the installers say so and
  ask to retry).
- `release.yml`: `check` (sender `St0nefish`, not draft or prerelease, tag `vX.Y.Z` == `Cargo.toml` at the tagged
  commit == this run's commit, on master, highest stable `v*` tag, `verified`, the commit's `herdr-tools-sha-<commit>`
  artifact with all six archives and a matching `SHA256SUMS`) → `attest` (public repo only) → `binaries` (re-checks
  highest tag, uploads the archives then `SHA256SUMS`, marks the release latest, reads it back) and `notes` (fills an
  empty body) → `roll` (the App opens and arms `release/roll-vX.Y.(Z+1)`, which lands with no build).
- **Transient failure:** `gh run rerun <run id> --failed` (every job is idempotent; `gh release upload --clobber`).
- **Broken commit:** `gh release delete vX.Y.Z --cleanup-tag --yes`, merge the fix (master still says `X.Y.Z`: `roll`
  runs only after everything shipped), release again.
- **Archives expired** (90 days after `master.yml` attached them): `gh workflow run master.yml --ref master -f
  sha=<commit>` rebuilds them from the tested tree, then re-run the release run.
- **A master commit whose run failed or was cancelled:** the same `gh workflow run master.yml ... -f sha=<commit>`.
- **A stuck `ci-slow`:** `gh workflow run slow.yml --ref master -f pr=<n>`.
- **A Dependabot PR** (weekly action bumps) is not the owner's, so nothing arms it: review, then
  `gh pr merge <n> --auto --merge`.

## What is verified, and the exercise plan

Verified locally (no GitHub): every workflow parses and passes actionlint 1.7.12 (with shellcheck); the scripts pass
shellcheck; `code-paths.sh` classifies roll/docs/code changes; `set-version.sh`; `package.sh`, `check-dist.sh` and
`install.sh`/`self-update` against a mirror of host-built archives (including an upgrade); the six release targets
type-check (clippy) and both Linux musl targets link statically with rust-lld.

**UNVERIFIED until GitHub runs it** — everything that needs Actions: the workflows themselves, the cross-run artifact
lookup (`artifact.sh`), the macOS and Windows builds and tests, `claude plugin validate` and rumdl installs in CI,
attestation, the roll PR, and `install.ps1` (not run anywhere). Prove it in this order after steps 1–6 (the KB step 10;
the template's `scripts/exercise.sh` automates the image-repo version of this and does not apply as is):

1. **Code PR** (e.g. a comment in `src/main.rs`): `ci-fast` green with the `checks` job run; then `ci-slow` pending,
   then green `passed: merge of <head> onto <base>; tree <tree>` (its run: `integration` 3 OS green, `binaries`
   built 6 targets, `bundle` uploaded `herdr-tools-tree-<tree>`); merged by `st0nefish-ci[bot]`, two parents, branch
   deleted. `master.yml` on the merge: mode `tested`, `build` found the tree artifact (no matrix jobs ran), `attach`
   uploaded `herdr-tools-sha-<merge sha>`, `verified` success. No release.
2. **Docs PR** (a README line): `ci-fast` without `checks`, `ci-slow` "no code paths"; `master.yml` mode `inherit`
   copies the parent's archives to `herdr-tools-sha-<docs commit>`, `verified` "inherits".
3. **Two code PRs at once**: the second merge's `master.yml` runs mode `fallback` (both tiers, all builds) and still
   attaches and verifies.
4. **Negative releases** (each must fail at `check`, attach nothing, open no roll PR; delete each with
   `gh release delete <tag> --cleanup-tag --yes`): a tag that is not `Cargo.toml`'s version (`v9.9.9` at master);
   the right version at a commit lacking `verified`.
5. **Release** `v0.6.0` at the docs commit, with `--latest=false`: all jobs green (`attest` skipped while private);
   the release has six archives + `SHA256SUMS`, is marked latest; notes filled; the App's roll PR
   `release: roll version to 0.6.1` passes both checks with no build and merges; master's `Cargo.toml`, `Cargo.lock`,
   `package.json` and both plugin manifests say 0.6.1.
6. **Release the roll commit** as `v0.6.1`: fails at `check` (no archives for a version-only commit).
7. **Install from it**: on Linux, macOS and Windows run the one-liner (private: the `gh api` form) and
   `herdr-tools doctor`; then after a second release `herdr-tools self-update --check` exits 10 and `self-update --yes`
   upgrades (Windows: run it while `herdr-tools watch` is running, then again to see `herdr-tools.old.exe` cleaned).
