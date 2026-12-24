# herdr-tools

[Herdr](https://herdr.dev) tooling for coding agents: a sidebar that shows each agent's background work, a parent alert
when a child session has really finished, a stuck-session watcher, and a better ctrl-p picker. Works with GitHub Copilot
CLI, Claude Code and pi. Nothing here changes Herdr's shipped files.

Everything outside Herdr and pi is one program, `hrdr`: a single Rust binary with no runtime to install (no Node, no
Python, no bash, no jq). The plugins only tell the agent to run it.

| Folder | What it is |
| ------ | ---------- |
| `src/` | `hrdr`: the hook handlers, the stuck watcher, the installer, the doctor, the upstream check, `agent` and `self-update` |
| `plugins/herdr-copilot/` | Copilot CLI plugin: hooks that run `hrdr hook copilot <event>` |
| `plugins/herdr/` | Claude Code plugin: hooks that run `hrdr hook bg-report`, `child-done`, `child-blocked` and `session-context` |
| `pi/` | Extension for the `pi` coding agent (TypeScript, runs inside pi): the parent alert, and a label for long runs |
| `agents-bg/` | Herdr mod (JavaScript, runs inside Herdr): the Agents sidebar plus background work under each agent |
| `sidebar-all/` | Herdr mod (opt-in layout): one sidebar block with machines, spaces under them and agents under their space; an alternative to `agents-bg`'s split sidebar |
| `picker-names/` | Herdr mod: the ctrl-p "go to a tab" popup, with rows named like the tab bar |
| `new-menu-keys/` | Herdr mod: the + menu with arrow-key selection; bind a key to it yourself (`new-menu-keys/RECIPE.md`) |

The mods, the pi extension and the pi skill are built into the binary, so `hrdr install` can put them in place without a clone.

## Quick start

You need Herdr (the app and `hc`) and the agent you use (Claude Code, Copilot CLI or pi).

### 1. Install: one line

macOS and Linux:

```bash
curl -fsSL https://raw.githubusercontent.com/St0nefish/herdr-tools/master/install.sh | sh
```

Windows (PowerShell 5.1 or 7):

```powershell
irm https://raw.githubusercontent.com/St0nefish/herdr-tools/master/install.ps1 | iex
```

Each downloads the release build for your OS and CPU (Linux x86_64/aarch64, static; macOS Apple silicon/Intel; Windows
x86_64/ARM64), checks it against the release's `SHA256SUMS` (a mismatch installs nothing), puts `hrdr` in
`~/.local/bin` (Windows: `%LOCALAPPDATA%\herdr-tools\bin`), then runs `hrdr install`, which shows what it will set up
for the tools it finds and asks y/N. Without a terminal to ask on it shows the plan and prints the command to run.
Re-running the line upgrades.

No GitHub login is needed: the downloads are anonymous (GitHub allows 60 API calls an hour per address; a 403 says
so). When `gh` is installed and logged in the scripts download through it instead, and `GH_TOKEN` (or `GITHUB_TOKEN`)
is used when set. To install from a private fork or mirror, set `HERDR_TOOLS_REPO=<owner>/<repo>`, log in to `gh`
(or set `GH_TOKEN`) and fetch the script through `gh`:

```bash
gh api repos/<owner>/<repo>/contents/install.sh -H 'Accept: application/vnd.github.raw' | HERDR_TOOLS_REPO=<owner>/<repo> sh
```

Options (`sh -s -- <options>` after the pipe; on Windows the scriptblock form
`& ([scriptblock]::Create((irm <url>))) -Yes -AddToPath`, or the environment variables, since `irm | iex` cannot pass
arguments):

| sh option | PowerShell | Environment | Effect |
| --- | --- | --- | --- |
| `--version v0.6.1` | `-Version v0.6.1` | `HERDR_TOOLS_VERSION` | that release instead of the latest |
| `--install-dir <dir>` | `-InstallDir <dir>` | `HERDR_TOOLS_INSTALL_DIR` | another folder for the binary |
| `--no-install` | `-NoInstall` | `HERDR_TOOLS_NO_INSTALL=1` | the binary only, no `hrdr install` |
| `--components a,b` | `-Components a,b` | `HERDR_TOOLS_COMPONENTS` | `hrdr install --only a,b` |
| `--yes` | `-Yes` | `HERDR_TOOLS_YES=1` | install the components without asking |
| `--add-to-path` | `-AddToPath` | `HERDR_TOOLS_ADD_TO_PATH=1` | put the folder on PATH (below) |

Anything else is passed to `hrdr install` (`--dry-run`, `--force`, `--source <path>`).

**PATH.** The installers change nothing outside their folder unless asked: when the folder is not on PATH they print
the line to add. `--add-to-path` appends it to your shell's startup file (`~/.zshrc`, `~/.bashrc`, `~/.bash_profile` on
macOS, fish's `conf.d`, else `~/.profile`); `-AddToPath` adds it to your **user** Path (never the machine Path).
Restart terminals and agents afterwards. **The hooks run `hrdr` from the PATH the agent starts with.** If it is not
there, the hooks do nothing at all: no label, no alert, and no error either (Claude Code 2.1.352 and Copilot CLI
1.0.129 both run on silently). `hrdr doctor` fails loudly in that case.

Then check:

```bash
hrdr doctor            # add --online to also ask GitHub whether a newer release is out
```

### 2. Keep it current

```bash
hrdr self-update --check     # exit 0 up to date, 10 a newer release exists
hrdr self-update             # shows what it will do and asks; --yes to skip the question
hrdr install --update --yes  # then move the plugins, mods and pi extension to the new version
```

`self-update` downloads the latest release's archive for this machine (with `gh` when it is logged in, else `curl` with
`GH_TOKEN`/`GITHUB_TOKEN`, else anonymously), checks it against `SHA256SUMS` and, when the repo is public and `gh` is
logged in, against GitHub's build provenance (`gh attestation verify`; `--skip-attestation` to do without), runs it to
confirm its version, and only then replaces the running binary (Windows: the old one is moved aside as
`hrdr.old.exe` and removed on the next run). It never installs an older release unless `--to <version>` names it.
`--and-install` runs `hrdr install --update` with the new binary straight after; `--dry-run` changes nothing. If
the stuck watcher runs, `hrdr watch restart` afterwards. Needs `curl` and `tar` (both ship with macOS, Linux and
Windows 10 1803+) or `gh`.

