// Test harness: a scratch world per test (HOME, XDG dirs, the lock dir, a Herdr app home, a pi agent dir and
// COPILOT_HOME under one folder in target/tmp), the stand-in programs (examples/stub.rs, linked as hc, claude,
// copilot, herdr-app, pi and notify), and helpers to run hrdr with a payload and read what the stubs saw.
// Tests never touch the real terminals or the user's config: every run starts from an empty environment.
#![allow(dead_code)]
use serde_json::{json, Value};
use std::collections::BTreeMap;
use std::fs;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::OnceLock;
use std::time::Duration;

pub const BIN: &str = env!("CARGO_BIN_EXE_hrdr");
pub const REPO: &str = env!("CARGO_MANIFEST_DIR");
pub const EXE: &str = std::env::consts::EXE_SUFFIX;

pub fn repo(rel: &str) -> PathBuf {
    rel.split('/').fold(PathBuf::from(REPO), |p, s| p.join(s))
}

fn tmp_root() -> PathBuf {
    PathBuf::from(env!("CARGO_TARGET_TMPDIR"))
}

/// The stub programs, linked once per test binary under each name they answer to.
pub fn stubs() -> &'static Path {
    static DIR: OnceLock<PathBuf> = OnceLock::new();
    DIR.get_or_init(|| {
        let profile_dir = Path::new(BIN).parent().unwrap().to_path_buf(); // target/<profile>, next to hrdr
        let stub = profile_dir.join("examples").join(format!("stub{EXE}"));
        if !stub.exists() {
            // `cargo test --test x` builds no examples: build the stub now.
            let cargo = std::env::var("CARGO").unwrap_or_else(|_| "cargo".into());
            let mut c = Command::new(cargo);
            c.args(["build", "--example", "stub"]).current_dir(REPO);
            if profile_dir.file_name().and_then(|n| n.to_str()) == Some("release") {
                c.arg("--release");
            }
            assert!(c.status().map(|s| s.success()).unwrap_or(false), "could not build the stub example");
        }
        let dir = tmp_root().join(format!("stubs-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        for n in ["hc", "claude", "copilot", "herdr-app", "pi", "notify"] {
            let to = dir.join(format!("{n}{EXE}"));
            if fs::hard_link(&stub, &to).is_err() {
                fs::copy(&stub, &to).unwrap_or_else(|e| panic!("{} -> {}: {e}", stub.display(), to.display()));
            }
        }
        dir
    })
}

