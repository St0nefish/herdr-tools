// install.rs: install, update, list and remove the herdr-tools pieces on this machine, on any OS.
//
//   herdr-tools install [install|uninstall|list|doctor] [--only a,b] [--skip a,b] [--dry-run] [--yes] [--force]
//                     [--update] [--json] [--source <owner/repo|path>] [--clone-layout <layout>] [--uninstall]
//                     [--all-layout <layout>]
//
// Two sidebar modes, both opt-in per layout: agents-bg (--clone-layout <n> makes <n>-bg: the Agents block runs agents-bg) and
// sidebar-all (--all-layout <n> makes <n>-all: the spaces and agents blocks become one all-in-one block).
//
// It prints the exact plan first and acts only after --yes (or a y at the prompt on a terminal). --dry-run never acts.
// What it did is recorded in <state dir>/herdr-tools/install.json; uninstall removes exactly what that record lists.
// Agent settings change only through the agents' own plugin CLIs; PATH and the registry are never touched.
// Test seams: HERDR_TOOLS_CLAUDE / _COPILOT / _PI / _HERDR_APP (debug builds only) and HERDR_BG_HC name a stand-in for
// a program.
use serde_json::{json, Value};
use std::collections::{BTreeMap, HashSet};
use std::fs;
use std::io::{BufRead, IsTerminal, Write};
use std::path::{Path, PathBuf};

use crate::env::Env;
use crate::fsx::{read_json, write_atomic};
use crate::tools::*;
use crate::util::{iso, parse_json, real_now_ms, sha256_hex, to_json, Obj};
use crate::watch::{self, Buf};

pub fn usage() -> String {
    format!(
        "usage: herdr-tools install [install|uninstall|list|doctor] [options]
  --only a,b          just these components ({})
  --skip a,b          leave these out
  --dry-run           print the plan, change nothing
  --yes               act without asking (without it a terminal gets a y/N prompt; no terminal: plan only)
  --force             replace a file or mod folder that is not ours, remove an edited one
  --update            refresh what is installed (plugins, mods, watcher) to this version
  --json              machine-readable output
  --source <s>        owner/repo or a path to a clone: where the Claude/Copilot marketplace comes from (default
                      {DEFAULT_SOURCE}). A path also supplies the mod and pi files; otherwise they come from this binary
  --clone-layout <n>  with --yes: clone Herdr layout <n> as <n>-bg and point its Agents block at agents-bg.
                      herdr-app's layout.clone SWITCHES the window to the clone. UNVERIFIED live: not tried on a real window.
  --all-layout <n>    with --yes: clone Herdr layout <n> as <n>-all and replace its sidebar-lists column (spaces + agents blocks)
                      with one sidebar-all block (the all-in-one sidebar: machines, spaces, agents). Same layout.clone caveat.
  --uninstall         same as the uninstall command
  --list              same as the list command
Default selection: Claude plugin if claude is installed, Copilot plugin if copilot is, the three mods if herdr-app is, the pi
extension if pi is. The watcher is only installed with --only watcher. herdr-tools itself must be on the PATH the agents
see: the plugin hooks run it from there.",
        component_ids().join(", ")
    )
}

#[derive(Debug, Default)]
pub struct Opts {
    pub command: String,
    pub only: Option<Vec<String>>,
    pub skip: HashSet<String>,
    pub dry_run: bool,
    pub yes: bool,
    pub force: bool,
    pub update: bool,
    pub json: bool,
    pub source: Option<String>,
    pub clone_layout: Option<String>,
    pub all_layout: Option<String>,
    pub help: bool,
    pub rest: Vec<String>,
    pub errors: Vec<String>,
}

fn list(v: &str) -> Vec<String> {
    v.split(',').map(|s| s.trim().to_string()).filter(|s| !s.is_empty()).collect()
}

pub fn parse_args(argv: &[String]) -> Opts {
    let mut o = Opts { command: "install".into(), ..Default::default() };
    let mut args: Vec<String> = argv.to_vec();
    if let Some(first) = args.first() {
        if ["install", "uninstall", "list", "doctor"].contains(&first.as_str()) {
            o.command = args.remove(0);
        }
    }
    if o.command == "doctor" {
        o.rest = args;
        return o;
    }
    let mut i = 0;
    while i < args.len() {
        let a = args[i].clone();
        let eq = if a.starts_with("--") { a.find('=') } else { None };
        let (name, inline) = match eq {
            Some(e) if e > 0 => (a[..e].to_string(), Some(a[e + 1..].to_string())),
            _ => (a.clone(), None),
        };
        let mut take = |o: &mut Opts| -> Option<String> {
            if inline.is_some() {
                return inline.clone();
            }
            let v = args.get(i + 1).cloned();
            if v.as_ref().is_none_or(|v| v.starts_with("--")) {
                o.errors.push(format!("{name} needs a value"));
            }
            i += 1;
            v
        };
        match name.as_str() {
            "--only" => o.only = Some(list(&take(&mut o).unwrap_or_default())),
            "--skip" => {
                for s in list(&take(&mut o).unwrap_or_default()) {
                    o.skip.insert(s);
                }
            }
            "--dry-run" => o.dry_run = true,
            "--yes" | "-y" => o.yes = true,
            "--force" => o.force = true,
            "--update" => o.update = true,
            "--json" => o.json = true,
            "--source" => o.source = take(&mut o),
            "--clone-layout" => o.clone_layout = take(&mut o),
            "--all-layout" => o.all_layout = take(&mut o),
            "--list" => o.command = "list".into(),
            "--uninstall" => o.command = "uninstall".into(),
            "--help" | "-h" => o.help = true,
            _ => o.errors.push(format!("unknown argument {a}")),
        }
        i += 1;
    }
    let ids = component_ids();
    let named: Vec<String> = o.only.clone().unwrap_or_default().into_iter().chain(o.skip.iter().cloned()).collect();
    for id in named {
        if !ids.contains(&id.as_str()) {
            o.errors.push(format!("unknown component {id} (known: {})", ids.join(", ")));
        }
    }
    if let Some(l) = &o.clone_layout {
        if l.is_empty() || !l.chars().all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '-') {
            o.errors.push("--clone-layout takes a layout name (letters, digits, _ and -)".into());
        }
    }
    if let Some(l) = &o.all_layout {
        if l.is_empty() || !l.chars().all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '-') {
            o.errors.push("--all-layout takes a layout name (letters, digits, _ and -)".into());
        }
    }
    o
}

#[derive(Clone, Debug)]
pub struct Res {
    pub component: String,
    pub status: &'static str,
    pub message: String,
}

fn res(component: &str, status: &'static str, message: impl Into<String>) -> Res {
    Res { component: component.into(), status, message: message.into() }
}

fn shown(tool: &str, args: &[String]) -> String {
    std::iter::once(tool.to_string())
        .chain(args.iter().cloned())
        .map(|a| if a.chars().any(|c| c.is_whitespace() || c == '"' || c == '\'') { to_json(&json!(a)) } else { a })
        .collect::<Vec<_>>()
        .join(" ")
}

fn sv(a: &[&str]) -> Vec<String> {
    a.iter().map(|s| s.to_string()).collect()
}

fn now_iso() -> String {
    iso(real_now_ms())
}

type StepFn = Box<dyn FnOnce(&Ctx, &mut Record, &Opts) -> Vec<Res>>;

pub struct Step {
    component: String,
    text: String,
    run: StepFn,
}

#[derive(Default)]
struct Plan {
    steps: Vec<Step>,
    results: Vec<Res>,
    notes: Vec<String>,
}

fn step(
    component: &str,
    text: impl Into<String>,
    run: impl FnOnce(&Ctx, &mut Record, &Opts) -> Vec<Res> + 'static,
) -> Step {
    Step { component: component.into(), text: text.into(), run: Box::new(run) }
}

fn comp<'a>(rec: &'a Record, id: &str) -> Option<&'a Obj> {
    rec.components.get(id).and_then(Value::as_object)
}

fn comp_mut<'a>(rec: &'a mut Record, id: &str) -> &'a mut Obj {
    if !rec.components.get(id).is_some_and(Value::is_object) {
        rec.components.insert(id.into(), json!({"at": now_iso()}));
    }
    rec.components.get_mut(id).and_then(Value::as_object_mut).expect("object")
}

fn tail_lines(s: &str, n: usize) -> String {
    let lines: Vec<&str> = s.trim().split('\n').collect();
    lines[lines.len().saturating_sub(n)..].join(" | ")
}

fn head_lines(s: &str, n: usize) -> String {
    s.trim().split('\n').take(n).collect::<Vec<_>>().join(" | ")
}

// ---------------------------------------------------------------------------------------------------------------
// Claude Code and Copilot CLI plugins: one planner, two descriptions.

struct Installed {
    found: bool,
    version: Option<String>,
    enabled: bool,
}

#[derive(Clone)]
struct Agent {
    id: &'static str,
    tool: &'static str,
    plugin: &'static str,
    marketplace_file: &'static str,
    add: Vec<String>,
    install: Vec<String>,
    uninstall: Vec<String>,
    mkt_remove: Vec<String>,
    updates: Vec<Vec<String>>,
}

fn agent(id: &str, source: &str) -> Agent {
    if id == "claude-plugin" {
        Agent {
            id: "claude-plugin",
            tool: "claude",
            plugin: CLAUDE_PLUGIN,
            marketplace_file: ".claude-plugin/marketplace.json",
            add: sv(&["plugin", "marketplace", "add", source, "--scope", "user"]),
            install: sv(&["plugin", "install", CLAUDE_PLUGIN, "--scope", "user"]),
            uninstall: sv(&["plugin", "uninstall", CLAUDE_PLUGIN, "--scope", "user"]),
            mkt_remove: sv(&["plugin", "marketplace", "remove", MARKETPLACE]),
            updates: vec![
                sv(&["plugin", "marketplace", "update", MARKETPLACE]),
                sv(&["plugin", "update", CLAUDE_PLUGIN, "--scope", "user"]),
            ],
        }
    } else {
        Agent {
            id: "copilot-plugin",
            tool: "copilot",
            plugin: COPILOT_PLUGIN,
            marketplace_file: ".github/plugin/marketplace.json",
            add: sv(&["plugin", "marketplace", "add", source]),
            install: sv(&["plugin", "install", COPILOT_PLUGIN]),
            uninstall: sv(&["plugin", "uninstall", COPILOT_PLUGIN]),
            mkt_remove: sv(&["plugin", "marketplace", "remove", MARKETPLACE]),
            updates: vec![
                sv(&["plugin", "marketplace", "update", MARKETPLACE]),
                sv(&["plugin", "update", COPILOT_PLUGIN]),
            ],
        }
    }
}