### 3. Or build it with cargo

| How | Command | Puts it in |
| --- | ------- | ---------- |
| From GitHub | `cargo install --git https://github.com/St0nefish/herdr-tools` | `~/.cargo/bin` |
| From a clone | `cargo install --path .` | `~/.cargo/bin` |

Cargo needs Rust 1.98 or newer (`rust-toolchain.toml` pins the version a clone builds with). Then `hrdr install`
as above. `hrdr self-update` works on a cargo-installed binary too (it replaces it with the release build).

### 4. Checklist

1. Herdr installed and running; open a Herdr terminal.
2. Run the one-liner for your OS.
3. Answer `y` to the plan, or re-run with `--yes` / `-Yes`.
4. New terminal: `hrdr version` works (on PATH), `hrdr doctor` shows no `fail`.
5. Restart your agents so they pick up the plugin and PATH.
6. Later: `hrdr self-update`, then `hrdr install --update --yes`.

Something off? The checks in "Please test on Windows (and macOS)" below, and their output, are what helps.

The installer picks components for the tools it finds (`claude`, `copilot`, `pi`, `herdr-app`); `--only` and `--skip`
change that, `hrdr list` shows them. Re-running it is safe: it reports what is already up to date.

### Copilot CLI only

```bash
hrdr install --only copilot-plugin,mod-agents-bg --yes
```

Or by hand: `copilot plugin marketplace add St0nefish/herdr-tools` and `copilot plugin install herdr-copilot@herdr-tools`.
Then point a layout at the sidebar mod (below). Start Copilot inside a Herdr terminal; nothing else to configure.
Details and limits: `plugins/herdr-copilot/README.md`.

