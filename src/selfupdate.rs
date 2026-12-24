// selfupdate.rs: `hrdr self-update` (replace this binary with a GitHub release) and the release lookup behind
// `doctor --online`. No HTTP client in the binary: downloads go through programs found on PATH, run from argument
// vectors with timeouts (proc), in this order:
//   HERDR_TOOLS_BASE_URL   a mirror or test folder: <base>/latest holds the tag, <base>/download/<tag>/<file> the files
//   gh                   when it is logged in: `gh release view/download` (also reads a private fork or mirror)
//   curl + a token       GH_TOKEN or GITHUB_TOKEN, through the REST API (a private fork or mirror); the token goes to
//                        curl on stdin (`--config -`), never in its arguments
//   curl                 anonymous, the public release (no login needed)
// curl ships with macOS, every Linux this targets, and Windows 10 1803+ (curl.exe), as does tar (bsdtar on Windows,
// which also reads .zip). Every archive is checked against the release's SHA256SUMS; when the repo is public and gh is
// logged in, also against GitHub's build provenance (`gh attestation verify`, signed by the repo's release workflow);
// a check that could not run is said in the output, never skipped silently. The new binary must run and report
// the expected version before it replaces this one.
//
// Replacing a running program: Unix writes a temporary file in the same folder and renames it over (the running
// process keeps the old inode). Windows cannot overwrite a running .exe but can rename it: hrdr.exe becomes
// hrdr.old.exe (hrdr.old-<n>.exe when an older one is still running), the new file takes its name, and the
// next self-update or install removes the old ones it can.
use serde_json::Value;
use std::fs;
use std::io::IsTerminal;
use std::path::{Path, PathBuf};

use crate::env::Env;
use crate::proc::{run, run_attached, run_input, which, RunResult};
use crate::tools::{cmp_version, DEFAULT_SOURCE, VERSION};
use crate::util::{err, out, sha256_hex};

/// `self-update --check`: a newer release exists.
pub const EXIT_NEWER: i32 = 10;

pub const USAGE: &str = "usage: hrdr self-update [--check] [--to <version>] [--dry-run] [--yes] [--and-install]
                             [--skip-attestation]
  Replace this hrdr with the latest GitHub release, never an older one unless --to names it.
  --check             only compare: exit 0 up to date, 10 a newer release exists, 1 could not check
  --to <version>      install this release (vX.Y.Z or X.Y.Z), older or newer
  --dry-run           say what would happen; download and replace nothing
  --yes               do not ask (without it a terminal gets a y/N prompt; no terminal: plan only)
  --and-install       afterwards run the new binary's `install --update` (adding --yes if given here)
  --skip-attestation  do not require GitHub's build provenance (checked with gh, when it is installed and logged in)
Downloads, first that applies: HERDR_TOOLS_BASE_URL (a mirror); gh, when logged in; GH_TOKEN or GITHUB_TOKEN with
curl (for a private fork or mirror); curl, anonymous (the public releases, no login needed). Every archive is checked
against the release's SHA256SUMS. HERDR_TOOLS_REPO names another owner/repo.
Exit codes: 0 updated or nothing to do; 1 an error (nothing replaced); 2 usage; 10 (--check) a newer release exists.";

const CURL_MS: u64 = 300_000;
const API_MS: u64 = 30_000;

#[derive(Debug, Default)]
struct Opts {
    check: bool,
    to: Option<String>,
    dry_run: bool,
    yes: bool,
    and_install: bool,
    skip_attestation: bool,
    help: bool,
}

fn parse_args(argv: &[String]) -> Result<Opts, String> {
    let mut o = Opts::default();
    let mut i = 0;
    while i < argv.len() {
        match argv[i].as_str() {
            "--check" => o.check = true,
            "--dry-run" => o.dry_run = true,
            "--yes" | "-y" => o.yes = true,
            "--and-install" => o.and_install = true,
            "--skip-attestation" => o.skip_attestation = true,
            "--help" | "-h" => o.help = true,
            "--to" => {
                i += 1;
                o.to = Some(argv.get(i).ok_or("--to needs a version")?.clone());
            }
            a if a.starts_with("--to=") => o.to = Some(a["--to=".len()..].to_string()),
            a => return Err(format!("unknown argument {a}")),
        }
        i += 1;
    }
    if let Some(t) = &o.to {
        o.to = Some(norm_tag(t).ok_or_else(|| format!("--to {t}: not a version like v1.2.3"))?);
    }
    Ok(o)
}

/// "v1.2.3" or "1.2.3" -> "v1.2.3"; anything else -> None.
pub fn norm_tag(s: &str) -> Option<String> {
    let t = s.trim();
    let bare = t.strip_prefix('v').unwrap_or(t);
    let parts: Vec<&str> = bare.split('.').collect();
    let ok = parts.len() == 3
        && parts.iter().all(|p| !p.is_empty() && p.len() <= 9 && p.bytes().all(|b| b.is_ascii_digit()));
    ok.then(|| format!("v{bare}"))
}