/// The version in a `(v1.2.3)` of a Copilot `plugin list` line.
pub fn paren_version(s: &str) -> Option<String> {
    let mut i = 0;
    while let Some(off) = s[i..].find('(') {
        let p = i + off + 1;
        i = p;
        let r = s[p..].strip_prefix('v').unwrap_or(&s[p..]);
        let close = r.find(')')?;
        let inner = &r[..close];
        if crate::tools::parse_version(inner).is_some() {
            let b = inner.as_bytes();
            // \d+\.\d+\.\d+ must start right after "(" or "(v".
            if b.first().is_some_and(u8::is_ascii_digit) {
                let mut k = 0;
                let mut dots = 0;
                while k < b.len() && (b[k].is_ascii_digit() || (b[k] == b'.' && dots < 2)) {
                    if b[k] == b'.' {
                        dots += 1;
                    }
                    k += 1;
                }
                if dots == 2 && b[k - 1].is_ascii_digit() {
                    return Some(inner.to_string());
                }
            }
        }
    }
    None
}

/// The rest of the line after `herdr-copilot@herdr-tools` in `copilot plugin list`, if listed. The id must end
/// there: `herdr-copilot@herdr-tools-dev` (another marketplace) is not ours.
pub fn copilot_line_rest(text: &str) -> Option<String> {
    let id_char = |c: char| c.is_ascii_alphanumeric() || matches!(c, '_' | '-' | '.' | '@');
    for line in text.split('\n') {
        let line = line.strip_suffix('\r').unwrap_or(line);
        for (i, _) in line.match_indices(COPILOT_PLUGIN) {
            let rest = &line[i + COPILOT_PLUGIN.len()..];
            let before = line[..i].chars().next_back();
            if rest.chars().next().is_none_or(|c| !id_char(c)) && before.is_none_or(|c| !id_char(c)) {
                return Some(rest.to_string());
            }
        }
    }
    None
}

/// Does `copilot plugin marketplace list` list herdr-tools? (`^\s*\S\s+herdr-tools(\s|$)`)
pub fn copilot_has_marketplace(text: &str) -> bool {
    text.split('\n').any(|l| {
        let l = l.trim_start();
        let mut it = l.chars();
        let Some(c) = it.next() else { return false };
        if c.is_whitespace() {
            return false;
        }
        let rest = it.as_str();
        let r2 = rest.trim_start();
        r2.len() < rest.len()
            && r2.strip_prefix(MARKETPLACE).is_some_and(|x| x.is_empty() || x.starts_with(char::is_whitespace))
    })
}

fn installed(ctx: &Ctx, a: &Agent) -> Result<Installed, String> {
    if a.tool == "claude" {
        let r = ctx.run("claude", &["plugin", "list", "--json"], 30000);
        let j = if r.code == 0 { parse_json(&r.stdout) } else { None };
        let Some(Value::Array(list)) = j else {
            return Err(format!("claude plugin list --json failed (exit {})", r.code));
        };
        let p = list
            .iter()
            .filter_map(Value::as_object)
            .find(|x| x.get("id").and_then(Value::as_str) == Some(CLAUDE_PLUGIN));
        Ok(Installed {
            found: p.is_some(),
            version: p.and_then(|p| p.get("version")).and_then(Value::as_str).map(str::to_string),
            enabled: p.is_some_and(|p| p.get("enabled") != Some(&json!(false))),
        })
    } else {
        let r = ctx.run("copilot", &["plugin", "list"], 30000);
        if r.code != 0 {
            return Err(format!("copilot plugin list failed (exit {})", r.code));
        }
        match copilot_line_rest(&r.stdout) {
            None => Ok(Installed { found: false, version: None, enabled: false }),
            Some(rest) => Ok(Installed {
                found: true,
                version: paren_version(&rest),
                enabled: !rest.to_ascii_lowercase().contains("disabled"),
            }),
        }
    }
}

fn marketplaces(ctx: &Ctx, a: &Agent) -> Result<bool, String> {
    if a.tool == "claude" {
        let r = ctx.run("claude", &["plugin", "marketplace", "list", "--json"], 30000);
        let j = if r.code == 0 { parse_json(&r.stdout) } else { None };
        let Some(Value::Array(list)) = j else {
            return Err(format!("claude plugin marketplace list --json failed (exit {})", r.code));
        };
        Ok(list.iter().any(|x| x.get("name").and_then(Value::as_str) == Some(MARKETPLACE)))
    } else {
        let r = ctx.run("copilot", &["plugin", "marketplace", "list"], 30000);
        if r.code != 0 {
            return Err(format!("copilot plugin marketplace list failed (exit {})", r.code));
        }
        Ok(copilot_has_marketplace(&r.stdout))
    }
}

fn cli_step(id: &'static str, tool: &'static str, args: Vec<String>, ok: String, after: Option<Value>) -> Step {
    let text = format!("run: {}", shown(tool, &args));
    step(id, text, move |ctx, rec, _o| {
        let a: Vec<&str> = args.iter().map(String::as_str).collect();
        let r = ctx.run(tool, &a, 180000);
        if r.code != 0 {
            let out = if r.stderr.trim().is_empty() { &r.stdout } else { &r.stderr };
            return vec![res(
                id,
                "error",
                format!(
                    "{} failed (exit {}{}): {}",
                    shown(tool, &args),
                    r.code,
                    if r.timed_out { ", timed out" } else { "" },
                    tail_lines(out, 3)
                ),
            )];
        }
        if let Some(v) = after {
            rec.components.insert(id.into(), v);
        }
        vec![res(id, "ok", ok)]
    })
}

fn plan_plugin(ctx: &Ctx, id: &str, o: &Opts, rec: &Record, source: &str, uninstall: bool) -> Plan {
    let a = agent(id, source);
    let id = a.id;
    let mut out = Plan::default();
    let mine = comp(rec, id).cloned();
    let inst = installed(ctx, &a);
    let mkt = marketplaces(ctx, &a);
    let (inst, mkt_has) = match (inst, mkt) {
        (Ok(i), Ok(m)) => (i, m),
        (Err(e), _) | (_, Err(e)) => {
            out.results.push(res(id, "error", e));
            return out;
        }
    };
    let added_before = mine.as_ref().is_some_and(|m| crate::util::truthy(m.get("marketplace_added")));
    let keep_added = added_before && mkt_has;
    if uninstall {
        let Some(_) = mine else {
            let msg = if inst.found {
                format!(
                    "{} is installed but not by this tool (no record); remove it by hand: {}",
                    a.plugin,
                    shown(a.tool, &a.uninstall)
                )
            } else {
                "not installed".into()
            };
            out.results.push(res(id, "skipped", msg));
            return out;
        };
        if inst.found {
            out.steps.push(cli_step(id, a.tool, a.uninstall.clone(), format!("uninstalled {}", a.plugin), None));
        }
        if added_before && mkt_has {
            out.steps.push(cli_step(
                id,
                a.tool,
                a.mkt_remove.clone(),
                format!("removed marketplace {MARKETPLACE} (this tool added it)"),
                None,
            ));
        }
        if out.steps.is_empty() {
            out.results.push(res(id, "up-to-date", "already gone"));
        }
        out.steps.push(step(id, "forget the record entry", move |_c, rec, _o| {
            rec.components.shift_remove(id);
            vec![]
        }));
        if id == "copilot-plugin" && inst.found {
            out.notes.push("Copilot loads a plugin from a local marketplace live from its directory: uninstall may only disable it.".into());
        }
        return out;
    }
    let record = |added: bool| json!({"at": now_iso(), "marketplace_added": added, "source": source});
    if inst.found {
        let cmp = inst.version.as_deref().and_then(|v| cmp_version(v, VERSION));
        if o.update {
            for u in &a.updates {
                out.steps.push(cli_step(
                    id,
                    a.tool,
                    u.clone(),
                    format!("ran {}", shown(a.tool, u)),
                    Some(record(keep_added)),
                ));
            }
        } else if cmp == Some(0) && inst.enabled {
            out.results.push(res(
                id,
                "up-to-date",
                format!("already installed (version {})", inst.version.unwrap_or_default()),
            ));
        } else {
            out.results.push(res(
                id,
                "skipped",
                format!(
                    "already installed (version {}{}, this herdr-tools {VERSION}); re-run with --update",
                    inst.version.as_deref().unwrap_or("?"),
                    if inst.enabled { "" } else { ", disabled" }
                ),
            ));
        }
        return out;
    }
    if crate::paths::is_absolute(ctx.env.platform(), source) && !Path::new(source).join(a.marketplace_file).exists() {
        out.results.push(res(id, "error", format!("{source} has no {}: not a herdr-tools clone", a.marketplace_file)));
        return out;
    }
    if !mkt_has {
        out.steps.push(cli_step(
            id,
            a.tool,
            a.add.clone(),
            format!("added marketplace {MARKETPLACE} from {source}"),
            Some(record(true)),
        ));
    } else {
        out.notes.push(format!("marketplace {MARKETPLACE} is already configured; leaving it as it is"));
    }
    out.steps.push(cli_step(id, a.tool, a.install.clone(), format!("installed {}", a.plugin), Some(record(!mkt_has))));
    out
}

// ---------------------------------------------------------------------------------------------------------------
// Mods.

fn copy_tree(src: &BTreeMap<String, Vec<u8>>, dst: &Path) -> std::io::Result<()> {
    for rel in tree_hashes(dst).keys() {
        if !src.contains_key(rel) {
            let _ = fs::remove_file(rel_path(dst, rel));
        }
    }
    for (rel, bytes) in src {
        let to = rel_path(dst, rel);
        if let Some(d) = to.parent() {
            fs::create_dir_all(d)?;
        }
        write_atomic(&to, bytes, 0o644)?;
    }
    Ok(())
}

/// Remove empty folders under dir, bottom-up (dir itself too, when nothing but generated files is left).
fn prune_dir(dir: &Path) {
    fn rec(d: &Path) {
        if let Ok(rd) = fs::read_dir(d) {
            for e in rd.flatten() {
                if e.file_type().is_ok_and(|t| t.is_dir()) {
                    rec(&e.path());
                }
            }
        }
        if fs::read_dir(d).map(|mut r| r.next().is_none()).unwrap_or(false) {
            let _ = fs::remove_dir(d);
        }
    }
    if tree_hashes(dir).is_empty() {
        let _ = fs::remove_dir_all(dir);
    } else {
        rec(dir);
    }
}

