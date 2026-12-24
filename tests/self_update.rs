// `hrdr self-update` and `doctor --online` against local release fixtures: a file:// mirror
// (HERDR_TOOLS_BASE_URL) and a loopback HTTP server standing in for the GitHub REST API (HERDR_TOOLS_API_URL), with the
// real curl and tar. The "new release" is a shell script that prints the next version, so these run on Unix only;
// the Windows replace rules are unit tests in src/selfupdate.rs.
#![cfg(unix)]
mod common;
use common::*;
use serde_json::{json, Value};
use std::collections::BTreeMap;
use std::fs;
use std::io::{BufRead, BufReader, Write};
use std::net::TcpListener;
use std::os::unix::fs::PermissionsExt;
use std::os::unix::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::{Arc, Mutex};

const V: &str = env!("CARGO_PKG_VERSION");

fn bump(v: &str, by: i64) -> String {
    let mut p: Vec<i64> = v.split('.').map(|x| x.parse().unwrap()).collect();
    p[2] += by;
    if p[2] < 0 {
        p[1] -= 1;
        p[2] = 0;
    }
    format!("{}.{}.{}", p[0], p[1], p[2])
}

fn host_tool(name: &str) -> Option<String> {
    std::env::var("PATH")
        .ok()?
        .split(':')
        .map(|d| Path::new(d).join(name))
        .find(|p| p.is_file())
        .map(|p| p.display().to_string())
}

fn target() -> &'static str {
    match std::env::consts::OS {
        "macos" if cfg!(target_arch = "aarch64") => "aarch64-apple-darwin",
        "macos" => "x86_64-apple-darwin",
        _ if cfg!(target_arch = "aarch64") => "aarch64-unknown-linux-musl",
        _ => "x86_64-unknown-linux-musl",
    }
}

fn sha256(p: &Path) -> String {
    // Independent of the code under test: the system tool.
    let (prog, args): (&str, &[&str]) =
        if host_tool("sha256sum").is_some() { ("sha256sum", &[]) } else { ("shasum", &["-a", "256"]) };
    let o = Command::new(prog).args(args).arg(p).output().unwrap();
    String::from_utf8_lossy(&o.stdout).split_whitespace().next().unwrap().to_string()
}

struct Fixture {
    root: PathBuf,
    world: World,
    exe: PathBuf,
}

impl Fixture {
    /// A world, a copy of hrdr to update in its own folder, and an empty mirror.
    fn new(name: &str) -> Option<Fixture> {
        if host_tool("curl").is_none() || host_tool("tar").is_none() {
            eprintln!("skipped: curl or tar is not installed");
            return None;
        }
        let world = World::new(name);
        let root = world.root.clone();
        let bin = root.join("bin");
        fs::create_dir_all(&bin).unwrap();
        let exe = bin.join("hrdr");
        fs::copy(BIN, &exe).unwrap();
        fs::create_dir_all(root.join("mirror")).unwrap();
        Some(Fixture { root, world, exe })
    }

    /// Publish `version` in the mirror: an archive whose hrdr prints `prints`, and SHA256SUMS (`sum` overrides
    /// the archive's line).
    fn publish(&self, version: &str, prints: &str, sum: Option<&str>, latest: bool) -> String {
        self.publish_as("hrdr", version, prints, sum, latest)
    }

    fn publish_as(&self, prog: &str, version: &str, prints: &str, sum: Option<&str>, latest: bool) -> String {
        let tag = format!("v{version}");
        let dir = self.root.join("mirror").join("download").join(&tag);
        let stage = self.root.join(format!("stage-{version}"));
        fs::create_dir_all(&dir).unwrap();
        fs::create_dir_all(&stage).unwrap();
        let script = stage.join(prog);
        fs::write(&script, format!("#!/bin/sh\necho '{prints}'\n")).unwrap();
        fs::set_permissions(&script, fs::Permissions::from_mode(0o755)).unwrap();
        fs::write(stage.join("README.md"), "readme\n").unwrap();
        let name = format!("herdr-tools-{version}-{}.tar.gz", target());
        let st = Command::new("tar")
            .args([
                "-czf",
                &dir.join(&name).display().to_string(),
                "-C",
                &stage.display().to_string(),
                prog,
                "README.md",
            ])
            .status()
            .unwrap();
        assert!(st.success());
        let h = sum.map(str::to_string).unwrap_or_else(|| sha256(&dir.join(&name)));
        fs::write(
            dir.join("SHA256SUMS"),
            format!("{h}  {name}\n{}  herdr-tools-{version}-other.zip\n", "0".repeat(64)),
        )
        .unwrap();
        if latest {
            fs::write(self.root.join("mirror").join("latest"), format!("{tag}\n")).unwrap();
        }
        name
    }

