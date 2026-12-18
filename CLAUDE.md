# herdr-kit

Herdr app mods (JavaScript). Read `~/.config/herdr-app/AGENTS.md` before writing any mod; never edit its `.d.ts` files.
Default branch `master`. Work in worktrees under `/data/workspace/worktrees/herdr-kit-<branch>`.
Test a mod with `herdr-app check`; opening overlays in the user's live window interrupts them, so ask first.
Never switch the user's active layout or touch their settings.json/keys.json.

Also holds the `herdr` Claude Code plugin (`plugins/herdr`, marketplace `herdr-kit`). Run `./test.sh` before committing.
The `bg` label schema in `plugins/herdr/README.md` is a contract with `agents-bg`: change both together.
Clones keep their shipped base in `<folder>/upstream/` (`origin.json`); `node tools/check-upstream.mjs` says when to re-merge. Never reformat a clone: keep its diff against the base minimal.