enum Keys {
    Absent,
    Obj(Obj),
    Error(String),
}

fn read_keys(file: &Path) -> Keys {
    if !file.exists() {
        return Keys::Absent;
    }
    match fs::read_to_string(file)
        .map_err(|e| e.to_string())
        .and_then(|t| serde_json::from_str::<Value>(crate::util::strip_bom(&t)).map_err(|e| e.to_string()))
    {
        Ok(Value::Object(o)) => Keys::Obj(o),
        Ok(_) => Keys::Error("top level is not an object".into()),
        Err(e) => Keys::Error(e),
    }
}

fn write_keys(file: &Path, obj: &Obj, existed: bool) -> std::io::Result<()> {
    #[cfg_attr(not(unix), allow(unused_mut))]
    let mut mode = 0o644;
    #[cfg(unix)]
    if existed {
        use std::os::unix::fs::PermissionsExt;
        if let Ok(m) = fs::metadata(file) {
            mode = m.permissions().mode() & 0o777;
        }
    }
    let _ = existed;
    let text = serde_json::to_string_pretty(&Value::Object(obj.clone())).unwrap_or_default() + "\n";
    write_atomic(file, text.as_bytes(), mode)
}

fn plan_mod(ctx: &Ctx, id: &str, o: &Opts, rec: &Record, app: Option<&AppHome>, uninstall: bool) -> Plan {
    let m = mod_def(id).expect("mod");
    let id = m.id;
    let mut out = Plan::default();
    let Some(app) = app else {
        out.results.push(res(id, "skipped", APP_HOME_HELP));
        return out;
    };
    let dst = Path::new(&app.path).join("mods").join(m.name);
    if uninstall {
        return plan_mod_uninstall(id, rec, &dst, &Path::new(&app.path).join("keys.json"), out);
    }
    let Some(src) = ctx.source.tree(m.src) else {
        out.results.push(res(id, "error", format!("{} is missing", ctx.source.show(m.src))));
        return out;
    };
    if !Path::new(&app.path).is_dir() {
        out.results.push(res(id, "error", format!("the Herdr app home {} ({}) does not exist", app.path, app.source)));
        return out;
    }
    let src_h = hashes_of(&src);
    let dst_h = tree_hashes(&dst);
    let st = fs::symlink_metadata(&dst).ok();
    let mine = comp(rec, id).cloned();
    let recorded = mine.as_ref().and_then(|m| hash_map(m.get("files")));
    let dst_s = dst.display().to_string();
    let n_files = src.len();
    let copy_step = |why: &str| {
        let (src, src_h, dst, app_path) = (src.clone(), src_h.clone(), dst.clone(), app.path.clone());
        let dst_s = dst_s.clone();
        step(
            id,
            format!("copy {} -> {} ({n_files} files; {why})", ctx.source.show(m.src), dst_s),
            move |ctx, rec, _o| {
                if let Err(e) =
                    fs::create_dir_all(Path::new(&app_path).join("mods")).and_then(|_| copy_tree(&src, &dst))
                {
                    return vec![res(id, "error", format!("copy failed: {e}"))];
                }
                let c = comp_mut(rec, id);
                c.insert("at".into(), json!(now_iso()));
                c.insert("path".into(), json!(dst_s));
                c.insert("files".into(), hashes_value(&src_h));
                let chk = ctx.run("herdr-app", &["check", &dst_s], 60000);
                if chk.code != 0 {
                    return vec![res(
                        id,
                        "error",
                        format!(
                            "copied, but herdr-app check {dst_s} failed (exit {}): {}",
                            chk.code,
                            head_lines(&format!("{}{}", chk.stdout, chk.stderr), 4)
                        ),
                    )];
                }
                let first = chk.stdout.trim().split('\n').next().unwrap_or("").to_string();
                vec![res(
                    id,
                    "ok",
                    format!("copied to {dst_s}; herdr-app check: {}", if first.is_empty() { "passed" } else { &first }),
                )]
            },
        )
    };
    match st {
        Some(st) if !st.is_dir() => {
            out.results.push(res(id, "conflict", format!("{dst_s} exists and is not a folder; left alone")));
        }
        None => out.steps.push(copy_step("new")),
        Some(_) if src_h == dst_h => {
            out.results.push(res(id, "up-to-date", format!("{dst_s} is already up to date")));
            if mine.is_none() || recorded.as_ref() != Some(&src_h) {
                let (src_h, dst_s2) = (src_h.clone(), dst_s.clone());
                out.steps.push(step(
                    id,
                    format!("record the identical copy at {dst_s} as installed"),
                    move |_c, rec, _o| {
                        let c = comp_mut(rec, id);
                        c.insert("at".into(), json!(now_iso()));
                        c.insert("path".into(), json!(dst_s2));
                        c.insert("files".into(), hashes_value(&src_h));
                        c.insert("adopted".into(), json!(true));
                        vec![]
                    },
                ));
            }
        }
        Some(_) if recorded.as_ref() == Some(&dst_h) => {
            if o.update || o.force {
                out.steps.push(copy_step("update"));
            } else {
                out.results.push(res(
                    id,
                    "skipped",
                    format!("update available for {dst_s} (the repo copy changed); re-run with --update"),
                ));
            }
        }
        Some(_) if o.force => {
            out.steps.push(copy_step("--force: replacing a folder this tool did not install or that was edited"))
        }
        Some(_) => out.results.push(res(
            id,
            "conflict",
            format!(
                "{dst_s} exists and differs from the repo copy, and {}; not touched (--force replaces it)",
                if mine.is_some() {
                    "was edited since this tool installed it"
                } else {
                    "was not installed by this tool"
                }
            ),
        )),
    }
    if id == "mod-picker-names" {
        plan_keys(ctx, app, &mut out);
    }
    if id == "mod-agents-bg" {
        plan_layout(o, app, &mut out);
    }
    if id == "mod-sidebar-all" {
        plan_all_layout(o, app, &mut out);
    }
    out
}

fn plan_keys(ctx: &Ctx, app: &AppHome, out: &mut Plan) {
    let id = "mod-picker-names";
    let want = ctx
        .source
        .file(mod_def(id).and_then(|m| m.keys).unwrap_or("picker-names/keys.json"))
        .and_then(|b| parse_json(&String::from_utf8_lossy(&b)));
    let Some(Value::Object(want)) = want else {
        out.results.push(res(id, "error", "picker-names/keys.json does not parse"));
        return;
    };
    let file = Path::new(&app.path).join("keys.json");
    let fs_ = file.display().to_string();
    let k = read_keys(&file);
    let (absent, cur) = match k {
        Keys::Error(e) => {
            out.results.push(res(
                id,
                "error",
                format!("{fs_} does not parse ({e}); not touched. Add by hand: {}", to_json(&Value::Object(want))),
            ));
            return;
        }
        Keys::Absent => (true, Obj::new()),
        Keys::Obj(o) => (false, o),
    };
    let mut add = Obj::new();
    for (sec, binds) in &want {
        let Some(binds) = binds.as_object() else { continue };
        for (key, val) in binds {
            let c = cur.get(sec).and_then(Value::as_object).and_then(|s| s.get(key));
            match c {
                Some(c) if c == val => continue,
                None => {
                    let e = add.entry(sec.clone()).or_insert_with(|| json!({}));
                    e.as_object_mut().expect("object").insert(key.clone(), val.clone());
                }
                Some(c) => out.results.push(res(
                    id,
                    "conflict",
                    format!(
                        "keys.json: \"{key}\" in \"{sec}\" is bound to {}; left unchanged. To use the picker, change that line by hand to: \"{key}\": {}",
                        to_json(c),
                        to_json(val)
                    ),
                )),
            }
        }
    }
    if add.is_empty() {
        return;
    }
    let text = format!(
        "{} {fs_}: {} (other keys and their order are kept)",
        if absent { "create" } else { "merge into" },
        to_json(&Value::Object(add.clone()))
    );
    out.steps.push(step(id, text, move |_c, rec, _o| {
        let (absent, mut cur) = match read_keys(&file) {
            Keys::Error(e) => return vec![res(id, "error", format!("{fs_} does not parse ({e}); not touched"))],
            Keys::Absent => (true, Obj::new()),
            Keys::Obj(o) => (false, o),
        };
        let mut created = Vec::new();
        for (sec, binds) in &add {
            if !cur.get(sec).is_some_and(Value::is_object) {
                cur.insert(sec.clone(), json!({}));
                created.push(sec.clone());
            }
            let s = cur.get_mut(sec).and_then(Value::as_object_mut).expect("object");
            for (k, v) in binds.as_object().into_iter().flatten() {
                s.insert(k.clone(), v.clone());
            }
        }
        if let Err(e) = write_keys(&file, &cur, !absent) {
            return vec![res(id, "error", format!("could not write {fs_}: {e}"))];
        }
        let c = comp_mut(rec, id);
        let prev = c.get("keys").and_then(Value::as_object).cloned();
        let mut added = prev.as_ref().and_then(|p| p.get("added")).and_then(Value::as_object).cloned().unwrap_or_default();
        for (sec, binds) in &add {
            let e = added.entry(sec.clone()).or_insert_with(|| json!({}));
            if !e.is_object() {
                *e = json!({});
            }
            for (k, v) in binds.as_object().into_iter().flatten() {
                e.as_object_mut().expect("object").insert(k.clone(), v.clone());
            }
        }
        let prev_created_file = prev.as_ref().is_some_and(|p| crate::util::truthy(p.get("created_file")));
        let mut sections: Vec<Value> =
            prev.as_ref().and_then(|p| p.get("created_sections")).and_then(Value::as_array).cloned().unwrap_or_default();
        for s in created {
            if !sections.contains(&json!(s)) {
                sections.push(json!(s));
            }
        }
        c.insert(
            "keys".into(),
            json!({"file": fs_, "added": added, "created_file": prev_created_file || absent, "created_sections": sections}),
        );
        let names: Vec<String> = add
            .iter()
            .flat_map(|(s, b)| b.as_object().into_iter().flatten().map(move |(k, _)| format!("{s}.{k}")))
            .collect();
        vec![res(id, "ok", format!("keys.json: {} bound", names.join(", ")))]
    }));
}

fn is_agents(c: &Value) -> bool {
    let Some(o) = c.as_object() else { return false };
    let m = o.get("mod").and_then(Value::as_str);
    m == Some("agents")
        || (m == Some("sheet-side")
            && o.get("props").and_then(|p| p.get("part")).and_then(Value::as_str) == Some("agents"))
}