    fn env(&self, extra: &[(&str, &str)]) -> EnvMap {
        let mut e = self.world.env_with(&[
            ("HERDR_TOOLS_BASE_URL", &format!("file://{}", self.root.join("mirror").display())),
            ("HERDR_TOOLS_CURL", &host_tool("curl").unwrap()),
            ("HERDR_TOOLS_TAR", &host_tool("tar").unwrap()),
            ("HERDR_TOOLS_GH", "/nonexistent/gh"),
        ]);
        for (k, v) in extra {
            e.insert(k.to_string(), v.to_string());
        }
        // GNU tar runs gzip from PATH.
        let tar_dir = Path::new(&host_tool("tar").unwrap()).parent().unwrap().display().to_string();
        let path = format!("{}:{tar_dir}", e["PATH"]);
        e.insert("PATH".into(), path);
        e
    }

    fn run(&self, args: &[&str], env: &EnvMap) -> Out {
        wait_timeout(self.spawn(args, env), std::time::Duration::from_secs(60))
    }

    /// `run`, but everything it started is killed after `secs`: for a bug that would start processes without end.
    fn run_bounded(&self, args: &[&str], env: &EnvMap, secs: u64) -> Out {
        let child = self.spawn(args, env);
        let group = child.id() as i32;
        let (done, wait) = std::sync::mpsc::channel::<()>();
        let guard = std::thread::spawn(move || {
            if wait.recv_timeout(std::time::Duration::from_secs(secs)).is_err() {
                // SAFETY: plain kill(2) on the process group `spawn` made; its leader is not reaped before `done`
                // unless it has already ended.
                unsafe { libc::kill(-group, libc::SIGKILL) };
            }
        });
        let o = wait_timeout(child, std::time::Duration::from_secs(secs + 30));
        let _ = done.send(());
        guard.join().unwrap();
        o
    }

    /// Start the program as the leader of its own process group.
    fn spawn(&self, args: &[&str], env: &EnvMap) -> std::process::Child {
        let mut c = Command::new(&self.exe);
        c.args(args).env_clear().envs(env).current_dir(&self.root);
        c.stdin(std::process::Stdio::null());
        c.stdout(std::process::Stdio::piped()).stderr(std::process::Stdio::piped()).process_group(0);
        // A test thread that forks while another one still has a file it just wrote open makes exec fail with
        // ETXTBSY for a moment (the child holds the write descriptor until its own exec): try again.
        let mut tries = 0;
        loop {
            match c.spawn() {
                Err(e) if e.kind() == std::io::ErrorKind::ExecutableFileBusy && tries < 50 => {
                    tries += 1;
                    std::thread::sleep(std::time::Duration::from_millis(20));
                }
                r => break r.unwrap(),
            }
        }
    }

    fn version(&self) -> String {
        let o = Command::new(&self.exe).arg("version").output().unwrap();
        String::from_utf8_lossy(&o.stdout).trim().to_string()
    }
}

