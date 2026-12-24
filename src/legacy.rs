// legacy.rs: the program was called `herdr-tools` up to v0.6.4 and is `hrdr` since. An install from before that updates
// itself with its own old code: it takes `herdr-tools` out of the release archive, wants `herdr-tools version` to print
// "herdr-tools <version>", and puts the file at its own old path. So each archive also holds this program under the old
// name (.github/scripts/package.sh), it answers `version` with the name it runs as, and the first real use under the old
// name puts `hrdr`, which the plugins' hooks run, beside it. The old file is never deleted here: sessions started
// before the update still run it, so `hrdr doctor` says when it can go.
use std::path::{Path, PathBuf};

use crate::proc::{run, run_attached};
use crate::selfupdate::replace_exe;
use crate::tools::{cmp_version, VERSION};
use crate::util::err;

pub const BIN: &str = "hrdr";
pub const OLD_BIN: &str = "herdr-tools";

/// Does this path name the program by `bin` (with or without .exe, any case)?
pub fn is_named(path: &str, bin: &str) -> bool {
    let b = path.rsplit(['/', '\\']).next().unwrap_or(path).to_ascii_lowercase();
    b.strip_suffix(".exe").unwrap_or(&b) == bin
}

fn old_exe() -> Option<PathBuf> {
    std::env::current_exe().ok().filter(|p| is_named(&p.to_string_lossy(), OLD_BIN))
}

/// The name `version` prints: the one this program runs as.
pub fn name() -> &'static str {
    if old_exe().is_some() {
        OLD_BIN
    } else {
        BIN
    }
}

fn beside(old: &Path) -> PathBuf {
    old.with_file_name(format!("{BIN}{}", std::env::consts::EXE_SUFFIX))
}

/// Make sure `hrdr` beside `old` is there and not older than this program; its path. A file of that name that is not
/// ours is left alone (an error).
fn ensure_current(old: &Path) -> Result<PathBuf, String> {
    let new = beside(old);
    if new.exists() {
        let r = run(&new.display().to_string(), &["version".into()], false, 10_000, &[]);
        let theirs = r.stdout.trim().strip_prefix("hrdr ").map(str::to_string);
        let Some(theirs) = theirs else {
            return Err(format!("{} is not this program; it was left alone", new.display()));
        };
        if cmp_version(VERSION, &theirs).unwrap_or(0) <= 0 {
            return Ok(new);
        }
    }
    replace_exe(&new, old, cfg!(windows))?;
    err(&format!(
        "{OLD_BIN} is now called {BIN}: put it at {}. {} stays for sessions that still run it.",
        new.display(),
        old.display()
    ));
    Ok(new)
}

/// Does this command set something up that should name `hrdr` from now on (plugins, the watcher, the binary)?
fn hands_over(cmd: &str, rest: &[String]) -> bool {
    let has = |names: &[&str]| rest.iter().any(|a| names.contains(&a.as_str()));
    match cmd {
        "install" => !has(&["--dry-run", "--help", "-h", "uninstall", "list", "doctor"]),
        "self-update" => !has(&["--check", "--dry-run", "--help", "-h"]),
        "watch" => matches!(rest.first().map(String::as_str), Some("start" | "restart")),
        _ => false,
    }
}

/// Called first thing. Under the old name: a command that sets something up runs as `hrdr` instead (Some(its exit
/// code)); a hook or `agent` call only puts a missing `hrdr` in place, silently, and goes on. Read-only commands
/// change nothing.
pub fn start(cmd: &str, args: &[String]) -> Option<i32> {
    let old = old_exe()?;
    if hands_over(cmd, args.get(1..).unwrap_or(&[])) {
        return match ensure_current(&old) {
            Ok(new) => Some(run_attached(&new.display().to_string(), args, 1_800_000)),
            Err(e) => {
                err(&format!("{OLD_BIN} is now called {BIN}, but it could not be put in place: {e}"));
                Some(1)
            }
        };
    }
    if matches!(cmd, "hook" | "agent") {
        let new = beside(&old);
        if !new.exists() {
            let _ = replace_exe(&new, &old, cfg!(windows));
        }
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names() {
        for p in ["/x/y/hrdr", "C:\\b\\hrdr.exe", "C:\\b\\HRDR.EXE", "hrdr"] {
            assert!(is_named(p, BIN) && !is_named(p, OLD_BIN), "{p}");
        }
        assert!(is_named("/x/herdr-tools", OLD_BIN) && is_named("C:\\b\\herdr-tools.exe", OLD_BIN));
        for p in ["/x/hrdr/other", "/x/hrdr.old.exe", "/x/xhrdr", ""] {
            assert!(!is_named(p, BIN), "{p}");
        }
    }

    #[test]
    fn only_commands_that_change_something_are_handed_over() {
        let h = |c: &str, a: &[&str]| hands_over(c, &a.iter().map(|s| s.to_string()).collect::<Vec<_>>());
        assert!(h("install", &["--update"]) && h("install", &[]) && h("self-update", &["--yes"]));
        assert!(h("watch", &["restart"]) && h("watch", &["start"]));
        for (c, a) in [
            ("install", &["--update", "--dry-run"][..]),
            ("install", &["uninstall"]),
            ("self-update", &["--check"]),
            ("watch", &["run"]),
            ("watch", &["stop"]),
            ("hook", &["bg-report"]),
            ("doctor", &[]),
            ("version", &[]),
            ("uninstall", &[]),
        ] {
            assert!(!h(c, a), "{c} {a:?}");
        }
    }
}
