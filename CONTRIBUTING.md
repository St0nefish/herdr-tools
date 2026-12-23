# Contributing

Issues and pull requests are welcome. `AGENTS.md` is the rule book (layout, code rules, tests, Herdr rules, version
rule); a coding agent reads it first, and so should you.

## Build and test

You need Rust (the version in `rust-toolchain.toml`; rustup picks it up). Then:

```bash
cargo build
cargo test                 # all suites; one suite: cargo test --test <name>
./test.sh                  # everything CI's fast tier checks, run it before you push
```

`./test.sh` runs `cargo fmt --check`, clippy with `-D warnings`, `cargo test`, the version and Rust-pin checks, and
then whatever is installed of cargo deny, node (the mod and pi extension tests), shellcheck, actionlint, rumdl,
`claude plugin validate .` and `herdr-app check`. It says which checks it skipped. Tests never touch your real
terminals, agents or config: they run against stub programs in scratch folders under `target/tmp`.

## Pull requests

- Branch from `master` and open the PR against `master`. `master` is protected: every change is a PR, merged with a
  merge commit once the required checks `ci-fast` and `ci-slow` pass and a maintainer arms the merge.
- **CI does not run on a fork's pull request by itself.** This repository's Linux jobs run only on the maintainer's
  self-hosted runners (no GitHub-hosted Linux runners, by policy), and those do not run code from a fork until a
  maintainer has reviewed it. So run `./test.sh` locally and say in the PR what it reported (and which checks it
  skipped). After review the maintainer starts CI for your PR.
- Never add a workflow job on a GitHub-hosted Linux runner: `.github/scripts/check-runners.sh` (in `./test.sh`) fails
  it.
- Do not change version numbers: the maintainer does that (`scripts/set-version.sh`). Releasing is the maintainer's
  act too.
- Keep the dependency list short; a new crate needs a reason, and `cargo deny check` must pass.
- Every new test must fail when the code it covers is broken: break the code once and watch it fail.

## Security issues

Not in a public issue: see `SECURITY.md`.

## Licence

By contributing you agree that your contribution is licensed like the files it changes: MIT, except the four Herdr
mod folders (Apache-2.0); see `THIRD-PARTY-NOTICES.md`.
