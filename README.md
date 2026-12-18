# herdr-kit

[Herdr](https://herdr.dev) tooling for coding agents: a sidebar that shows each agent's background work, a parent alert
when a child session has really finished, a stuck-session watcher, and a better ctrl-p picker. Works with GitHub Copilot
CLI, Claude Code and pi. Nothing here changes Herdr's shipped files.

Everything outside Herdr and pi is one program, `herdr-kit`: a single Rust binary with no runtime to install (no Node, no
Python, no bash, no jq). The plugins only tell the agent to run it.

| Folder | What it is |
| ------ | ---------- |
| `src/` | `herdr-kit`: the hook handlers, the stuck watcher, the installer, the doctor and the upstream check |
| `plugins/herdr-copilot/` | Copilot CLI plugin: hooks that run `herdr-kit hook copilot <event>` |
| `plugins/herdr/` | Claude Code plugin: hooks that run `herdr-kit hook bg-report` and `herdr-kit hook child-done` |
| `pi/` | Extension for the `pi` coding agent (TypeScript, runs inside pi): the parent alert, and a label for long runs |
| `agents-bg/` | Herdr mod (JavaScript, runs inside Herdr): the Agents sidebar plus background work under each agent |
| `picker-names/` | Herdr mod: the ctrl-p "go to a tab" popup, with rows named like the tab bar |

The mods and the pi extension are built into the binary, so `herdr-kit install` can put them in place without a clone.

## Quick start

You need Herdr (the app and `hc`) and the agent you use. Get `herdr-kit` onto your PATH (below), then:

```bash
herdr-kit install --dry-run     # what it would do, for the tools it finds on this machine
herdr-kit install --yes         # do it
herdr-kit doctor                # check
```

The installer picks components for the tools it finds (`claude`, `copilot`, `pi`, `herdr-app`); `--only` and `--skip`
change that, `herdr-kit list` shows them. Re-running it is safe: it reports what is already up to date.

**The hooks run `herdr-kit` from the PATH the agent starts with.** If it is not there, the hooks do nothing at all: no
label, no alert, and no error either (Claude Code 2.1.352 and Copilot CLI 1.0.129 both run on silently). `herdr-kit
doctor` fails loudly in that case.

### Get the binary

Releases carry builds for Linux (x86_64, aarch64; static), macOS (Intel, Apple silicon) and Windows (x86_64, ARM64).

| How | Command | Puts it in |
| --- | ------- | ---------- |
| Bootstrap, Linux/macOS | `sh install.sh --dry-run` (from a clone, or download the script) | `~/.local/bin` |
| Bootstrap, Windows | `powershell -ExecutionPolicy Bypass -File install.ps1 --dry-run` | `%LOCALAPPDATA%\herdr-kit\bin` |
| Cargo, from GitHub | `cargo install --git https://github.com/St0nefish/herdr-kit` | `~/.cargo/bin` |
| Cargo, from a clone | `cargo install --path .` | `~/.cargo/bin` |

The bootstrap scripts detect the OS and CPU, download that release archive, check its sha256 (a mismatch installs
nothing), put the binary in place, and then run `herdr-kit install` with the arguments you gave them (so `--dry-run`
first, then `--yes`). While the repo is private they download with `gh release download` (install the GitHub CLI and
`gh auth login` first); with no logged-in `gh` they use the public release URL, which works only once releases are
public. `HERDR_KIT_VERSION=v0.6.0` picks a release (default: the latest).

They never edit your PATH or shell profile. If the folder is not on PATH they say what to add. On Windows,
`install.ps1 -AddToPath` adds it to your user Path (never the machine Path); restart terminals and agents afterwards.
Cargo needs Rust 1.85 or newer.

### Copilot CLI only

```bash
herdr-kit install --only copilot-plugin,mod-agents-bg --yes
```

Or by hand: `copilot plugin marketplace add St0nefish/herdr-kit` and `copilot plugin install herdr-copilot@herdr-kit`.
Then point a layout at the sidebar mod (below). Start Copilot inside a Herdr terminal; nothing else to configure.
Details and limits: `plugins/herdr-copilot/README.md`.

### Claude Code

```bash
herdr-kit install --only claude-plugin,mod-agents-bg --yes
```

Or by hand: `claude plugin marketplace add St0nefish/herdr-kit --scope user` and
`claude plugin install herdr@herdr-kit --scope user` (`/reload-plugins` in running sessions). Details:
`plugins/herdr/README.md`.

### pi

```bash
herdr-kit install --only pi-extension --yes    # or, from a clone: pi install "$PWD"
```

Details: `pi/README.md`.

### The sidebar and the picker

The installer copies `agents-bg` (and `picker-names`) into your Herdr app home and runs `herdr-app check` on them. It
does not change your layout: to see the sidebar, clone your layout and point its Agents block at `agents-bg`
(`agents-bg/README.md`). `--clone-layout <your layout> --yes` does that for you, but note that Herdr switches to the new
layout when it clones one (not tested live here). For `picker-names` the installer adds `ctrl-p` to `keys.json` unless
`ctrl-p` is already bound to something else: then it changes nothing and tells you.

The Herdr app home is `HERDR_APP_HOME`, else the `Home:` line of `herdr-app --help`, else `~/.config/herdr-app` (or, on
macOS, `~/Library/Application Support/herdr-app`; on Windows `%APPDATA%\herdr-app` or `%LOCALAPPDATA%\herdr-app`) if
that folder exists. The macOS and Windows locations are guesses: if the installer says it cannot find the app home, set
`HERDR_APP_HOME`.

`--source <path to a clone>` installs the mods, the pi extension and the plugins from that clone instead of the copies
built into the binary and GitHub (for development).

## What works where

| Feature | Linux | macOS | Windows |
| ------- | ----- | ----- | ------- |
| Copilot plugin: label, parent alert | Verified live (Copilot CLI 1.0.129, Rust binary) | Unit tests compiled for macOS, not run | Test suites pass on the Windows build under Wine; its `powershell` hook command never run |
| Claude plugin: label, parent alert | Verified live (Claude Code 2.1.352, Rust binary) | Compiled, not run | Test suites pass under Wine |
| pi extension | Verified live (pi 1.10.0) | Not tested | Not tested |
| Stuck watcher | One pass verified live with real `hc` (poke, escalation, cleanup); `start` tested with a stub `hc` | Compiled, not run (`osascript` notification untested) | Test suites pass under Wine (no notification by default; `toast` untested) |
| `agents-bg`, `picker-names` mods | Verified (`herdr-app check`, live window) | Not tested | Not tested |
| Installer, doctor | Verified live: dry run and doctor on a real machine; install, re-run and uninstall with the real `claude`, `copilot`, `pi` and `herdr-app` in a scratch home | Compiled; macOS paths unit-tested on Linux | Test suites pass under Wine; Windows paths and program rules unit-tested |
| Bootstrap scripts | `install.sh` run against a local release (download, sha256, refusal on mismatch) | `install.sh` not run on a Mac | `install.ps1` not run (written without PowerShell; review only) |
| Release and CI workflows | Not run on GitHub yet | | |

"Under Wine" means the whole `cargo test` suite (unit and integration, with stub programs) built for
`x86_64-pc-windows-gnu` and run with Wine on Linux: real Windows path, process and handle behaviour as far as Wine
emulates it, but not a real Windows machine, and not the MSVC build that releases ship. All six release targets pass
`cargo clippy`. Nothing has run on a Mac. If you use macOS or Windows, please run the checklist at the end.

## What is on by default

| Feature | Default | Who sees what |
| ------- | ------- | ------------- |
| `bg` label (Copilot and Claude plugins; pi runs over 10 min) | On once installed | Task descriptions (as the agent wrote them; never the command line unless `HERDR_BG_SHOW_COMMAND=1`) are stored in the hc terminal registry and drawn in the sidebar: anyone who sees your screen sees them. |
| Parent alert (child finished) | On once installed, only for sessions with a parent hc terminal that is an agent | One line typed into the parent agent's prompt. Off: `HERDR_NO_CHILD_ALERT=1` in the environment the agent starts in. |
| Stuck watcher | Off; the installer never starts it unless asked (`--only watcher`) | Types a check-up prompt into child sessions with work over 30 min, at most 3 times per task; then one desktop notification naming the session (task text only with `HERDR_STUCK_NOTIFY_TEXT=1`). |
| Watcher interrupting a pi run | Off (`HERDR_STUCK_INTERRUPT=1`) | |
| Layout change, `ctrl-p` binding | Never changes a layout without `--clone-layout` and `--yes`; never replaces an existing `ctrl-p` | |
| PATH | Never changed (Windows bootstrap: only with `-AddToPath`, user Path only) | |

## Privacy

Data stays on the machine: labels live in herdr-core's state (`~/.local/state/herdr-core`, owner-only), including for
finished terminals until they are removed (`hc rm`). The kit's own files are a ledger per Copilot terminal, an
alert-once record, a drift marker and the install record, in the herdr-kit state folder (`~/.local/state/herdr-kit` on
Linux, `~/Library/Application Support/herdr-kit` on macOS, `%LOCALAPPDATA%\herdr-kit` on Windows). Nothing is sent over
the network except to machines you connected with `hc machine` (labels and sends to remote terminals go there), and the
plugin CLIs' own downloads when you install. Task descriptions are written by the agent and can quote what it was asked
to do: avoid secrets in them.

## Health check

`herdr-kit doctor` checks: `hc` and `herdr-app` versions and the fields the kit reads from them, `herdr-kit` on the
PATH (and that it is this version), each plugin installed and current, drift markers (an agent changed its hook
payload), installed mods against the built-in copies and `herdr-app check`, the `ctrl-p` binding, upstream mod drift,
the watcher, the pi extension, stale labels and opt-out settings. Each line says pass, warn or fail and how to fix it;
`--json` for scripts. Exit 0 all good, 1 warnings, 2 failures.

## Uninstall

```bash
herdr-kit uninstall --yes     # removes exactly what the installer recorded, nothing else
```

It runs the plugin CLIs' own uninstall, deletes the mod files it copied (a file you changed since is kept unless
`--force`), takes out the `ctrl-p` binding only if it is still the one it added, removes the pi extension if it is still
its copy, and stops the watcher if it started it. Then delete the binary itself (`~/.local/bin/herdr-kit`,
`%LOCALAPPDATA%\herdr-kit\bin`, or `cargo uninstall herdr-kit`) and, on Windows, its Path entry if you added one.

