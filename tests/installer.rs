// install.sh end to end against local release fixtures: a file:// mirror (HERDR_TOOLS_BASE_URL) and a loopback HTTP
// server standing in for the GitHub REST API. The archive's "hrdr" is a shell script that answers `version` and
// logs every other call, so what the installer runs is visible. `sh` is the system's (dash on Debian and Ubuntu, bash
// elsewhere). Unix only: Windows uses install.ps1.
#![cfg(unix)]
mod common;
use common::*;
use serde_json::json;
use std::collections::BTreeMap;
use std::fs;
use std::io::{BufRead, BufReader, Write};
use std::net::TcpListener;
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::{Arc, Mutex};

const NEXT: &str = "7.8.9";

fn host_dir(name: &str) -> Option<PathBuf> {
    std::env::var("PATH").ok()?.split(':').map(PathBuf::from).find(|d| d.join(name).is_file())
}

fn target() -> String {
    let arch = if cfg!(target_arch = "aarch64") { "aarch64" } else { "x86_64" };
    let os = if cfg!(target_os = "macos") { "apple-darwin" } else { "unknown-linux-musl" };
    format!("{arch}-{os}")
}

fn script(path: &Path, body: &str) {
    fs::write(path, format!("#!/bin/sh\n{body}")).unwrap();
    fs::set_permissions(path, fs::Permissions::from_mode(0o755)).unwrap();
}

fn sha256(p: &Path) -> String {
    let o = if host_dir("sha256sum").is_some() {
        Command::new("sha256sum").arg(p).output().unwrap()
    } else {
        Command::new("shasum").args(["-a", "256"]).arg(p).output().unwrap()
    };
    String::from_utf8_lossy(&o.stdout).split_whitespace().next().unwrap().to_string()
}

struct T {
    root: PathBuf,
    home: PathBuf,
    stubs: PathBuf,
    log: PathBuf,
    env: BTreeMap<String, String>,
    _world: World, // removes the scratch folder when the test ends
}

impl T {
    fn new(name: &str) -> Option<T> {
        if host_dir("curl").is_none() || host_dir("tar").is_none() {
            eprintln!("skipped: curl or tar is not installed");
            return None;
        }
        let w = World::new(name);
        let root = w.root.clone();
        let home = w.dir("home").to_path_buf();
        let stubs = root.join("stubs");
        fs::create_dir_all(&stubs).unwrap();
        // A gh that is never logged in: the user's own must not be used.
        script(&stubs.join("gh"), "exit 1\n");
        let log = root.join("calls.log");
        let mut path = vec![stubs.display().to_string()];
        for p in ["/usr/local/bin", "/usr/bin", "/bin", "/usr/sbin", "/sbin"] {
            path.push(p.into());
        }
        for tool in ["curl", "tar", "gzip", "sha256sum", "shasum", "mktemp"] {
            if let Some(d) = host_dir(tool) {
                path.push(d.display().to_string());
            }
        }
        let mut env = BTreeMap::new();
        for (k, v) in [
            ("HOME", home.display().to_string()),
            ("PATH", path.join(":")),
            ("HERDR_TOOLS_BASE_URL", format!("file://{}", root.join("mirror").display())),
            ("HERDR_TOOLS_TTY", "/nonexistent/tty".into()),
            ("FAKE_LOG", log.display().to_string()),
            ("SHELL", "/bin/sh".into()),
            ("TMPDIR", w.dir("run").display().to_string()),
        ] {
            env.insert(k.to_string(), v);
        }
        Some(T { root, home, stubs, log, env, _world: w })
    }

    /// Publish `version` in the mirror: hrdr answers `version` with `prints` and logs other calls (and its stdin).
    fn publish(&self, version: &str, prints: &str, latest: bool) -> PathBuf {
        self.publish_as("hrdr", version, prints, latest)
    }