/// A folder with only `hrdr` in it, for PATH: the build folder may still hold a `herdr-tools` from before the rename.
fn bin_dir() -> &'static Path {
    static DIR: OnceLock<PathBuf> = OnceLock::new();
    DIR.get_or_init(|| {
        let dir = tmp_root().join(format!("bin-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        let to = dir.join(format!("hrdr{EXE}"));
        if fs::hard_link(BIN, &to).is_err() {
            fs::copy(BIN, &to).unwrap();
        }
        dir
    })
}

pub fn stub(name: &str) -> String {
    stubs().join(format!("{name}{EXE}")).display().to_string()
}

pub struct Out {
    pub status: i32,
    pub stdout: String,
    pub stderr: String,
}

pub type EnvMap = BTreeMap<String, String>;

pub struct World {
    pub root: PathBuf,
    pub dirs: BTreeMap<&'static str, PathBuf>,
    pub env: EnvMap,
    pub conf_file: PathBuf,
    pub log_file: PathBuf,
}

fn uniq(name: &str) -> String {
    use std::sync::atomic::{AtomicU32, Ordering};
    static N: AtomicU32 = AtomicU32::new(0);
    format!("{name}-{}-{}", std::process::id(), N.fetch_add(1, Ordering::Relaxed))
}

impl World {
    /// A scratch world: per-user folders, a Herdr app home, a pi agent dir, COPILOT_HOME, the stub hc and the installer
    /// seams (HERDR_TOOLS_*) pointing at the stub CLIs.
    pub fn new(name: &str) -> World {
        let root = tmp_root().join(uniq(name));
        let _ = fs::remove_dir_all(&root);
        let mut dirs = BTreeMap::new();
        for d in ["home", "state", "data", "config", "run", "app", "pi", "copilot"] {
            let p = root.join(d);
            fs::create_dir_all(&p).unwrap();
            #[cfg(unix)]
            {
                use std::os::unix::fs::PermissionsExt;
                fs::set_permissions(&p, fs::Permissions::from_mode(0o700)).unwrap();
            }
            dirs.insert(d, p);
        }
        let conf_file = root.join("stub.json");
        let log_file = root.join("log.jsonl");
        let s = |p: &Path| p.display().to_string();
        let sep = if cfg!(windows) { ";" } else { ":" };
        let mut env: EnvMap = BTreeMap::new();
        for (k, v) in [
            ("PATH", format!("{}{sep}{}", s(stubs()), s(bin_dir()))),
            ("HOME", s(&dirs["home"])),
            ("USERPROFILE", s(&dirs["home"])),
            ("XDG_STATE_HOME", s(&dirs["state"])),
            ("XDG_DATA_HOME", s(&dirs["data"])),
            ("XDG_CONFIG_HOME", s(&dirs["config"])),
            ("XDG_RUNTIME_DIR", s(&dirs["run"])),
            ("LOCALAPPDATA", s(&dirs["data"])),
            ("APPDATA", s(&dirs["config"])),
            ("TMPDIR", s(&dirs["run"])),
            ("TEMP", s(&dirs["run"])),
            ("TMP", s(&dirs["run"])),
            ("HERDR_BG_HC", stub("hc")),
            ("STUB_CONF", s(&conf_file)),
            ("STUB_LOG", s(&log_file)),
            ("HC_TERMINAL_ID", "t9".into()),
            ("COPILOT_HOME", s(&dirs["copilot"])),
            ("PI_CODING_AGENT_DIR", s(&dirs["pi"])),
            ("HERDR_TOOLS_CLAUDE", stub("claude")),
            ("HERDR_TOOLS_COPILOT", stub("copilot")),
            ("HERDR_TOOLS_HERDR_APP", stub("herdr-app")),
            ("HERDR_TOOLS_PI", stub("pi")),
            ("HERDR_APP_HOME", s(&dirs["app"])),
        ] {
            env.insert(k.into(), v);
        }
        for k in ["SystemRoot", "SYSTEMROOT", "ComSpec", "PATHEXT", "WINDIR"] {
            if let Ok(v) = std::env::var(k) {
                env.insert(k.into(), v);
            }
        }
        let w = World { root, dirs, env, conf_file, log_file };
        w.conf(json!({}));
        w.clear_log();
        w
    }

    pub fn dir(&self, d: &str) -> &Path {
        &self.dirs[d]
    }

    /// Replace the stub config (and forget stored labels).
    pub fn conf(&self, c: Value) {
        fs::write(&self.conf_file, c.to_string()).unwrap();
        let _ = fs::remove_file(format!("{}.labels.json", self.conf_file.display()));
    }

    /// Merge sections into the stub config (a section is replaced wholesale).
    pub fn set(&self, extra: Value) {
        let mut cur: Value =
            fs::read_to_string(&self.conf_file).ok().and_then(|t| serde_json::from_str(&t).ok()).unwrap_or(json!({}));
        for (k, v) in extra.as_object().unwrap() {
            cur[k] = v.clone();
        }
        self.conf(cur);
    }

    pub fn clear_log(&self) {
        fs::write(&self.log_file, "").unwrap();
    }

    pub fn calls(&self) -> Vec<Vec<String>> {
        fs::read_to_string(&self.log_file)
            .unwrap_or_default()
            .lines()
            .filter(|l| !l.is_empty())
            .map(|l| serde_json::from_str::<Vec<String>>(l).unwrap())
            .collect()
    }

    /// hc calls of one subcommand, as argument lists without the subcommand.
    pub fn of(&self, cmd: &str) -> Vec<Vec<String>> {
        self.calls()
            .into_iter()
            .filter(|c| c.first().map(String::as_str) == Some(cmd))
            .map(|c| c[1..].to_vec())
            .collect()
    }

    /// Calls of a CLI stub (claude, copilot, herdr-app, pi), without its name.
    pub fn cli(&self, name: &str) -> Vec<Vec<String>> {
        self.of(name)
    }

    pub fn cli_count(&self, name: &str, prefix: &[&str]) -> usize {
        self.cli(name)
            .iter()
            .filter(|a| prefix.iter().enumerate().all(|(i, p)| a.get(i).map(String::as_str) == Some(*p)))
            .count()
    }

    /// Calls whose argument list starts with these words.
    pub fn count(&self, prefix: &[&str]) -> usize {
        self.calls()
            .iter()
            .filter(|c| prefix.iter().enumerate().all(|(i, p)| c.get(i).map(String::as_str) == Some(*p)))
            .count()
    }

    pub fn stored(&self) -> Value {
        fs::read_to_string(format!("{}.labels.json", self.conf_file.display()))
            .ok()
            .and_then(|t| serde_json::from_str(&t).ok())
            .unwrap_or(json!({}))
    }

    pub fn env_with(&self, extra: &[(&str, &str)]) -> EnvMap {
        let mut e = self.env.clone();
        for (k, v) in extra {
            e.insert(k.to_string(), v.to_string());
        }
        e
    }

    pub fn command(&self, args: &[&str], env: &EnvMap) -> Command {
        let mut c = Command::new(BIN);
        c.args(args).env_clear().envs(env).current_dir(&self.root);
        // cargo llvm-cov: let the instrumented binary write its profile (nothing else of the caller's env leaks in).
        if let Some(p) = std::env::var_os("LLVM_PROFILE_FILE") {
            c.env("LLVM_PROFILE_FILE", p);
        }
        c
    }

    /// Run hrdr with these arguments, stdin and environment; wait for it (60 s at most).
    pub fn run_env(&self, args: &[&str], input: &str, env: &EnvMap) -> Out {
        let mut c = self.command(args, env);
        c.stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::piped());
        let mut child = c.spawn().expect("start hrdr");
        let mut si = child.stdin.take().unwrap();
        let input = input.to_string();
        let w = std::thread::spawn(move || {
            let _ = si.write_all(input.as_bytes());
        });
        let o = wait_timeout(child, Duration::from_secs(60));
        let _ = w.join();
        o
    }

    pub fn run(&self, args: &[&str], input: &str, extra: &[(&str, &str)]) -> Out {
        self.run_env(args, input, &self.env_with(extra))
    }

    /// Start hrdr without waiting (overlap tests).
    pub fn spawn(&self, args: &[&str], input: &str, env: &EnvMap) -> std::thread::JoinHandle<Out> {
        let mut c = self.command(args, env);
        let input = input.to_string();
        std::thread::spawn(move || {
            c.stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::piped());
            let mut child = c.spawn().expect("start hrdr");
            let mut si = child.stdin.take().unwrap();
            let _ = si.write_all(input.as_bytes());
            drop(si);
            wait_timeout(child, Duration::from_secs(60))
        })
    }

    /// Content of everything the installer may touch, to compare before and after.
    pub fn snapshot(&self) -> BTreeMap<String, String> {
        fn walk(dir: &Path, rel: &str, out: &mut BTreeMap<String, String>) {
            let mut ents: Vec<_> = fs::read_dir(dir).unwrap().flatten().collect();
            ents.sort_by_key(|e| e.file_name());
            for e in ents {
                let p = e.path();
                let r = format!("{rel}/{}", e.file_name().to_string_lossy());
                let ft = e.file_type().unwrap();
                if ft.is_symlink() {
                    out.insert(r, format!("-> {}", fs::read_link(&p).unwrap().display()));
                } else if ft.is_dir() {
                    out.insert(r.clone(), "dir".into());
                    walk(&p, &r, out);
                } else {
                    out.insert(r, format!("{:?}", fs::read(&p).unwrap()));
                }
            }
        }
        let mut out = BTreeMap::new();
        for k in ["home", "state", "data", "config", "run", "app", "pi", "copilot"] {
            walk(&self.dirs[k], k, &mut out);
        }
        // The lock folder is created by any hook run; it is not installer state.
        out.retain(|k, _| !k.starts_with("run/herdr-tools-"));
        out
    }

    /// The shipped-mod bases the upstream check wants to see (a copy of each upstream/ base and its assets).
    pub fn shipped_mods(&self) {
        let app = &self.dirs["app"];
        for f in ["agents-bg", "new-menu-keys", "picker-names", "sidebar-all"] {
            let o: Value =
                serde_json::from_str(&fs::read_to_string(repo(&format!("{f}/upstream/origin.json"))).unwrap()).unwrap();
            // The top-level entry and every `also` entry: a shipped file whose base is <folder>/<base>.
            let mut entries = vec![o.clone()];
            entries.extend(o["also"].as_array().cloned().unwrap_or_default());
            for e in &entries {
                let shipped = app.join("mods").join(e["shipped"].as_str().unwrap());
                fs::create_dir_all(&shipped).unwrap();
                let file = e["file"].as_str().unwrap();
                let base = e["base"].as_str().map(String::from).unwrap_or(format!("upstream/{file}"));
                fs::copy(repo(&format!("{f}/{base}")), shipped.join(file)).unwrap();
            }
            for a in o["assets"].as_array().unwrap() {
                let p = a.as_str().unwrap().split('/').fold(app.clone(), |p, s| p.join(s));
                fs::create_dir_all(p.parent().unwrap()).unwrap();
                fs::write(p, "<svg/>").unwrap();
            }
        }
    }
}

