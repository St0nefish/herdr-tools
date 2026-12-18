# herdr-kit

[Herdr](https://herdr.dev) tooling for coding agents: a sidebar that shows each agent's background work, a parent alert
when a child session has really finished, a stuck-session watcher, and a better ctrl-p picker. Works with GitHub Copilot
CLI, Claude Code and pi. Nothing here changes Herdr's shipped files.

| Folder | What it is |
| ------ | ---------- |
| `plugins/herdr-copilot/` | Copilot CLI plugin: writes the `bg` label the sidebar reads, and tells a parent session when a child finished |
| `plugins/herdr/` | The same for Claude Code. Also holds the stuck-session watcher |
| `pi/` | Extension for the `pi` coding agent: the parent alert, and a label for runs over 10 minutes |
| `agents-bg/` | Herdr mod: the Agents sidebar plus background work (shells, monitors, subagents, crons) under each agent |
| `picker-names/` | Herdr mod: the ctrl-p "go to a tab" popup, with rows named like the tab bar |
| `tools/` | `install.mjs` (installer), `doctor.mjs` (health check), `check-upstream.mjs` (mod drift after a Herdr update) |

Everything runs on Node 20 or newer, with no npm packages and no shell scripts in the hooks: the same files on Linux,
macOS and Windows.

## Quick start

You need Herdr (the app and `hc`), Node 20+ on your PATH, `git`, and GitHub access to this private repo.

```bash
git clone https://github.com/St0nefish/herdr-kit && cd herdr-kit
node tools/install.mjs --dry-run      # what it would do, for the tools it finds on this machine
node tools/install.mjs --yes          # do it
node tools/doctor.mjs                 # check
```

`./install.sh` (Linux, macOS) and `.\install.ps1` (Windows) are the same command; they only find `node`. The installer
picks components for the tools it finds (`claude`, `copilot`, `pi`, `herdr-app`); `--only` and `--skip` change that,
`node tools/install.mjs list` shows them. Re-running it is safe: it reports what is already up to date.

### Copilot CLI only

```bash
node tools/install.mjs --only copilot-plugin,mod-agents-bg --yes
```

Or by hand: `copilot plugin marketplace add <path to the clone>` and `copilot plugin install herdr-copilot@herdr-kit`.
Then point a layout at the sidebar mod (below). Start Copilot inside a Herdr terminal; nothing else to configure.
Details and limits: `plugins/herdr-copilot/README.md`.

### Claude Code

```bash
node tools/install.mjs --only claude-plugin,mod-agents-bg --yes
```

Or by hand: `claude plugin marketplace add St0nefish/herdr-kit --scope user` and
`claude plugin install herdr@herdr-kit --scope user` (`/reload-plugins` in running sessions). Details:
`plugins/herdr/README.md`.

### pi

```bash
node tools/install.mjs --only pi-extension --yes    # or: pi install "$PWD"
```

Details: `pi/README.md`.

### The sidebar and the picker

The installer copies `agents-bg` (and `picker-names`) into your Herdr app home and runs `herdr-app check` on them. It
does not change your layout: to see the sidebar, clone your layout and point its Agents block at `agents-bg`
(`agents-bg/README.md`). `--clone-layout <your layout> --yes` does that for you, but note that Herdr switches to the new
layout when it clones one (not tested live here). For `picker-names` the installer adds `ctrl-p` to `keys.json` unless
`ctrl-p` is already bound to something else: then it changes nothing and tells you.

## What works where

| Feature | Linux | macOS | Windows |
| ------- | ----- | ----- | ------- |
| Copilot plugin: label, parent alert | Verified live (Copilot CLI 1.0.124) | Unit-tested only | Unit-tested only (its `powershell` hook command never run) |
| Claude plugin: label, parent alert | Verified live (Claude Code 2.1.352) | Unit-tested only | Unit-tested only |
| pi extension | Verified live (pi 1.10.0) | Not tested | Not tested |
| Stuck watcher | One pass verified live with real `hc` (poke, escalation, cleanup); `start` unit-tested only | Unit-tested only (`osascript` notification untested) | Unit-tested only (no notification by default; `toast` untested) |
| `agents-bg`, `picker-names` mods | Verified (`herdr-app check`, live window) | Not tested | Not tested |
| Installer, doctor | Unit-tested; dry-run on a real machine | Unit-tested with macOS paths only | Unit-tested with Windows paths only |

"Unit-tested only" means the code ran under Linux with that platform's paths and rules injected; nothing here has run
on a Mac or a Windows machine. If you use either, please run the checklist at the end and report back.

## What is on by default

| Feature | Default | Who sees what |
| ------- | ------- | ------------- |
| `bg` label (Copilot and Claude plugins; pi runs over 10 min) | On once installed | Task descriptions (as the agent wrote them; never the command line unless `HERDR_BG_SHOW_COMMAND=1`) are stored in the hc terminal registry and drawn in the sidebar: anyone who sees your screen sees them. |
| Parent alert (child finished) | On once installed, only for sessions with a parent hc terminal that is an agent | One line typed into the parent agent's prompt. Off: `HERDR_NO_CHILD_ALERT=1` in the environment the agent starts in. |
| Stuck watcher | Off; the installer never starts it unless asked (`--only watcher`) | Types a check-up prompt into child sessions with work over 30 min, at most 3 times per task; then one desktop notification naming the session (task text only with `HERDR_STUCK_NOTIFY_TEXT=1`). |
| Watcher interrupting a pi run | Off (`HERDR_STUCK_INTERRUPT=1`) | |
| Layout change, `ctrl-p` binding | Never changes a layout without `--clone-layout` and `--yes`; never replaces an existing `ctrl-p` | |

## Privacy

Data stays on the machine: labels live in herdr-core's state (`~/.local/state/herdr-core`, owner-only), including for
finished terminals until they are removed (`hc rm`). The kit's own files are a ledger per Copilot terminal, an
alert-once record, a drift marker and the install record, in the herdr-kit state folder (`~/.local/state/herdr-kit` on
Linux, `~/Library/Application Support/herdr-kit` on macOS, `%LOCALAPPDATA%\herdr-kit` on Windows). Nothing is sent over
the network except to machines you connected with `hc machine` (labels and sends to remote terminals go there). Task
descriptions are written by the agent and can quote what it was asked to do: avoid secrets in them.

## Health check

`node tools/doctor.mjs` (or `node tools/install.mjs doctor`) checks: `hc` and `herdr-app` versions and the fields the
kit reads from them, `node` on the PATH, each plugin installed and current, drift markers (an agent changed its hook
payload), installed mods against the repo and `herdr-app check`, the `ctrl-p` binding, upstream mod drift, the watcher,
the pi extension, stale labels and opt-out settings. Each line says pass, warn or fail and how to fix it; `--json` for
scripts. Exit 0 all good, 1 warnings, 2 failures.

## Uninstall

```bash
node tools/install.mjs uninstall --yes     # removes exactly what the installer recorded, nothing else
```

It runs the plugin CLIs' own uninstall, deletes the mod folders it copied (a file you changed since is kept unless
`--force`), takes out the `ctrl-p` binding only if it is still the one it added, and stops the watcher if it started it.
By hand: `claude plugin uninstall herdr@herdr-kit --scope user`, `copilot plugin uninstall herdr-copilot@herdr-kit`,
`node plugins/herdr/scripts/herdr-stuck-watch.mjs stop`, then delete `<Herdr app home>/mods/agents-bg` and
`picker-names` and the herdr-kit data, state and config folders. Point your layout's Agents block back at the shipped
mod (or switch back to your own layout and delete the clone). Labels already written (`bg`, `stuck`, `herdr.nopoke`)
stay on live terminals until the session ends; remove one with `hc label <t> bg=`.