#[test]
fn updates_to_the_latest_release_from_a_mirror() {
    let Some(f) = Fixture::new("su-ok") else { return };
    let next = bump(V, 1);
    f.publish(&next, &format!("hrdr {next}"), None, true);
    let env = f.env(&[]);

    let r = f.run(&["self-update", "--check"], &env);
    assert_eq!(r.status, 10, "{}{}", r.stdout, r.stderr);
    assert!(r.stdout.contains(&format!("release v{next} is newer")), "{}", r.stdout);

    let r = f.run(&["self-update", "--dry-run"], &env);
    assert_eq!(r.status, 0, "{}", r.stderr);
    assert_eq!(f.version(), format!("hrdr {V}"), "dry run replaced nothing");

    // No terminal and no --yes: the plan only.
    let r = f.run(&["self-update"], &env);
    assert_eq!(r.status, 0, "{}", r.stderr);
    assert!(r.stdout.contains("Not applied: re-run with --yes"), "{}", r.stdout);
    assert_eq!(f.version(), format!("hrdr {V}"));

    let r = f.run(&["self-update", "--yes"], &env);
    assert_eq!(r.status, 0, "{}{}", r.stdout, r.stderr);
    assert!(r.stdout.contains("sha256 ok"), "{}", r.stdout);
    assert!(r.stdout.contains(&format!("hrdr {V} -> {next}")), "{}", r.stdout);
    assert!(r.stdout.contains("Next: hrdr install --update"), "{}", r.stdout);
    assert_eq!(f.version(), format!("hrdr {next}"));
    let left: Vec<_> = fs::read_dir(f.exe.parent().unwrap()).unwrap().flatten().map(|e| e.file_name()).collect();
    assert_eq!(left.len(), 1, "no temporary file left beside the binary: {left:?}");
}

#[test]
fn up_to_date_and_never_downgrades_without_to() {
    let Some(f) = Fixture::new("su-same") else { return };
    f.publish(V, &format!("hrdr {V}"), None, true);
    let env = f.env(&[]);
    let r = f.run(&["self-update", "--check"], &env);
    assert_eq!(r.status, 0, "{}{}", r.stdout, r.stderr);
    assert!(r.stdout.contains("up to date"), "{}", r.stdout);
    let r = f.run(&["self-update", "--yes"], &env);
    assert_eq!((r.status, r.stdout.contains("nothing to do")), (0, true), "{}", r.stdout);

    let Some(f) = Fixture::new("su-older") else { return };
    let older = bump(V, -1);
    if older == V {
        return; // x.y.0 with y = 0: nothing older to publish
    }
    f.publish(&older, &format!("hrdr {older}"), None, true);
    let env = f.env(&[]);
    let r = f.run(&["self-update", "--yes"], &env);
    assert_eq!(r.status, 0, "{}", r.stderr);
    assert!(r.stdout.contains("is newer than the latest release"), "{}", r.stdout);
    assert_eq!(f.version(), format!("hrdr {V}"));
    // --to names it: an explicit downgrade.
    let r = f.run(&["self-update", "--yes", "--to", &older], &env);
    assert_eq!(r.status, 0, "{}{}", r.stdout, r.stderr);
    assert!(r.stdout.contains("downgrade"), "{}", r.stdout);
    assert_eq!(f.version(), format!("hrdr {older}"));
}

#[test]
fn refuses_a_checksum_mismatch_and_a_binary_that_is_not_the_release() {
    let Some(f) = Fixture::new("su-bad") else { return };
    let next = bump(V, 1);
    f.publish(&next, &format!("hrdr {next}"), Some(&"ab".repeat(32)), true);
    let r = f.run(&["self-update", "--yes"], &f.env(&[]));
    assert_eq!(r.status, 1);
    assert!(r.stderr.contains("does not match SHA256SUMS"), "{}", r.stderr);
    assert_eq!(f.version(), format!("hrdr {V}"));

    f.publish(&next, "hrdr 9.9.9", None, true);
    let r = f.run(&["self-update", "--yes"], &f.env(&[]));
    assert_eq!(r.status, 1);
    assert!(r.stderr.contains("nothing replaced"), "{}", r.stderr);
    assert_eq!(f.version(), format!("hrdr {V}"));

    // A release without this machine's archive.
    let tag_dir = f.root.join("mirror").join("download").join(format!("v{next}"));
    for e in fs::read_dir(&tag_dir).unwrap().flatten() {
        if e.file_name().to_string_lossy().ends_with(".tar.gz") {
            fs::remove_file(e.path()).unwrap();
        }
    }
    let r = f.run(&["self-update", "--yes"], &f.env(&[]));
    assert_eq!(r.status, 1);
    assert!(r.stderr.contains("has no herdr-tools-"), "{}", r.stderr);
}

