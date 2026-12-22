// tools.rs: what the installer, the doctor and check-upstream share: the version, tested versions, where the mod and
// pi files come from (built into the binary, or a clone given with --source), the context (env, tools, paths), the
// Herdr app home, the component table and the install record.
use serde_json::{json, Value};
use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};

use crate::env::{Env, Platform};
use crate::fsx::{read_json, write_json_atomic};
use crate::paths::{expand_tilde, home, join, tools_paths, ToolsPaths};
use crate::proc::{find_tool, run_tool, RunResult, Tool};
use crate::util::{sha256_hex, Obj};

pub const VERSION: &str = env!("CARGO_PKG_VERSION");

/// Versions this repo was last checked against (docs/live-check.md). Older installed ones only get a warning.
pub fn tested(tool: &str) -> &'static str {
    match tool {
        "hc" => "0.1.23",
        "herdr-app" => "0.1.21",
        "claude" => "2.1.352",
        "copilot" => "1.0.124",
        "pi" => "1.10.0",
        _ => "0.0.0",
    }
}

pub const MARKETPLACE: &str = "herdr-tools";
pub const CLAUDE_PLUGIN: &str = "herdr@herdr-tools";
pub const COPILOT_PLUGIN: &str = "herdr-copilot@herdr-tools";
pub const DEFAULT_SOURCE: &str = "St0nefish/herdr-tools";
pub const PICKER_MARK: &str = "herdr-tools for pi";
pub const TOOL_NAMES: [&str; 5] = ["claude", "copilot", "pi", "herdr-app", "hc"];

mod embedded {
    include!(concat!(env!("OUT_DIR"), "/embedded.rs"));
}

// ---------------------------------------------------------------------------------------------------------------
// Versions.

/// The first x.y.z in a text.
pub fn parse_version(text: &str) -> Option<[u64; 3]> {
    let b = text.as_bytes();
    let digits = |mut i: usize| {
        let s = i;
        while i < b.len() && b[i].is_ascii_digit() {
            i += 1;
        }
        (i > s).then_some(i)
    };
    for start in 0..b.len() {
        if !b[start].is_ascii_digit() {
            continue;
        }
        let Some(e1) = digits(start) else { continue };
        if b.get(e1) != Some(&b'.') {
            continue;
        }
        let Some(e2) = digits(e1 + 1) else { continue };
        if b.get(e2) != Some(&b'.') {
            continue;
        }
        let Some(e3) = digits(e2 + 1) else { continue };
        let n = |a: usize, z: usize| text[a..z].parse::<u64>().unwrap_or(u64::MAX);
        return Some([n(start, e1), n(e1 + 1, e2), n(e2 + 1, e3)]);
    }
    None
}

/// -1, 0, 1 (a vs b); None when either does not parse.
pub fn cmp_version(a: &str, b: &str) -> Option<i32> {
    let (x, y) = (parse_version(a)?, parse_version(b)?);
    Some(match x.cmp(&y) {
        std::cmp::Ordering::Less => -1,
        std::cmp::Ordering::Equal => 0,
        std::cmp::Ordering::Greater => 1,
    })
}

pub fn vstr(v: [u64; 3]) -> String {
    format!("{}.{}.{}", v[0], v[1], v[2])
}

// ---------------------------------------------------------------------------------------------------------------
// Where the mod, key and pi files come from.

pub fn is_generated(rel: &str) -> bool {
    let base = rel.rsplit('/').next().unwrap_or(rel);
    matches!(base, "gpui-kit.d.ts" | "herdr.d.ts" | "jsconfig.json") || rel.ends_with(".error")
}

#[derive(Clone, Debug)]
pub enum Source {
    /// The copy built into this binary.
    Embedded,
    /// A herdr-tools clone (--source <path>).
    Dir(PathBuf),
}

impl Source {
    pub fn describe(&self) -> String {
        match self {
            Source::Embedded => format!("the copy built into herdr-tools {VERSION}"),
            Source::Dir(d) => d.display().to_string(),
        }
    }