## Upgrading

- `git pull`, then `node tools/install.mjs --update --yes`: it updates the plugins through their CLIs and re-copies
  changed mods and the pi extension. Then `node plugins/herdr/scripts/herdr-stuck-watch.mjs restart` if the watcher
  runs (a watcher from the old bash version is replaced by `start` or `restart`).
- Herdr updates rewrite the shipped `agents` and `picker` mods; the clones here do not follow. `node
  tools/check-upstream.mjs` compares each clone's recorded base (`<folder>/upstream/`) with the installed shipped mod and
  prints a `git merge-file` recipe when one changed. `agents-bg` also shows an amber "needs an update" line when a
  label schema or a Herdr field it depends on changes, and the doctor reports hook payload drift.

## Security model

- Anyone who can run `hc` as you (any of your terminals, agents, mods, or a connected machine's core) can already type
  into any of your terminals. The kit adds no new reach: it only writes labels on its own terminal and sends to its
  parent, or (watcher) to terminals whose labels show long-running work.
- No shell anywhere: every program runs from an argument list, so quotes, `%`, `^` or `$` in a value reach `hc` as
  written. Terminal ids are checked against the address charset before any `hc` call.
- Text typed into another session is cut to a plain character set; names and addresses to their hc charsets. Task
  descriptions in watcher prompts keep words, so a prompt-injected child can put about 160 characters of its own words
  in front of its parent via the escalation message. It could send the parent anything with `hc send` anyway; parents
  should treat `<hc from=...>` text as a child's report, not instructions (hc's own guidance).
