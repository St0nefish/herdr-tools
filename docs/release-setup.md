# Release pipeline: maintainer setup

What a repository needs so this repo's workflows can test, build and release it: the self-hosted runners, a GitHub
App, the repo settings, two rulesets and one environment. Contributors need none of this (see `CONTRIBUTING.md`); a
fork that only sends pull requests needs none of it either. It is for a maintainer, or for someone running their own
copy of the pipeline.

The commands assume `gh` logged in as the repository owner with the `repo` and `workflow` scopes, and:

```bash
R=<owner>/<repo>            # e.g. acme/herdr-tools
```

A copy under another name must also change what names this repository: `Cargo.toml` `repository` (the workflows
build and release nothing while it names another repo, see `.github/scripts/crate-meta.sh`), the owner checks in
`release.yml` (`RELEASE_SENDERS`) and `slow.yml`, and `DEFAULT_SOURCE` in `install.sh`, `install.ps1` and
`src/tools.rs`.

## 1. Self-hosted runners

Every Linux job runs on `runs-on: self-hosted`; `.github/scripts/check-runners.sh` (in `./test.sh` and `ci-fast`)
fails any GitHub-hosted Linux label. The only GitHub-hosted jobs are `build-binaries.yml` `native`: one
`macos-latest` and one `windows-latest` job that run the test suite and build the four `apple-darwin`/`windows-msvc`
release targets, only for a tree with a code change that has no archives yet.

Register runners to the repository (Settings → Actions → Runners) before the first PR: until one is online every
self-hosted job queues, and GitHub cancels a job that waited 24 hours. Recommended:

- **Ephemeral** (one job per fresh container or VM): the workflows assume nothing survives a job but `actions/cache`.
- **Three runners** (`slow.yml` fans out to several jobs next to other PRs' `ci-fast`; with fewer, jobs queue), about
  2 CPUs and 16 GB each.
- An image with git, gh, jq, curl, zstd, zip/unzip, a C toolchain, node and python3. Rust and the lint tools are
  installed by each job (`.github/actions/rust`, `.github/actions/ci-tools`, pins in `rust-toolchain.toml` and
  `.github/scripts/ci-tools.sh`).
- **Isolated from anything you care about.** A runner executes the code of every PR it runs: give it no network reach
  beyond what CI needs (GitHub, crates.io, the tool downloads) and no credentials of its own.

Check: `gh api "repos/$R/actions/runners" --jq '.runners[] | "\(.name) \(.status)"'` lists them `online`.

## 2. A GitHub App for the roll PR

After a release, `release.yml` `roll` opens and arms the PR that moves master to the next version, as a GitHub App
(a PR opened with the workflow token would not trigger CI). `dependabot-arm.yml` uses the same App to arm Dependabot
PRs. Without it, `roll` fails after a release and master keeps the released version.

Create an App (Settings → Developer settings → GitHub Apps) with repository permissions **Contents: read and write**
and **Pull requests: read and write**, install it on this repository only, and generate a private key. Then:

```bash
gh variable set APP_ID --body <app id> --repo "$R"
gh secret set APP_PRIVATE_KEY --env release --repo "$R" <path/to/app-private-key.pem
```

Keep the key in your password manager, not on disk. A `Failed to create token … Not Found` in a run means the App is
not installed on the repo; 401 means a bad key.

## 3. Repo settings

Merge commits only (`ci-slow` tests the tree a merge commit gets; a squash or rebase lands a different commit), delete
the branch on merge, allow auto-merge:

```bash
gh api -X PATCH "repos/$R" \
  -F allow_merge_commit=true -F allow_squash_merge=false -F allow_rebase_merge=false \
  -F allow_auto_merge=true -F delete_branch_on_merge=true
```

For a public repository, also set Settings → Actions → General → "Approval for running fork pull request workflows
from contributors" to **all external contributors**, and never approve a fork's workflow run you have not read: on
`pull_request` a fork's PR runs its own copy of the workflow files, so that approval, not any `if:` in a workflow, is
what keeps fork code off the self-hosted runners. This setting cannot be read or set while the repository is private:
stop the runners before making a repository public, set it right after, then start them again.

```bash
gh api -X PUT "repos/$R/actions/permissions/fork-pr-contributor-approval" -f approval_policy=all_external_contributors
```

## 4. Release tags and the `release` environment

Only the owner may create, move or delete a `v*` tag (the workflow's sender check refuses anyone else's release, but
the tag itself needs the ruleset):

```bash
gh api -X POST "repos/$R/rulesets" --input - <<'EOF'
{"name":"release-tags","target":"tag","enforcement":"active",
 "conditions":{"ref_name":{"include":["refs/tags/v*"],"exclude":[]}},
 "rules":[{"type":"creation"},{"type":"update"},{"type":"deletion"},{"type":"non_fast_forward"}],
 "bypass_actors":[{"actor_id":5,"actor_type":"RepositoryRole","bypass_mode":"always"}]}
EOF
```

The `release` environment holds the App key and admits only `v*` tags and `master`, so no job from a feature branch
can read it:

```bash
gh api -X PUT "repos/$R/environments/release" \
  -F 'deployment_branch_policy[protected_branches]=false' \
  -F 'deployment_branch_policy[custom_branch_policies]=true'
gh api -X POST "repos/$R/environments/release/deployment-branch-policies" -f name='v*' -f type=tag
gh api -X POST "repos/$R/environments/release/deployment-branch-policies" -f name='master' -f type=branch
```

## 5. The `master` ruleset

PR required, merge commits only, and the required checks. `integration_id` 15368 is GitHub Actions: a status with the
same name from anything else does not count.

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
    "required_status_checks":[{"context":"ci-fast","integration_id":15368},{"context":"ci-slow","integration_id":15368}]}},
  {"type":"deletion"},{"type":"non_fast_forward"}],
 "bypass_actors":[]}