    /// The same with the program's file name in the archive given (a release from before the rename: herdr-tools).
    fn publish_as(&self, prog: &str, version: &str, prints: &str, latest: bool) -> PathBuf {
        let tag = format!("v{version}");
        let dir = self.root.join("mirror").join("download").join(&tag);
        let stage = self.root.join(format!("stage-{version}"));
        fs::create_dir_all(&dir).unwrap();
        fs::create_dir_all(&stage).unwrap();
        script(
            &stage.join(prog),
            &format!(
                "if [ \"$1\" = version ]; then echo '{prints}'; exit 0; fi\n\
                 printf 'args:%s\\n' \"$*\" >>\"$FAKE_LOG\"\n\
                 if [ -t 0 ]; then echo 'stdin:tty' >>\"$FAKE_LOG\"; else printf 'stdin:%s\\n' \"$(cat)\" >>\"$FAKE_LOG\"; fi\n"
            ),
        );
        fs::write(stage.join("README.md"), "readme\n").unwrap();
        let name = format!("herdr-tools-{version}-{}.tar.gz", target());
        let ok = Command::new("tar")
            .arg("-czf")
            .arg(dir.join(&name))
            .arg("-C")
            .arg(&stage)
            .args([prog, "README.md"])
            .status()
            .unwrap()
            .success();
        assert!(ok);
        fs::write(dir.join("SHA256SUMS"), format!("{}  {name}\n", sha256(&dir.join(&name)))).unwrap();
        if latest {
            fs::write(self.root.join("mirror").join("latest"), format!("{tag}\n")).unwrap();
        }
        dir.join(name)
    }

    fn run(&self, args: &[&str], extra: &[(&str, &str)]) -> Out {
        let mut c = Command::new("sh");
        c.arg(repo("install.sh")).args(args).env_clear().envs(&self.env).current_dir(&self.root);
        for (k, v) in extra {
            c.env(k, v);
        }
        c.stdin(Stdio::null()).stdout(Stdio::piped()).stderr(Stdio::piped());
        wait_timeout(c.spawn().unwrap(), std::time::Duration::from_secs(60))
    }

    fn bin(&self) -> PathBuf {
        self.home.join(".local").join("bin").join("hrdr")
    }

    fn calls(&self) -> String {
        fs::read_to_string(&self.log).unwrap_or_default()
    }
}

#[test]
fn fresh_install_without_a_terminal_shows_the_plan_and_the_path_hint() {
    let Some(t) = T::new("ins-fresh") else { return };
    t.publish(NEXT, &format!("hrdr {NEXT}"), true);
    let r = t.run(&[], &[]);
    assert_eq!(r.status, 0, "{}{}", r.stdout, r.stderr);
    let bin = t.bin();
    assert_eq!(fs::metadata(&bin).unwrap().permissions().mode() & 0o777, 0o755);
    assert!(r.stdout.contains(&format!("installed hrdr {NEXT} at {}", bin.display())), "{}", r.stdout);
    let dir = bin.parent().unwrap().display().to_string();
    assert!(r.stdout.contains(&format!("export PATH=\"{dir}:$PATH\"")), "PATH hint: {}", r.stdout);
    assert!(r.stdout.contains("no terminal to ask on"), "{}", r.stdout);
    assert!(r.stdout.contains(&format!("{} install --yes\n", bin.display())), "{}", r.stdout);
    assert_eq!(t.calls(), "args:install --dry-run\nstdin:\n");
    // Nothing else was written outside the install folder.
    let mut top: Vec<String> =
        fs::read_dir(&t.home).unwrap().flatten().map(|e| e.file_name().to_string_lossy().into()).collect();
    top.sort();
    assert_eq!(top, [".local"]);
    let left: Vec<_> = fs::read_dir(bin.parent().unwrap()).unwrap().flatten().map(|e| e.file_name()).collect();
    assert_eq!(left.len(), 1, "{left:?}");
}

#[test]
fn a_terminal_gets_the_install_prompt_on_dev_tty() {
    let Some(t) = T::new("ins-tty") else { return };
    t.publish(NEXT, &format!("hrdr {NEXT}"), true);
    let tty = t.root.join("tty");
    fs::write(&tty, "y\n").unwrap();
    let r = t
        .run(&["--components", "claude-plugin,watcher", "--force"], &[("HERDR_TOOLS_TTY", &tty.display().to_string())]);
    assert_eq!(r.status, 0, "{}{}", r.stdout, r.stderr);
    // hrdr install itself shows the plan and asks; its stdin is the terminal, not the piped script.
    assert_eq!(t.calls(), "args:install --only claude-plugin,watcher --force\nstdin:y\n");
}

#[test]
fn piped_into_sh_like_the_one_liner() {
    let Some(t) = T::new("ins-pipe") else { return };
    t.publish(NEXT, &format!("hrdr {NEXT}"), true);
    let tty = t.root.join("tty");
    fs::write(&tty, "y\n").unwrap();
    for (args, want) in [
        (&["-s"][..], "args:install\nstdin:y\n"),
        (&["-s", "--", "--yes", "--components", "mods"][..], "args:install --yes --only mods --update\nstdin:\n"),
    ] {
        let _ = fs::remove_file(&t.log);
        let mut c = Command::new("sh");
        c.args(args).env_clear().envs(&t.env).env("HERDR_TOOLS_TTY", &tty).current_dir(&t.root);
        c.stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::piped());
        let mut child = c.spawn().unwrap();
        child.stdin.take().unwrap().write_all(&fs::read(repo("install.sh")).unwrap()).unwrap();
        let r = wait_timeout(child, std::time::Duration::from_secs(60));
        assert_eq!(r.status, 0, "{args:?}: {}{}", r.stdout, r.stderr);
        assert_eq!(t.calls(), want, "{args:?}");
    }
}

