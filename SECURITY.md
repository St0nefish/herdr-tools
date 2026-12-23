# Security policy

## Supported versions

Only the latest release gets fixes. Update with `herdr-tools self-update` (or re-run the install one-liner), then
`herdr-tools install --update --yes`.

## Reporting a vulnerability

Please report it privately through GitHub's form: the repository's **Security** tab → **Advisories** → **Report a
vulnerability** (<https://github.com/St0nefish/herdr-tools/security/advisories/new>). Do not open a public issue or
pull request for it.

Useful to include: what an attacker controls and what they gain, the herdr-tools version (`herdr-tools version`), the
OS, the agent and its version, `hc --version`, and steps or a proof of concept. You will get an answer in the
advisory thread; a fix ships as a new release and the advisory is published with it.

What counts: anything that lets someone other than you run code, type into your terminals, read your session text or
replace the binary (the installers, `self-update`, the hooks, the stuck watcher, the mods). The README's "Security
model" section describes what herdr-tools assumes; a way around it is in scope.