EOF
```

`ci-slow` is posted by `slow.yml` run from master: on a new repository whose master has no `slow.yml` yet, require
only `ci-fast` until the PR that adds the workflows has merged, then add `ci-slow`. You may add your own approval
check (a required review, or a status from an approval App) to the list.

## How a release works, and recovery

```bash
gh release create vX.Y.Z --target <full master sha> --title vX.Y.Z --generate-notes --latest=false
```

- `X.Y.Z` = `Cargo.toml`'s version at that commit (master always names the next release). Target the full sha of a
  master commit with a `verified` status (any code merge, or a docs-only commit on top of one). The roll commit
  (version-only) has no archives: releasing it fails at `check`.
- `--latest=false`: the release becomes "latest" only once every archive is attached, so the installers and
  `self-update` never see a latest release without files.
- `release.yml`: `check` (sender, tag == `Cargo.toml` at the tagged commit, on master, highest stable `v*` tag,
  `verified`, the commit's archives and a matching `SHA256SUMS`) → `attest` (public repository only) → `binaries`
  (uploads the archives then `SHA256SUMS`, marks the release latest) and `notes` (fills an empty body) → `roll` (the
  App opens and arms `release/roll-vX.Y.(Z+1)`).
- **Transient failure:** `gh run rerun <run id> --failed` (every job is idempotent).
- **Broken commit:** `gh release delete vX.Y.Z --cleanup-tag --yes`, merge the fix (master still says `X.Y.Z`:
  `roll` runs only after everything shipped), release again.
- **Archives expired** (90 days after `master.yml` attached them), or a master commit whose run failed or was
  cancelled: `gh workflow run master.yml --ref master -f sha=<commit>`, then re-run the release run.
- **A stuck `ci-slow`:** `gh workflow run slow.yml --ref master -f pr=<n>`.

Releases made while a repository was private carry no attestation (GitHub's Free plan attests public repositories
only), so `self-update` on a public repository refuses them unless `--skip-attestation`.

Before a release, run `docs/live-check.md`.