/// The release target for an OS and CPU, as `std::env::consts` names them.
pub fn target_for(os: &str, arch: &str) -> Option<&'static str> {
    Some(match (os, arch) {
        ("linux", "x86_64") => "x86_64-unknown-linux-musl",
        ("linux", "aarch64") => "aarch64-unknown-linux-musl",
        ("macos", "x86_64") => "x86_64-apple-darwin",
        ("macos", "aarch64") => "aarch64-apple-darwin",
        ("windows", "x86_64") => "x86_64-pc-windows-msvc",
        ("windows", "aarch64") => "aarch64-pc-windows-msvc",
        _ => return None,
    })
}

/// herdr-tools-<version>-<target>.tar.gz, or .zip for Windows (.github/scripts/package.sh makes them).
pub fn asset_name(version: &str, target: &str) -> String {
    let ext = if target.contains("-windows-") { "zip" } else { "tar.gz" };
    format!("herdr-tools-{}-{target}.{ext}", version.trim_start_matches('v'))
}

/// The sha256 SHA256SUMS lists for `name` ("<hex>  <name>" or "<hex> *<name>"), lower case.
pub fn sum_for(sums: &str, name: &str) -> Option<String> {
    sums.lines().find_map(|l| {
        let mut it = l.split_whitespace();
        let (h, n) = (it.next()?, it.next()?);
        let ok = h.len() == 64 && h.bytes().all(|b| b.is_ascii_hexdigit());
        (ok && n.trim_start_matches('*') == name).then(|| h.to_ascii_lowercase())
    })
}

#[derive(Debug, Clone)]
struct Asset {
    name: String,
    api_url: String,
    download_url: String,
}

#[derive(Debug, Clone)]
struct Release {
    tag: String,
    assets: Vec<Asset>,
}

#[derive(Debug, Clone)]
enum Via {
    Base(String),
    Gh(String),
    Api { api: String, token: Option<String> },
}

impl Via {
    fn describe(&self) -> &'static str {
        match self {
            Via::Base(_) => "HERDR_TOOLS_BASE_URL",
            Via::Gh(_) => "gh",
            Via::Api { token: Some(_), .. } => "curl with GH_TOKEN/GITHUB_TOKEN",
            Via::Api { token: None, .. } => "curl (anonymous)",
        }
    }
}

struct Net<'a> {
    env: &'a Env,
    repo: String,
    curl: Option<String>,
    via: Via,
}

/// A program: the HERDR_TOOLS_<NAME> override when set (a test seam: debug builds only); on Windows, curl and tar from
/// System32 first (a Git for Windows tar on PATH cannot read .zip); else PATH.
fn tool(env: &Env, var: &str, name: &str) -> Option<String> {
    if let Some(p) = env.test_seam(var) {
        return Some(p.to_string());
    }
    if cfg!(windows) && (name == "curl" || name == "tar") {
        if let Some(root) = env.get("SystemRoot").or_else(|| env.get("SYSTEMROOT")) {
            let p = Path::new(root).join("System32").join(format!("{name}.exe"));
            if p.is_file() {
                return Some(p.display().to_string());
            }
        }
    }
    which(name, env)
}

fn gh_logged_in(gh: &str) -> bool {
    run(gh, &["auth".into(), "status".into()], false, 20_000, &[]).code == 0
}