#[test]
fn yes_and_environment_settings() {
    let Some(t) = T::new("ins-yes") else { return };
    t.publish(NEXT, &format!("hrdr {NEXT}"), true);
    let dir = t.root.join("custom bin");
    let r = t.run(
        &["--", "--source", "a b"],
        &[
            ("HERDR_TOOLS_YES", "1"),
            ("HERDR_TOOLS_COMPONENTS", "mods"),
            ("HERDR_TOOLS_INSTALL_DIR", &dir.display().to_string()),
        ],
    );
    assert_eq!(r.status, 0, "{}{}", r.stdout, r.stderr);
    assert!(dir.join("hrdr").is_file());
    assert_eq!(t.calls(), "args:install --yes --only mods --source a b\nstdin:\n");

    // --no-install: the binary only.
    fs::remove_file(&t.log).unwrap();
    let r = t.run(&["--no-install", "--install-dir", &dir.display().to_string()], &[]);
    assert_eq!(r.status, 0, "{}", r.stderr);
    assert!(r.stdout.contains("binary only"), "{}", r.stdout);
    assert_eq!(t.calls(), "");
}

#[test]
fn an_upgrade_replaces_the_binary_and_updates_the_components() {
    let Some(t) = T::new("ins-up") else { return };
    let bin = t.bin();
    fs::create_dir_all(bin.parent().unwrap()).unwrap();
    script(&bin, "echo 'hrdr 0.0.1'\n");
    t.publish(NEXT, &format!("hrdr {NEXT}"), true);
    let r = t.run(&["--yes"], &[]);
    assert_eq!(r.status, 0, "{}{}", r.stdout, r.stderr);
    assert!(r.stdout.contains(&format!("updated 0.0.1 -> {NEXT}")), "{}", r.stdout);
    assert_eq!(t.calls(), "args:install --yes --update\nstdin:\n");
    // Re-running is harmless.
    let r = t.run(&["--yes"], &[]);
    assert_eq!(r.status, 0, "{}", r.stderr);
    assert!(r.stdout.contains("was already at"), "{}", r.stdout);

    // A pinned older release.
    t.publish("1.0.0", "hrdr 1.0.0", false);
    let r = t.run(&["--version", "1.0.0", "--no-install"], &[]);
    assert_eq!(r.status, 0, "{}", r.stderr);
    assert!(r.stdout.contains(&format!("updated {NEXT} -> 1.0.0")), "{}", r.stdout);
}

#[test]
fn refuses_a_checksum_mismatch_a_wrong_binary_and_an_unknown_cpu() {
    let Some(t) = T::new("ins-bad") else { return };
    let archive = t.publish(NEXT, &format!("hrdr {NEXT}"), true);
    let sums = archive.parent().unwrap().join("SHA256SUMS");
    let good = fs::read_to_string(&sums).unwrap();
    fs::write(&sums, format!("{}  {}\n", "ab".repeat(32), archive.file_name().unwrap().to_string_lossy())).unwrap();
    let r = t.run(&["--yes"], &[]);
    assert_eq!(r.status, 1);
    assert!(r.stderr.contains("sha256 mismatch"), "{}", r.stderr);
    assert!(!t.bin().exists(), "nothing installed");
    fs::write(&sums, good).unwrap();

    t.publish(NEXT, "hrdr 0.0.0", true);
    let r = t.run(&["--yes"], &[]);
    assert_eq!(r.status, 1);
    assert!(r.stderr.contains("does not run here or is not"), "{}", r.stderr);
    assert!(!t.bin().exists());

    script(&t.stubs.join("uname"), "case \"$1\" in -m) echo riscv64 ;; *) echo Linux ;; esac\n");
    let r = t.run(&["--yes"], &[]);
    assert_eq!(r.status, 1);
    assert!(r.stderr.contains("no release build for riscv64"), "{}", r.stderr);
    assert!(r.stderr.contains("cargo install --git"), "{}", r.stderr);
    fs::remove_file(t.stubs.join("uname")).unwrap();

    // No archive for this machine in the release.
    fs::remove_file(&archive).unwrap();
    let r = t.run(&["--yes"], &[]);
    assert_eq!(r.status, 1);
    assert!(r.stderr.contains(&format!("has no herdr-tools-{NEXT}-")), "{}", r.stderr);
}

