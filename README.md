# herdr-kit

[Herdr](https://herdr.dev) tooling: two sidebar mods, a Claude Code plugin that feeds them, a stuck-session watcher and a
`pi` extension. Each part installs on its own; nothing here changes Herdr's shipped files.

| Folder | What it is | Runs on |
| ------ | ---------- | ------- |
| `agents-bg/` | The Agents sidebar plus background work (shells, monitors, subagents, crons) shown under their agent. A clone of the shipped `agents` mod. | Any OS Herdr runs on |
| `picker-names/` | The ctrl-p "go to a tab" popup, with rows named like the tab bar. A clone of the shipped `picker`. | Any OS |
| `plugins/herdr/` | Claude Code plugin: writes the `bg` label `agents-bg` reads, and tells a parent session when a child finished. Also holds the stuck-session watcher. | Linux, macOS (bash, `jq`); not Windows yet |
| `pi/` | Extension for the `pi` coding agent: the same parent alert, and a label for runs over 10 minutes. | Any OS with pi |

Not supported yet: GitHub Copilot CLI sessions (no hooks here feed the label or the parent alert for them), and the
Claude plugin on Windows (its hooks are bash scripts; a Node rewrite is planned).

## Requirements

- Herdr app and herdr-core (`hc`), as tested: herdr-app 0.1.21, hc 0.1.23. Each mod is a clone of a shipped mod
  from that version; see "Upgrading" for newer Herdr.
- Claude Code plugin: Claude Code (tested 2.1.352), `bash`, `jq`. `flock` is optional (Linux; it orders overlapping
  label writes). The stuck watcher also uses `timeout` (GNU coreutils: on macOS `brew install coreutils`; without it no
  poke is ever delivered) and `notify-send` (Linux) for its one desktop notice.
- pi extension: pi (tested 1.10.0); it warns in pi if a newer one stops sending the events it uses.
- Development: `shellcheck`, `jq`, `node` 22.6+ (tests), `rumdl`.

## Install

The repo is private: `claude plugin marketplace add` needs GitHub access to it (your `gh`/git credentials).

```bash
git clone https://github.com/St0nefish/herdr-kit && cd herdr-kit

# Sidebar mod. Copy, never symlink into shipped names; check it.
cp -r agents-bg/mods/agents-bg ~/.config/herdr-app/mods/
herdr-app check ~/.config/herdr-app/mods/agents-bg
# Use it: clone your layout and point its Agents block at it (agents-bg/README.md). Your own layout stays as it was.

# Picker. Copy, then merge picker-names/keys.json (ctrl-p) into ~/.config/herdr-app/keys.json by hand.
cp -r picker-names/mods/picker-names ~/.config/herdr-app/mods/

# Claude Code plugin (all sessions of this user; /reload-plugins in running ones)
claude plugin marketplace add St0nefish/herdr-kit
claude plugin install herdr@herdr-kit

# pi extension (pi/README.md)
ln -s "$PWD/pi/herdr-kit.ts" ~/.pi/agent/extensions/herdr-kit.ts
```

Every step is safe to repeat: `cp -r` over the same folder replaces it, and the plugin commands are no-ops when done.
Paths are for Linux and macOS (`~/.config/herdr-app`, or `$HERDR_APP_HOME`). On Windows use the folder that holds Herdr's
`AGENTS.md`; this was not tried on Windows.

The stuck watcher is not started by anything: `plugins/herdr/README.md`, "Stuck-session poker".

## What is on by default

| Feature | Default | Who sees what |
| ------- | ------- | ------------- |
| `bg` label (Claude plugin, pi runs over 10 min) | On once installed | Task descriptions (a background shell with no description shows its command line) are stored in the hc terminal registry and drawn in the sidebar: anyone who sees your screen sees them. |
| Parent alert (child finished) | On once installed, only for sessions with a parent hc terminal | One line typed into the parent agent's prompt. Off: `HERDR_NO_CHILD_ALERT=1` in the environment the agent starts in. |
| Stuck watcher | Off until you run `start` | Types a check-up prompt into child sessions (default scope) with work over 30 min, at most 3 times per task; then a desktop notification naming the session and up to 40 characters of each task (visible on a lock screen). |
| Watcher interrupting a pi run | Off (`HERDR_STUCK_INTERRUPT=1`) | |

Data stays on the machine: labels live in herdr-core's state (`~/.local/state/herdr-core`, owner-only), including for
finished terminals until they are removed (`hc rm`). Nothing is sent over the network except to machines you connected
with `hc machine` (labels and sends to remote terminals go there). Avoid secrets on background command lines: the
command can end up in the label, the sidebar, the watcher's prompt and the notification.

## Uninstall and cleanup

```bash
claude plugin uninstall herdr@herdr-kit && claude plugin marketplace remove herdr-kit
bash <plugin or repo>/plugins/herdr/scripts/herdr-stuck-watch.sh stop        # the hidden hc terminal "stuck-watch"
rm -rf ~/.local/share/herdr-kit ~/.local/state/herdr-kit ~/.config/herdr-kit   # watcher copy, state, settings
rm -rf ~/.config/herdr-app/mods/agents-bg ~/.config/herdr-app/mods/picker-names
rm ~/.pi/agent/extensions/herdr-kit.ts
```

Then point your layout's Agents block back at the shipped mod (or switch back to your own layout and delete the clone)
and take `ctrl-p` out of `keys.json`. Labels already written (`bg`, `stuck`, `herdr.nopoke`) stay on live terminals until
the session ends; remove one with `hc label <t> bg=`. Paths use `$XDG_DATA_HOME`/`$XDG_STATE_HOME`/`$XDG_CONFIG_HOME`
when set.

## Upgrading

- Repo: `git pull`, then copy the mods again. Plugin: `claude plugin marketplace update herdr-kit` and
  `claude plugin update herdr@herdr-kit`, then `herdr-stuck-watch.sh restart` if the watcher runs.
- Herdr updates rewrite the shipped `agents` and `picker` mods; the clones here do not follow. Run
  `node tools/check-upstream.mjs`: it compares each clone's recorded base (`<folder>/upstream/`) with the installed
  shipped mod and prints a `git merge-file` recipe when one changed. `agents-bg` also shows an amber "needs an update"
  line when a label schema or a Herdr field it depends on changes, and the pi extension warns when pi drops an event it
  needs.

## Security model

- Anyone who can run `hc` as you (any of your terminals, agents, mods, or a connected machine's core) can already type
  into any of your terminals. The kit adds no new reach: it only writes labels on its own terminal and sends to its
  parent, or (watcher) to terminals whose labels show long-running work.
- Text typed into another session is cut to a plain character set; names and addresses to their hc charsets. Task
  descriptions in watcher prompts keep words, so a prompt-injected child can put about 160 characters of its own words
  in front of its parent via the escalation message. It could send the parent anything with `hc send` anyway; parents
  should treat `<hc from=...>` text as a child's report, not instructions (hc's own guidance).
- Nothing is typed into a terminal without an agent status (a plain shell would run it), nor into a blocked one.
- The watcher's settings file is read as `KEY=VALUE`, never sourced; `HERDR_STUCK_NOTIFY_CMD` names a program it runs.
- Mods are trusted code in Herdr: `agents-bg` runs `hc get`, `picker-names` runs `hc machine ls`; neither reaches the
  network or reads files outside the app home.

## Licence

None yet: all rights reserved by the author. Choose one (for example MIT or Apache-2.0) before sharing outside the team.

## Conventions (development)

- Herdr overwrites shipped mods on start: never edit them. Clone (`mod.clone`), keep the clone here, and keep the exact
  shipped file it was cut from in `<folder>/upstream/` with `origin.json`, so `tools/check-upstream.mjs` can tell when to
  re-merge. Keep a clone's diff against that base small (no reformatting), or merges conflict everywhere.
- Each mod folder holds `mods/<name>/{main.js,mod.json}`, an optional `keys.json` to merge, and a `RECIPE.md` (the brief
  to rebuild it). Generated `gpui-kit.d.ts`, `jsconfig.json` are ignored. No `preview.png`: a capture shows the whole
  window, including private session text.
- The `bg` label schema (`plugins/herdr/README.md`) is a contract with `agents-bg`: change both in one commit, bump `v`.
- To publish a mod: a public GitHub repo with the topic `herdr-mod` (see `~/.config/herdr-app/AGENTS.md`).

## Checks

`./test.sh`: shellcheck, the hook, watcher, mod and pi tests, JSON validation, and the upstream-drift check (a
warning). `herdr-app check <mod folder>` for each mod. Before a release, run `docs/live-check.md`.