/// A loopback HTTP/1.1 server; `routes` gets its base URL and returns path -> (status, body). Records every request's
/// path and headers.
type Seen = Arc<Mutex<Vec<(String, BTreeMap<String, String>)>>>;

struct Server {
    url: String,
    seen: Seen,
}

fn serve(routes: impl FnOnce(&str) -> BTreeMap<String, (u16, Vec<u8>)>) -> Server {
    let l = TcpListener::bind("127.0.0.1:0").unwrap();
    let url = format!("http://{}", l.local_addr().unwrap());
    let routes = routes(&url);
    let seen = Arc::new(Mutex::new(Vec::new()));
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
    Server { url, seen }
}

/// The REST API's answer for a release, with asset URLs on `base`.
fn release_json(base: &str, version: &str, name: &str) -> Vec<u8> {
    json!({"tag_name": format!("v{version}"), "assets": [
        {"name": name, "url": format!("{base}/assets/1"), "browser_download_url": format!("{base}/dl/1")},
        {"name": "SHA256SUMS", "url": format!("{base}/assets/2"), "browser_download_url": format!("{base}/dl/2")},
    ]})
    .to_string()
    .into_bytes()
}

#[test]
fn a_token_goes_to_the_api_and_the_asset_download_as_a_header() {
    let Some(f) = Fixture::new("su-api") else { return };
    let next = bump(V, 1);
    let name = f.publish(&next, &format!("hrdr {next}"), None, false);
    let dir = f.root.join("mirror").join("download").join(format!("v{next}"));
    let (archive, sums) = (fs::read(dir.join(&name)).unwrap(), fs::read(dir.join("SHA256SUMS")).unwrap());
    let srv = serve(|base| {
        let mut r = BTreeMap::new();
        r.insert("/repos/o/r/releases/latest".to_string(), (200, release_json(base, &next, &name)));
        r.insert("/assets/1".to_string(), (200, archive));
        r.insert("/assets/2".to_string(), (200, sums));
        r
    });
    let env = f.env(&[
        ("HERDR_TOOLS_BASE_URL", ""),
        ("HERDR_TOOLS_API_URL", &srv.url),
        ("HERDR_TOOLS_REPO", "o/r"),
        ("GH_TOKEN", "tok-123"),
    ]);
    let r = f.run(&["self-update", "--yes"], &env);
    assert_eq!(r.status, 0, "{}{}", r.stdout, r.stderr);
    assert!(r.stdout.contains("curl with GH_TOKEN"), "{}", r.stdout);
    assert_eq!(f.version(), format!("hrdr {next}"));
    let seen = srv.seen.lock().unwrap().clone();
    let paths: Vec<&str> = seen.iter().map(|(p, _)| p.as_str()).collect();
    assert_eq!(paths, ["/repos/o/r/releases/latest", "/assets/2", "/assets/1"]);
    for (p, h) in &seen {
        assert_eq!(h.get("authorization").map(String::as_str), Some("Bearer tok-123"), "{p}");
    }
    assert_eq!(seen[2].1.get("accept").map(String::as_str), Some("application/octet-stream"));
}

