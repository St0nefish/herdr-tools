# herdr-kit

Herdr app mods (JavaScript), the `herdr` Claude Code plugin (`plugins/herdr`), the `herdr-copilot` Copilot CLI plugin
(`plugins/herdr-copilot`), a pi extension (`pi/`), and `tools/` (installer, doctor, upstream check). Marketplace
`herdr-kit`, with both manifests: `.claude-plugin/marketplace.json` (Claude) and `.github/plugin/marketplace.json`
(Copilot).

## Workflow

- Default branch `master`. Work in worktrees under `/data/workspace/worktrees/herdr-kit-<branch>`; never edit in the
  primary checkout. Edit files in place: no `.bak`/`.orig` copies.
- `./test.sh` before committing: every node:test suite (`node --test tests/*.test.mjs`), shellcheck on the `.sh`
  wrappers, JSON validation, upstream drift. One suite: `node --test tests/<name>.test.mjs`. Also `rumdl check .`,
  `claude plugin validate .`, and `herdr-app check <mod folder>` for each mod.
- Every test must fail when the code it covers is broken: when adding one, break the code once and watch it fail.

## Code rules

- Node >= 20, ES modules (`.mjs`), no npm dependencies. Never a shell: `execFile`/`spawn` with argv arrays, a timeout
  on every call, `windowsHide`. Run scripts as `node <file>`, never by exec bit. `os.homedir()`, not `$HOME`. No `jq`,
  `setsid`, `timeout`, `flock` or other non-portable tools. Forward slashes in JSON manifests.
- A plugin may not reach outside its folder (it is copied into a cache). The shared hook code is
  `plugins/herdr/lib/herdr-lib.mjs`; `node tools/sync-lib.mjs` copies it into `plugins/herdr-copilot/lib/` (a test
  checks the copies match). No symlinks.
- Hooks never fail the session: exit 0, no output, validate `HC_TERMINAL_ID` before any `hc` call, never type into a
  terminal that has no agent status.
- Tests use the stub `hc` (`tests/lib/stub-hc.mjs`) and scratch homes (`tests/lib/harness.mjs`), never the real
  terminals or the user's config. Live checks: `docs/live-check.md`.
- Bump the version in both plugin manifests and `package.json` together.

## Herdr

- Read `~/.config/herdr-app/AGENTS.md` before writing any mod; never edit its `.d.ts` files.
- Test a mod with `herdr-app check`; opening overlays in the user's live window interrupts them, so ask first.
- Never switch the user's active layout or touch their settings.json/keys.json.
- The `bg` label schema in `plugins/herdr/README.md` is a contract with `agents-bg`: change both together.
- Clones keep their shipped base in `<folder>/upstream/` (`origin.json`); `node tools/check-upstream.mjs` says when to
  re-merge. Never reformat a clone: keep its diff against the base minimal.