### Claude Code

```bash
hrdr install --only claude-plugin,mod-agents-bg --yes
```

Or by hand: `claude plugin marketplace add St0nefish/herdr-tools --scope user` and
`claude plugin install herdr@herdr-tools --scope user` (`/reload-plugins` in running sessions). Details:
`plugins/herdr/README.md`.

### pi

```bash
hrdr install --only pi-extension,pi-skill --yes    # or, from a clone: pi install "$PWD"
```

Details: `pi/README.md`.

### The sidebar and the picker

The installer copies `agents-bg` (and `picker-names` and `new-menu-keys`) into your Herdr app home and runs `herdr-app check` on them. It
does not change your layout: to see the sidebar, clone your layout and point its Agents block at `agents-bg`
(`agents-bg/README.md`). `--clone-layout <your layout> --yes` does that for you (it makes `<layout>-bg`), but note that Herdr
switches to the new layout when it clones one (not tested live here).

There is a second, opt-in sidebar mode: `sidebar-all` puts machines, their spaces and the agents under each space in one block
(`sidebar-all/README.md`). The installer copies that mod too, but a layout only uses it when you ask:
`hrdr install --only mod-sidebar-all --all-layout <your layout> --yes` makes `<layout>-all` (same caveat: Herdr switches
to it). Both modes can be installed side by side; switch with `layout.switch` or `ctrl-shift-l`. `hrdr doctor` reports
whether any layout uses it (`layout-all`: a skip when none does, since the mode is optional). For `picker-names` the installer adds `ctrl-p` to `keys.json` unless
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
| `sidebar-all` mod | `herdr-app check` and node tests; verified live on a hand-made layout (renders, space drag-reorder within a machine, no active-space highlight). Rail mode and agents of remote machines not tried | Not tested | Not tested |
| `--all-layout` (`layout.clone` + rewrite) | Tested with a stub `herdr-app` and compared with the `jq` patch; not tried against a real `herdr-app` | Not tested | Not tested |
| Installer, doctor | Verified live: dry run and doctor on a real machine; install, re-run and uninstall with the real `claude`, `copilot`, `pi` and `herdr-app` in a scratch home | Compiled; macOS paths unit-tested on Linux | Test suites pass under Wine; Windows paths and program rules unit-tested |
| Bootstrap scripts | `install.sh` run against a local release (download, sha256, refusal on mismatch) | `install.sh` not run on a Mac | `install.ps1` not run (written without PowerShell; review only) |
| Release and CI workflows | Run on GitHub: `ci-fast`, `ci-slow`, `master.yml`, releases since v0.6.0 and the roll PRs. Attestation not run yet (no release made while the repo is public) | Same runs | Same runs |

"Under Wine" means the whole `cargo test` suite (unit and integration, with stub programs) built for
`x86_64-pc-windows-gnu` and run with Wine in a Linux container (`scripts/test-windows.sh`): real Windows path, process and handle behaviour as far as Wine
emulates it. Separately, CI (`build-binaries.yml`, job `native`) runs the whole `cargo test` suite and a `--version`
smoke test of the built binary on real `macos-latest` and `windows-latest` runners (MSVC builds): the stub-program
suites, never a real agent, Herdr or `hc`. All six release targets pass `cargo clippy`. No live agent run has been
done on a Mac. If you use macOS or Windows, please run the checklist at the end.

## What is on by default