#[test]
fn add_to_path_appends_once_to_the_shell_startup_file() {
    let Some(t) = T::new("ins-path") else { return };
    t.publish(NEXT, &format!("hrdr {NEXT}"), true);
    for _ in 0..2 {
        let r = t.run(&["--no-install", "--add-to-path"], &[("SHELL", "/bin/zsh")]);
        assert_eq!(r.status, 0, "{}", r.stderr);
    }
    let rc = fs::read_to_string(t.home.join(".zshrc")).unwrap();
    let dir = t.bin().parent().unwrap().display().to_string();
    assert_eq!(rc, format!("\nexport PATH=\"{dir}:$PATH\" # added by herdr-tools install.sh\n"));
}

type Seen = Arc<Mutex<Vec<(String, BTreeMap<String, String>)>>>;

fn serve(routes: impl FnOnce(&str) -> BTreeMap<String, (u16, Vec<u8>)>) -> (String, Seen) {
    let l = TcpListener::bind("127.0.0.1:0").unwrap();
    let url = format!("http://{}", l.local_addr().unwrap());
    let routes = routes(&url);
    let seen: Seen = Arc::new(Mutex::new(Vec::new()));
    let s2 = seen.clone();
    std::thread::spawn(move || {
        for mut c in l.incoming().flatten() {
            let mut r = BufReader::new(c.try_clone().unwrap());
            let mut line = String::new();
            if r.read_line(&mut line).is_err() {
                continue;
            }
            let path = line.split_whitespace().nth(1).unwrap_or("").to_string();
            let mut h = BTreeMap::new();
            loop {
                let mut l = String::new();
                if r.read_line(&mut l).unwrap_or(0) == 0 || l.trim().is_empty() {
                    break;
                }
                if let Some((k, v)) = l.trim().split_once(':') {
                    h.insert(k.trim().to_ascii_lowercase(), v.trim().to_string());
                }
            }
            s2.lock().unwrap().push((path.clone(), h));
            let (st, body) = routes.get(&path).cloned().unwrap_or((404, b"{\"message\":\"Not Found\"}".to_vec()));
            let _ = write!(c, "HTTP/1.1 {st} X\r\nContent-Length: {}\r\nConnection: close\r\n\r\n", body.len());
            let _ = c.write_all(&body);
            let _ = c.flush();
        }
    });
    (url, seen)
}

#[test]
fn a_token_reaches_curl_on_stdin_and_github_as_a_header() {
    let Some(t) = T::new("ins-token") else { return };
    let archive = t.publish(NEXT, &format!("hrdr {NEXT}"), false);
    let name = archive.file_name().unwrap().to_string_lossy().to_string();
    let (a, s) = (fs::read(&archive).unwrap(), fs::read(archive.parent().unwrap().join("SHA256SUMS")).unwrap());
    let (url, seen) = serve(|base| {
        // The API's real shape, pretty-printed as GitHub sends it.
        let rel = json!({"url": format!("{base}/repos/o/r/releases/1"), "tag_name": format!("v{NEXT}"), "assets": [
            {"url": format!("{base}/repos/o/r/releases/assets/11"), "id": 11, "name": "SHA256SUMS",
             "uploader": {"url": format!("{base}/users/x"), "login": "x"}, "browser_download_url": "x"},
            {"url": format!("{base}/repos/o/r/releases/assets/12"), "id": 12, "name": name,
             "uploader": {"url": format!("{base}/users/x"), "login": "x"}, "browser_download_url": "x"},
        ]});
        let mut r = BTreeMap::new();
        r.insert("/repos/o/r/releases/latest".into(), (200, serde_json::to_vec_pretty(&rel).unwrap()));
        r.insert("/repos/o/r/releases/assets/11".into(), (200, s));
        r.insert("/repos/o/r/releases/assets/12".into(), (200, a));
        r
    });
    // A curl that records its arguments and stdin, then runs the real one.
    let real = host_dir("curl").unwrap().join("curl");
    let curl_log = t.root.join("curl.log");
    script(
        &t.stubs.join("curl"),
        &format!(
            "in=$(cat)\nprintf 'args:%s\\nstdin:%s\\n' \"$*\" \"$in\" >>'{}'\nprintf '%s\\n' \"$in\" | exec '{}' \"$@\"\n",
            curl_log.display(),
            real.display()
        ),
    );
    let mut env: Vec<(&str, &str)> =
        vec![("HERDR_TOOLS_API_URL", &url), ("HERDR_TOOLS_REPO", "o/r"), ("GH_TOKEN", "tok-secret")];
    env.push(("HERDR_TOOLS_BASE_URL", ""));
    let r = t.run(&["--no-install"], &env);
    assert_eq!(r.status, 0, "{}{}", r.stdout, r.stderr);
    assert!(t.bin().is_file());
    let log = fs::read_to_string(&curl_log).unwrap();
    for l in log.lines().filter(|l| l.starts_with("args:")) {
        assert!(!l.contains("tok-secret"), "the token is never an argument: {l}");
        assert!(l.contains("--config -"), "{l}");
    }
    assert_eq!(log.matches("stdin:header = \"Authorization: Bearer tok-secret\"").count(), 3, "{log}");
    let seen = seen.lock().unwrap().clone();
    let paths: Vec<&str> = seen.iter().map(|(p, _)| p.as_str()).collect();
    assert_eq!(paths, ["/repos/o/r/releases/latest", "/repos/o/r/releases/assets/11", "/repos/o/r/releases/assets/12"]);
    for (p, h) in &seen {
        assert_eq!(h.get("authorization").map(String::as_str), Some("Bearer tok-secret"), "{p}");
    }
    assert_eq!(seen[2].1.get("accept").map(String::as_str), Some("application/octet-stream"));
}