impl<'a> Net<'a> {
    fn new(env: &'a Env) -> Result<Net<'a>, String> {
        let repo = env.get("HERDR_TOOLS_REPO").unwrap_or(DEFAULT_SOURCE).to_string();
        let ok = |p: &str| !p.is_empty() && p.chars().all(|c| c.is_ascii_alphanumeric() || "._-".contains(c));
        match repo.split_once('/') {
            Some((a, b)) if ok(a) && ok(b) => {}
            _ => return Err(format!("HERDR_TOOLS_REPO={repo} is not owner/repo")),
        }
        let curl = tool(env, "HERDR_TOOLS_CURL", "curl");
        let via = if let Some(b) = env.get("HERDR_TOOLS_BASE_URL").filter(|b| !b.is_empty()) {
            Via::Base(b.trim_end_matches('/').to_string())
        } else if let Some(gh) = tool(env, "HERDR_TOOLS_GH", "gh").filter(|g| gh_logged_in(g)) {
            Via::Gh(gh)
        } else {
            let token = ["GH_TOKEN", "GITHUB_TOKEN"].iter().find_map(|k| env.get(k).filter(|t| !t.is_empty()));
            let api = env.get("HERDR_TOOLS_API_URL").unwrap_or("https://api.github.com").trim_end_matches('/');
            Via::Api { api: api.to_string(), token: token.map(str::to_string) }
        };
        if !matches!(via, Via::Gh(_)) && curl.is_none() {
            return Err(
                "curl was not found on PATH (Windows 10 1803 and later ship curl.exe); install it, or install \
                        and log in to gh (`gh auth login`)"
                    .into(),
            );
        }
        Ok(Net { env, repo, curl, via })
    }

    /// GET `url` with curl; (http status, body). `file://` answers 200 when curl succeeds. `out` writes the body
    /// to that file instead.
    fn get(&self, url: &str, auth: bool, accept: Option<&str>, out: Option<&Path>) -> Result<(u16, String), String> {
        let curl = self.curl.as_deref().ok_or("curl was not found on PATH")?;
        let mut a: Vec<String> = ["-sS", "-L", "--retry", "2", "--connect-timeout", "20", "--max-time", "280"]
            .iter()
            .map(|s| s.to_string())
            .collect();
        if url.starts_with("https://") {
            a.extend(["--proto-redir".into(), "=https".into()]);
        }
        a.extend(["-H".into(), "User-Agent: herdr-tools".into()]);
        if let Some(acc) = accept {
            a.extend(["-H".into(), format!("Accept: {acc}")]);
        }
        let mut input = None;
        if auth {
            if let Via::Api { token: Some(t), .. } = &self.via {
                // curl reads this from stdin: the token never shows in the process list.
                let t = t.replace(['"', '\\', '\n', '\r'], "");
                input = Some(format!("header = \"Authorization: Bearer {t}\"\n").into_bytes());
                a.extend(["--config".into(), "-".into()]);
            }
        }
        match out {
            Some(f) => a.extend(["-o".into(), f.display().to_string(), "-w".into(), "%{http_code}".into()]),
            None => a.extend(["-w".into(), "\n%{http_code}".into()]),
        }
        a.push(url.into());
        let r = run_input(curl, &a, input.as_deref(), crate::proc::cap_timeout(CURL_MS, self.env), &[], false);
        if url.starts_with("file:") && r.code == 37 {
            return Ok((404, String::new())); // FILE_COULDNT_READ_FILE: a mirror folder without that file
        }
        if r.code != 0 {
            return Err(format!("curl {url}: exit {} {}", r.code, r.stderr.trim()));
        }
        let (body, code) = match out {
            Some(_) => (String::new(), r.stdout.trim().to_string()),
            None => match r.stdout.rsplit_once('\n') {
                Some((b, c)) => (b.to_string(), c.trim().to_string()),
                None => (String::new(), r.stdout.trim().to_string()),
            },
        };
        let status = if url.starts_with("file:") { 200 } else { code.parse().unwrap_or(0) };
        Ok((status, body))
    }

    fn not_found(&self, what: &str) -> String {
        let hint = match &self.via {
            Via::Api { token: None, .. } => format!(
                ". Check that the release exists on github.com/{repo}/releases. For a private fork or mirror, log in \
                 to gh (`gh auth login`) or set GH_TOKEN to a token that can read it, then re-run",
                repo = self.repo
            ),
            _ => String::new(),
        };
        format!("{what} was not found on github.com/{}{hint}", self.repo)
    }

    /// The release to install: `want` (a tag), or the latest.
    fn release(&self, want: Option<&str>) -> Result<Release, String> {
        match &self.via {
            Via::Base(base) => {
                let tag = match want {
                    Some(t) => t.to_string(),
                    None => {
                        let (st, body) = self.get(&format!("{base}/latest"), false, None, None)?;
                        if st != 200 {
                            return Err(format!("{base}/latest answered HTTP {st}"));
                        }
                        norm_tag(&body).ok_or_else(|| format!("{base}/latest holds no tag: {:?}", body.trim()))?
                    }
                };
                Ok(Release { tag, assets: Vec::new() })
            }
            Via::Gh(gh) => {
                let mut a: Vec<String> = vec!["release".into(), "view".into()];
                if let Some(t) = want {
                    a.push(t.into());
                }
                a.extend(["--repo".into(), self.repo.clone(), "--json".into(), "tagName,assets".into()]);
                let r = run(gh, &a, false, crate::proc::cap_timeout(API_MS, self.env), &[]);
                if r.code != 0 {
                    let what = want.map(|t| format!("release {t}")).unwrap_or("a release".into());
                    return Err(format!("gh release view: {} ({})", self.not_found(&what), first_line(&r)));
                }
                let v: Value = serde_json::from_str(&r.stdout).map_err(|e| format!("gh release view: {e}"))?;
                let tag = v["tagName"].as_str().unwrap_or("").to_string();
                let assets = v["assets"]
                    .as_array()
                    .map(|a| {
                        a.iter()
                            .filter_map(|x| x["name"].as_str())
                            .map(|n| Asset { name: n.into(), api_url: String::new(), download_url: String::new() })
                            .collect()
                    })
                    .unwrap_or_default();
                Ok(Release { tag, assets })
            }
            Via::Api { api, token } => {
                let url = match want {
                    Some(t) => format!("{api}/repos/{}/releases/tags/{t}", self.repo),
                    None => format!("{api}/repos/{}/releases/latest", self.repo),
                };
                let (st, body) = self.get(&url, token.is_some(), Some("application/vnd.github+json"), None)?;
                match st {
                    200 => {}
                    404 => {
                        let what = want.map(|t| format!("release {t}")).unwrap_or("a release".into());
                        return Err(self.not_found(&what));
                    }
                    401 | 403 => {
                        return Err(format!(
                            "{url} answered HTTP {st}: the token was refused or the API rate limit was hit; log in to \
                             gh (`gh auth login`) or set GH_TOKEN to a token that can read {}",
                            self.repo
                        ))
                    }
                    _ => return Err(format!("{url} answered HTTP {st}")),
                }
                let v: Value = serde_json::from_str(&body).map_err(|e| format!("{url}: {e}"))?;
                let tag = v["tag_name"].as_str().unwrap_or("").to_string();
                let assets = v["assets"]
                    .as_array()
                    .map(|a| {
                        a.iter()
                            .map(|x| Asset {
                                name: x["name"].as_str().unwrap_or("").into(),
                                api_url: x["url"].as_str().unwrap_or("").into(),
                                download_url: x["browser_download_url"].as_str().unwrap_or("").into(),
                            })
                            .collect()
                    })
                    .unwrap_or_default();
                Ok(Release { tag, assets })
            }
        }
    }

    /// Download one file of `rel` into `dir`; its path.
    fn download(&self, rel: &Release, name: &str, dir: &Path) -> Result<PathBuf, String> {
        let dest = dir.join(name);
        let missing = || {
            format!(
                "release {} has no {name}: it was published moments ago (its files are still being attached; retry \
                 in a few minutes), or there is no build for this machine",
                rel.tag
            )
        };
        match &self.via {
            Via::Base(base) => {
                let url = format!("{base}/download/{}/{name}", rel.tag);
                let (st, _) = self.get(&url, false, None, Some(&dest))?;
                if st != 200 {
                    return Err(if st == 404 { missing() } else { format!("{url} answered HTTP {st}") });
                }
            }
            Via::Gh(gh) => {
                if !rel.assets.iter().any(|a| a.name == name) {
                    return Err(missing());
                }
                let a: Vec<String> = vec![
                    "release".into(),
                    "download".into(),
                    rel.tag.clone(),
                    "--repo".into(),
                    self.repo.clone(),
                    "--pattern".into(),
                    name.into(),
                    "--dir".into(),
                    dir.display().to_string(),
                    "--clobber".into(),
                ];
                let r = run(gh, &a, false, crate::proc::cap_timeout(CURL_MS, self.env), &[]);
                if r.code != 0 {
                    return Err(format!("gh release download {} {name}: {}", rel.tag, first_line(&r)));
                }
            }
            Via::Api { token, .. } => {
                let asset = rel.assets.iter().find(|a| a.name == name).ok_or_else(missing)?;
                let (st, _) = if token.is_some() {
                    self.get(&asset.api_url, true, Some("application/octet-stream"), Some(&dest))?
                } else {
                    self.get(&asset.download_url, false, None, Some(&dest))?
                };
                if st != 200 {
                    return Err(format!("downloading {name} of {} answered HTTP {st}", rel.tag));
                }
            }
        }
        if !dest.is_file() {
            return Err(format!("{name} was not downloaded"));
        }
        Ok(dest)
    }

    /// When the repo is public and gh is logged in: `gh attestation verify`, pinned to the repo's release workflow
    /// (the one that attests the archives), so an attestation made by any other workflow of the repo is refused.
    /// Ok(None) = verified; Ok(Some(why)) = not checked, and why.
    fn attest(&self, archive: &Path) -> Result<Option<String>, String> {
        let gh = match &self.via {
            Via::Base(_) => return Ok(Some("HERDR_TOOLS_BASE_URL is set".into())),
            Via::Gh(g) => g.clone(),
            Via::Api { .. } => match tool(self.env, "HERDR_TOOLS_GH", "gh").filter(|g| gh_logged_in(g)) {
                Some(g) => g,
                None => return Ok(Some("it needs gh, installed and logged in (`gh auth login`)".into())),
            },
        };
        let r = run(
            &gh,
            &["api".into(), format!("repos/{}", self.repo), "--jq".into(), ".private".into()],
            false,
            API_MS,
            &[],
        );
        // A failed lookup is not "private": say which it was, so a skipped check is never mistaken for the expected one.
        if r.code != 0 {
            return Ok(Some(format!("could not ask GitHub whether {} is public: {}", self.repo, first_line(&r))));
        }
        if r.stdout.trim() != "false" {
            return Ok(Some("the repo is private (GitHub attests public repos only)".into()));
        }
        let r = run(
            &gh,
            &[
                "attestation".into(),
                "verify".into(),
                archive.display().to_string(),
                "--repo".into(),
                self.repo.clone(),
                "--signer-workflow".into(),
                signer_workflow(&self.repo),
            ],
            false,
            120_000,
            &[],
        );
        if r.code != 0 {
            return Err(format!(
                "gh attestation verify refused {}: {} (re-run with --skip-attestation to install it anyway)",
                archive.display(),
                first_line(&r)
            ));
        }
        Ok(None)
    }
}

/// The workflow that attests the release archives (`.github/workflows/release.yml`), in the
/// `<owner>/<repo>/<path>` form `gh attestation verify --signer-workflow` takes.
fn signer_workflow(repo: &str) -> String {
    format!("{repo}/.github/workflows/release.yml")
}

fn first_line(r: &RunResult) -> String {
    let t = if r.stderr.trim().is_empty() { &r.stdout } else { &r.stderr };
    t.trim().lines().next().unwrap_or("").to_string()
}

/// The latest release's tag, for `doctor --online`.
pub fn latest_tag(env: &Env) -> Result<String, String> {
    let net = Net::new(env)?;
    let rel = net.release(None)?;
    norm_tag(&rel.tag).ok_or_else(|| format!("the latest release's tag {:?} is not vX.Y.Z", rel.tag))
}

/// A private scratch folder for the download, removed on drop.
struct Scratch(PathBuf);

impl Scratch {
    fn new() -> Result<Scratch, String> {
        let base = std::env::temp_dir();
        for _ in 0..8 {
            let p = base.join(format!("herdr-tools-update-{}-{}", std::process::id(), crate::util::token()));
            #[cfg_attr(not(unix), allow(unused_mut))]
            let mut b = fs::DirBuilder::new();
            #[cfg(unix)]
            {
                use std::os::unix::fs::DirBuilderExt;
                b.mode(0o700);
            }
            if b.create(&p).is_ok() {
                return Ok(Scratch(p));
            }
        }
        Err(format!("could not create a folder in {}", base.display()))
    }
}

impl Drop for Scratch {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

fn exe_name(windows: bool) -> &'static str {
    if windows {
        "hrdr.exe"
    } else {
        "hrdr"
    }
}

/// Unpack `archive` into `dir` with tar (bsdtar on Windows reads .zip too); the binary's path.
fn unpack(env: &Env, archive: &Path, dir: &Path, windows: bool) -> Result<PathBuf, String> {
    let tar = tool(env, "HERDR_TOOLS_TAR", "tar").ok_or("tar was not found on PATH")?;
    let flag = if archive.extension().and_then(|e| e.to_str()) == Some("zip") { "-xf" } else { "-xzf" };
    let r = run(
        &tar,
        &[flag.into(), archive.display().to_string(), "-C".into(), dir.display().to_string()],
        false,
        120_000,
        &[],
    );
    if r.code != 0 {
        return Err(format!("tar {flag} {}: {}", archive.display(), first_line(&r)));
    }
    let bin = dir.join(exe_name(windows));
    if !bin.is_file() {
        if dir.join(exe_name(windows).replace(crate::legacy::BIN, crate::legacy::OLD_BIN)).is_file() {
            return Err(format!(
                "{} is from before herdr-tools became hrdr, and self-update cannot go back past that: use install.sh or \
                 install.ps1 with --version to install that release as herdr-tools",
                archive.file_name().unwrap_or_default().to_string_lossy()
            ));
        }
        return Err(format!("{} holds no {}", archive.display(), exe_name(windows)));
    }
    Ok(bin)
}

/// Remove what an earlier Windows update left: <stem>.old.exe and <stem>.old-<n>.exe beside `exe` (also under the
/// program's old name). One still
/// running stays (it is removed next time).
pub fn cleanup_old(exe: &Path) {
    let (Some(dir), Some(stem)) = (exe.parent(), exe.file_stem().and_then(|s| s.to_str())) else { return };
    let Ok(rd) = fs::read_dir(dir) else { return };
    let prefixes = [stem.to_ascii_lowercase(), crate::legacy::OLD_BIN.to_string()].map(|s| format!("{s}.old"));
    for e in rd.flatten() {
        let n = e.file_name().to_string_lossy().to_ascii_lowercase();
        let Some(n) = n.strip_suffix(".exe") else { continue };
        if let Some(rest) = prefixes.iter().find_map(|p| n.strip_prefix(p.as_str())) {
            if rest.is_empty() || (rest.starts_with('-') && rest[1..].bytes().all(|b| b.is_ascii_digit())) {
                let _ = fs::remove_file(e.path());
            }
        }
    }
}

/// Put `new` (a file in any folder) at `exe`. Unix: a temporary file beside `exe`, renamed over it. Windows rules
/// (`windows`): the current file is renamed to <stem>.old.exe first (<stem>.old-<n>.exe when that one is still in
/// use), because a running .exe cannot be overwritten; on failure the old file is put back.
pub fn replace_exe(exe: &Path, new: &Path, windows: bool) -> Result<(), String> {
    let dir = exe.parent().ok_or_else(|| format!("{} has no folder", exe.display()))?;
    let stem = exe.file_stem().and_then(|s| s.to_str()).unwrap_or(crate::legacy::BIN).to_string();
    let tmp = dir.join(format!(".{stem}.new-{}", std::process::id()));
    let _ = fs::remove_file(&tmp);
    // A new file of our own (create_new: O_EXCL, so a symlink or file planted at that name after the remove is
    // refused, never followed), then the bytes copied into it.
    let copied = fs::OpenOptions::new().write(true).create_new(true).open(&tmp).and_then(|mut f| {
        let mut src = fs::File::open(new)?;
        std::io::copy(&mut src, &mut f)?;
        f.sync_all()
    });
    copied.map_err(|e| {
        let _ = fs::remove_file(&tmp);
        format!(
            "cannot write in {}: {e} (re-run as the user who installed it, or reinstall with install.sh)",
            dir.display()
        )
    })?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let mode = fs::metadata(exe).map(|m| m.permissions().mode() & 0o7777).unwrap_or(0o755) | 0o500;
        let _ = fs::set_permissions(&tmp, fs::Permissions::from_mode(mode));
    }
    let fail = |e: std::io::Error, what: &str| {
        let _ = fs::remove_file(&tmp);
        format!("{what}: {e}")
    };
    if !windows {
        return fs::rename(&tmp, exe).map_err(|e| fail(e, &format!("cannot replace {}", exe.display())));
    }
    let mut old = None;
    if exe.exists() {
        for n in 0..10 {
            let name = if n == 0 { format!("{stem}.old.exe") } else { format!("{stem}.old-{n}.exe") };
            let p = dir.join(name);
            // A leftover that is still running cannot be removed: try the next name.
            if p.exists() && fs::remove_file(&p).is_err() {
                continue;
            }
            old = Some(p);
            break;
        }
        let o = old.as_ref().ok_or_else(|| {
            let _ = fs::remove_file(&tmp);
            format!("ten older copies of {} beside it are still running; stop them and retry", exe.display())
        })?;
        fs::rename(exe, o).map_err(|e| fail(e, &format!("cannot move {} aside", exe.display())))?;
    }
    if let Err(e) = fs::rename(&tmp, exe) {
        if let Some(o) = &old {
            let _ = fs::rename(o, exe);
        }
        return Err(fail(e, &format!("cannot put the new {} in place", exe.display())));
    }
    if let Some(o) = old {
        let _ = fs::remove_file(o); // fails while this very process runs from it: cleanup_old gets it next time
    }
    Ok(())
}