    /// Where a repo file is, for messages.
    pub fn show(&self, rel: &str) -> String {
        match self {
            Source::Embedded => format!("{rel} (built into herdr-tools {VERSION})"),
            Source::Dir(d) => d.join(rel).display().to_string(),
        }
    }

    pub fn file(&self, rel: &str) -> Option<Vec<u8>> {
        match self {
            Source::Embedded => embedded::FILES.iter().find(|(p, _)| *p == rel).map(|(_, b)| b.to_vec()),
            Source::Dir(d) => fs::read(d.join(rel)).ok(),
        }
    }

    /// {path relative to dir (with /): bytes} of the regular files under dir, generated files left out. None when
    /// the folder is missing.
    pub fn tree(&self, dir: &str) -> Option<BTreeMap<String, Vec<u8>>> {
        match self {
            Source::Embedded => {
                let pre = format!("{dir}/");
                let m: BTreeMap<String, Vec<u8>> = embedded::FILES
                    .iter()
                    .filter_map(|(p, b)| p.strip_prefix(&pre).map(|r| (r.to_string(), b.to_vec())))
                    .filter(|(r, _)| !is_generated(r))
                    .collect();
                (!m.is_empty()).then_some(m)
            }
            Source::Dir(d) => {
                let root = d.join(dir);
                if !root.is_dir() {
                    return None;
                }
                let mut out = BTreeMap::new();
                for (rel, _) in tree_hashes(&root) {
                    if let Ok(b) = fs::read(root.join(&rel)) {
                        out.insert(rel, b);
                    }
                }
                Some(out)
            }
        }
    }

    /// Top-level folders that hold an upstream/origin.json (clones of shipped Herdr mods).
    pub fn upstream_folders(&self) -> Vec<String> {
        match self {
            Source::Embedded => {
                let mut v: Vec<String> = embedded::FILES
                    .iter()
                    .filter_map(|(p, _)| p.strip_suffix("/upstream/origin.json"))
                    .filter(|p| !p.contains('/'))
                    .map(str::to_string)
                    .collect();
                v.sort();
                v
            }
            Source::Dir(d) => {
                let mut v: Vec<String> = fs::read_dir(d)
                    .into_iter()
                    .flatten()
                    .flatten()
                    .filter(|e| e.path().join("upstream").join("origin.json").is_file())
                    .map(|e| e.file_name().to_string_lossy().into_owned())
                    .collect();
                v.sort();
                v
            }
        }
    }
}

pub fn hashes_of(files: &BTreeMap<String, Vec<u8>>) -> BTreeMap<String, String> {
    files.iter().map(|(k, v)| (k.clone(), sha256_hex(v))).collect()
}

/// {relative/posix/path: sha256} of the regular files under dir (symlinks not followed), generated files left out.
/// Empty when dir is absent.
pub fn tree_hashes(dir: &Path) -> BTreeMap<String, String> {
    fn walk(d: &Path, rel: &str, out: &mut BTreeMap<String, String>) {
        let Ok(rd) = fs::read_dir(d) else { return };
        let mut ents: Vec<fs::DirEntry> = rd.flatten().collect();
        ents.sort_by_key(|e| e.file_name());
        for e in ents {
            let name = e.file_name().to_string_lossy().into_owned();
            let r = if rel.is_empty() { name.clone() } else { format!("{rel}/{name}") };
            let Ok(ft) = e.file_type() else { continue };
            if ft.is_dir() {
                walk(&e.path(), &r, out);
            } else if ft.is_file() && !is_generated(&r) {
                if let Ok(b) = fs::read(e.path()) {
                    out.insert(r, sha256_hex(&b));
                }
            }
        }
    }
    let mut out = BTreeMap::new();
    walk(dir, "", &mut out);
    out
}

pub fn file_hash(f: &Path) -> Option<String> {
    fs::read(f).ok().map(|b| sha256_hex(&b))
}