/// Point every Agents block (mod "agents", or sheet-side part "agents") of a layout at agents-bg; how many.
pub fn agents_node_rewrite(v: &mut Value) -> usize {
    let mut n = 0;
    match v {
        Value::Array(a) => {
            for x in a {
                n += agents_node_rewrite(x);
            }
        }
        Value::Object(o) => {
            if o.get("content").is_some_and(is_agents) {
                o.insert("content".into(), json!({"mod": "agents-bg"}));
                n += 1;
            }
            for (_, x) in o.iter_mut() {
                n += agents_node_rewrite(x);
            }
        }
        _ => {}
    }
    n
}

/// The one block that replaces the `sidebar-lists` column's two children (same value as sidebar-all/layout.patch.jq).
fn all_lists_block() -> Value {
    json!({"id": "lists", "type": "block", "content": {"mod": "sidebar-all"}, "size": {"weight": 1}, "min": 90})
}

fn is_lists_column(o: &Obj) -> bool {
    o.get("id").and_then(Value::as_str) == Some("sidebar-lists")
}

fn count_lists_columns(v: &Value) -> usize {
    match v {
        Value::Array(a) => a.iter().map(count_lists_columns).sum(),
        Value::Object(o) => usize::from(is_lists_column(o)) + o.values().map(count_lists_columns).sum::<usize>(),
        _ => 0,
    }
}

fn lists_column(v: &Value) -> Option<&Obj> {
    match v {
        Value::Array(a) => a.iter().find_map(lists_column),
        Value::Object(o) if is_lists_column(o) => Some(o),
        Value::Object(o) => o.values().find_map(lists_column),
        _ => None,
    }
}

fn all_rewrite_in(v: &mut Value) {
    match v {
        Value::Array(a) => a.iter_mut().for_each(all_rewrite_in),
        Value::Object(o) if is_lists_column(o) => {
            o.insert("children".into(), json!([all_lists_block()]));
        }
        Value::Object(o) => o.values_mut().for_each(all_rewrite_in),
        _ => {}
    }
}

/// Turn a layout into the all-in-one one, as sidebar-all/layout.patch.jq does: the single `sidebar-lists` column must
/// hold exactly the `spaces` and `agents` blocks (by id); they become one `sidebar-all` block. Nothing else changes.
pub fn all_layout_rewrite(v: &mut Value) -> Result<(), String> {
    if count_lists_columns(v) != 1 {
        return Err("layout has no single sidebar-lists column".into());
    }
    let mut ids: Vec<String> = lists_column(v)
        .and_then(|c| c.get("children"))
        .and_then(Value::as_array)
        .map(|k| k.iter().map(|b| b.get("id").and_then(Value::as_str).unwrap_or("").to_string()).collect())
        .unwrap_or_default();
    ids.sort();
    if ids != ["agents", "spaces"] {
        return Err("sidebar-lists does not hold the spaces and agents blocks".into());
    }
    all_rewrite_in(v);
    Ok(())
}

fn plan_all_layout(o: &Opts, app: &AppHome, out: &mut Plan) {
    let id = "mod-sidebar-all";
    let layouts = Path::new(&app.path).join("layouts");
    let Some(name) = o.all_layout.clone() else {
        out.notes.push(
            "To use it (opt-in; the split sidebar keeps working): herdr-tools install --only mod-sidebar-all --all-layout <your layout> --yes (it clones <your layout> as <your layout>-all and switches the window to the clone; unverified live). Your own layout is not touched. By hand: see sidebar-all/README.md.".into(),
        );
        return;
    };
    let as_ = format!("{name}-all");
    let file = layouts.join(format!("{as_}.json"));
    let arg = to_json(&json!({"name": name, "as": as_}));
    let back = format!("herdr-app do layout.switch '{}'", to_json(&json!({"name": name})));
    if !o.yes {
        out.notes.push(format!(
            "--all-layout {name} needs --yes: it would run herdr-app do layout.clone {arg}, which switches the window to {as_}. Nothing was done."
        ));
        return;
    }
    if file.exists() {
        let j = read_json(&file);
        let already = to_json(&j.unwrap_or(json!(""))).contains("\"mod\":\"sidebar-all\"");
        out.results.push(if already {
            res(id, "up-to-date", format!("layout {as_} already uses sidebar-all"))
        } else {
            res(
                id,
                "skipped",
                format!(
                    "layout file {} already exists but does not use sidebar-all (an unpatched clone left by an earlier run, or your own file); not overwritten. To fix: switch back with {back}, then delete {as_} in Herdr and re-run, or replace the children of its sidebar-lists column with one {{\"mod\":\"sidebar-all\"}} block by hand (sidebar-all/README.md)",
                    file.display()
                ),
            )
        });
        return;
    }
    // The source layout, when it is a file we can read: refuse before the clone (it switches the window).
    if let Some(mut src) = read_json(layouts.join(format!("{name}.json"))) {
        if let Err(e) = all_layout_rewrite(&mut src) {
            out.results.push(res(
                id,
                "error",
                format!("layout {name} cannot be turned into the all-in-one sidebar: {e}; nothing was done"),
            ));
            return;
        }
    }
    let text = format!(
        "run: herdr-app do layout.clone {arg}, then replace the sidebar-lists children with the sidebar-all block   (WARNING: this switches the window to the new layout; UNVERIFIED live)"
    );
    out.steps.push(step(id, text, move |ctx, rec, _o| {
        let r = ctx.run("herdr-app", &["do", "layout.clone", &arg], 30000);
        if r.code != 0 {
            let s: String = format!("{}{}", r.stdout, r.stderr).trim().chars().take(300).collect();
            return vec![res(id, "error", format!("layout.clone failed (exit {}): {s}", r.code))];
        }
        // From here the window is on the clone. Record it however the rewrite goes, so uninstall and a re-run can name it.
        let record = |rec: &mut Record, patched: bool| {
            comp_mut(rec, id).insert(
                "layout".into(),
                json!({"name": name, "as": as_, "file": file.display().to_string(), "patched": patched}),
            );
        };
        let Some(mut j) = read_json(&file) else {
            record(rec, false);
            return vec![res(id, "error", format!("layout.clone ran but {} was not found or does not parse: the window is now on the unpatched clone {as_}. Switch back with {back}; to retry, delete {as_} in Herdr and re-run", file.display()))];
        };
        if let Err(e) = all_layout_rewrite(&mut j) {
            record(rec, false);
            return vec![res(id, "error", format!("cloned layout {as_} could not be rewritten: {e}. The window is now on the unpatched clone {} (a plain copy of {name}). Switch back with {back}; to retry, delete {as_} in Herdr and re-run", file.display()))];
        }
        let text = serde_json::to_string_pretty(&j).unwrap_or_default() + "\n";
        if let Err(e) = write_atomic(&file, text.as_bytes(), 0o644) {
            record(rec, false);
            return vec![res(id, "error", format!("could not write {}: {e}. The window is on the unpatched clone {as_}; switch back with {back}", file.display()))];
        }
        record(rec, true);
        vec![res(id, "ok", format!("layout {as_} cloned from {name}; its sidebar-lists column now holds one sidebar-all block (the window switched to it)"))]
    }));
}

fn plan_layout(o: &Opts, app: &AppHome, out: &mut Plan) {
    let id = "mod-agents-bg";
    let Some(name) = o.clone_layout.clone() else {
        out.notes.push(format!(
            "To use it: herdr-app do layout.clone '{{\"name\":\"main\",\"as\":\"main-bg\"}}' (this clones AND switches the window to the clone), then in {} set the Agents block's content to {{\"mod\":\"agents-bg\"}}. Your own layout is not touched. Or re-run with --clone-layout <name> --yes (unverified live).",
            Path::new(&app.path).join("layouts").join("main-bg.json").display()
        ));
        return;
    };
    let as_ = format!("{name}-bg");
    let file = Path::new(&app.path).join("layouts").join(format!("{as_}.json"));
    let arg = to_json(&json!({"name": name, "as": as_}));
    if !o.yes {
        out.notes.push(format!(
            "--clone-layout {name} needs --yes: it would run herdr-app do layout.clone {arg}, which switches the window to {as_}. Nothing was done."
        ));
        return;
    }
    if file.exists() {
        let j = read_json(&file);
        let already = to_json(&j.unwrap_or(json!(""))).contains("\"mod\":\"agents-bg\"");
        out.results.push(if already {
            res(id, "up-to-date", format!("layout {as_} already uses agents-bg"))
        } else {
            res(
                id,
                "skipped",
                format!(
                    "layout file {} already exists; not overwritten (edit its Agents block by hand)",
                    file.display()
                ),
            )
        });
        return;
    }
    let text = format!(
        "run: herdr-app do layout.clone {arg}   (WARNING: this switches the window to the new layout; UNVERIFIED live)"
    );
    out.steps.push(step(id, text, move |ctx, rec, _o| {
        let r = ctx.run("herdr-app", &["do", "layout.clone", &arg], 30000);
        if r.code != 0 {
            let s: String = format!("{}{}", r.stdout, r.stderr).trim().chars().take(300).collect();
            return vec![res(id, "error", format!("layout.clone failed (exit {}): {s}", r.code))];
        }
        let Some(mut j) = read_json(&file) else {
            return vec![res(id, "error", format!("layout.clone ran but {} was not found or does not parse; set the Agents block by hand", file.display()))];
        };
        let n = agents_node_rewrite(&mut j);
        if n == 0 {
            return vec![res(id, "skipped", format!("cloned layout {as_}: no Agents block found to rewrite; set it to {{\"mod\":\"agents-bg\"}} by hand"))];
        }
        let text = serde_json::to_string_pretty(&j).unwrap_or_default() + "\n";
        if let Err(e) = write_atomic(&file, text.as_bytes(), 0o644) {
            return vec![res(id, "error", format!("could not write {}: {e}", file.display()))];
        }
        comp_mut(rec, id).insert(
            "layout".into(),
            json!({"name": name, "as": as_, "file": file.display().to_string(), "replaced": n}),
        );
        vec![res(
            id,
            "ok",
            format!("layout {as_} cloned from {name}; {n} Agents block{} now use agents-bg (the window switched to it)", if n == 1 { "" } else { "s" }),
        )]
    }));
}

