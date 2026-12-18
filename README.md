# herdr-kit

Personal [Herdr](https://herdr.dev) tooling: mods, the Claude Code plugin that feeds them, a stuck-session watcher and a `pi` extension.
One folder per mod, each laid out like the app home
(`~/.config/herdr-app`), so a folder's `mods/<name>/` copies straight into it.

| Folder | What it is |
| ------ | ---------- |
| `picker-names/` | The ctrl-p "go to a tab" popup, with rows named like the tab bar (a clone of the shipped `picker`). |
| `agents-bg/` | The Agents sidebar plus background work (shells, monitors, subagents, crons) shown under their agent. Needs the `herdr` plugin (`plugins/herdr`, in this repo) to fill the `bg` label. |
| `plugins/herdr/` | The Claude Code plugin (below) and the stuck-session watcher. |
| `pi/` | Extension for the `pi` coding agent: parent alert and a long-run `bg` label. |

## Conventions

- Herdr overwrites shipped mods on start: never edit them. Clone (`mod.clone`) and keep the clone here.
- Each mod folder holds `mods/<name>/{main.js,mod.json}`, an optional `keys.json` to merge, a `RECIPE.md`
  (the brief to rebuild it from scratch) and a `preview.png`. Generated `gpui-kit.d.ts`, `jsconfig.json` are ignored.
- Check a mod with `herdr-app check <mods/name folder>` before calling it done.
- To publish: public GitHub repo with the topic `herdr-mod` (see the installed `~/.config/herdr-app/AGENTS.md`).
- Install: `cp -r <folder>/mods/<name> ~/.config/herdr-app/mods/` (saving a file reloads the mod live).

## Claude Code plugin

`plugins/herdr` is a Claude Code plugin (marketplace `herdr-kit`): Stop/SubagentStop hooks write a `bg` label on the
session's herdr-core terminal, SessionEnd removes it. The label schema is the contract with `agents-bg`; see
`plugins/herdr/README.md`. Change both sides in the same commit and bump `v` on schema changes.

    claude plugin marketplace add St0nefish/herdr-kit
    claude plugin install herdr@herdr-kit

Then `/reload-plugins` in running sessions.

## Checks

`./test.sh` runs shellcheck, the hook, watcher and pi extension tests and JSON validation. `herdr-app check <mod folder>` for mods.