| Feature | Default | Who sees what |
| ------- | ------- | ------------- |
| `bg` label (Copilot and Claude plugins; pi runs over 10 min) | On once installed | Task descriptions (as the agent wrote them; never the command line unless `HERDR_BG_SHOW_COMMAND=1`) are stored in the hc terminal registry and drawn in the sidebar: anyone who sees your screen sees them. |
| Parent alert (child finished) | On once installed, only for sessions with a parent hc terminal that is an agent | One line typed into the parent agent's prompt. Off: `HERDR_NO_CHILD_ALERT=1` in the environment the agent starts in. |
| Stuck watcher | Off; the installer never starts it unless asked (`--only watcher`) | Types a check-up prompt into child sessions with work over 30 min, at most 3 times per task; then one desktop notification naming the session (task text only with `HERDR_STUCK_NOTIFY_TEXT=1`). |
| Watcher interrupting a pi run | Off (`HERDR_STUCK_INTERRUPT=1`) | |
| Layout change, `ctrl-p` binding | Never changes a layout without `--clone-layout` or `--all-layout` and `--yes`; never replaces an existing `ctrl-p` | |
| PATH | Never changed (Windows bootstrap: only with `-AddToPath`, user Path only) | |

## Privacy

Data stays on the machine: labels live in herdr-core's state (`~/.local/state/herdr-core`, owner-only), including for
finished terminals until they are removed (`hc rm`). herdr-tools's own files are a ledger per Copilot terminal, an
alert-once record, a drift marker and the install record, in the herdr-tools state folder (`~/.local/state/herdr-tools` on
Linux, `~/Library/Application Support/herdr-tools` on macOS, `%LOCALAPPDATA%\herdr-tools` on Windows). Nothing is sent over
the network except to machines you connected with `hc machine` (labels and sends to remote terminals go there), and the
plugin CLIs' own downloads when you install. Task descriptions are written by the agent and can quote what it was asked
to do: avoid secrets in them.

## Health check

`hrdr doctor` checks: `hc` and `herdr-app` versions and the fields herdr-tools reads from them, `hrdr` on the
PATH (and that it is this version), each plugin installed and current, drift markers (an agent changed its hook
payload), installed mods against the built-in copies and `herdr-app check`, the `ctrl-p` binding, upstream mod drift,
the watcher, the pi extension, stale labels and opt-out settings. Each line says pass, warn or fail and how to fix it;
`--json` for scripts. Exit 0 all good, 1 warnings, 2 failures.

## Uninstall

```bash
hrdr uninstall --yes     # removes exactly what the installer recorded, nothing else
```

It runs the plugin CLIs' own uninstall, deletes the mod files it copied (a file you changed since is kept unless
`--force`), takes out the `ctrl-p` binding only if it is still the one it added, removes the pi extension and skill if still
its copy, and stops the watcher if it started it. Then delete the binary itself (`~/.local/bin/hrdr`,
`%LOCALAPPDATA%\herdr-tools\bin`, or `cargo uninstall herdr-tools`) and, on Windows, its Path entry if you added one.

By hand: `claude plugin uninstall herdr@herdr-tools --scope user`, `copilot plugin uninstall herdr-copilot@herdr-tools`,
`hrdr watch stop`, then delete `<Herdr app home>/mods/agents-bg`, `sidebar-all`, `picker-names` and `new-menu-keys` and the herdr-tools data, state
and config folders. Point your layout's Agents block back at the shipped mod (or switch back to your own layout and
delete the clone). Labels already written (`bg`, `stuck`, `herdr.nopoke`) stay on live terminals until the session
ends; remove one with `hc label <t> bg=`.

## Upgrading

- `hrdr self-update` (or re-run the one-liner, or `cargo install` again), then `hrdr install --update --yes`:
  it updates the plugins through their CLIs and re-copies changed mods and the pi extension. Then
  `hrdr watch restart` if the watcher runs (`self-update --and-install` does the first part in one go). A watcher from the old bash or Node versions is
  replaced by `start` or `restart`.
- Coming from v0.6.4 or older, where the program was called `herdr-tools`: `herdr-tools self-update`, then
  `herdr-tools install --update --yes` (or re-run the one-liner). That puts `hrdr` beside it and moves the plugins to hooks
  that run `hrdr`. Do both: hooks that run `hrdr` do nothing while it is missing. The old file stays, because sessions
  started before the update still call it. Then, by hand: restart your agents, `hrdr watch restart` if the watcher runs,
  change permission rules and scripts that name `herdr-tools` (for example `Bash(herdr-tools agent:*)`; as
  `Bash(hrdr agent:*)` it also covers the new `agent approve`), and delete the old
  file (`hrdr doctor` warns while it is on the PATH). The repo, marketplace, plugins, release archives, `HERDR_TOOLS_*`
  variables and the state and config folders keep their names. `self-update --to` cannot go back past the rename; the
  one-liner with `--version` can.