/// A file the install record names under `dst`, or None when the name could reach outside it (the record is a file
/// anyone running as this user can edit): plain names only, no `..`, no drive or stream (`:`), no `\`, and no
/// symlink on the way (a mod folder linked to a clone must not lose the clone's files).
pub fn recorded_file(dst: &Path, rel: &str) -> Option<PathBuf> {
    let parts: Vec<&str> = rel.split('/').collect();
    if parts.iter().any(|p| p.is_empty() || *p == "." || *p == ".." || p.contains(['\\', ':', '\0'])) {
        return None;
    }
    let mut cur = dst.to_path_buf();
    if fs::symlink_metadata(&cur).is_ok_and(|m| m.file_type().is_symlink()) {
        return None;
    }
    for (i, part) in parts.iter().enumerate() {
        cur.push(part);
        if i + 1 < parts.len() && fs::symlink_metadata(&cur).is_ok_and(|m| m.file_type().is_symlink()) {
            return None;
        }
    }
    Some(cur)
}

fn plan_mod_uninstall(id: &'static str, rec: &Record, dst: &Path, keys_json: &Path, mut out: Plan) -> Plan {
    let dst_s = dst.display().to_string();
    let Some(mine) = comp(rec, id).cloned() else {
        let msg = if dst.is_dir() {
            format!("{dst_s} exists but was not installed by this tool (no record); not touched")
        } else {
            "not installed".into()
        };
        out.results.push(res(id, "skipped", msg));
        return out;
    };
    if let Some(files) = hash_map(mine.get("files")) {
        let dst = dst.to_path_buf();
        out.steps.push(step(
            id,
            format!("remove the {} recorded files under {dst_s} (edited ones are kept unless --force)", files.len()),
            move |c, rec, o| {
                let (mut kept, mut removed) = (0, 0);
                let mut refused = Vec::new();
                for (rel, h) in &files {
                    let Some(f) = recorded_file(&dst, rel) else {
                        refused.push(rel.clone());
                        continue;
                    };
                    if !f.exists() {
                        continue;
                    }
                    if file_hash(&f).as_deref() != Some(h.as_str()) && !o.force {
                        kept += 1;
                        continue;
                    }
                    let _ = fs::remove_file(&f);
                    removed += 1;
                }
                if !refused.is_empty() {
                    return vec![res(
                        id,
                        "error",
                        format!(
                            "the install record names {} outside {} or through a symlink: not removed ({removed} files removed). Check {} and remove the rest by hand",
                            refused.iter().map(|r| to_json(&json!(r))).collect::<Vec<_>>().join(", "),
                            dst.display(),
                            c.paths.install
                        ),
                    )];
                }
                if fs::symlink_metadata(&dst).is_ok_and(|m| m.file_type().is_symlink()) {
                    return vec![res(id, "error", format!("{} is a symlink now; nothing under it was removed", dst.display()))];
                }
                prune_dir(&dst);
                let c = comp_mut(rec, id);
                c.shift_remove("files");
                if kept > 0 {
                    let left: BTreeMap<String, String> = files
                        .iter()
                        .filter(|(rel, _)| rel_path(&dst, rel).exists())
                        .map(|(k, v)| (k.clone(), v.clone()))
                        .collect();
                    c.insert("files".into(), hashes_value(&left));
                    return vec![res(
                        id,
                        "ok",
                        format!(
                            "removed {removed} files; kept {kept} edited file{} in {} (--force removes them)",
                            if kept == 1 { "" } else { "s" },
                            dst.display()
                        ),
                    )];
                }
                vec![res(id, "ok", format!("removed {}", dst.display()))]
            },
        ));
    }
    if let Some(keys) = mine.get("keys").and_then(Value::as_object).cloned() {
        // Only the app home's own keys.json, whatever file the record names.
        let named = keys.get("file").and_then(Value::as_str).unwrap_or("").to_string();
        let file = keys_json.to_path_buf();
        let added = keys.get("added").and_then(Value::as_object).cloned().unwrap_or_default();
        let created_file = crate::util::truthy(keys.get("created_file"));
        let created_sections: Vec<String> = keys
            .get("created_sections")
            .and_then(Value::as_array)
            .map(|a| a.iter().filter_map(Value::as_str).map(str::to_string).collect())
            .unwrap_or_default();
        let text = format!(
            "keys.json: remove {} from {} only if still bound to that",
            to_json(&Value::Object(added.clone())),
            file.display()
        );
        out.steps.push(step(id, text, move |_c, rec, _o| {
            if Path::new(&named) != file {
                return vec![res(
                    id,
                    "error",
                    format!(
                        "the install record names {} as keys.json, not {}: not touched; remove the binding by hand",
                        to_json(&json!(named)),
                        file.display()
                    ),
                )];
            }
            let mut obj = match read_keys(&file) {
                Keys::Error(e) => {
                    return vec![res(
                        id,
                        "error",
                        format!("{} does not parse ({e}); remove the binding by hand", file.display()),
                    )]
                }
                Keys::Absent => return vec![res(id, "ok", "keys.json already gone")],
                Keys::Obj(o) => o,
            };
            let mut n = 0;
            for (sec, binds) in &added {
                for (key, val) in binds.as_object().into_iter().flatten() {
                    if let Some(s) = obj.get_mut(sec).and_then(Value::as_object_mut) {
                        if s.get(key) == Some(val) {
                            s.shift_remove(key);
                            n += 1;
                        }
                    }
                }
                if obj.get(sec).and_then(Value::as_object).is_some_and(Obj::is_empty) && created_sections.contains(sec)
                {
                    obj.shift_remove(sec);
                }
            }
            let w = if created_file && obj.is_empty() { fs::remove_file(&file) } else { write_keys(&file, &obj, true) };
            if let Err(e) = w {
                return vec![res(id, "error", format!("could not write {}: {e}", file.display()))];
            }
            comp_mut(rec, id).shift_remove("keys");
            vec![res(
                id,
                "ok",
                if n > 0 {
                    format!("keys.json: removed {n} binding{} this tool added", if n == 1 { "" } else { "s" })
                } else {
                    "keys.json: the binding was changed since; left as it is".into()
                },
            )]
        }));
    }
    if let Some(l) = mine.get("layout").and_then(Value::as_object) {
        out.notes.push(format!(
            "the layout {} this tool cloned stays ({}{}): switch away from it and delete it in Herdr if you want it gone",
            l.get("as").and_then(Value::as_str).unwrap_or("?"),
            l.get("file").and_then(Value::as_str).unwrap_or("?"),
            if l.get("patched") == Some(&json!(false)) { "; it was left unpatched, a plain copy" } else { "" }
        ));
    }
    out.steps.push(step(id, "forget the record entry", move |_c, rec, _o| {
        let c = comp(rec, id);
        if c.is_some_and(|c| !c.contains_key("files") && !c.contains_key("keys")) {
            rec.components.shift_remove(id);
        }
        vec![]
    }));
    out
}

// ---------------------------------------------------------------------------------------------------------------
// pi extension.

#[derive(PartialEq, Eq, Debug, Clone, Copy)]
enum PiKind {
    Absent,
    Same,
    Different,
    RepoLink,
    Symlink,
    BrokenLink,
    Other,
}

struct PiState {
    dir: PathBuf,
    dst: PathBuf,
    kind: PiKind,
    linked: Option<PathBuf>,
}

fn pi_state(ctx: &Ctx, src: &[u8]) -> PiState {
    let dir = PathBuf::from(pi_dir(ctx)).join("extensions");
    let dst = dir.join("herdr-tools.ts");
    let st = fs::symlink_metadata(&dst).ok();
    let mut kind = PiKind::Absent;
    let mut linked = None;
    let src_hash = sha256_hex(src);
    if let Some(st) = st {
        if st.file_type().is_symlink() {
            kind = PiKind::Symlink;
            match fs::canonicalize(&dst) {
                Ok(real) => {
                    let same = match &ctx.source {
                        Source::Dir(d) => {
                            fs::canonicalize(d.join("pi").join("herdr-tools.ts")).ok().as_ref() == Some(&real)
                        }
                        Source::Embedded => file_hash(&real).as_deref() == Some(src_hash.as_str()),
                    };
                    if same {
                        kind = PiKind::RepoLink;
                    }
                    linked = Some(real);
                }
                Err(_) => kind = PiKind::BrokenLink,
            }
        } else if st.is_file() {
            kind = if file_hash(&dst).as_deref() == Some(src_hash.as_str()) { PiKind::Same } else { PiKind::Different };
        } else {
            kind = PiKind::Other;
        }
    }
    PiState { dir, dst, kind, linked }
}

fn other_pi_copies(st: &PiState) -> Vec<String> {
    let mut hits = Vec::new();
    let Ok(rd) = fs::read_dir(&st.dir) else { return hits };
    let mut names: Vec<PathBuf> = rd.flatten().map(|e| e.path()).collect();
    names.sort();
    for f in names {
        if f == st.dst || f.extension().and_then(|e| e.to_str()) != Some("ts") {
            continue;
        }
        if fs::metadata(&f).is_ok_and(|m| m.len() < 5_000_000) {
            if let Ok(t) = fs::read_to_string(&f) {
                if t.contains(PICKER_MARK) {
                    hits.push(f.display().to_string());
                }
            }
        }
    }
    hits
}