#[test]
fn anonymous_downloads_use_the_public_urls_and_a_404_says_what_to_do() {
    let Some(f) = Fixture::new("su-anon") else { return };
    let next = bump(V, 1);
    let name = f.publish(&next, &format!("hrdr {next}"), None, false);
    let dir = f.root.join("mirror").join("download").join(format!("v{next}"));
    let (archive, sums) = (fs::read(dir.join(&name)).unwrap(), fs::read(dir.join("SHA256SUMS")).unwrap());
    let srv = serve(|base| {
        let mut r = BTreeMap::new();
        r.insert("/repos/o/r/releases/latest".to_string(), (200, release_json(base, &next, &name)));
        r.insert("/dl/1".to_string(), (200, archive));
        r.insert("/dl/2".to_string(), (200, sums));
        r
    });
    let env = f.env(&[("HERDR_TOOLS_BASE_URL", ""), ("HERDR_TOOLS_API_URL", &srv.url), ("HERDR_TOOLS_REPO", "o/r")]);
    let r = f.run(&["self-update", "--yes"], &env);
    assert_eq!(r.status, 0, "{}{}", r.stdout, r.stderr);
    assert!(r.stdout.contains("curl (anonymous)"), "{}", r.stdout);
    let seen = srv.seen.lock().unwrap().clone();
    assert!(seen.iter().all(|(_, h)| !h.contains_key("authorization")));
    assert_eq!(
        seen.iter().map(|(p, _)| p.as_str()).collect::<Vec<_>>(),
        ["/repos/o/r/releases/latest", "/dl/2", "/dl/1"]
    );

    // A private repo answers 404 to an anonymous client.
    let Some(f) = Fixture::new("su-anon-404") else { return };
    let env =
        f.env(&[("HERDR_TOOLS_BASE_URL", ""), ("HERDR_TOOLS_API_URL", &srv.url), ("HERDR_TOOLS_REPO", "o/private")]);
    let r = f.run(&["self-update", "--check"], &env);
    assert_eq!(r.status, 1);
    for want in
        ["was not found on github.com/o/private", "releases", "private fork or mirror", "gh auth login", "GH_TOKEN"]
    {
        assert!(r.stderr.contains(want), "{want}: {}", r.stderr);
    }
}

#[test]
fn doctor_checks_the_release_only_when_asked() {
    let Some(f) = Fixture::new("su-doctor") else { return };
    let next = bump(V, 1);
    f.publish(&next, &format!("hrdr {next}"), None, true);
    let env = f.env(&[]);
    let ids = |o: &Out| -> Vec<Value> { parse(&o.stdout).as_array().unwrap().clone() };
    let r = f.run(&["doctor", "--json"], &env);
    assert!(ids(&r).iter().all(|c| c["id"] != "version"), "never by default");
    let r = f.run(&["doctor", "--json", "--online"], &env);
    let v = ids(&r).into_iter().find(|c| c["id"] == "version").expect("a version check");
    assert_eq!(v["status"], "warn");
    assert_eq!(v["fix"], "hrdr self-update");
    assert!(v["message"].as_str().unwrap().contains(&format!("v{next}")));
    // Unreachable: a skip, not a failure.
    let env = f.env(&[("HERDR_TOOLS_BASE_URL", "file:///nonexistent/mirror")]);
    let r = f.run(&["doctor", "--json", "--online"], &env);
    let v = ids(&r).into_iter().find(|c| c["id"] == "version").unwrap();
    assert_eq!(v["status"], "skip", "{v}");
}

/// A gh that is logged in, serves the release from the fixture mirror, answers `api repos/<repo>` with `api`, and
/// logs every `attestation` call's arguments to <root>/attest.log (exit `verify_exit`).
fn fake_gh(f: &Fixture, next: &str, name: &str, api: &str, verify_exit: i32) -> PathBuf {
    let dl = f.root.join("mirror").join("download").join(format!("v{next}"));
    let gh = f.root.join("gh");
    let log = f.root.join("attest.log");
    fs::write(
        &gh,
        format!(
            "#!/bin/sh\ncase \"$1 $2\" in\n\
             'auth status') exit 0 ;;\n\
             'release view') echo '{{\"tagName\":\"v{next}\",\"assets\":[{{\"name\":\"{name}\"}},{{\"name\":\"SHA256SUMS\"}}]}}' ;;\n\
             'release download') while [ $# -gt 0 ]; do case \"$1\" in --pattern) p=$2 ;; --dir) d=$2 ;; esac; shift; done; /bin/cp \"{dl}/$p\" \"$d/$p\" ;;\n\
             'api '*) echo '{api}' ;;\n\
             'attestation verify') shift 2; printf '%s\\n' \"$@\" > '{log}'; exit {verify_exit} ;;\n\
             *) exit 1 ;;\n\
             esac\n",
            dl = dl.display(),
            log = log.display()
        ),
    )
    .unwrap();
    fs::set_permissions(&gh, fs::Permissions::from_mode(0o755)).unwrap();
    gh
}