/// A record's {rel: hash} object as a map.
pub fn hash_map(v: Option<&Value>) -> Option<BTreeMap<String, String>> {
    let o = v?.as_object()?;
    Some(o.iter().map(|(k, v)| (k.clone(), v.as_str().unwrap_or("").to_string())).collect())
}

pub fn hashes_value(h: &BTreeMap<String, String>) -> Value {
    Value::Object(h.iter().map(|(k, v)| (k.clone(), json!(v))).collect())
}

pub fn rel_path(base: &Path, rel: &str) -> PathBuf {
    rel.split('/').fold(base.to_path_buf(), |p, s| p.join(s))
}

// ---------------------------------------------------------------------------------------------------------------
// Context.

pub struct Ctx {
    pub env: Env,
    pub home: String,
    pub source: Source,
    pub tools: BTreeMap<&'static str, Option<Tool>>,
    pub paths: ToolsPaths,
}

impl Ctx {
    pub fn new(env: Env, source: Source) -> Ctx {
        let tools = TOOL_NAMES.iter().map(|n| (*n, find_tool(n, &env))).collect();
        Ctx { home: home(&env), paths: tools_paths(&env), tools, source, env }
    }

    pub fn tool(&self, name: &str) -> Option<&Tool> {
        self.tools.get(name).and_then(Option::as_ref)
    }

    /// Run a tool. Copilot must not auto-update itself mid-install.
    pub fn run(&self, name: &str, args: &[&str], timeout_ms: u64) -> RunResult {
        let args: Vec<String> = args.iter().map(|s| s.to_string()).collect();
        let extra =
            if name == "copilot" { vec![("COPILOT_AUTO_UPDATE".to_string(), "false".to_string())] } else { vec![] };
        run_tool(self.tool(name), &args, timeout_ms, &self.env, &extra)
    }
}

// ---------------------------------------------------------------------------------------------------------------
// Herdr app home: $HERDR_APP_HOME, else the `Home:` line of `herdr-app --help`, else the first of the usual folders
// that exists. Herdr documents ~/.config/herdr-app; the macOS and Windows folders are guesses (UNVERIFIED), used only
// when they exist.

pub struct AppHome {
    pub path: String,
    pub source: &'static str,
}

/// The path in a `Home: <path> (HERDR_APP_HOME ...).` line of herdr-app --help.
pub fn home_line(text: &str) -> Option<String> {
    for line in text.split('\n') {
        let Some(rest) = line.strip_prefix("Home:") else { continue };
        let mut t = rest.trim_start().trim_end();
        if let Some(x) = t.strip_suffix('.') {
            t = x.trim_end();
        }
        if t.ends_with(')') {
            if let Some(i) = t.rfind("(HERDR_APP_HOME") {
                if !t[i..t.len() - 1].contains(')') {
                    t = t[..i].trim_end();
                }
            }
        }
        if !t.is_empty() {
            return Some(t.trim().to_string());
        }
    }
    None
}

pub fn app_home_candidates(env: &Env, home: &str) -> Vec<String> {
    let p = env.platform();
    let mut c = vec![join(p, &[home, ".config", "herdr-app"])];
    match p {
        Platform::Mac => c.push(join(p, &[home, "Library", "Application Support", "herdr-app"])),
        Platform::Windows => {
            if let Some(a) = env.get("APPDATA") {
                c.push(join(p, &[a, "herdr-app"]));
            }
            if let Some(a) = env.get("LOCALAPPDATA") {
                c.push(join(p, &[a, "herdr-app"]));
            }
        }
        Platform::Linux => {}
    }
    c
}