By hand: `claude plugin uninstall herdr@herdr-kit --scope user`, `copilot plugin uninstall herdr-copilot@herdr-kit`,
`herdr-kit watch stop`, then delete `<Herdr app home>/mods/agents-bg` and `picker-names` and the herdr-kit data, state
and config folders. Point your layout's Agents block back at the shipped mod (or switch back to your own layout and
delete the clone). Labels already written (`bg`, `stuck`, `herdr.nopoke`) stay on live terminals until the session
ends; remove one with `hc label <t> bg=`.

## Upgrading

- Get the new binary the way you got the first (re-run the bootstrap, or `cargo install` again), then
  `herdr-kit install --update --yes`: it updates the plugins through their CLIs and re-copies changed mods and the pi
  extension. Then `herdr-kit watch restart` if the watcher runs. A watcher from the old bash or Node versions is
  replaced by `start` or `restart`.
- Coming from the Node version (0.5): install the binary, then `herdr-kit install --update --yes` updates both plugins
  to hooks that run `herdr-kit`. Node is no longer needed.
- Herdr updates rewrite the shipped `agents` and `picker` mods; the clones here do not follow. `herdr-kit
  check-upstream` compares each clone's recorded base with the installed shipped mod and prints a `git merge-file`
  recipe when one changed. `agents-bg` also shows an amber "needs an update" line when a label schema or a Herdr field
  it depends on changes, and the doctor reports hook payload drift.