#[test]
fn provenance_is_pinned_to_the_release_workflow() {
    let Some(f) = Fixture::new("su-attest") else { return };
    let next = bump(V, 1);
    let name = f.publish(&next, &format!("hrdr {next}"), None, false);
    let gh = fake_gh(&f, &next, &name, "false", 0);
    let env = f.env(&[
        ("HERDR_TOOLS_BASE_URL", ""),
        ("HERDR_TOOLS_GH", &gh.display().to_string()),
        ("HERDR_TOOLS_REPO", "o/r"),
    ]);
    let r = f.run(&["self-update", "--yes"], &env);
    assert_eq!(r.status, 0, "{}{}", r.stdout, r.stderr);
    assert!(
        r.stdout.contains("provenance ok: gh attestation verify (signed by o/r/.github/workflows/release.yml)"),
        "{}",
        r.stdout
    );
    let args: Vec<String> = fs::read_to_string(f.root.join("attest.log")).unwrap().lines().map(String::from).collect();
    let pair = |flag: &str| args.iter().position(|a| a == flag).and_then(|i| args.get(i + 1)).cloned();
    assert_eq!(pair("--repo").as_deref(), Some("o/r"), "{args:?}");
    assert_eq!(pair("--signer-workflow").as_deref(), Some("o/r/.github/workflows/release.yml"), "{args:?}");
    assert_eq!(f.version(), format!("hrdr {next}"));

    // A refused attestation replaces nothing.
    let Some(f) = Fixture::new("su-attest-bad") else { return };
    let name = f.publish(&next, &format!("hrdr {next}"), None, false);
    let gh = fake_gh(&f, &next, &name, "false", 1);
    let env = f.env(&[
        ("HERDR_TOOLS_BASE_URL", ""),
        ("HERDR_TOOLS_GH", &gh.display().to_string()),
        ("HERDR_TOOLS_REPO", "o/r"),
    ]);
    let r = f.run(&["self-update", "--yes"], &env);
    assert_eq!(r.status, 1, "{}{}", r.stdout, r.stderr);
    assert!(r.stderr.contains("gh attestation verify refused"), "{}", r.stderr);
    assert_ne!(f.version(), format!("hrdr {next}"));
}

#[test]
fn a_failed_visibility_lookup_is_not_reported_as_a_private_repo() {
    // gh logged in, the release downloads through it, but `gh api repos/<repo>` fails: provenance is not checked,
    // and the output must say why, not claim the repo is private.
    let Some(f) = Fixture::new("su-gh") else { return };
    let next = bump(V, 1);
    let name = f.publish(&next, &format!("hrdr {next}"), None, false);
    let dl = f.root.join("mirror").join("download").join(format!("v{next}"));
    let gh = f.root.join("gh");
    fs::write(
        &gh,
        format!(
            "#!/bin/sh\ncase \"$1 $2\" in\n\
             'auth status') exit 0 ;;\n\
             'release view') echo '{{\"tagName\":\"v{next}\",\"assets\":[{{\"name\":\"{name}\"}},{{\"name\":\"SHA256SUMS\"}}]}}' ;;\n\
             'release download') while [ $# -gt 0 ]; do case \"$1\" in --pattern) p=$2 ;; --dir) d=$2 ;; esac; shift; done; /bin/cp \"{dl}/$p\" \"$d/$p\" ;;\n\
             *) echo 'HTTP 502: Bad Gateway' >&2; exit 1 ;;\n\
             esac\n",
            dl = dl.display()
        ),
    )
    .unwrap();
    fs::set_permissions(&gh, fs::Permissions::from_mode(0o755)).unwrap();
    let env = f.env(&[("HERDR_TOOLS_BASE_URL", ""), ("HERDR_TOOLS_GH", &gh.display().to_string())]);
    let r = f.run(&["self-update", "--yes"], &env);
    assert_eq!(r.status, 0, "{}{}", r.stdout, r.stderr);
    assert!(r.stdout.contains("via gh"), "{}", r.stdout);
    assert!(!r.stdout.contains("private"), "{}", r.stdout);
    assert!(
        r.stdout.contains("WARNING: provenance not checked (could not ask GitHub") && r.stdout.contains("HTTP 502"),
        "{}",
        r.stdout
    );
    assert_eq!(f.version(), format!("hrdr {next}"));
}