pub fn resolve_app_home(ctx: &Ctx) -> Option<AppHome> {
    let p = ctx.env.platform();
    if let Some(h) = ctx.env.get("HERDR_APP_HOME") {
        return Some(AppHome { path: expand_tilde(p, h, &ctx.home), source: "HERDR_APP_HOME" });
    }
    if ctx.tool("herdr-app").is_some() {
        let r = ctx.run("herdr-app", &["--help"], 10000);
        if r.code == 0 {
            if let Some(h) = home_line(&format!("{}\n{}", r.stdout, r.stderr)) {
                return Some(AppHome { path: expand_tilde(p, &h, &ctx.home), source: "herdr-app --help" });
            }
        }
    }
    app_home_candidates(&ctx.env, &ctx.home)
        .into_iter()
        .find(|d| Path::new(d).is_dir())
        .map(|path| AppHome { path, source: "default" })
}

pub const APP_HOME_HELP: &str =
    "Herdr's app home could not be found: set HERDR_APP_HOME to the folder that holds Herdr's AGENTS.md and re-run";

pub fn pi_dir(ctx: &Ctx) -> String {
    ctx.env
        .get("PI_CODING_AGENT_DIR")
        .map(str::to_string)
        .unwrap_or_else(|| join(ctx.env.platform(), &[&ctx.home, ".pi", "agent"]))
}

// ---------------------------------------------------------------------------------------------------------------
// Components. `tool` is the program that has to exist; `deflt` says whether a detected tool selects it.

pub struct Component {
    pub id: &'static str,
    pub tool: &'static str,
    pub deflt: bool,
    pub what: &'static str,
}

pub const COMPONENTS: [Component; 9] = [
    Component { id: "claude-plugin", tool: "claude", deflt: true, what: "Claude Code plugin herdr@herdr-tools" },
    Component {
        id: "copilot-plugin",
        tool: "copilot",
        deflt: true,
        what: "Copilot CLI plugin herdr-copilot@herdr-tools",
    },
    Component { id: "mod-agents-bg", tool: "herdr-app", deflt: true, what: "Herdr mod agents-bg (sidebar)" },
    Component {
        id: "mod-sidebar-all",
        tool: "herdr-app",
        deflt: true,
        what: "Herdr mod sidebar-all (all-in-one sidebar)",
    },
    Component {
        id: "mod-picker-names",
        tool: "herdr-app",
        deflt: true,
        what: "Herdr mod picker-names (ctrl-p) and its key",
    },
    Component {
        id: "mod-new-menu-keys",
        tool: "herdr-app",
        deflt: true,
        what: "Herdr mod new-menu-keys (+ menu with arrow keys)",
    },
    Component { id: "pi-extension", tool: "pi", deflt: true, what: "pi extension herdr-tools.ts" },
    Component { id: "pi-skill", tool: "pi", deflt: true, what: "pi skill agent (herdr-tools agent)" },
    Component { id: "watcher", tool: "hc", deflt: false, what: "stuck-session watcher (hidden hc terminal)" },
];

pub fn component_ids() -> Vec<&'static str> {
    COMPONENTS.iter().map(|c| c.id).collect()
}

pub struct ModDef {
    pub id: &'static str,
    pub name: &'static str,
    pub src: &'static str,
    pub keys: Option<&'static str>,
}

pub const MODS: [ModDef; 4] = [
    ModDef { id: "mod-agents-bg", name: "agents-bg", src: "agents-bg/mods/agents-bg", keys: None },
    ModDef { id: "mod-sidebar-all", name: "sidebar-all", src: "sidebar-all/mods/sidebar-all", keys: None },
    ModDef {
        id: "mod-picker-names",
        name: "picker-names",
        src: "picker-names/mods/picker-names",
        keys: Some("picker-names/keys.json"),
    },
    ModDef { id: "mod-new-menu-keys", name: "new-menu-keys", src: "new-menu-keys/mods/new-menu-keys", keys: None },
];

pub fn mod_def(id: &str) -> Option<&'static ModDef> {
    MODS.iter().find(|m| m.id == id)
}

// ---------------------------------------------------------------------------------------------------------------
// The install record: <state>/herdr-tools/install.json = {v:1, repo_version, components:{id:{at, ...}}}.

#[derive(Clone, Debug, Default)]
pub struct Record {
    pub components: Obj,
}

