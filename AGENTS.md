# herdr-tools

One Rust binary, `herdr-tools` (`src/`): the Claude Code and Copilot CLI hook handlers, the stuck watcher, the
installer, the doctor, the upstream check and `agent` (spawn/tell/read/ls/wait/close: a session's parent, children and
peers by role, `tell parent|child <name>|peer <id>`; the `agent` skill in `plugins/herdr/skills/` and `plugins/herdr-copilot/skills/` points sessions at it). Around
it: Herdr app mods (JavaScript, `agents-bg/`, `picker-names/`, `new-menu-keys/`, `sidebar-all/`), the pi extension (TypeScript, `pi/`), and two plugins
that hold only manifests (plus the `agent` skill file in each) whose hooks run `herdr-tools` from PATH:
`herdr` for Claude Code (`plugins/herdr`) and `herdr-copilot` for Copilot CLI (`plugins/herdr-copilot`). Marketplace
`herdr-tools`, with both manifests: `.claude-plugin/marketplace.json` (Claude) and `.github/plugin/marketplace.json`
(Copilot).

Two sidebar modes, both installed as mods and chosen per layout: the split one (`agents-bg`, `install --clone-layout <n>`
makes `<n>-bg`) and the opt-in all-in-one one (`sidebar-all`: machines, spaces and agents in one block,
`install --all-layout <n>` makes `<n>-all`, same rewrite as `sidebar-all/layout.patch.jq`). Installing a mod never changes a
layout. Both mods are in `build.rs` ROOTS; `check-upstream` reads each folder's `origin.json` top entry and its `also` entries.

## Workflow (pr-manual-release)

The repo follows the owner's `pr-manual-release` pattern (KB `dev/tools/repo-workflow-patterns.md`; copied from
`St0nefish/template-pr-manual-release`). One-time GitHub setup and the exercise plan: `docs/release-setup.md`.

- Default branch `master`, protected: never push to it. Work in a worktree under
  `/data/workspace/worktrees/herdr-tools-<branch>` (never edit in the primary checkout), push the branch, open a PR. The
  required checks are `ci-fast`, `ci-slow` and `pr-gate/approval`. Nothing arms a PR on open: arm your own with
  `gh pr merge <n> --auto --merge`, and it merges (merge commit) when all three are green. pr-gate (`St0nefish/pr-gate`)
  passes owner PRs at once; other PRs need the owner's APPROVE or arm after the last push; bot PRs
  (`st0nefish-hermes[bot]`, `dependabot[bot]`) pass on the reviewer App's APPROVE of the head (`agent-review` label);
  CI App roll PRs pass and arm themselves; `dependabot-arm.yml` arms Dependabot PRs every 15 minutes. Read
  history with `git log --first-parent`. Edit files in place: no `.bak`/`.orig` copies.
- `ci-fast` (`ci-fast.yml`): lint always; fmt, clippy (host and all six release targets), `cargo test`, cargo deny when
  a code path changed (`.github/scripts/code-paths.sh`). `ci-slow` (status from `slow.yml`, run from master once the PR
  is armed and `ci-fast` passed): tests on Linux, macOS, Windows and the six release builds of the PR merged onto
  master, smoke-tested and packed (`build-binaries.yml`, `.github/scripts/package.sh`). Re-test a head: `gh run rerun
  <id> --failed` (keeps the paid jobs that passed), or `gh workflow run slow.yml --ref master -f pr=<n>`.
- Runners: every job is `runs-on: self-hosted` (the owner's ephemeral Linux runners on atlas, one fresh container per
  job: only `actions/cache` survives; three runners, `herdr-tools-1`..`3`, shared with other repos) except
  `build-binaries.yml` `native` (`macos-latest`, `windows-latest`: paid minutes, one job per OS per untested tree).
  `hosted-watch.yml` runs here for the whole account: every 10 minutes it cancels and reports hosted Linux jobs in any
  repository (KB `dev/tools/no-hosted-linux.md`).
  `.github/scripts/check-runners.sh` enforces it; never add a GitHub-hosted job without the
  owner's say. Self-hosted jobs install what the image lacks: Rust via `.github/actions/rust` (pin from
  `rust-toolchain.toml`, installed by rustup each run, not cached), tools via `.github/actions/ci-tools` (pins in `.github/scripts/ci-tools.sh`). Only
  `master.yml` writes caches (`slow.yml` runs on the master ref but builds merged PR code: the cache-save conditions
  require `github.workflow != 'CI slow'`).