/// The program under its old name, as the self-update of a release up to v0.6.4 leaves it.
fn under_the_old_name(f: &mut Fixture) -> PathBuf {
    let new = f.exe.clone();
    f.exe = new.with_file_name("herdr-tools");
    fs::rename(&new, &f.exe).unwrap();
    new
}

#[test]
fn the_release_archive_is_what_a_self_update_from_before_the_rename_expects() {
    // package.sh packs this very build: v0.6.4 takes `herdr-tools` from the archive and wants that name and the new
    // version from it; from here on it is `hrdr`.
    let Some(f) = Fixture::new("su-pack") else { return };
    let target = match (std::env::consts::OS, std::env::consts::ARCH) {
        ("linux" | "macos", "x86_64" | "aarch64") if host_tool("gzip").is_some() && host_tool("bash").is_some() => {
            target()
        }
        _ => return,
    };
    let bins = f.root.join("bins");
    fs::create_dir_all(bins.join(target)).unwrap();
    fs::copy(BIN, bins.join(target).join("hrdr")).unwrap();
    let dist = f.root.join("dist");
    let o = Command::new("bash")
        .arg(repo(".github/scripts/package.sh"))
        .args([&bins.display().to_string(), V, &dist.display().to_string()])
        .env("TARGETS", target)
        .current_dir(REPO)
        .output()
        .unwrap();
    assert!(o.status.success(), "{}", String::from_utf8_lossy(&o.stderr));
    let x = f.root.join("x");
    fs::create_dir_all(&x).unwrap();
    let archive = dist.join(format!("herdr-tools-{V}-{target}.tar.gz"));
    let ok = Command::new("tar").arg("-xzf").arg(&archive).arg("-C").arg(&x).status().unwrap().success();
    assert!(ok, "{}", archive.display());
    for name in ["hrdr", "herdr-tools"] {
        let o = Command::new(x.join(name)).arg("version").output().unwrap();
        assert_eq!(String::from_utf8_lossy(&o.stdout).trim(), format!("{name} {V}"));
    }
}

#[test]
fn under_the_old_name_install_continues_as_hrdr() {
    let Some(mut f) = Fixture::new("su-old-install") else { return };
    let hrdr = under_the_old_name(&mut f);
    let env = f.env(&[]);
    // Read-only commands change nothing.
    for args in [&["version"][..], &["doctor"], &["install", "--dry-run"], &["self-update", "--help"]] {
        f.run(args, &env);
        assert!(!hrdr.exists(), "{args:?}");
    }
    let args = ["install", "--only", "watcher", "--yes"];
    let r = f.run(&args, &env);
    assert_eq!(r.status, 0, "{}{}", r.stdout, r.stderr);
    assert!(r.stderr.contains("herdr-tools is now called hrdr"), "{}", r.stderr);
    assert!(f.exe.is_file(), "the old name stays for running sessions");
    let run = &f.world.of("run")[0];
    let i = run.iter().position(|a| a == "--").unwrap();
    assert_eq!(run[i + 1..], [hrdr.display().to_string(), "watch".into(), "run".into()], "started as hrdr");

    // An older hrdr beside it is brought up to this version; one that is not ours is left alone.
    let script = |body: &str| {
        // Written by cp, not by this process: a test thread forking meanwhile would make running it fail (ETXTBSY).
        let src = hrdr.with_file_name("script");
        fs::write(&src, body).unwrap();
        fs::remove_file(&hrdr).unwrap();
        assert!(Command::new("cp").arg(&src).arg(&hrdr).status().unwrap().success());
        fs::set_permissions(&hrdr, fs::Permissions::from_mode(0o755)).unwrap();
    };
    script("#!/bin/sh\necho 'hrdr 0.0.1'\n");
    f.run(&args, &env);
    assert_eq!(fs::read(&hrdr).unwrap(), fs::read(BIN).unwrap());
    // The installers put a release from before the rename under both names: that one is ours too.
    script("#!/bin/sh\necho 'herdr-tools 0.6.4'\n");
    let r = f.run(&args, &env);
    assert_eq!(r.status, 0, "{}{}", r.stdout, r.stderr);
    assert_eq!(fs::read(&hrdr).unwrap(), fs::read(BIN).unwrap());
    script("#!/bin/sh\necho 'other 1.0.0'\n");
    let r = f.run(&args, &env);
    assert_eq!(r.status, 1, "{}{}", r.stdout, r.stderr);
    assert!(r.stderr.contains("is not this program"), "{}", r.stderr);
    assert!(fs::read_to_string(&hrdr).unwrap().contains("other"));
}