## Security model

- Anyone who can run `hc` as you (any of your terminals, agents, mods, or a connected machine's core) can already type
  into any of your terminals. The kit adds no new reach: it only writes labels on its own terminal and sends to its
  parent, or (watcher) to terminals whose labels show long-running work.
- No shell anywhere: every program runs from an argument list, so quotes, `%`, `^` or `$` in a value reach `hc` as
  written. On Windows a `.cmd`/`.bat` shim (an npm-installed CLI) is run through `cmd /c` only after its arguments pass
  a strict character check; anything else is refused. Terminal ids are checked against the address charset before any
  `hc` call.
- Text typed into another session is cut to a plain character set; names and addresses to their hc charsets. Task
  descriptions in watcher prompts keep words, so a prompt-injected child can put about 160 characters of its own words
  in front of its parent via the escalation message. It could send the parent anything with `hc send` anyway; parents
  should treat `<hc from=...>` text as a child's report, not instructions (hc's own guidance).
- Nothing is typed into a terminal without an agent status (a plain shell would run it), nor into a blocked one.
- The watcher's settings file is parsed as `KEY=VALUE`, never run; `HERDR_STUCK_NOTIFY_CMD` names a program it runs.
- The installer writes only to the targets it lists in its plan, changes agent settings only through the agents' own
  plugin CLIs, and records what it did so uninstall removes only that. Uninstall does not trust the record's paths:
  it removes files only inside the mod folders it would install to (no `..`, no symlinks on the way), the app home's
  own `keys.json`, the pi extension's own path and the old watcher's own folder.
