# herdr-mods

Personal [Herdr](https://herdr.dev) mods. One folder per mod, each laid out like the app home
(`~/.config/herdr-app`), so a folder's `mods/<name>/` copies straight into it.

| Folder | What it is |
| ------ | ---------- |
| `picker-names/` | The ctrl-p "go to a tab" popup, with rows named like the tab bar (a clone of the shipped `picker`). |
| `agents-bg/` | The Agents sidebar plus background work (shells, monitors, subagents, crons) shown under their agent. Needs the `herdr` Claude Code plugin from agent-toolkit to fill the `bg` label. |

## Conventions

- Herdr overwrites shipped mods on start: never edit them. Clone (`mod.clone`) and keep the clone here.
- Each mod folder holds `mods/<name>/{main.js,mod.json}`, an optional `keys.json` to merge, a `RECIPE.md`
  (the brief to rebuild it from scratch) and a `preview.png`. Generated `gpui-kit.d.ts`, `jsconfig.json` are ignored.
- Check a mod with `herdr-app check <mods/name folder>` before calling it done.
- To publish: public GitHub repo with the topic `herdr-mod` (see the installed `~/.config/herdr-app/AGENTS.md`).
- Install: `cp -r <folder>/mods/<name> ~/.config/herdr-app/mods/` (saving a file reloads the mod live).