fn plan_pi(ctx: &Ctx, o: &Opts, rec: &Record, uninstall: bool) -> Plan {
    let id = "pi-extension";
    let mut out = Plan::default();
    let Some(src) = ctx.source.file("pi/herdr-tools.ts") else {
        out.results.push(res(id, "error", format!("{} is missing", ctx.source.show("pi/herdr-tools.ts"))));
        return out;
    };
    let st = pi_state(ctx, &src);
    let mine = comp(rec, id).cloned();
    let dst = st.dst.clone();
    let dst_s = dst.display().to_string();
    if uninstall {
        let Some(mine) = mine else {
            let msg = if st.kind == PiKind::Absent {
                "not installed".into()
            } else {
                format!("{dst_s} was not installed by this tool (no record); not touched")
            };
            out.results.push(res(id, "skipped", msg));
            return out;
        };
        let want = mine.get("sha256").and_then(Value::as_str).unwrap_or("").to_string();
        out.steps.push(step(
            id,
            format!("remove {dst_s} (only if it is still the copy this tool made)"),
            move |_c, rec, o| {
                match fs::symlink_metadata(&dst) {
                    Err(_) => {
                        rec.components.shift_remove(id);
                    }
                    Ok(m) if m.is_file() && (file_hash(&dst).as_deref() == Some(want.as_str()) || o.force) => {
                        let _ = fs::remove_file(&dst);
                        rec.components.shift_remove(id);
                    }
                    Ok(_) => {
                        return vec![res(
                            id,
                            "ok",
                            format!("{} was changed since install; kept (--force removes it)", dst.display()),
                        )]
                    }
                }
                vec![res(id, "ok", format!("removed {}", dst.display()))]
            },
        ));
        return out;
    }
    let src_hash = sha256_hex(&src);
    let copy = |why: &str| {
        let (dir, dst, src, src_hash, kind) = (st.dir.clone(), dst.clone(), src.clone(), src_hash.clone(), st.kind);
        step(
            id,
            format!("copy {} -> {} ({why})", ctx.source.show("pi/herdr-tools.ts"), dst.display()),
            move |_c, rec, _o| {
                let r = (|| {
                    fs::create_dir_all(&dir)?;
                    if matches!(kind, PiKind::Symlink | PiKind::BrokenLink | PiKind::RepoLink) {
                        fs::remove_file(&dst)?;
                    }
                    write_atomic(&dst, &src, 0o644)
                })();
                if let Err(e) = r {
                    return vec![res(id, "error", format!("copy failed: {e}"))];
                }
                rec.components
                    .insert(id.into(), json!({"at": now_iso(), "path": dst.display().to_string(), "sha256": src_hash}));
                vec![res(id, "ok", format!("copied to {}; /reload in a running pi", dst.display()))]
            },
        )
    };
    match st.kind {
        PiKind::Absent => out.steps.push(copy("new")),
        PiKind::Same => {
            out.results.push(res(id, "up-to-date", format!("{dst_s} is already up to date")));
            if mine.as_ref().and_then(|m| m.get("sha256")).and_then(Value::as_str) != Some(src_hash.as_str()) {
                let (dst_s2, h) = (dst_s.clone(), src_hash.clone());
                out.steps.push(step(
                    id,
                    format!("record the identical copy at {dst_s} as installed"),
                    move |_c, rec, _o| {
                        rec.components
                            .insert(id.into(), json!({"at": now_iso(), "path": dst_s2, "sha256": h, "adopted": true}));
                        vec![]
                    },
                ));
            }
        }
        PiKind::RepoLink => {
            out.results.push(res(id, "up-to-date", format!("{dst_s} is linked to the repo's pi/herdr-tools.ts")))
        }
        kind => {
            let stale = mine.is_some()
                && kind == PiKind::Different
                && file_hash(&dst).as_deref() == mine.as_ref().and_then(|m| m.get("sha256")).and_then(Value::as_str);
            if stale && (o.update || o.force) {
                out.steps.push(copy("update"));
            } else if stale {
                out.results.push(res(id, "skipped", format!("update available for {dst_s}; re-run with --update")));
            } else if o.force {
                out.steps.push(copy("--force"));
            } else {
                let why = match kind {
                    PiKind::Different => {
                        "differs from the repo copy and was not installed by this tool (or was edited)".to_string()
                    }
                    PiKind::Other => "is not a regular file".to_string(),
                    _ => format!(
                        "is a symlink to {}, not to this repo",
                        st.linked.as_ref().map(|p| p.display().to_string()).unwrap_or_else(|| "a missing file".into())
                    ),
                };
                out.results.push(res(id, "conflict", format!("{dst_s} {why}; not touched (--force replaces it)")));
            }
        }
    }
    let dup = other_pi_copies(&st);
    if !dup.is_empty() {
        out.notes.push(format!(
            "warning: {} also contain{} \"{PICKER_MARK}\": pi would load the extension twice and send duplicate alerts",
            dup.join(", "),
            if dup.len() == 1 { "s" } else { "" }
        ));
    }
    out
}

// The `agent` skill for pi: <pi agent dir>/skills/agent/SKILL.md (pi's documented user skills folder), a plain copy.
const PI_SKILL_SRC: &str = "pi/skills/agent/SKILL.md";

fn pi_skill_dst(ctx: &Ctx) -> PathBuf {
    PathBuf::from(pi_dir(ctx)).join("skills").join("agent").join("SKILL.md")
}

fn plan_pi_skill(ctx: &Ctx, o: &Opts, rec: &Record, uninstall: bool) -> Plan {
    let id = "pi-skill";
    let mut out = Plan::default();
    let Some(src) = ctx.source.file(PI_SKILL_SRC) else {
        out.results.push(res(id, "error", format!("{} is missing", ctx.source.show(PI_SKILL_SRC))));
        return out;
    };
    let dst = pi_skill_dst(ctx);
    let dst_s = dst.display().to_string();
    let mine = comp(rec, id).cloned();
    let st = fs::symlink_metadata(&dst).ok();
    let src_hash = sha256_hex(&src);
    if uninstall {
        let Some(mine) = mine else {
            let msg = if st.is_none() {
                "not installed".into()
            } else {
                format!("{dst_s} was not installed by this tool (no record); not touched")
            };
            out.results.push(res(id, "skipped", msg));
            return out;
        };
        let want = mine.get("sha256").and_then(Value::as_str).unwrap_or("").to_string();
        out.steps.push(step(
            id,
            format!("remove {dst_s} (only if it is still the copy this tool made)"),
            move |_c, rec, o| {
                match fs::symlink_metadata(&dst) {
                    Err(_) => {
                        rec.components.shift_remove(id);
                    }
                    Ok(m) if m.is_file() && (file_hash(&dst).as_deref() == Some(want.as_str()) || o.force) => {
                        let _ = fs::remove_file(&dst);
                        if let Some(d) = dst.parent() {
                            let _ = fs::remove_dir(d); // only when empty
                        }
                        rec.components.shift_remove(id);
                    }
                    Ok(_) => {
                        return vec![res(
                            id,
                            "ok",
                            format!("{} was changed since install; kept (--force removes it)", dst.display()),
                        )]
                    }
                }
                vec![res(id, "ok", format!("removed {}", dst.display()))]
            },
        ));
        return out;
    }
    let copy = |why: &str| {
        let (dst, src, src_hash, replace) =
            (dst.clone(), src.clone(), src_hash.clone(), st.as_ref().is_some_and(|m| !m.is_file()));
        step(id, format!("copy {} -> {} ({why})", ctx.source.show(PI_SKILL_SRC), dst.display()), move |_c, rec, _o| {
            let r = (|| {
                if let Some(d) = dst.parent() {
                    fs::create_dir_all(d)?;
                }
                if replace {
                    fs::remove_file(&dst)?;
                }
                write_atomic(&dst, &src, 0o644)
            })();
            if let Err(e) = r {
                return vec![res(id, "error", format!("copy failed: {e}"))];
            }
            rec.components
                .insert(id.into(), json!({"at": now_iso(), "path": dst.display().to_string(), "sha256": src_hash}));
            vec![res(id, "ok", format!("copied to {}; /reload in a running pi", dst.display()))]
        })
    };
    let Some(m) = &st else {
        out.steps.push(copy("new"));
        return out;
    };
    if !m.is_file() {
        if o.force {
            out.steps.push(copy("--force"));
        } else {
            out.results.push(res(
                id,
                "conflict",
                format!("{dst_s} is not a regular file; not touched (--force replaces it)"),
            ));
        }
        return out;
    }
    let have = file_hash(&dst);
    if have.as_deref() == Some(src_hash.as_str()) {
        out.results.push(res(id, "up-to-date", format!("{dst_s} is already up to date")));
        if mine.as_ref().and_then(|m| m.get("sha256")).and_then(Value::as_str) != Some(src_hash.as_str()) {
            let (dst_s2, h) = (dst_s.clone(), src_hash.clone());
            out.steps.push(step(
                id,
                format!("record the identical copy at {dst_s} as installed"),
                move |_c, rec, _o| {
                    rec.components
                        .insert(id.into(), json!({"at": now_iso(), "path": dst_s2, "sha256": h, "adopted": true}));
                    vec![]
                },
            ));
        }
        return out;
    }
    let stale =
        mine.is_some() && have.as_deref() == mine.as_ref().and_then(|m| m.get("sha256")).and_then(Value::as_str);
    if stale && (o.update || o.force) {
        out.steps.push(copy("update"));
    } else if stale {
        out.results.push(res(id, "skipped", format!("update available for {dst_s}; re-run with --update")));
    } else if o.force {
        out.steps.push(copy("--force"));
    } else {
        out.results.push(res(
            id,
            "conflict",
            format!("{dst_s} differs from the repo copy and was not installed by this tool (or was edited); not touched (--force replaces it)"),
        ));
    }
    out
}

// ---------------------------------------------------------------------------------------------------------------
// Watcher.

fn watch_cmd(ctx: &Ctx, sub: &str) -> (i32, Vec<String>) {
    let mut b = Buf::default();
    let code = watch::main(sub, &ctx.env, &mut b);
    (code, b.0)
}

fn plan_watcher(ctx: &Ctx, o: &Opts, rec: &Record, uninstall: bool) -> Plan {
    let id = "watcher";
    let mut out = Plan::default();
    let mine = comp(rec, id).cloned();
    let running = watch_cmd(ctx, "status").0 == 0;
    let sub = |name: &'static str, mark: bool| {
        step(id, format!("run: herdr-tools watch {name}"), move |ctx, rec, _o| {
            let (code, lines) = watch_cmd(ctx, name);
            if code != 0 {
                let n = lines.len();
                return vec![res(
                    id,
                    "error",
                    format!("watcher {name} failed (exit {code}): {}", lines[n.saturating_sub(2)..].join(" | ")),
                )];
            }
            if mark {
                rec.components.insert(id.into(), json!({"at": now_iso(), "program": crate::proc::self_exe()}));
            }
            vec![res(id, "ok", format!("watcher {name}: {}", lines.first().cloned().unwrap_or_default()))]
        })
    };
    if uninstall {
        let Some(mine) = mine else {
            out.results.push(res(
                id,
                "skipped",
                if running {
                    "the watcher runs but was not started by this tool (no record); stop it with: herdr-tools watch stop"
                } else {
                    "not installed"
                },
            ));
            return out;
        };
        out.steps.push(sub("stop", false));
        // The Node version kept a copy of itself under <data>/herdr-tools/watcher: remove it when the record names it.
        let legacy = mine.get("dir").and_then(Value::as_str).map(PathBuf::from);
        let text = match &legacy {
            Some(d) => format!("remove {} (the old watcher's own copy) and forget the record entry", d.display()),
            None => "forget the record entry".into(),
        };
        out.steps.push(step(id, text, move |ctx, rec, _o| {
            let mut msg = "forgot the watcher".to_string();
            if let Some(d) = legacy {
                if d.file_name().and_then(|n| n.to_str()) == Some("watcher")
                    && d == Path::new(&ctx.paths.legacy_watcher)
                {
                    let _ = fs::remove_dir_all(&d);
                    msg = format!("removed {}", d.display());
                }
            }
            rec.components.shift_remove(id);
            vec![res(id, "ok", msg)]
        }));
        return out;
    }
    if running && !o.update {
        out.results.push(res(
            id,
            "up-to-date",
            "the watcher is already running (--update restarts it with this herdr-tools)",
        ));
        if mine.is_none() {
            out.notes.push("it was started outside this tool, so uninstall will not stop it".into());
        }
    } else {
        out.steps.push(sub(if running { "restart" } else { "start" }, true));
    }
    out
}