- Coming from the Node version (0.5): install the binary, then `hrdr install --update --yes` updates both plugins
  to hooks that run `hrdr`. Node is no longer needed.
- Herdr updates rewrite the shipped `agents`, `picker` and `sheet-side` mods; the clones here do not follow. `hrdr
  check-upstream` compares each clone's recorded base with the installed shipped mod and prints a `git merge-file`
  recipe when one changed. `agents-bg` also shows an amber "needs an update" line when a label schema or a Herdr field
  it depends on changes, and the doctor reports hook payload drift.

## Security model

- Anyone who can run `hc` as you (any of your terminals, agents, mods, or a connected machine's core) can already type
  into any of your terminals and read their screens. herdr-tools adds no reach beyond that, but it makes some of it a
  documented tool for your agents: the hooks write labels on their own terminal and send to its parent, the watcher
  sends to terminals whose labels show long-running work, and `hrdr agent` lets a session message and read its
  parent and its own children.
- **Peers:** `agent tell peer` and `agent read peer` let any top-level agent session in the same Herdr message, and read
  the screen and last 200 lines of, every other top-level agent session there (not shells, not other sessions'
  children; a spawned child cannot message peers). So a session that a prompt injection has taken over can pass that
  text on to your other sessions, and can read what they show (code, command output, anything on their screens). The
  receiver sees the message framed as `[From peer <id> (<where>), not your user. ...]` and the `agent` skill tells agents
  to weigh such a message, not obey it; that framing is a hint to the model, not a barrier. Do not run sessions with
  different trust levels (untrusted repositories, sensitive work) as top-level sessions in the same Herdr if that
  matters to you.
- No shell anywhere: every program runs from an argument list, so quotes, `%`, `^` or `$` in a value reach `hc` as
  written. On Windows a `.cmd`/`.bat` shim (an npm-installed CLI) is run through `cmd /c` only after its arguments pass
  a strict character check; anything else is refused. Terminal ids are checked against the address charset before any
  `hc` call.
- Text typed into another session cannot act as keystrokes: every `agent tell` (parent, child and peer) and the
  child-blocked alert go out as one line with every control character (ESC, CR, LF, tab, Ctrl-C and other C0, DEL, C1)
  turned into a space, so a sender cannot submit early, cancel, or drive a dialog in the receiver. Other text, Unicode
  included, passes as written; a `tell` over 8000 characters is refused. A blocked child's command or question is cut
  to 300 characters and put in quotes marked as the child's untrusted text. Watcher prompts are cut to a plain
  character set, names and addresses to their hc charsets. Task descriptions in watcher prompts keep words, so a prompt-injected child can put about 160 characters of its own words
  in front of its parent via the escalation message. It could send the parent anything with `hc send` anyway; parents
  should treat `<hc from=...>` text as a child's report, not instructions (hc's own guidance).