impl Drop for World {
    fn drop(&mut self) {
        if !std::thread::panicking() {
            let _ = fs::remove_dir_all(&self.root);
        }
    }
}

pub fn wait_timeout(mut child: std::process::Child, limit: Duration) -> Out {
    use std::io::Read;
    let mut so = child.stdout.take();
    let mut se = child.stderr.take();
    let t1 = std::thread::spawn(move || {
        let mut s = String::new();
        if let Some(o) = so.as_mut() {
            let _ = o.read_to_string(&mut s);
        }
        s
    });
    let t2 = std::thread::spawn(move || {
        let mut s = String::new();
        if let Some(o) = se.as_mut() {
            let _ = o.read_to_string(&mut s);
        }
        s
    });
    let start = std::time::Instant::now();
    let status = loop {
        if let Some(s) = child.try_wait().unwrap() {
            break s.code().unwrap_or(-1);
        }
        if start.elapsed() > limit {
            let _ = child.kill();
            let _ = child.wait();
            break -1;
        }
        std::thread::sleep(Duration::from_millis(5));
    };
    Out { status, stdout: t1.join().unwrap_or_default(), stderr: t2.join().unwrap_or_default() }
}

pub fn parse(s: &str) -> Value {
    serde_json::from_str(s).unwrap_or_else(|e| panic!("not JSON ({e}): {s}"))
}

pub fn read_json(p: impl AsRef<Path>) -> Value {
    parse(&fs::read_to_string(p).unwrap())
}

pub fn sleep_ms(ms: u64) {
    std::thread::sleep(Duration::from_millis(ms));
}