// ---------------------------------------------------------------------------------------------------------------

struct Live {
    installed: Option<bool>,
    recorded: bool,
    target: String,
    detail: String,
}

fn live_state(ctx: &Ctx, id: &str, app: Option<&AppHome>, source: &str, rec: &Record) -> Live {
    let recorded = rec.components.contains_key(id);
    let wrap = |installed: Option<bool>, target: String, detail: String| Live { installed, recorded, target, detail };
    if id == "claude-plugin" || id == "copilot-plugin" {
        let a = agent(id, source);
        if ctx.tool(a.tool).is_none() {
            return wrap(None, a.plugin.into(), "tool not found".into());
        }
        return match installed(ctx, &a) {
            Err(e) => wrap(None, a.plugin.into(), e),
            Ok(i) => {
                let d = if i.found { format!("version {}", i.version.unwrap_or_default()) } else { String::new() };
                wrap(Some(i.found), a.plugin.into(), d)
            }
        };
    }
    if let Some(m) = mod_def(id) {
        let Some(app) = app else { return wrap(None, "(app home unknown)".into(), "set HERDR_APP_HOME".into()) };
        let dst = Path::new(&app.path).join("mods").join(m.name);
        let d = tree_hashes(&dst);
        let same = ctx.source.tree(m.src).map(|t| hashes_of(&t)) == Some(d.clone());
        let detail = if d.is_empty() {
            String::new()
        } else if same {
            "matches the repo".into()
        } else {
            "differs from the repo".into()
        };
        return wrap(Some(!d.is_empty()), dst.display().to_string(), detail);
    }
    if id == "pi-extension" {
        let src = ctx.source.file("pi/herdr-tools.ts").unwrap_or_default();
        let st = pi_state(ctx, &src);
        let detail = match st.kind {
            PiKind::Absent => String::new(),
            k => format!("{k:?}").to_ascii_lowercase(),
        };
        return wrap(Some(st.kind != PiKind::Absent), st.dst.display().to_string(), detail);
    }
    if id == "pi-skill" {
        let dst = pi_skill_dst(ctx);
        let src = ctx.source.file(PI_SKILL_SRC).map(|s| sha256_hex(&s));
        let have = file_hash(&dst);
        let detail = match (&have, &src) {
            (None, _) => String::new(),
            (Some(h), Some(s)) if h == s => "matches the repo".into(),
            _ => "differs from the repo".into(),
        };
        return wrap(Some(fs::symlink_metadata(&dst).is_ok()), dst.display().to_string(), detail);
    }
    let running = if ctx.tool("hc").is_some() { Some(watch_cmd(ctx, "status").0 == 0) } else { None };
    wrap(
        running,
        format!("hc terminal {}", watch::NAME),
        if running == Some(true) { "running".into() } else { String::new() },
    )
}

fn pick_source(o: &Opts, env: &Env) -> Result<(String, Source), String> {
    let s = o.source.clone().unwrap_or_else(|| DEFAULT_SOURCE.into());
    if s.starts_with('-') {
        return Err("--source must not start with -".into());
    }
    let ok = |part: &str| !part.is_empty() && part.chars().all(|c| c.is_ascii_alphanumeric() || "._-".contains(c));
    // owner/repo shaped: two plain parts, the owner not `.`/`..` (`../clone` is a path).
    let repo_like = s.split_once('/').is_some_and(|(a, b)| ok(a) && ok(b) && !a.starts_with('.'));
    if o.source.is_some() {
        let p = Path::new(&s);
        if p.exists() && repo_like {
            return Err(format!(
                "--source {s} is both an owner/repo and a folder here: write ./{s} for the folder, or run from another folder for the repo"
            ));
        }
        if p.exists() {
            let abs = std::path::absolute(p).unwrap_or_else(|_| p.to_path_buf());
            let abs = PathBuf::from(abs.display().to_string().trim_end_matches(['/', '\\']));
            let src =
                if abs.join("agents-bg").join("mods").is_dir() { Source::Dir(abs.clone()) } else { Source::Embedded };
            return Ok((abs.display().to_string(), src));
        }
    }
    if repo_like {
        return Ok((s, Source::Embedded));
    }
    let _ = env;
    Err(format!("--source {} is neither owner/repo nor an existing path", to_json(&json!(s))))
}

fn confirm() -> bool {
    print!("Proceed? [y/N] ");
    let _ = std::io::stdout().flush();
    let mut a = String::new();
    let _ = std::io::stdin().lock().read_line(&mut a);
    let a = a.trim().to_ascii_lowercase();
    a == "y" || a == "yes"
}

