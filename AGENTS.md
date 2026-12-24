# herdr-tools

One Rust binary, `hrdr` (`src/`): the Claude Code and Copilot CLI hook handlers, the stuck watcher, the
installer, the doctor, the upstream check and `agent` (spawn/tell/read/ls/wait/approve/deny/close: a session's parent, children and
peers by role, `tell parent|child <name>|peer <id>`; the `agent` skill in `plugins/herdr/skills/` and `plugins/herdr-copilot/skills/` points sessions at it). Around
it: Herdr app mods (JavaScript, `agents-bg/`, `picker-names/`, `new-menu-keys/`, `sidebar-all/`), the pi extension (TypeScript, `pi/`), and two plugins
that hold only manifests (plus the `agent` skill file in each) whose hooks run `hrdr` from PATH:
`herdr` for Claude Code (`plugins/herdr`) and `herdr-copilot` for Copilot CLI (`plugins/herdr-copilot`). Marketplace
`herdr-tools`, with both manifests: `.claude-plugin/marketplace.json` (Claude) and `.github/plugin/marketplace.json`
(Copilot).

Two sidebar modes, both installed as mods and chosen per layout: the split one (`agents-bg`, `install --clone-layout <n>`
makes `<n>-bg`) and the opt-in all-in-one one (`sidebar-all`: machines, spaces and agents in one block,
`install --all-layout <n>` makes `<n>-all`, same rewrite as `sidebar-all/layout.patch.jq`). Installing a mod never changes a
layout. Both mods are in `build.rs` ROOTS; `check-upstream` reads each folder's `origin.json` top entry and its `also` entries.

## Workflow

- Default branch `master`, protected: never push to it. Work on a branch (a git worktree keeps the main checkout
  clean), push it, open a PR against `master`. Edit files in place: no `.bak`/`.orig` copies. Read history with
  `git log --first-parent` (merge commits only).
- **Minimize the PR count, never maximize it.** Every PR is a full CI pass and a review. One unit of work is one PR,
  even when it spans several areas (code, CI, docs, licence): split it into separate COMMITS, one per workstream, on
  one branch. Parallel agents or workstreams each work on their own branch only to avoid editing the same files at once;
  merge those branches into one integration branch first, then open a single PR from it. Open a second PR only when the
  work really cannot land together (for example one half must be live elsewhere before the other merges).
- Required checks: `ci-fast` (lint always; fmt, clippy for the host and all six release targets, `cargo test` and cargo
  deny when a code path changed, see `.github/scripts/code-paths.sh`) and `ci-slow` (the PR merged onto master, tested on
  Linux, macOS and Windows and built for the six release targets, smoke-tested and packed by
  `.github/scripts/package.sh`). `ci-slow` runs once a maintainer arms the PR's merge; never arm or merge a PR yourself
  unless you are the maintainer. A fork's PR gets no CI until a maintainer has reviewed it: run `./test.sh` locally and
  report what it said (see `CONTRIBUTING.md`).
- Runners: every Linux job is `runs-on: self-hosted` (the maintainer's ephemeral runners: only `actions/cache`
  survives between jobs). The only GitHub-hosted jobs are `build-binaries.yml` `native` (`macos-latest`,
  `windows-latest`). `.github/scripts/check-runners.sh` enforces it; never add a GitHub-hosted job. Self-hosted jobs
  install what the image lacks: Rust via `.github/actions/rust` (pin from `rust-toolchain.toml`), tools via
  `.github/actions/ci-tools` (pins in `.github/scripts/ci-tools.sh`). Only `master.yml` writes caches.
- **Releasing is the maintainer's act**, never a merge or a version change:
  `gh release create vX.Y.Z --target <full master sha> --title vX.Y.Z --generate-notes --latest=false`.
  `release.yml` never builds: it promotes the archives `master.yml` attached to that commit (`herdr-tools-sha-<commit>`)
  and `SHA256SUMS`, attests them when the repo is public, marks the release latest, then opens the roll PR that moves
  master to the next version. Maintainer setup: `docs/release-setup.md`.
- **Names:** the command is `hrdr`; the project, repo, crate, marketplace, release archives, `HERDR_TOOLS_*` variables and
  state/config folders are `herdr-tools`. Up to v0.6.4 the command was `herdr-tools` too, and those installs update
  themselves with their own old code, so every archive also holds the program under that name (`src/legacy.rs`,
  `.github/scripts/package.sh`): do not change the archive names or drop that entry.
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
  hrdr`. `installer` runs `install.sh` end to end against fixtures; `install.ps1` has no automated test (no
  PowerShell here): review it by hand for 5.1 and 7.
- Dependencies: `cargo deny check` and `cargo audit` must pass; keep the list short (`serde_json`, `sha2`, `libc`). No
  HTTP client crate: `self-update` shells out to `gh`/`curl`/`tar` through `proc`.
- Other platforms: `cargo clippy --target <triple> --all-targets -- -D warnings` for the six release targets (rustup
  targets only, no system packages). The Windows test suites: `scripts/test-windows.sh` (all, or a
  cargo selection such as `--test agent`). It cross-builds with mingw and runs them under Wine in a Docker container.
  **Never run `wine` on the host**, not even for a quick check: its windows and dialogs open on the user's desktop.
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
- Clones keep their shipped base in `<folder>/upstream/` (`origin.json`); `hrdr check-upstream --source .` says
  when to re-merge. Never reformat a clone: keep its diff against the base minimal.
- Licence: herdr-tools's own code is MIT (`LICENSE`); the four mod folders derive from Herdr's Apache-2.0 shipped mods
  (`LICENSE-APACHE`, `THIRD-PARTY-NOTICES.md`). A clone file that differs from its base starts with a one-line
  "Modified from ... of Herdr's shipped `<mod>` mod" comment (keep it when re-merging); `upstream/` copies stay byte
  for byte as shipped. A new clone gets a row in `THIRD-PARTY-NOTICES.md`.