- Nothing is typed into a terminal without an agent status (a plain shell would run it), nor into a blocked one,
  with two exceptions. `agent slash child` types a slash command into the caller's own idle claude child, with no mark
  that it came from the parent, and submits it only when the child's slash menu highlights that command. `agent approve
  child` and `agent deny child` press keys in the caller's own blocked child, and only
  when its screen ends in a known permission prompt. The parent agent makes that decision, so a parent that a child's
  text has misled can approve a bad request; approval is for the one prompt it read (`approve` takes the id that `read`
  printed), never a standing rule, and a request that is not wholly on the child's screen is declined instead.
- `agent spawn` never starts an allow-everything child on an agent's say-so: `--approve all` (Copilot's Allow All), and
  `--yolo`, `--allow-all`, `--allow-all-tools`, `--dangerously-skip-permissions`, `--allow-dangerously-skip-permissions`
  or `--permission-mode bypassPermissions` after `--`, are refused unless `HERDR_AGENT_ALLOW_ALL=1` is set in the
  environment `hrdr` runs in (set it where you start Herdr or the session). By default a `copilot` child starts in
  autopilot with Copilot's Assisted Permissions (its judge approves what it finds safe and asks about the rest), and a
  `claude` child with its usual permission prompts. This is a check of known flags, not a sandbox: `--allow <rule>`
  rules and other settings pass, and an agent that can run any shell command can start a program itself (or set the
  variable on its own command line, where your own permission prompt for that command shows it).
- The watcher's settings file is parsed as `KEY=VALUE`, never run; `HERDR_STUCK_NOTIFY_CMD` names a program it runs.
- The installer writes only to the targets it lists in its plan, changes agent settings only through the agents' own
  plugin CLIs, and records what it did so uninstall removes only that. Uninstall does not trust the record's paths:
  it removes files only inside the mod folders it would install to (no `..`, no symlinks on the way), the app home's
  own `keys.json`, the pi extension's own path and the old watcher's own folder.
- Release archives come with a `SHA256SUMS` that the installers and `self-update` check; it sits next to the archives,
  so on its own it protects against a broken download, not a compromised release. Releases of the public repo also
  carry GitHub build provenance (made by the release workflow, signed through Sigstore): `self-update` checks it when
  `gh` is installed and logged in, pinned to the release workflow (`--signer-workflow
  St0nefish/herdr-tools/.github/workflows/release.yml`), and prints a `WARNING: provenance not checked (<why>)` line when
  it could not. By hand: `gh attestation verify herdr-tools-<version>-<target>.tar.gz --repo St0nefish/herdr-tools
  --signer-workflow St0nefish/herdr-tools/.github/workflows/release.yml`. Private releases have none (GitHub's Free
  plan attests public repos only).
- Only the owner can cause a release: the `v*` tag ruleset, the `release` environment, the workflow's sender check, and
  release archives that are byte for byte the ones CI built and tested (see "Releasing").
- Mods are trusted code in Herdr: `agents-bg` runs `hc get`, `picker-names` runs `hc machine ls`, `sidebar-all` runs both
  `hc machine ls` and `hc get`; none reaches the network or reads files outside the app home (`sidebar-all` also
  imports `watchFolder`, which was not checked for that).

## Licence

herdr-tools's own code is MIT (`LICENSE`). The four Herdr mod folders (`agents-bg/`, `sidebar-all/`, `picker-names/`,
`new-menu-keys/`) are cut from mods that ship with the [Herdr app](https://github.com/herdrdev/herdr-app) and are
Apache-2.0 (`LICENSE-APACHE`); `THIRD-PARTY-NOTICES.md` says which files derive from which upstream file. The binary
embeds those mods, so the release archives carry all three files.

## Please test on Windows (and macOS)

No live agent run (real Claude Code, Copilot, pi or Herdr) has been done on Windows or a Mac; only the CI test suites ran there. If you have a few minutes, run these in a Herdr terminal
(PowerShell on Windows) and send back the output, with your OS, `hrdr version`, `hc --version` and the agent's
version:

```text
1.  the one-liner with --dry-run: ... | sh -s -- --dry-run
    (Windows: & ([scriptblock]::Create((irm <url>))) --dry-run)  (binary downloaded, checksum ok, plan sane?)
2.  hrdr version; hrdr list
3.  hrdr doctor                                           (hrdr on PATH? app home found?)
4.  hrdr install --only copilot-plugin --yes              (or claude-plugin)
5.  Start the agent in a Herdr terminal and ask it: run "sleep 30" (PowerShell: "Start-Sleep 30") in the
    background, then reply done.
6.  While it waits:  hc get <its terminal> --json     (labels.bg lists one shell?)
7.  After it is done: hc get <its terminal> --json    (labels.bg gone?)
8.  Start it as a child of another agent session (hc run --bg <agent> from inside one): the parent gets one
    "ended its turn with nothing left running" line when the child is done? Does any console window flash up?