fn confirm(q: &str) -> bool {
    use std::io::{BufRead, Write};
    print!("{q} [y/N] ");
    let _ = std::io::stdout().flush();
    let mut a = String::new();
    let _ = std::io::stdin().lock().read_line(&mut a);
    matches!(a.trim().to_ascii_lowercase().as_str(), "y" | "yes")
}

pub fn main(argv: &[String], env: Env) -> i32 {
    let o = match parse_args(argv) {
        Ok(o) => o,
        Err(e) => {
            err(&format!("{e}\n{USAGE}"));
            return 2;
        }
    };
    if o.help {
        out(USAGE);
        return 0;
    }
    match update(&o, &env) {
        Ok(code) => code,
        Err(e) => {
            err(&format!("hrdr self-update: {e}"));
            1
        }
    }
}

fn update(o: &Opts, env: &Env) -> Result<i32, String> {
    let windows = cfg!(windows);
    let exe = std::env::current_exe().map_err(|e| format!("cannot find this program's path: {e}"))?;
    let exe = fs::canonicalize(&exe).unwrap_or(exe);
    if windows && !o.check {
        cleanup_old(&exe);
    }
    let target = target_for(std::env::consts::OS, std::env::consts::ARCH)
        .ok_or_else(|| format!("no release build for {} {}", std::env::consts::OS, std::env::consts::ARCH))?;
    let net = Net::new(env)?;
    let rel = net.release(o.to.as_deref())?;
    let tag = norm_tag(&rel.tag).ok_or_else(|| format!("release tag {:?} is not vX.Y.Z", rel.tag))?;
    let version = tag.trim_start_matches('v').to_string();
    let cmp = cmp_version(&version, VERSION).unwrap_or(0);
    let here = format!("hrdr {VERSION} at {}", exe.display());

    if o.check {
        return Ok(if cmp > 0 {
            out(&format!("{here}: release {tag} is newer (hrdr self-update)"));
            EXIT_NEWER
        } else {
            out(&format!("{here}: up to date (latest release {tag})"));
            0
        });
    }
    if cmp == 0 {
        out(&format!("{here}: already {tag}; nothing to do"));
        return Ok(0);
    }
    if cmp < 0 && o.to.is_none() {
        out(&format!("{here} is newer than the latest release {tag}; nothing to do (--to {tag} installs it)"));
        return Ok(0);
    }
    let name = asset_name(&version, target);
    let verb = if cmp < 0 { "downgrade" } else { "update" };
    out(&format!("{here}: {verb} to {tag} ({name}, via {})", net.via.describe()));
    if o.dry_run {
        out("Dry run: nothing downloaded or replaced.");
        return Ok(0);
    }
    if !o.yes {
        if std::io::stdin().is_terminal() && std::io::stdout().is_terminal() {
            if !confirm("Proceed?") {
                out("Not applied.");
                return Ok(0);
            }
        } else {
            out("Not applied: re-run with --yes.");
            return Ok(0);
        }
    }

    let scratch = Scratch::new()?;
    let sums = net.download(&rel, "SHA256SUMS", &scratch.0)?;
    let archive = net.download(&rel, &name, &scratch.0)?;
    let sums = fs::read_to_string(&sums).map_err(|e| format!("SHA256SUMS: {e}"))?;
    let want = sum_for(&sums, &name).ok_or_else(|| format!("SHA256SUMS of {tag} does not list {name}"))?;
    let got = sha256_hex(&fs::read(&archive).map_err(|e| format!("{name}: {e}"))?);
    if got != want {
        return Err(format!("{name}: sha256 {got} does not match SHA256SUMS ({want}); nothing replaced"));
    }
    out(&format!("  sha256 ok: {name}"));
    if o.skip_attestation {
        out("  provenance: not checked (--skip-attestation)");
    } else {
        match net.attest(&archive)? {
            None => out(&format!("  provenance ok: gh attestation verify (signed by {})", signer_workflow(&net.repo))),
            Some(why) => out(&format!(
                "  WARNING: provenance not checked ({why}): only SHA256SUMS, from the same release, vouches for this \
                 download"
            )),
        }
    }
    let unpacked = scratch.0.join("x");
    fs::create_dir_all(&unpacked).map_err(|e| format!("{}: {e}", unpacked.display()))?;
    let bin = unpack(env, &archive, &unpacked, windows)?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let _ = fs::set_permissions(&bin, fs::Permissions::from_mode(0o755));
    }
    let r = run(&bin.display().to_string(), &["version".into()], false, 30_000, &[]);
    let says = r.stdout.trim().to_string();
    if r.code != 0 || says != format!("hrdr {version}") {
        return Err(format!("the downloaded binary does not run here or is not {version} (it printed {says:?}, exit {}); nothing replaced", r.code));
    }
    replace_exe(&exe, &bin, windows)?;
    out(&format!("hrdr {VERSION} -> {version} at {}", exe.display()));

    let watcher = matches!(crate::watch::running(env), Some(crate::watch::Running::Tools(_)));
    if o.and_install {
        let mut a: Vec<String> = vec!["install".into(), "--update".into()];
        if o.yes {
            a.push("--yes".into());
        }
        out(&format!("Running: {} {}", exe.display(), a.join(" ")));
        let code = run_attached(&exe.display().to_string(), &a, 1_800_000, &[]);
        if code != 0 {
            return Err(format!("`hrdr install --update` exited {code}; the binary itself is updated"));
        }
    } else {
        out("Next: hrdr install --update   (moves the installed plugins, mods and pi extension to this version)");
    }
    if watcher {
        out("The stuck watcher still runs the old binary: hrdr watch restart");
    }
    Ok(0)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tags_and_targets() {
        assert_eq!(norm_tag("0.6.1").as_deref(), Some("v0.6.1"));
        assert_eq!(norm_tag(" v10.20.30\n").as_deref(), Some("v10.20.30"));
        for bad in ["", "v1.2", "1.2.3.4", "v1.2.x", "latest", "v1..2", "vv1.2.3", "1.2.3-rc1"] {
            assert_eq!(norm_tag(bad), None, "{bad}");
        }
        assert_eq!(target_for("linux", "x86_64"), Some("x86_64-unknown-linux-musl"));
        assert_eq!(target_for("macos", "aarch64"), Some("aarch64-apple-darwin"));
        assert_eq!(target_for("windows", "aarch64"), Some("aarch64-pc-windows-msvc"));
        assert_eq!(target_for("freebsd", "x86_64"), None);
        assert_eq!(target_for("linux", "riscv64"), None);
        assert_eq!(asset_name("v0.6.1", "x86_64-pc-windows-msvc"), "herdr-tools-0.6.1-x86_64-pc-windows-msvc.zip");
        assert_eq!(asset_name("0.6.1", "aarch64-apple-darwin"), "herdr-tools-0.6.1-aarch64-apple-darwin.tar.gz");
    }

    #[test]
    fn sums_are_matched_by_exact_name() {
        let h = "a".repeat(64);
        let sums =
            format!("{h}  herdr-tools-1.0.0-x.tar.gz\n{}  *herdr-tools-1.0.0-y.zip\nnot a line\n", "B".repeat(64));
        assert_eq!(sum_for(&sums, "herdr-tools-1.0.0-x.tar.gz"), Some(h.clone()));
        assert_eq!(sum_for(&sums, "herdr-tools-1.0.0-y.zip"), Some("b".repeat(64)));
        assert_eq!(sum_for(&sums, "herdr-tools-1.0.0-x.tar"), None);
        assert_eq!(sum_for(&format!("{}  n\n", "a".repeat(63)), "n"), None);
    }

    #[test]
    fn args() {
        let a = |v: &[&str]| parse_args(&v.iter().map(|s| s.to_string()).collect::<Vec<_>>());
        let o = a(&["--to", "1.2.3", "--yes", "--and-install"]).unwrap();
        assert_eq!((o.to.as_deref(), o.yes, o.and_install), (Some("v1.2.3"), true, true));
        assert_eq!(a(&["--to=v2.0.0"]).unwrap().to.as_deref(), Some("v2.0.0"));
        assert!(a(&["--to"]).is_err());
        assert!(a(&["--to", "nope"]).is_err());
        assert!(a(&["--bogus"]).is_err());
    }

    fn scratch(name: &str) -> PathBuf {
        let d = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("target").join("tmp").join(format!(
            "su-{name}-{}-{}",
            std::process::id(),
            crate::util::token()
        ));
        let _ = fs::remove_dir_all(&d);
        fs::create_dir_all(&d).unwrap();
        d
    }

    #[test]
    fn unix_replace_is_a_rename_over_the_file() {
        let d = scratch("unix");
        let exe = d.join("hrdr");
        let new = d.join("new");
        fs::write(&exe, "old").unwrap();
        fs::write(&new, "new").unwrap();
        replace_exe(&exe, &new, false).unwrap();
        assert_eq!(fs::read_to_string(&exe).unwrap(), "new");
        let left: Vec<_> = fs::read_dir(&d).unwrap().flatten().map(|e| e.file_name()).collect();
        assert_eq!(left.len(), 2, "no temporary file left: {left:?}");
    }

    #[test]
    fn windows_replace_moves_the_old_exe_aside_and_cleanup_removes_it() {
        let d = scratch("win");
        let exe = d.join("hrdr.exe");
        let new = d.join("new.exe");
        fs::write(&exe, "v1").unwrap();
        fs::write(&new, "v2").unwrap();
        replace_exe(&exe, &new, true).unwrap();
        assert_eq!(fs::read_to_string(&exe).unwrap(), "v2");
        // Not running here, so the old copy is already gone; a leftover from a crashed update is cleaned next time.
        assert!(!d.join("hrdr.old.exe").exists());
        fs::write(d.join("hrdr.old.exe"), "x").unwrap();
        fs::write(d.join("hrdr.old-3.exe"), "x").unwrap();
        fs::write(d.join("herdr-tools.old.exe"), "x").unwrap();
        fs::write(d.join("hrdr.older.exe"), "keep").unwrap();
        cleanup_old(&exe);
        assert!(!d.join("hrdr.old.exe").exists());
        assert!(!d.join("hrdr.old-3.exe").exists());
        assert!(!d.join("herdr-tools.old.exe").exists(), "left by the last update under the old name");
        assert!(d.join("hrdr.older.exe").exists(), "only our own names are removed");
    }

    #[cfg(unix)]
    #[test]
    fn windows_replace_skips_an_old_copy_it_cannot_remove() {
        // Stand-in for "hrdr.old.exe is still running": a directory of that name cannot be removed as a file.
        let d = scratch("win-busy");
        let exe = d.join("hrdr.exe");
        let new = d.join("new.exe");
        fs::write(&exe, "v2").unwrap();
        fs::write(&new, "v3").unwrap();
        fs::create_dir(d.join("hrdr.old.exe")).unwrap();
        replace_exe(&exe, &new, true).unwrap();
        assert_eq!(fs::read_to_string(&exe).unwrap(), "v3");
        assert!(d.join("hrdr.old.exe").is_dir(), "left alone");
    }

    #[test]
    fn a_failed_replace_leaves_the_old_binary() {
        let d = scratch("fail");
        let exe = d.join("hrdr.exe");
        fs::write(&exe, "v1").unwrap();
        for windows in [false, true] {
            assert!(replace_exe(&exe, &d.join("missing"), windows).is_err());
            assert_eq!(fs::read_to_string(&exe).unwrap(), "v1");
        }
    }
}
