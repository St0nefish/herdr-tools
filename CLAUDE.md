# herdr-kit

One Rust binary, `herdr-kit` (`src/`): the Claude Code and Copilot CLI hook handlers, the stuck watcher, the
installer, the doctor and the upstream check. Around it: Herdr app mods (JavaScript, `agents-bg/`, `picker-names/`),
the pi extension (TypeScript, `pi/`), and two plugins that hold only manifests whose hooks run `herdr-kit` from PATH:
`herdr` for Claude Code (`plugins/herdr`) and `herdr-copilot` for Copilot CLI (`plugins/herdr-copilot`). Marketplace
`herdr-kit`, with both manifests: `.claude-plugin/marketplace.json` (Claude) and `.github/plugin/marketplace.json`
(Copilot).

## Workflow

- Default branch `master`. Work in worktrees under `/data/workspace/worktrees/herdr-kit-<branch>`; never edit in the
  primary checkout. Edit files in place: no `.bak`/`.orig` copies.
- `./test.sh` before committing: `cargo fmt --check`, `cargo clippy --all-targets -- -D warnings`, `cargo test`, then
  node (the mod and pi tests only; skipped without node), shellcheck, rumdl, `claude plugin validate .`, `herdr-app
  check` on both mods, and the upstream check (a warning). One suite: `cargo test --test <name>` (`bg_report`,
  `child_done`, `copilot`, `stuck_watch`, `install`, `doctor`, `manifests`); unit tests: `cargo test --bin herdr-kit`.
- Dependencies: `cargo deny check` and `cargo audit` must pass; keep the list short (`serde_json`, `sha2`, `libc`).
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
- Hooks never fail the session: exit 0, no output, a panic is caught, validate `HC_TERMINAL_ID` before any `hc` call,
  never type into a terminal that has no agent status.
- Plugins hold no code and no symlinks (they are copied into caches); the mod, key, pi and upstream files are built
  into the binary by `build.rs`.
- Tests: `tests/common/mod.rs` builds scratch worlds under `target/tmp` and a stub program (`examples/stub.rs`) linked
  as `hc`, `claude`, `copilot`, `herdr-app`, `pi` and a notifier; never the real terminals or the user's config. Live
  checks: `docs/live-check.md`.
- Bump the version in `Cargo.toml`, both plugin manifests and `package.json` together (`tests/manifests.rs` checks).

## Herdr

- Read `~/.config/herdr-app/AGENTS.md` before writing any mod; never edit its `.d.ts` files.
- Test a mod with `herdr-app check`; opening overlays in the user's live window interrupts them, so ask first.
- Never switch the user's active layout or touch their settings.json/keys.json.
- The `bg` label schema in `plugins/herdr/README.md` is a contract with `agents-bg`: change both together.
- Clones keep their shipped base in `<folder>/upstream/` (`origin.json`); `herdr-kit check-upstream --source .` says
  when to re-merge. Never reformat a clone: keep its diff against the base minimal.
