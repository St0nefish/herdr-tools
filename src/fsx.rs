// fsx.rs: atomic file writes, JSON files, and a per-user lock (an exclusive-create file with stale takeover) that
// works the same on every OS.
use serde_json::Value;
use std::fs;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant, SystemTime};

use crate::env::Env;
use crate::util::{parse_json, to_json, token};

pub fn read_json(file: impl AsRef<Path>) -> Option<Value> {
    parse_json(&fs::read_to_string(file).ok()?)
}

/// Create a folder and its parents; new ones are owner-only on Unix.
pub fn mkdirs(dir: &Path) -> std::io::Result<()> {
    let mut b = fs::DirBuilder::new();
    b.recursive(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::DirBuilderExt;
        b.mode(0o700);
    }
    b.create(dir)
}

/// Write via a temporary file and a rename, so a reader never sees half a file. `mode` applies on Unix.
pub fn write_atomic(file: impl AsRef<Path>, data: &[u8], mode: u32) -> std::io::Result<()> {
    let file = file.as_ref();
    if let Some(dir) = file.parent() {
        if !dir.as_os_str().is_empty() {
            mkdirs(dir)?;
        }
    }
    let tmp = PathBuf::from(format!("{}.{}.{}.tmp", file.display(), std::process::id(), token()));
    let res = (|| {
        let mut o = fs::OpenOptions::new();
        o.write(true).create_new(true);
        #[cfg(unix)]
        {
            use std::os::unix::fs::OpenOptionsExt;
            o.mode(mode);
        }
        #[cfg(not(unix))]
        let _ = mode;
        let mut f = o.open(&tmp)?;
        f.write_all(data)?;
        drop(f);
        fs::rename(&tmp, file)
    })();
    if res.is_err() {
        let _ = fs::remove_file(&tmp);
    }
    res
}

/// JSON.stringify(value) + "\n", owner-only.
pub fn write_json_atomic(file: impl AsRef<Path>, v: &Value) -> std::io::Result<()> {
    write_atomic(file, format!("{}\n", to_json(v)).as_bytes(), 0o600)
}

/// A 0700 folder only this user can write: $XDG_RUNTIME_DIR (not on Windows) or the temp folder, plus
/// herdr-kit-<uid> (Windows: herdr-kit-<user name>). On Unix a folder someone else made, or opened up, is refused:
/// then no lock is taken.
pub fn lock_dir(env: &Env) -> Option<PathBuf> {
    let win = env.platform().is_windows();
    let mut base: Option<PathBuf> = None;
    if !win {
        if let Some(rt) = env.get("XDG_RUNTIME_DIR") {
            if fs::metadata(rt).map(|m| m.is_dir()).unwrap_or(false) {
                base = Some(PathBuf::from(rt));
            }
        }
    }
    let base = base.unwrap_or_else(|| {
        let keys: &[&str] = if win { &["TMP", "TEMP"] } else { &["TMPDIR"] };
        keys.iter().find_map(|k| env.get(k)).map(PathBuf::from).unwrap_or_else(std::env::temp_dir)
    });
    #[cfg(unix)]
    let who = {
        // SAFETY: getuid() has no preconditions.
        unsafe { libc::getuid() }.to_string()
    };
    #[cfg(not(unix))]
    let who: String = env
        .get("USERNAME")
        .unwrap_or("user")
        .chars()
        .map(|c| if c.is_ascii_alphanumeric() || c == '_' || c == '-' { c } else { '_' })
        .collect();
    let dir = base.join(format!("herdr-kit-{who}"));
    #[cfg_attr(not(unix), allow(unused_mut))]
    let mut b = fs::DirBuilder::new();
    #[cfg(unix)]
    {
        use std::os::unix::fs::DirBuilderExt;
        b.mode(0o700);
    }
    if let Err(e) = b.create(&dir) {
        if e.kind() != std::io::ErrorKind::AlreadyExists {
            return None;
        }
    }
    #[cfg(unix)]
    {
        use std::os::unix::fs::MetadataExt;
        let m = fs::symlink_metadata(&dir).ok()?;
        // SAFETY: getuid() has no preconditions.
        if !m.is_dir() || m.uid() != unsafe { libc::getuid() } || m.mode() & 0o077 != 0 {
            return None;
        }
    }
    Some(dir)
}

fn rand_ms(lo: u64, span: u64) -> u64 {
    let t = token();
    lo + u64::from_str_radix(&t[t.len().saturating_sub(8)..], 16).unwrap_or(0) % span
}

/// Run `f` while holding the lock `name` (one file, created exclusively). A lock older than `stale_ms` is taken
/// over (its holder died). After `wait_ms` `f` runs anyway: callers keep their own ordering check for that case.
pub fn with_lock<T>(env: &Env, name: &str, wait_ms: u64, stale_ms: u64, f: impl FnOnce() -> T) -> T {
    let Some(dir) = lock_dir(env) else { return f() };
    let safe: String =
        name.chars().map(|c| if c.is_ascii_alphanumeric() || c == '_' || c == '-' { c } else { '_' }).collect();
    let file = dir.join(format!("{safe}.lock"));
    let tok = format!("{}-{}", std::process::id(), token());
    let deadline = Instant::now() + Duration::from_millis(wait_ms);
    let mut held = false;
    loop {
        match fs::OpenOptions::new().write(true).create_new(true).open(&file) {
            Ok(mut fh) => {
                let _ = fh.write_all(tok.as_bytes());
                held = true;
                break;
            }
            Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => {}
            // Windows reports a file being deleted as access denied: treat it like "exists" and retry.
            Err(e) if cfg!(windows) && e.kind() == std::io::ErrorKind::PermissionDenied => {}
            Err(_) => break,
        }
        match fs::metadata(&file).and_then(|m| m.modified()) {
            Ok(mtime) => {
                let age = SystemTime::now().duration_since(mtime).unwrap_or_default();
                if age > Duration::from_millis(stale_ms) {
                    // Move it aside first: of two waiters taking over, only one rename succeeds.
                    let aside = PathBuf::from(format!("{}.{}.stale", file.display(), tok));
                    if fs::rename(&file, &aside).is_ok() {
                        let _ = fs::remove_file(&aside);
                    }
                    continue;
                }
            }
            Err(_) => continue, // released (or taken over) meanwhile: try again
        }
        if Instant::now() > deadline {
            break;
        }
        std::thread::sleep(Duration::from_millis(rand_ms(15, 25)));
    }
    let out = f();
    if held && fs::read_to_string(&file).map(|s| s == tok).unwrap_or(false) {
        let _ = fs::remove_file(&file);
    }
    out
}