- **Releasing is the owner's act**, never a merge or a version change:
  `gh release create vX.Y.Z --target <full master sha> --title vX.Y.Z --generate-notes --latest=false`.
  `release.yml` never builds: it promotes the archives `master.yml` attached to that commit (`herdr-tools-sha-<commit>`)
  and `SHA256SUMS`, attests them when the repo is public, marks the release latest, then the App opens the roll PR.
- **Version rule:** `Cargo.toml` is the single source; on master it names the NEXT release. Change it only with
  `scripts/set-version.sh` (it moves `Cargo.lock`, `package.json` and both plugin manifests too; `tests/manifests.rs`
  checks). The roll PR does `patch` after each release; a minor or major bump is `scripts/set-version.sh minor` by hand
  in the PR that needs it. The Rust version lives only in `rust-toolchain.toml` (`Cargo.toml` `rust-version` = its
  major.minor; `check-rust-pin.sh`).
- `./test.sh` before committing: `cargo fmt --check`, `cargo clippy --all-targets -- -D warnings`, `cargo test`,
  `scripts/set-version.sh --check`, the Rust-pin check, then cargo deny, node (the mod and pi tests only; skipped
  without node), shellcheck (all repo scripts), actionlint, rumdl, `claude plugin validate .`, `herdr-app check` on all four
  mods, and the upstream check (a warning). One suite: `cargo test --test <name>` (`agent`, `bg_report`, `child_blocked`,
  `child_done`, `copilot`, `doctor`, `install`, `installer`, `manifests`, `self_update`, `session_context`,
  `stuck_watch`); unit tests: `cargo test --bin
  herdr-tools`. `installer` runs `install.sh` end to end against fixtures; `install.ps1` has no automated test (no
  PowerShell here): review it by hand for 5.1 and 7.
- Dependencies: `cargo deny check` and `cargo audit` must pass; keep the list short (`serde_json`, `sha2`, `libc`). No
  HTTP client crate: `self-update` shells out to `gh`/`curl`/`tar` through `proc`.
- Other platforms: `cargo clippy --target <triple> --all-targets -- -D warnings` for the six release targets (rustup
  targets only, no system packages). The Windows test suites run under Wine: build with
  `CARGO_TARGET_X86_64_PC_WINDOWS_GNU_LINKER=x86_64-w64-mingw32-gcc cargo test --target x86_64-pc-windows-gnu
  --no-run` plus `cargo build --target x86_64-pc-windows-gnu --example stub`, then run each test `.exe` with `wine`
  and a `WINEPREFIX` in a scratch folder.
- Every test must fail when the code it covers is broken: when adding one, break the code once and watch it fail.

## Code rules

- No runtime dependencies: the binary must run on a machine with no Node, Python, bash or jq. No async runtime.
- Never a shell: `std::process::Command` with argument vectors, a timeout on every call (`proc::run`), no console
  window on Windows. Programs are found on PATH (with PATHEXT on Windows); a `.cmd`/`.bat` runs only through the
  validated `cmd /c` line in `proc`, anything else is refused. Detached workers via `proc::spawn_detached`.
- Paths: per-OS logic takes an injected `Platform` (`env.rs`, `paths.rs`) so all three OSes are unit-tested on any
  host; the env overrides (`HERDR_APP_HOME`, `COPILOT_HOME`, `PI_CODING_AGENT_DIR`, `XDG_*`) work everywhere.
- Hooks never fail the session: exit 0, no output (one exception: `hook session-context` and Copilot `sessionStart`
  print their one `additionalContext` JSON object, and only inside herdr), a panic is caught, validate `HC_TERMINAL_ID`
  before any `hc` call, never type into a terminal that has no agent status.
- Plugins hold no code and no symlinks (they are copied into caches); the mod, key, pi and upstream files are built
  into the binary by `build.rs`.
- Tests: `tests/common/mod.rs` builds scratch worlds under `target/tmp` and a stub program (`examples/stub.rs`) linked
  as `hc`, `claude`, `copilot`, `herdr-app`, `pi` and a notifier; never the real terminals or the user's config. Live
  checks: `docs/live-check.md`.

## Herdr

- Read `~/.config/herdr-app/AGENTS.md` before writing any mod; never edit its `.d.ts` files.
- Test a mod with `herdr-app check`; opening overlays in the user's live window interrupts them, so ask first.
- Never switch the user's active layout or touch their settings.json/keys.json.
- The `bg` label schema in `plugins/herdr/README.md` is a contract with `agents-bg`: change both together.
- Clones keep their shipped base in `<folder>/upstream/` (`origin.json`); `herdr-tools check-upstream --source .` says
  when to re-merge. Never reformat a clone: keep its diff against the base minimal.