#[test]
fn a_link_named_hrdr_to_the_old_name_is_replaced_not_run_for_ever() {
    let Some(mut f) = Fixture::new("su-old-link") else { return };
    let hrdr = under_the_old_name(&mut f);
    let env = f.env(&[]);
    for args in [&["install", "--only", "watcher", "--yes"][..], &["self-update"], &["watch", "start"]] {
        let _ = fs::remove_file(&hrdr);
        std::os::unix::fs::symlink("herdr-tools", &hrdr).unwrap();
        let r = f.run_bounded(args, &env, 10);
        assert!(r.stderr.contains("herdr-tools is now called hrdr"), "{args:?}: {}{}", r.stdout, r.stderr);
        assert!(!r.stderr.contains("again: remove it"), "{args:?}: {}", r.stderr);
        assert!(fs::symlink_metadata(&hrdr).unwrap().is_file(), "{args:?}: a file of its own, not a link");
        for p in [&hrdr, &f.exe] {
            assert_eq!(fs::read(p).unwrap(), fs::read(BIN).unwrap(), "{args:?}: {}", p.display());
        }
        if args[0] == "install" {
            assert_eq!(r.status, 0, "{}{}", r.stdout, r.stderr);
        }
    }
}

#[test]
fn a_command_that_was_handed_over_is_never_handed_over_again() {
    let Some(mut f) = Fixture::new("su-old-twice") else { return };
    let hrdr = under_the_old_name(&mut f);
    let env = f.env(&[("HERDR_TOOLS_HANDED_OVER", "1")]);
    let r = f.run_bounded(&["install", "--only", "watcher", "--yes"], &env, 10);
    assert_eq!(r.status, 1, "{}{}", r.stdout, r.stderr);
    assert!(r.stderr.contains("runs herdr-tools again"), "{}", r.stderr);
    assert!(!hrdr.exists() && f.world.of("run").is_empty());
}

#[test]
fn a_hook_under_the_old_name_puts_hrdr_in_place_without_a_word() {
    let Some(mut f) = Fixture::new("su-old-hook") else { return };
    let hrdr = under_the_old_name(&mut f);
    let env = f.env(&[]);
    let r = f.run(&["hook", "bg-report"], &env);
    assert_eq!((r.status, r.stdout.as_str(), r.stderr.as_str()), (0, "", ""));
    assert_eq!(fs::read(&hrdr).unwrap(), fs::read(BIN).unwrap());
    let o = Command::new(&hrdr).arg("version").output().unwrap();
    assert_eq!(String::from_utf8_lossy(&o.stdout).trim(), format!("hrdr {V}"));
}

#[test]
fn a_release_from_before_the_rename_is_refused() {
    let Some(f) = Fixture::new("su-prerename") else { return };
    let older = bump(V, -1);
    f.publish_as("herdr-tools", &older, &format!("herdr-tools {older}"), None, false);
    let r = f.run(&["self-update", "--yes", "--to", &older], &f.env(&[]));
    if older != V {
        assert_eq!(r.status, 1, "{}{}", r.stdout, r.stderr);
        assert!(r.stderr.contains("from before herdr-tools became hrdr"), "{}", r.stderr);
    }
    assert_eq!(f.version(), format!("hrdr {V}"));
}
