# Third-party notices

herdr-tools's own code is under the MIT licence (`LICENSE`). The four Herdr app mods in this repository are cut from
mods that ship with the Herdr app, and they are distributed under the Apache License 2.0 (`LICENSE-APACHE`, the
licence text exactly as Herdr ships it). The `herdr-tools` binary embeds these mods (`build.rs`), so release
archives carry this file and `LICENSE-APACHE` next to `LICENSE`.

## Herdr app mods

- Upstream: Herdr app, <https://github.com/herdrdev/herdr-app> (shipped mods under `defaults/mods/`), <https://herdr.dev>
- Licence: Apache-2.0 (the upstream `LICENSE` file and the `license` field of its `Cargo.toml` workspace)
- Copyright notice: the upstream `LICENSE` carries none (only the licence's blank appendix template), the shipped mod
  files carry none, and there is no upstream `NOTICE` file. The copyright is the Herdr authors'.

| Folder (Apache-2.0) | Cut from (Herdr app `defaults/mods/`) | Modified copies | Unmodified copies |
| ------------------- | ------------------------------------- | --------------- | ----------------- |
| `agents-bg/` | `agents/main.js` | `mods/agents-bg/main.js` | |
| `sidebar-all/` | `sheet-side/spaces.js`, `sheet-side/sidebar.js`, `agents/main.js` | `mods/sidebar-all/spaces.js`, `mods/sidebar-all/agents.js` | `mods/sidebar-all/sidebar.js` |
| `picker-names/` | `picker/main.js`, `picker/mod.json` | `mods/picker-names/main.js` | `mods/picker-names/mod.json` |
| `new-menu-keys/` | `new-menu/main.js`, `new-menu/mod.json` | `mods/new-menu-keys/main.js` | `mods/new-menu-keys/mod.json` |

Each modified copy starts with a "Modified from Herdr's shipped ... mod" comment. `<folder>/upstream/` holds the
unmodified upstream files, byte for byte as Herdr shipped them (Herdr app version in `<folder>/upstream/origin.json`),
so `herdr-tools check-upstream` can tell when to re-merge; they carry no added notice on purpose. The other files in
these four folders (the mods' other scripts, icons, the other `mod.json` files, `keys.json`, READMEs and recipes) are
herdr-tools additions; none matches a file of Herdr's `defaults/` byte for byte. They are distributed under Apache-2.0
with the rest of their folder.

At run time the mods also draw a few icons from Herdr's installed `workspace-chrome` mod by path (listed under
`assets` in each `origin.json`); those files are not copied into this repository.