#[test]
fn anonymous_against_a_private_repo_says_how_to_log_in() {
    let Some(t) = T::new("ins-private") else { return };
    let (url, _) = serve(|_| BTreeMap::new());
    let r =
        t.run(&[], &[("HERDR_TOOLS_BASE_URL", ""), ("HERDR_TOOLS_API_URL", &url), ("HERDR_TOOLS_REPO", "o/private")]);
    assert_eq!(r.status, 1);
    for want in ["HTTP 404", "gh auth login", "GH_TOKEN", "gh api repos/o/private/contents/install.sh", "public"] {
        assert!(r.stderr.contains(want), "{want}: {}", r.stderr);
    }
    assert!(!t.bin().exists());
}

#[test]
fn an_install_from_before_the_rename_is_upgraded_and_its_file_stays() {
    let Some(t) = T::new("ins-rename") else { return };
    let old = t.bin().with_file_name("herdr-tools");
    fs::create_dir_all(old.parent().unwrap()).unwrap();
    script(&old, "echo 'herdr-tools 0.6.4'\n");
    t.publish(NEXT, &format!("hrdr {NEXT}"), true);
    let r = t.run(&["--yes"], &[]);
    assert_eq!(r.status, 0, "{}{}", r.stdout, r.stderr);
    assert!(r.stdout.contains(&format!("updated 0.6.4 -> {NEXT} at {}", t.bin().display())), "{}", r.stdout);
    assert!(r.stdout.contains(&format!("{} stays", old.display())), "{}", r.stdout);
    assert_eq!(t.calls(), "args:install --yes --update\nstdin:\n", "the plugins move to hooks that run hrdr");
    assert!(fs::read_to_string(&old).unwrap().contains("0.6.4"), "running sessions still call it");
}

#[test]
fn a_release_from_before_the_rename_is_installed_under_both_names() {
    // The script on master serves every release, and between the merge and the next release the latest one is older;
    // the plugins it sets up come from master too, and their hooks run hrdr.
    let Some(t) = T::new("ins-prerename") else { return };
    t.publish_as("herdr-tools", "0.6.4", "herdr-tools 0.6.4", true);
    let r = t.run(&["--yes"], &[]);
    assert_eq!(r.status, 0, "{}{}", r.stdout, r.stderr);
    let old = t.bin().with_file_name("herdr-tools");
    assert_eq!(fs::read(&old).unwrap(), fs::read(t.bin()).unwrap());
    assert_eq!(fs::metadata(t.bin()).unwrap().permissions().mode() & 0o777, 0o755);
    assert_eq!(fs::read_dir(old.parent().unwrap()).unwrap().count(), 2, "nothing else is left there");
    assert_eq!(t.calls(), "args:install --yes\nstdin:\n");

    // An hrdr that is there already stays.
    script(&t.bin(), "echo 'hrdr 9.0.0'\n");
    let r = t.run(&["--no-install"], &[]);
    assert_eq!(r.status, 0, "{}{}", r.stdout, r.stderr);
    assert!(fs::read_to_string(t.bin()).unwrap().contains("9.0.0") && r.stdout.contains("hrdr stays"), "{}", r.stdout);
}