pub fn main(argv: &[String], env: Env) -> i32 {
    let o = parse_args(argv);
    let out = |s: &str| {
        let _ = writeln!(std::io::stdout(), "{s}");
    };
    if o.help {
        out(&usage());
        return 0;
    }
    if !o.errors.is_empty() {
        crate::util::err(&format!("{}\n{}", o.errors.join("\n"), usage()));
        return 2;
    }
    if o.command == "doctor" {
        return crate::doctor::main(&o.rest, env);
    }
    let (source, files) = match pick_source(&o, &env) {
        Ok(s) => s,
        Err(e) => {
            crate::util::err(&e.to_string());
            return 2;
        }
    };
    let ctx = Ctx::new(env, files);
    let say = |s: &str| {
        if !o.json {
            out(s);
        }
    };
    let app = resolve_app_home(&ctx);
    let mut rec = read_record(&ctx);
    let uninstall = o.command == "uninstall";

    if o.command == "list" {
        let mut rows = Vec::new();
        for c in COMPONENTS.iter() {
            let t = ctx.tool(c.tool);
            let l = live_state(&ctx, c.id, app.as_ref(), &source, &rec);
            rows.push(json!({"id": c.id, "what": c.what, "tool": c.tool, "tool_path": t.map(|t| t.path.clone()), "default": c.deflt && t.is_some(),
                "installed": l.installed, "recorded": l.recorded, "target": l.target, "detail": l.detail}));
        }
        if o.json {
            out(&serde_json::to_string_pretty(
                &json!({"command": "list", "app_home": app.as_ref().map(|a| a.path.clone()), "components": rows}),
            )
            .unwrap_or_default());
        } else {
            out(&format!("{:<18}{:<22}{:<9}{:<11}target", "component", "tool", "default", "installed"));
            for r in &rows {
                let s = |k: &str| r[k].as_str().unwrap_or("").to_string();
                let inst = match r["installed"].as_bool() {
                    None => "?",
                    Some(true) if r["recorded"] == json!(true) => "yes",
                    Some(true) => "yes*",
                    Some(false) => "no",
                };
                let detail = s("detail");
                out(&format!(
                    "{:<18}{:<22}{:<9}{:<11}{}{}",
                    s("id"),
                    if r["tool_path"].is_string() { "found" } else { "missing" },
                    if r["default"] == json!(true) { "yes" } else { "no" },
                    inst,
                    s("target"),
                    if detail.is_empty() { String::new() } else { format!("  ({detail})") }
                ));
            }
            out("yes* = present but not installed by this tool (no record)");
            out(&format!("files from: {}", ctx.source.describe()));
        }
        return 0;
    }

    // Selection.
    let mut results: Vec<Res> = Vec::new();
    let ids: Vec<&str> = match &o.only {
        Some(only) => component_ids().into_iter().filter(|i| only.iter().any(|x| x == i)).collect(),
        None if uninstall => component_ids().into_iter().filter(|i| rec.components.contains_key(*i)).collect(),
        None => COMPONENTS.iter().filter(|c| c.deflt).map(|c| c.id).collect(),
    };
    let ids: Vec<&str> = ids.into_iter().filter(|i| !o.skip.contains(*i)).collect();
    let all_wanted = ids.contains(&"mod-sidebar-all");
    let mut selected = Vec::new();
    for id in ids {
        let c = COMPONENTS.iter().find(|c| c.id == id).expect("component");
        let plugin = id == "claude-plugin" || id == "copilot-plugin";
        if ctx.tool(c.tool).is_none() && (!uninstall || plugin) {
            results.push(res(id, "skipped", format!("{} not found on PATH; skipped", c.tool)));
        } else {
            selected.push(id);
        }
    }
    if uninstall && selected.is_empty() && results.is_empty() {
        say("nothing recorded as installed by this tool.");
    }

    let mut steps: Vec<Step> = Vec::new();
    let mut notes: Vec<(String, String)> = Vec::new();
    if let Some(l) = &o.all_layout {
        let why = if uninstall {
            Some("uninstall never clones a layout")
        } else if !all_wanted {
            Some("mod-sidebar-all is not selected (--only / --skip)")
        } else if !selected.contains(&"mod-sidebar-all") {
            Some("herdr-app was not found on the PATH")
        } else {
            None
        };
        if let Some(why) = why {
            notes.push((
                "mod-sidebar-all".into(),
                format!("--all-layout {l} was ignored: {why}. No layout was cloned."),
            ));
        }
    }
    for id in selected {
        let p = match id {
            "claude-plugin" | "copilot-plugin" => plan_plugin(&ctx, id, &o, &rec, &source, uninstall),
            "pi-extension" => plan_pi(&ctx, &o, &rec, uninstall),
            "pi-skill" => plan_pi_skill(&ctx, &o, &rec, uninstall),
            "watcher" => plan_watcher(&ctx, &o, &rec, uninstall),
            _ => plan_mod(&ctx, id, &o, &rec, app.as_ref(), uninstall),
        };
        steps.extend(p.steps);
        results.extend(p.results);
        notes.extend(p.notes.into_iter().map(|n| (id.to_string(), n)));
    }

    say(&format!(
        "{}{} plan{}",
        if o.dry_run { "Dry run: " } else { "" },
        o.command,
        if steps.is_empty() { ": nothing to do" } else { "" }
    ));
    for s in &steps {
        say(&format!("  [{}] {}", s.component, s.text));
    }
    for (c, n) in &notes {
        say(&format!("  [{c}] note: {n}"));
    }
    for r in &results {
        say(&format!("  [{}] {}: {}", r.component, r.status, r.message));
    }
    let plan: Vec<Value> = steps
        .iter()
        .map(|s| json!({"component": s.component, "action": s.text}))
        .chain(notes.iter().map(|(c, n)| json!({"component": c, "note": n})))
        .collect();
    let finish = |code: i32, results: &[Res]| {
        if o.json {
            let rs: Vec<Value> = results
                .iter()
                .map(|r| json!({"component": r.component, "status": r.status, "message": r.message}))
                .collect();
            out(&serde_json::to_string_pretty(
                &json!({"command": o.command, "dry_run": o.dry_run, "plan": plan, "results": rs}),
            )
            .unwrap_or_default());
        }
        code
    };
    // An error or conflict found while planning fails the run however it ends: nothing to do, a dry run, a plan not
    // applied, or applied.
    let bad = |rs: &[Res]| i32::from(rs.iter().any(|r| r.status == "error" || r.status == "conflict"));
    if steps.is_empty() || o.dry_run {
        return finish(bad(&results), &results);
    }
    if !o.yes {
        if std::io::stdin().is_terminal() && std::io::stdout().is_terminal() && !o.json {
            if !confirm() {
                say("Not applied.");
                return finish(bad(&results), &results);
            }
        } else {
            say("Not applied: re-run with --yes to apply this plan.");
            return finish(bad(&results), &results);
        }
    }
    // Apply, component by component; an error stops that component's remaining steps.
    let mut failed: HashSet<String> = HashSet::new();
    for s in steps {
        if failed.contains(&s.component) {
            continue;
        }
        let comp_id = s.component.clone();
        for r in (s.run)(&ctx, &mut rec, &o) {
            say(&format!("  [{}] {}: {}", r.component, r.status, r.message));
            if r.status == "error" {
                failed.insert(r.component.clone());
            }
            results.push(r);
        }
        if let Err(e) = write_record(&ctx, &rec) {
            results.push(res(
                &comp_id,
                "error",
                format!("could not write the install record {}: {e}", ctx.paths.install),
            ));
            failed.insert(comp_id);
        }
    }
    finish(bad(&results), &results)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn a(v: &[&str]) -> Vec<String> {
        v.iter().map(|s| s.to_string()).collect()
    }

    #[test]
    fn parse_args_cases() {
        let o = parse_args(&a(&["uninstall", "--only=pi-extension,watcher", "--skip", "watcher", "-y", "--update"]));
        assert_eq!(o.command, "uninstall");
        assert_eq!(o.only, Some(a(&["pi-extension", "watcher"])));
        assert!(o.skip.contains("watcher") && o.yes && o.update);
        assert!(o.errors.is_empty());
        assert_eq!(parse_args(&a(&["--list"])).command, "list");
        assert_eq!(parse_args(&a(&["--uninstall"])).command, "uninstall");
        assert!(!parse_args(&a(&["--only", "nope"])).errors.is_empty());
        assert!(!parse_args(&a(&["--bogus"])).errors.is_empty());
        assert!(!parse_args(&a(&["--clone-layout", "a b"])).errors.is_empty());
        assert!(!parse_args(&a(&["--source"])).errors.is_empty());
        assert_eq!(parse_args(&a(&["doctor", "--json"])).rest, a(&["--json"]));
    }

    #[test]
    fn copilot_list_parsing() {
        let t = "Built-in plugins:\n  \u{2022} computer-use (v0.1.102) [disabled]\n\nInstalled plugins:\n  \u{2022} herdr-copilot@herdr-tools (v0.6.0) (enabled)\n";
        let rest = copilot_line_rest(t).unwrap();
        assert_eq!(paren_version(&rest).as_deref(), Some("0.6.0"));
        assert!(!rest.contains("disabled"));
        assert!(copilot_line_rest("herdr-copilot@herdr-toolsx (v1.0.0)").is_none());
        assert!(copilot_line_rest("  \u{2022} herdr-copilot@herdr-tools-dev (v1.0.0)").is_none());
        assert!(copilot_line_rest("  \u{2022} my-herdr-copilot@herdr-tools (v1.0.0)").is_none());
        let two = "  \u{2022} herdr-copilot@herdr-tools-dev (v0.1.0) [disabled]\n  \u{2022} herdr-copilot@herdr-tools (v0.6.0)\n";
        assert_eq!(copilot_line_rest(two).as_deref(), Some(" (v0.6.0)"));
        assert!(copilot_has_marketplace("Registered marketplaces:\n  \u{2022} herdr-tools (GitHub: x/y)\n"));
        assert!(!copilot_has_marketplace("  \u{2022} herdr-tools-other (GitHub: x/y)\n"));
        assert!(!copilot_has_marketplace("herdr-tools\n"));
    }

    #[test]
    fn layout_rewrite() {
        let mut v = json!({"nodes": [
            {"content": {"mod": "sheet-side", "props": {"part": "top"}}},
            {"content": {"mod": "sheet-side", "props": {"part": "agents"}}},
            {"children": [{"content": {"mod": "agents"}}, {"content": {"mod": "files"}}]}
        ]});
        assert_eq!(agents_node_rewrite(&mut v), 2);
        assert_eq!(v["nodes"][1]["content"], json!({"mod": "agents-bg"}));
        assert_eq!(v["nodes"][2]["children"][0]["content"], json!({"mod": "agents-bg"}));
        assert_eq!(v["nodes"][0]["content"]["props"]["part"], "top");
    }

    fn fixture(n: &str) -> Value {
        let p = format!("{}/tests/fixtures/layouts/{n}", env!("CARGO_MANIFEST_DIR"));
        serde_json::from_str(&fs::read_to_string(p).unwrap()).unwrap()
    }

    fn split() -> Value {
        json!({"id": "root", "children": [
            {"id": "sidebar", "type": "column", "children": [
                {"id": "sidebar-top", "type": "block", "content": {"mod": "sheet-side", "props": {"part": "top"}}},
                {"id": "sidebar-lists", "type": "column", "divider": {"width": 1}, "children": [
                    {"id": "spaces", "type": "block", "content": {"mod": "sheet-side", "props": {"part": "spaces"}}},
                    {"id": "agents", "type": "block", "content": {"mod": "sheet-side", "props": {"part": "agents"}}}]},
                {"id": "sidebar-foot", "type": "block", "content": {"mod": "sheet-side", "props": {"part": "foot"}}}]},
            {"id": "main", "type": "block", "content": {"mod": "panes"}}]})
    }

    #[test]
    fn all_layout_rewrite_matches_the_jq_patch_on_a_real_main_bg_layout() {
        // tests/fixtures/layouts/main-bg.all.json is `jq -f sidebar-all/layout.patch.jq main-bg.json`.
        let mut v = fixture("main-bg.json");
        all_layout_rewrite(&mut v).unwrap();
        assert_eq!(v, fixture("main-bg.all.json"));
        assert_eq!(to_json(&v), to_json(&fixture("main-bg.all.json")), "key order is kept too");
    }

    #[test]
    fn all_layout_rewrite_main_like_layout_with_a_sheet_side_agents_block() {
        let mut v = split();
        all_layout_rewrite(&mut v).unwrap();
        let col = &v["children"][0]["children"][1];
        assert_eq!(
            col["children"],
            json!([{"id": "lists", "type": "block", "content": {"mod": "sidebar-all"}, "size": {"weight": 1}, "min": 90}])
        );
        assert_eq!(col["divider"], json!({"width": 1}), "the column's other keys stay");
        let mut want = split();
        want["children"][0]["children"][1]["children"] = col["children"].clone();
        assert_eq!(v, want, "nothing but the column's children changed");
    }

    #[test]
    fn all_layout_rewrite_is_not_applied_twice_and_refuses_the_wrong_shape() {
        let mut v = split();
        all_layout_rewrite(&mut v).unwrap();
        let once = v.clone();
        assert_eq!(
            all_layout_rewrite(&mut v),
            Err("sidebar-lists does not hold the spaces and agents blocks".to_string())
        );
        assert_eq!(v, once, "a refused layout is not modified");
        // Wrong children: one block, three blocks, other ids, none.
        for kids in [
            json!([{"id": "spaces"}]),
            json!([{"id": "spaces"}, {"id": "agents"}, {"id": "extra"}]),
            json!([{"id": "spaces"}, {"id": "files"}]),
            json!([{"id": "spaces"}, {"content": {}}]),
            json!([]),
            json!("x"),
        ] {
            let mut v = split();
            v["children"][0]["children"][1]["children"] = kids;
            let before = v.clone();
            assert!(all_layout_rewrite(&mut v).is_err());
            assert_eq!(v, before);
        }
        let mut no_children = split();
        no_children["children"][0]["children"][1].as_object_mut().unwrap().remove("children");
        assert!(all_layout_rewrite(&mut no_children).is_err());
        // The order of the two blocks does not matter, as in the jq patch (it sorts the ids).
        let mut rev = split();
        rev["children"][0]["children"][1]["children"].as_array_mut().unwrap().reverse();
        assert!(all_layout_rewrite(&mut rev).is_ok());
    }

    #[test]
    fn all_layout_rewrite_needs_exactly_one_sidebar_lists_column() {
        let mut t = fixture("terminals.json");
        let before = t.clone();
        assert_eq!(all_layout_rewrite(&mut t), Err("layout has no single sidebar-lists column".to_string()));
        assert_eq!(t, before);
        let mut two = json!({"children": [split(), split()]});
        assert!(all_layout_rewrite(&mut two).is_err());
        assert!(all_layout_rewrite(&mut json!("x")).is_err());
    }

    #[test]
    fn parse_args_all_layout() {
        let o = parse_args(&a(&["--all-layout", "main", "--yes"]));
        assert_eq!(o.all_layout.as_deref(), Some("main"));
        assert!(o.errors.is_empty());
        assert_eq!(parse_args(&a(&["--all-layout=my_l-2"])).all_layout.as_deref(), Some("my_l-2"));
        assert!(!parse_args(&a(&["--all-layout", "a b"])).errors.is_empty());
        assert!(!parse_args(&a(&["--all-layout", "../x"])).errors.is_empty());
        assert!(!parse_args(&a(&["--all-layout="])).errors.is_empty());
        assert!(!parse_args(&a(&["--all-layout"])).errors.is_empty());
        assert!(parse_args(&a(&["--clone-layout", "main", "--all-layout", "main"])).errors.is_empty());
    }
}