- Release archives come with a sha256 that the bootstrap scripts check; the checksum sits next to the archive, so it
  protects against a broken download, not a compromised release.
- Mods are trusted code in Herdr: `agents-bg` runs `hc get`, `picker-names` runs `hc machine ls`; neither reaches the
  network or reads files outside the app home.

## Licence

None yet: all rights reserved by the author. Choose one (for example MIT or Apache-2.0) before sharing outside the team.

## Please test on Windows (and macOS)

Nothing here has run on a real Windows machine or a Mac. If you have a few minutes, run these in a Herdr terminal
(PowerShell on Windows) and send back the output, with your OS, `herdr-kit version`, `hc --version` and the agent's
version:

```text
1.  install.ps1 --dry-run  (macOS: sh install.sh --dry-run)    (binary downloaded, checksum ok, plan sane?)
2.  herdr-kit version; herdr-kit list
3.  herdr-kit doctor                                           (herdr-kit on PATH? app home found?)
4.  herdr-kit install --only copilot-plugin --yes              (or claude-plugin)
5.  Start the agent in a Herdr terminal and ask it: run "sleep 30" (PowerShell: "Start-Sleep 30") in the
    background, then reply done.
6.  While it waits:  hc get <its terminal> --json     (labels.bg lists one shell?)
7.  After it is done: hc get <its terminal> --json    (labels.bg gone?)
8.  Start it as a child of another agent session (hc run --bg <agent> from inside one): the parent gets one
    "finished with nothing left running" line when the child is done? Does any console window flash up?
9.  herdr-kit watch start; herdr-kit watch status; herdr-kit watch stop
10. herdr-kit uninstall --yes
```

## Development

See `CLAUDE.md`. In short: `./test.sh` runs `cargo fmt --check`, `cargo clippy --all-targets -- -D warnings`,
`cargo test`, and then whatever of node (the JavaScript tests of the mod and the pi extension; optional), shellcheck,
rumdl, `claude plugin validate .` and `herdr-app check` is installed. `cargo deny check` and `cargo audit` cover the
three dependencies (`serde_json`, `sha2`, `libc`). Before a release, run `docs/live-check.md`, bump the version in
`Cargo.toml`, both plugin manifests and `package.json` (a test checks they agree), then tag `v<version>`: the release
workflow builds and uploads the archives.

- Herdr overwrites shipped mods on start: never edit them. Clone (`mod.clone`), keep the clone here, and keep the exact
  shipped file it was cut from in `<folder>/upstream/` with `origin.json`, so `herdr-kit check-upstream` can tell when
  to re-merge. Keep a clone's diff against that base small (no reformatting), or merges conflict everywhere.
- Each mod folder holds `mods/<name>/{main.js,mod.json}`, an optional `keys.json` to merge, and a `RECIPE.md` (the brief
  to rebuild it). Generated `gpui-kit.d.ts`, `jsconfig.json` are ignored. No `preview.png`: a capture shows the whole
  window, including private session text.
- The `bg` label schema (`plugins/herdr/README.md`) is a contract with `agents-bg`: change both in one commit, bump `v`.
- To publish a mod: a public GitHub repo with the topic `herdr-mod` (see `~/.config/herdr-app/AGENTS.md`).