- Nothing is typed into a terminal without an agent status (a plain shell would run it), nor into a blocked one.
- The watcher's settings file is parsed as `KEY=VALUE`, never run; `HERDR_STUCK_NOTIFY_CMD` names a program it runs.
- The installer writes only to the targets it lists in its plan, changes agent settings only through the agents' own
  plugin CLIs, and records what it did so uninstall removes only that.
- Mods are trusted code in Herdr: `agents-bg` runs `hc get`, `picker-names` runs `hc machine ls`; neither reaches the
  network or reads files outside the app home.

## Licence

None yet: all rights reserved by the author. Choose one (for example MIT or Apache-2.0) before sharing outside the team.

## Please test on Windows (and macOS)

Nothing here has run on Windows or macOS. If you have a few minutes, run these in a Herdr terminal (PowerShell on
Windows) from the clone and send back the output, with your OS, `node --version`, `hc --version` and the agent's version:

```text
1.  node --version                                   (20 or newer?)
2.  node tools/install.mjs list
3.  node tools/install.mjs --dry-run                 (does the plan name the right folders?)
4.  node --test tests/                               (all pass?)
5.  node tools/install.mjs --only copilot-plugin --yes   (or claude-plugin)
6.  Start the agent in a Herdr terminal and ask it: run "sleep 30" (PowerShell: "Start-Sleep 30") in the
    background, then reply done.
7.  While it waits:  hc get <its terminal> --json     (labels.bg lists one shell?)
8.  After it is done: hc get <its terminal> --json    (labels.bg gone?)
9.  Start it as a child of another agent session (hc run --bg <agent> from inside one): the parent gets one
    "finished with nothing left running" line when the child is done?
10. node tools/doctor.mjs
11. node plugins/herdr/scripts/herdr-stuck-watch.mjs start, then status, then stop
```

## Development

- Node 20+ and `rumdl` (Markdown lint); `shellcheck` for `install.sh` and `test.sh`. `./test.sh` runs every node:test
  suite (`tests/*.test.mjs`), shellcheck, JSON validation and the upstream-drift check (a warning).
- The hook library lives in `plugins/herdr/lib/` and is copied into `plugins/herdr-copilot/lib/`: edit the first, run
  `node tools/sync-lib.mjs`, and a test checks the copies match (no symlinks: plugins are copied into caches and
  Windows has none).
- Herdr overwrites shipped mods on start: never edit them. Clone (`mod.clone`), keep the clone here, and keep the exact
  shipped file it was cut from in `<folder>/upstream/` with `origin.json`, so `tools/check-upstream.mjs` can tell when to
  re-merge. Keep a clone's diff against that base small (no reformatting), or merges conflict everywhere.
- Each mod folder holds `mods/<name>/{main.js,mod.json}`, an optional `keys.json` to merge, and a `RECIPE.md` (the brief
  to rebuild it). Generated `gpui-kit.d.ts`, `jsconfig.json` are ignored. No `preview.png`: a capture shows the whole
  window, including private session text.
- The `bg` label schema (`plugins/herdr/README.md`) is a contract with `agents-bg`: change both in one commit, bump `v`.
- Bump the version in `plugins/herdr/.claude-plugin/plugin.json`, `plugins/herdr-copilot/plugin.json` and
  `package.json` together (a test checks the plugins agree); installed plugins do not update without it.
- Before a release, run `docs/live-check.md`. To publish a mod: a public GitHub repo with the topic `herdr-mod`
  (see `~/.config/herdr-app/AGENTS.md`).