9.  hrdr watch start; hrdr watch status; hrdr watch stop
10. hrdr uninstall --yes
```

## Development

See `CONTRIBUTING.md` and `AGENTS.md`. In short: `./test.sh` runs `cargo fmt --check`, `cargo clippy --all-targets -- -D warnings`,
`cargo test`, the version and Rust-pin checks, and then whatever of cargo deny, node (the JavaScript tests of the mod
and the pi extension; optional), shellcheck, actionlint, rumdl, `claude plugin validate .` and `herdr-app check` is
installed. `cargo deny check` and `cargo audit` cover the three dependencies (`serde_json`, `sha2`, `libc`).

### Releasing

`master` is protected: every change is a PR, merged (merge commit) by auto-merge once a maintainer arms it and the
required checks pass:

- **`ci-fast`** on every push: actionlint, shellcheck, rumdl, the version and Rust-pin checks, `claude plugin
  validate`; when a code path changed, fmt, clippy (also for all six release targets), the test suite and cargo deny.
- **`ci-slow`** once a maintainer has armed the PR for auto-merge and `ci-fast` passed: the PR
  merged onto master is tested on Linux, macOS and Windows and built for all six release targets, each smoke-tested on
  its own OS where the runner can run it, packed as `herdr-tools-<version>-<target>.tar.gz`/`.zip` + `SHA256SUMS`.
A fork's PR gets no CI until a maintainer has reviewed it (see `CONTRIBUTING.md`).

Every job runs on the maintainer's self-hosted Linux runners (label `self-hosted`) except one GitHub-hosted job per OS for
macOS and Windows (their test suite and two release builds, only for a tree with a code change that has no archives
yet). `.github/scripts/check-runners.sh` (in `test.sh` and `ci-fast`) fails any other GitHub-hosted runner.

A merge ships nothing. The master workflow attaches the tested archives to the merge commit (an Actions artifact,
kept 90 days) and posts a `verified` status. **The maintainer releases by hand**:

```bash
gh release create vX.Y.Z --target <full master sha> --title vX.Y.Z --generate-notes --latest=false
```

`X.Y.Z` must be `Cargo.toml`'s version at that commit. The release workflow checks the sender, the tag, the version,
that it is the highest release and that the commit was verified, then attaches that commit's archives and
`SHA256SUMS` (never rebuilt) plus build provenance when the repo is public, marks the release latest, fills empty notes,
and opens the roll PR moving master to the next patch version. Details, recovery and the maintainer's one-time GitHub
setup: `docs/release-setup.md`.

**The version rule.** `Cargo.toml` is the single source and on master it always names the **next** release.
`scripts/set-version.sh` moves `Cargo.toml`, `Cargo.lock`, `package.json` and both plugin manifests together (a test
checks they agree): `patch` is the roll PR's job; a minor or major bump is made by hand, `scripts/set-version.sh minor`,
in the PR that needs it. Before a release, run `docs/live-check.md`.

- Herdr overwrites shipped mods on start: never edit them. Clone (`mod.clone`), keep the clone here, and keep the exact
  shipped file it was cut from in `<folder>/upstream/` with `origin.json`, so `hrdr check-upstream` can tell when
  to re-merge. Keep a clone's diff against that base small (no reformatting), or merges conflict everywhere.
- Each mod folder holds `mods/<name>/{main.js,mod.json}`, an optional `keys.json` to merge, and a `RECIPE.md` (the brief
  to rebuild it). Generated `gpui-kit.d.ts`, `jsconfig.json` are ignored. No `preview.png`: a capture shows the whole
  window, including private session text.
- The `bg` label schema (`plugins/herdr/README.md`) is a contract with `agents-bg`: change both in one commit, bump `v`.
- To publish a mod: a public GitHub repo with the topic `herdr-mod` (see `~/.config/herdr-app/AGENTS.md`).