pub fn read_record(ctx: &Ctx) -> Record {
    match read_json(&ctx.paths.install) {
        Some(Value::Object(o)) => match o.get("components") {
            Some(Value::Object(c)) => Record { components: c.clone() },
            _ => Record::default(),
        },
        _ => Record::default(),
    }
}

pub fn write_record(ctx: &Ctx, rec: &Record) -> std::io::Result<()> {
    let file = Path::new(&ctx.paths.install);
    if rec.components.is_empty() {
        let _ = fs::remove_file(file);
        if let Some(d) = file.parent() {
            let _ = fs::remove_dir(d);
        }
        return Ok(());
    }
    write_json_atomic(file, &json!({"v": 1, "repo_version": VERSION, "components": rec.components}))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn versions() {
        assert_eq!(parse_version("herdr-app 0.1.21"), Some([0, 1, 21]));
        assert_eq!(parse_version("v18.0.0"), Some([18, 0, 0]));
        assert_eq!(parse_version("1.2 then 3.4.5"), Some([3, 4, 5]));
        assert_eq!(parse_version("GitHub Copilot CLI 1.0.124."), Some([1, 0, 124]));
        assert_eq!(parse_version("x"), None);
        assert_eq!(cmp_version("0.1.9", "0.1.21"), Some(-1));
        assert_eq!(cmp_version("1.0.0", "0.9.9"), Some(1));
        assert_eq!(cmp_version("x", "1.0.0"), None);
    }

    #[test]
    fn home_lines() {
        assert_eq!(
            home_line("x\nHome: ~/.config/herdr-app (HERDR_APP_HOME picks another).\n").as_deref(),
            Some("~/.config/herdr-app")
        );
        assert_eq!(home_line("Home: /a b/c\r").as_deref(), Some("/a b/c"));
        assert_eq!(home_line("Home:   /x.").as_deref(), Some("/x"));
        assert_eq!(home_line("no home here"), None);
    }

    #[test]
    fn app_home_candidates_per_os() {
        let l = Env::from_pairs(&[]).with_platform(Platform::Linux);
        assert_eq!(app_home_candidates(&l, "/h"), ["/h/.config/herdr-app"]);
        let m = Env::from_pairs(&[]).with_platform(Platform::Mac);
        assert_eq!(
            app_home_candidates(&m, "/Users/u"),
            ["/Users/u/.config/herdr-app", "/Users/u/Library/Application Support/herdr-app"]
        );
        let w = Env::from_pairs(&[("APPDATA", "C:\\R"), ("LOCALAPPDATA", "C:\\L")]).with_platform(Platform::Windows);
        assert_eq!(
            app_home_candidates(&w, "C:\\U"),
            ["C:\\U\\.config\\herdr-app", "C:\\R\\herdr-app", "C:\\L\\herdr-app"]
        );
    }

    #[test]
    fn embedded_files_are_there_and_exclude_generated() {
        let s = Source::Embedded;
        let t = s.tree("agents-bg/mods/agents-bg").unwrap();
        assert!(t.contains_key("main.js") && t.contains_key("mod.json"));
        assert!(t.keys().all(|k| !is_generated(k)));
        assert!(s.file("pi/herdr-tools.ts").unwrap().windows(PICKER_MARK.len()).any(|w| w == PICKER_MARK.as_bytes()));
        assert_eq!(s.upstream_folders(), ["agents-bg", "new-menu-keys", "picker-names", "sidebar-all"]);
        assert!(s.tree("sidebar-all/mods/sidebar-all").unwrap().contains_key("main.js"));
        assert!(s.file("sidebar-all/upstream/spaces.js").is_some());
        assert!(s.file("picker-names/keys.json").is_some());
    }

    #[test]
    fn generated_names() {
        assert!(is_generated("gpui-kit.d.ts") && is_generated("a/herdr.d.ts") && is_generated("main.js.error"));
        assert!(!is_generated("main.js") && !is_generated("xjsconfig.json"));
    }
}
