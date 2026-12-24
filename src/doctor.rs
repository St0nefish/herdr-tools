// doctor.rs: read-only health check of a herdr-tools install. Writes nothing, changes nothing.
//   hrdr doctor [--json] [--online] [--source <path to a clone>]
// --online adds the one check that uses the network: is a newer herdr-tools release out (selfupdate::latest_tag)?
// One line per check: pass | warn | fail | skip, what was found, and how to fix it. Exit 0 all pass/skip, 1 any warn,
// 2 any fail.
use serde_json::{json, Value};
use std::path::{Path, PathBuf};

use crate::env::Env;
use crate::fsx::read_json;
use crate::legacy::{is_named, OLD_BIN};
use crate::proc::{run, self_exe, which};
use crate::tools::*;
use crate::util::{parse_json, safe_addr};
use crate::watch::{self, Buf, Running};

pub struct Check {
    pub id: String,
    pub status: &'static str,
    pub message: String,
    pub fix: String,
}

fn first(s: &str, n: usize) -> String {
    s.trim().split('\n').map(|l| l.strip_suffix('\r').unwrap_or(l)).take(n).collect::<Vec<_>>().join(" | ")
}

fn same_file(a: &str, b: &str) -> bool {
    match (std::fs::canonicalize(a), std::fs::canonicalize(b)) {
        (Ok(x), Ok(y)) => x == y,
        _ => a == b,
    }
}

pub fn run_doctor(ctx: &Ctx) -> Vec<Check> {
    let mut checks: Vec<Check> = Vec::new();
    let mut add = |id: &str, status: &'static str, message: String, fix: &str| {
        checks.push(Check { id: id.into(), status, message, fix: fix.into() })
    };
    let app = resolve_app_home(ctx);

    // hc and herdr-app versions.
    for name in ["hc", "herdr-app"] {
        let id = format!("tool-{name}");
        if ctx.tool(name).is_none() {
            let fix = if name == "hc" {
                "install Herdr (herdr.dev); hc ships with it"
            } else {
                "install the Herdr app (herdr.dev)"
            };
            add(&id, "fail", format!("{name} not found on PATH"), fix);
            continue;
        }
        let r = ctx.run(name, &["--version"], 10000);
        match parse_version(&r.stdout) {
            Some(v) if r.code == 0 => {
                if cmp_version(&vstr(v), tested(name)) == Some(-1) {
                    add(
                        &id,
                        "warn",
                        format!(
                            "{name} {} is older than {}, the version this repo was tested with",
                            vstr(v),
                            tested(name)
                        ),
                        &format!("update {name}"),
                    );
                } else {
                    add(&id, "pass", format!("{name} {} (tested {})", vstr(v), tested(name)), "");
                }
            }
            _ => add(
                &id,
                "warn",
                format!("{name} --version gave no version (exit {})", r.code),
                &format!("check that {name} runs"),
            ),
        }
    }

    // hc get on this terminal.
    let tid = ctx.env.get("HC_TERMINAL_ID").map(str::to_string);
    match &tid {
        None => add("hc-get", "skip", "not inside an hc terminal (HC_TERMINAL_ID unset)".into(), ""),
        Some(_) if ctx.tool("hc").is_none() => add("hc-get", "skip", "hc missing".into(), ""),
        Some(t) if !safe_addr(t) => add(
            "hc-get",
            "warn",
            format!("HC_TERMINAL_ID {} is not a terminal address", json!(t)),
            "check the environment",
        ),
        Some(t) => {
            let r = ctx.run("hc", &["get", t, "--json"], 10000);
            match if r.code == 0 { parse_json(&r.stdout) } else { None } {
                Some(Value::Object(j)) => {
                    let missing: Vec<&str> = ["status_ms", "labels", "parent", "turn", "status"]
                        .into_iter()
                        .filter(|k| !j.contains_key(*k))
                        .collect();
                    if !missing.is_empty() || !j.get("labels").is_some_and(Value::is_object) {
                        let what = if missing.is_empty() { "an object labels".to_string() } else { missing.join(", ") };
                        add(
                            "hc-get",
                            "fail",
                            format!("hc get {t} --json lacks {what}: hc changed its output"),
                            "update herdr-tools (hooks read these fields)",
                        );
                    } else if j.get("status") == Some(&Value::Null) {
                        add("hc-get", "pass", format!("hc get {t} has the fields herdr-tools reads (status is null: no agent status reported yet)"), "");
                    } else if !j.get("status").is_some_and(Value::is_object) {
                        add(
                            "hc-get",
                            "fail",
                            format!("hc get {t}: status is neither null nor an object"),
                            "update herdr-tools",
                        );
                    } else {
                        add(
                            "hc-get",
                            "pass",
                            format!("hc get {t} has status_ms, labels, parent, turn and a status object"),
                            "",
                        );
                    }
                }
                _ => add(
                    "hc-get",
                    "fail",
                    format!("hc get {t} --json failed (exit {})", r.code),
                    "run it by hand; update hc/herdr-tools if its output changed",
                ),
            }
        }
    }

    // hc ls.
    let mut live: Vec<String> = Vec::new();
    if ctx.tool("hc").is_none() {
        add("hc-ls", "skip", "hc missing".into(), "");
    } else {
        let r = ctx.run("hc", &["ls", "--json"], 15000);
        let terms = if r.code == 0 { parse_json(&r.stdout) } else { None }
            .and_then(|j| j.get("terminals").and_then(Value::as_array).cloned());
        match terms {
            None => add(
                "hc-ls",
                "fail",
                format!("hc ls --json failed or has no terminals[] (exit {})", r.code),
                "is herdr-core running? run: hc ls",
            ),
            Some(t)
                if !t.iter().all(|x| x.get("address").is_some_and(Value::is_string) && x.get("state").is_some()) =>
            {
                add("hc-ls", "fail", "hc ls --json terminals lack address or state".into(), "update herdr-tools")
            }
            Some(t) => {
                live = t
                    .iter()
                    .filter(|x| x.get("state").and_then(Value::as_str) == Some("live"))
                    .filter_map(|x| x.get("address").and_then(Value::as_str).map(str::to_string))
                    .collect();
                add("hc-ls", "pass", format!("hc ls --json: {} terminals ({} live)", t.len(), live.len()), "");
            }
        }
    }

    // hrdr on the PATH the agents see: the plugin hooks run it from there.
    {
        let me = self_exe().unwrap_or_default();
        let note = "the Claude and Copilot plugin hooks run `hrdr` from the PATH the agent starts with";
        match which("hrdr", &ctx.env) {
            None => add(
                "hrdr",
                "fail",
                format!("hrdr is not on PATH: {note}, so they do nothing (no label, no parent alert)"),
                &if is_named(&me, OLD_BIN) {
                    format!("this is it under its old name: {OLD_BIN} install --update --yes puts hrdr beside it")
                } else {
                    format!(
                    "put the folder of {me} on your PATH (install.sh / install.ps1 print how), then restart the agents"
                )
                },
            ),
            Some(found) if same_file(&found, &me) => {
                add("hrdr", "pass", format!("hrdr {VERSION} on PATH at {found} ({note})"), "")
            }
            Some(found) => {
                let r = run(&found, &["version".to_string()], false, 10000, &[]);
                match parse_version(&r.stdout) {
                    Some(v) if vstr(v) == VERSION => add("hrdr", "pass", format!("hrdr {VERSION} on PATH at {found} ({note})"), ""),
                    Some(v) => add(
                        "hrdr",
                        "warn",
                        format!("the hrdr on PATH ({found}) is {}, this one ({me}) is {VERSION}: the hooks run the one on PATH", vstr(v)),
                        "replace the one on PATH with this version (or run its own doctor)",
                    ),
                    None => add("hrdr", "warn", format!("{found} version gave no version (exit {})", r.code), "check that it runs"),
                }
            }
        }
    }

    // The program's name up to v0.6.4. Sessions started before the update still run it, so nothing deletes it for them.
    if let Some(old) = which(OLD_BIN, &ctx.env) {
        add(
            "old-name",
            "warn",
            format!("{old} is hrdr's old name; only sessions, permission rules and scripts from before the rename use it"),
            &format!("restart your agents, run hrdr watch restart if the watcher runs, change rules and scripts that name {OLD_BIN}, then delete {old}"),
        );
    }

    // Plugins.
    if ctx.tool("claude").is_none() {
        add("plugin-claude", "skip", "claude not found".into(), "");
    } else {
        let r = ctx.run("claude", &["plugin", "list", "--json"], 30000);
        match if r.code == 0 { parse_json(&r.stdout) } else { None } {
            Some(Value::Array(list)) => {
                let p = list
                    .iter()
                    .filter_map(Value::as_object)
                    .find(|x| x.get("id").and_then(Value::as_str) == Some(CLAUDE_PLUGIN));
                match p {
                    None => add(
                        "plugin-claude",
                        "warn",
                        format!("{CLAUDE_PLUGIN} is not installed"),
                        "hrdr install --only claude-plugin",
                    ),
                    Some(p) if p.get("enabled") == Some(&json!(false)) => add(
                        "plugin-claude",
                        "warn",
                        format!("{CLAUDE_PLUGIN} is installed but disabled"),
                        "claude plugin enable herdr@herdr-tools",
                    ),
                    Some(p) => {
                        let v = p.get("version").map(crate::util::js_string).unwrap_or_else(|| "undefined".into());
                        if v != VERSION {
                            add(
                                "plugin-claude",
                                "warn",
                                format!("{CLAUDE_PLUGIN} is {v}, this hrdr is {VERSION}"),
                                "hrdr install --only claude-plugin --update --yes",
                            );
                        } else {
                            add("plugin-claude", "pass", format!("{CLAUDE_PLUGIN} {v} enabled"), "");
                        }
                    }
                }
            }
            _ => add(
                "plugin-claude",
                "warn",
                format!("claude plugin list --json failed (exit {})", r.code),
                "run it by hand",
            ),
        }
    }
    if ctx.tool("copilot").is_none() {
        add("plugin-copilot", "skip", "copilot not found".into(), "");
    } else {
        let r = ctx.run("copilot", &["plugin", "list"], 30000);
        // The same reading as the installer's: our whole id, then the rest of that line.
        let line = crate::install::copilot_line_rest(&r.stdout);
        if r.code != 0 {
            add("plugin-copilot", "warn", format!("copilot plugin list failed (exit {})", r.code), "run it by hand");
        } else if let Some(line) = line {
            let ver = crate::install::paren_version(&line);
            if line.to_ascii_lowercase().contains("disabled") {
                add(
                    "plugin-copilot",
                    "warn",
                    format!("{COPILOT_PLUGIN} is installed but disabled"),
                    "copilot plugin enable herdr-copilot@herdr-tools",
                );
            } else if ver.as_deref() != Some(VERSION) {
                add(
                    "plugin-copilot",
                    "warn",
                    format!(
                        "{COPILOT_PLUGIN} is {}, this hrdr is {VERSION}",
                        ver.as_deref().unwrap_or("of unknown version")
                    ),
                    "hrdr install --only copilot-plugin --update --yes",
                );
            } else {
                add("plugin-copilot", "pass", format!("{COPILOT_PLUGIN} {} enabled", ver.unwrap_or_default()), "");
            }
        } else {
            add(
                "plugin-copilot",
                "warn",
                format!("{COPILOT_PLUGIN} is not installed"),
                "hrdr install --only copilot-plugin",
            );
        }
    }

    // Drift marker.
    if !Path::new(&ctx.paths.drift).exists() {
        add("drift", "pass", "no drift marker".into(), "");
    } else {
        match read_json(&ctx.paths.drift) {
            Some(Value::Object(j)) => {
                let parts: Vec<String> = j
                    .iter()
                    .map(|(k, v)| {
                        let d = match v.as_object() {
                            Some(o) => {
                                let note =
                                    o.get("note").filter(|n| crate::util::truthy(Some(n))).map(crate::util::js_string);
                                let missing = match o.get("missing") {
                                    Some(Value::Array(a)) => Some(format!(
                                        "missing {}",
                                        a.iter().map(crate::util::js_string).collect::<Vec<_>>().join("/")
                                    )),
                                    Some(m) if crate::util::truthy(Some(m)) => {
                                        Some(format!("missing {}", crate::util::js_string(m)))
                                    }
                                    _ => None,
                                };
                                [note, missing].into_iter().flatten().collect::<Vec<_>>().join("; ")
                            }
                            None => crate::util::js_string(v),
                        };
                        format!("{k}: {d}")
                    })
                    .collect();
                add(
                    "drift",
                    "warn",
                    format!(
                        "an agent's hook payload stopped carrying a field herdr-tools needs ({})",
                        parts.join(" | ")
                    ),
                    "update herdr-tools and the agent; the marker clears when the field is back",
                );
            }
            _ => add(
                "drift",
                "warn",
                format!("{} exists but does not parse", ctx.paths.drift),
                "delete it, then re-check",
            ),
        }
    }

    // Mods, layouts, keys.
    match &app {
        None => {
            for id in [
                "mod-agents-bg",
                "mod-sidebar-all",
                "mod-picker-names",
                "mod-new-menu-keys",
                "layout",
                "layout-all",
                "keys",
            ] {
                add(id, "skip", "Herdr app home not found".into(), "");
            }
        }
        Some(app) => {
            let dir = Path::new(&app.path).join("layouts");
            let mut names: Vec<PathBuf> =
                std::fs::read_dir(&dir).into_iter().flatten().flatten().map(|e| e.path()).collect();
            names.sort();
            let uses = |mod_name: &str| {
                let pat = format!("\"mod\":\"{mod_name}\"");
                names
                    .iter()
                    .filter(|f| f.extension().and_then(|e| e.to_str()) == Some("json"))
                    .find(|f| read_json(f).is_some_and(|j| crate::util::to_json(&j).contains(&pat)))
                    .cloned()
            };
            let hit = uses("agents-bg");
            let all_hit = uses("sidebar-all");
            for m in MODS.iter() {
                let dst = Path::new(&app.path).join("mods").join(m.name);
                let ds = dst.display().to_string();
                if !dst.is_dir() {
                    if m.id == "mod-sidebar-all" {
                        // Optional mode: absent is fine, unless a layout already points a block at it.
                        match &all_hit {
                            None => add(
                                m.id,
                                "skip",
                                format!("{ds} is not installed (the all-in-one sidebar is optional)"),
                                "to try it: hrdr install --only mod-sidebar-all --all-layout <layout> --yes",
                            ),
                            Some(f) => add(
                                m.id,
                                "fail",
                                format!(
                                    "{ds} is not installed, but layout {} uses it: that block is broken",
                                    f.file_name().unwrap_or_default().to_string_lossy()
                                ),
                                "hrdr install --only mod-sidebar-all --yes, or switch to another layout",
                            ),
                        }
                        continue;
                    }
                    add(m.id, "warn", format!("{ds} is not installed"), &format!("hrdr install --only {}", m.id));
                    continue;
                }
                let same = ctx.source.tree(m.src).map(|t| hashes_of(&t)) == Some(tree_hashes(&dst));
                let mut errs = Vec::new();
                fn walk(d: &Path, errs: &mut Vec<String>) {
                    for e in std::fs::read_dir(d).into_iter().flatten().flatten() {
                        let n = e.file_name().to_string_lossy().into_owned();
                        if e.file_type().is_ok_and(|t| t.is_dir()) {
                            walk(&e.path(), errs);
                        } else if n.ends_with(".error") {
                            errs.push(n);
                        }
                    }
                }
                walk(&dst, &mut errs);
                let chk = if ctx.tool("herdr-app").is_some() {
                    Some(ctx.run("herdr-app", &["check", &ds], 60000))
                } else {
                    None
                };
                if !errs.is_empty() {
                    add(
                        m.id,
                        "fail",
                        format!("{ds} has load errors: {}", errs.join(", ")),
                        &format!("read the .error file, then reinstall: hrdr install --only {} --update --yes", m.id),
                    );
                } else if let Some(c) = chk.filter(|c| c.code != 0) {
                    add(
                        m.id,
                        "fail",
                        format!("herdr-app check {ds} failed: {}", first(&format!("{}{}", c.stdout, c.stderr), 3)),
                        &format!("reinstall the mod: hrdr install --only {} --update --yes", m.id),
                    );
                } else if !same {
                    add(
                        m.id,
                        "warn",
                        format!("{ds} differs from {}", ctx.source.describe()),
                        &format!("hrdr install --only {} --update --yes (an edited copy needs --force)", m.id),
                    );
                } else {
                    add(m.id, "pass", format!("{ds} matches {} and passes herdr-app check", ctx.source.describe()), "");
                }
            }
            match hit {
                Some(f) => add(
                    "layout",
                    "pass",
                    format!("layout {} uses agents-bg", f.file_name().unwrap_or_default().to_string_lossy()),
                    "",
                ),
                // A user of only the all-in-one sidebar has no agents-bg layout, and that is fine.
                None if all_hit.is_some() => add(
                    "layout",
                    "pass",
                    "no layout uses agents-bg, but one uses the all-in-one sidebar (sidebar-all)".into(),
                    "",
                ),
                None => add(
                    "layout",
                    "warn",
                    "no layout uses the agents-bg mod".into(),
                    "see agents-bg/README.md, or: hrdr install --only mod-agents-bg --clone-layout <layout> --yes",
                ),
            }
            // The all-in-one sidebar is optional: no layout using it is information, not a problem.
            match all_hit {
                Some(f) => add(
                    "layout-all",
                    "pass",
                    format!("layout {} uses sidebar-all", f.file_name().unwrap_or_default().to_string_lossy()),
                    "",
                ),
                None => add(
                    "layout-all",
                    "skip",
                    "no layout uses the sidebar-all mod (the all-in-one sidebar is optional)".into(),
                    "to try it: hrdr install --only mod-sidebar-all --all-layout <layout> --yes (see sidebar-all/README.md)",
                ),
            }
            let file = Path::new(&app.path).join("keys.json");
            let fs_ = file.display().to_string();
            let want = "mod.open:picker-names";
            if !file.exists() {
                add(
                    "keys",
                    "warn",
                    format!("{fs_} does not exist: ctrl-p is not bound to the picker"),
                    "hrdr install --only mod-picker-names --yes",
                );
            } else {
                match read_json(&file) {
                    Some(Value::Object(j)) => {
                        let cur = j.get("global").and_then(Value::as_object).and_then(|g| g.get("ctrl-p"));
                        match cur {
                            Some(c) if c == &json!(want) => add("keys", "pass", format!("ctrl-p is {want}"), ""),
                            None => add(
                                "keys",
                                "warn",
                                "ctrl-p is not bound to the picker".into(),
                                &format!("add \"ctrl-p\": \"{want}\" under \"global\" in {fs_}"),
                            ),
                            Some(c) => add(
                                "keys",
                                "warn",
                                format!(
                                    "ctrl-p is bound to {}: the picker is not on ctrl-p (conflict)",
                                    crate::util::to_json(c)
                                ),
                                &format!("change it to \"ctrl-p\": \"{want}\" by hand, or use another key"),
                            ),
                        }
                    }
                    _ => add("keys", "warn", format!("{fs_} does not parse"), "fix the JSON, then bind ctrl-p"),
                }
            }
        }
    }

    // Upstream drift.
    {
        let mut b = Buf::default();
        // The optional sidebar-all mod's bases only count once that mod is installed.
        let all_installed =
            resolve_app_home(ctx).is_some_and(|a| Path::new(&a.path).join("mods").join("sidebar-all").is_dir());
        let skip: &[&str] = if all_installed { &[] } else { &["sidebar-all"] };
        let code = crate::upstream::check_skipping(ctx, &mut b, skip);
        let text = b.0.join("\n");
        if code == 0 {
            let f = first(&text, 1);
            add("upstream", "pass", if f.is_empty() { "shipped mods unchanged".into() } else { f }, "");
        } else {
            add(
                "upstream",
                "warn",
                format!("a shipped Herdr mod changed (check-upstream exit {code}): {}", first(&text, 2)),
                "hrdr check-upstream, then re-merge the clone",
            );
        }
    }

    // Watcher.
    let running = if ctx.tool("hc").is_some() { watch::running(&ctx.env) } else { None };
    let watcher_running = matches!(running, Some(Running::Tools(_)));
    match &running {
        Some(Running::LegacyBash) | Some(Running::LegacyNode) => {
            let which = if running == Some(Running::LegacyBash) { "bash" } else { "node" };
            add("watcher", "warn", format!("the old {which} stuck-watch is running"), "hrdr watch restart");
        }
        None => add("watcher", "pass", "stuck watcher is not running (optional)".into(), ""),
        Some(Running::Tools(p)) => {
            let me = self_exe().unwrap_or_default();
            if same_file(p, &me) {
                add("watcher", "pass", "stuck watcher is running (this hrdr)".into(), "");
            } else {
                add(
                    "watcher",
                    "warn",
                    format!("stuck watcher is running, but from {p}, not this hrdr ({me})"),
                    "hrdr watch restart",
                );
            }
        }
    }
    {
        let s = watch::settings(&ctx.env);
        let mut problems = Vec::new();
        if !s.conf_errors.is_empty() {
            problems.push(format!("{} has errors: {}", s.conf, s.conf_errors.join("; ")));
        }
        if Path::new(&s.state).exists() && read_json(&s.state).is_none() {
            problems.push(format!("state file {} is not valid JSON", s.state));
        }
        if problems.is_empty() {
            add("watcher-config", "pass", "watcher settings parse and the state file is valid or absent".into(), "");
        } else {
            add(
                "watcher-config",
                "warn",
                problems.join(" | "),
                "fix the settings file / delete the state file (the watcher recreates it)",
            );
        }
    }

    // pi.
    {
        let dir = Path::new(&pi_dir(ctx)).join("extensions");
        let ds = dir.display().to_string();
        let n = std::fs::read_dir(&dir)
            .into_iter()
            .flatten()
            .flatten()
            .filter(|e| e.path().extension().and_then(|x| x.to_str()) == Some("ts"))
            .filter(|e| std::fs::read_to_string(e.path()).is_ok_and(|t| t.contains(PICKER_MARK)))
            .count();
        if ctx.tool("pi").is_none() && n == 0 {
            add("pi", "skip", "pi not found".into(), "");
        } else {
            let mut parts = Vec::new();
            let mut status = "pass";
            let mut fix = String::new();
            if n == 0 {
                status = "warn";
                parts.push(format!("the pi extension is not in {ds}"));
                fix = "hrdr install --only pi-extension --yes".into();
            } else if n > 1 {
                status = "warn";
                parts.push(format!(
                    "{n} extensions in {ds} contain \"{PICKER_MARK}\": pi loads them all, so alerts come twice"
                ));
                fix = "remove all but one".into();
            } else {
                parts.push(format!("one extension in {ds}"));
            }
            // The agent skill: a copy under <pi agent dir>/skills, put there by `hrdr install` (the pi package route does not carry it).
            let skill = Path::new(&pi_dir(ctx)).join("skills").join("agent").join("SKILL.md");
            if ctx.tool("pi").is_some() && !skill.exists() {
                status = "warn";
                parts.push(format!("the pi skill is not at {}", skill.display()));
                if fix.is_empty() {
                    fix = "hrdr install --only pi-skill --yes".into();
                }
            }
            if ctx.tool("pi").is_some() {
                let r = ctx.run("pi", &["--version"], 10000);
                match parse_version(&format!("{}{}", r.stdout, r.stderr)) {
                    None => parts.push("pi --version gave no version".into()),
                    Some(v) if cmp_version(&vstr(v), tested("pi")) == Some(-1) => {
                        status = "warn";
                        parts.push(format!("pi {} is older than {}", vstr(v), tested("pi")));
                        if fix.is_empty() {
                            fix = "update pi".into();
                        }
                    }
                    Some(v) => parts.push(format!("pi {}", vstr(v))),
                }
            }
            add("pi", status, parts.join("; "), &fix);
        }
    }

    // Stale labels (read-only, at most 50 terminals, 8 at a time).
    if ctx.tool("hc").is_none() || live.is_empty() {
        add("labels", "skip", if ctx.tool("hc").is_some() { "no live terminals" } else { "hc missing" }.into(), "");
    } else {
        let batch: Vec<String> = live.iter().take(50).filter(|a| safe_addr(a)).cloned().collect();
        let mut stale: Vec<(usize, String)> = Vec::new();
        for (ci, chunk) in batch.chunks(8).enumerate() {
            let found: Vec<Vec<(usize, String)>> = std::thread::scope(|sc| {
                let hs: Vec<_> = chunk
                    .iter()
                    .enumerate()
                    .map(|(k, a)| {
                        let idx = ci * 8 + k;
                        sc.spawn(move || {
                            let mut out = Vec::new();
                            let r = ctx.run("hc", &["get", a, "--json"], 10000);
                            let Some(Value::Object(j)) = (if r.code == 0 { parse_json(&r.stdout) } else { None })
                            else {
                                return out;
                            };
                            let Some(labels) = j.get("labels").and_then(Value::as_object) else { return out };
                            if labels.get("bg").and_then(Value::as_str).is_some_and(|s| !s.is_empty())
                                && j.get("status") == Some(&Value::Null)
                            {
                                out.push((idx, format!("{a}: bg label but no agent")));
                            }
                            if labels.contains_key("stuck") && !watcher_running {
                                out.push((idx, format!("{a}: stuck label but the watcher is not running")));
                            }
                            out
                        })
                    })
                    .collect();
                hs.into_iter().map(|h| h.join().unwrap_or_default()).collect()
            });
            stale.extend(found.into_iter().flatten());
        }
        stale.sort_by_key(|x| x.0);
        if stale.is_empty() {
            add("labels", "pass", format!("no stale bg/stuck labels on {} live terminals", batch.len()), "");
        } else {
            let s: Vec<String> = stale.into_iter().map(|x| x.1).collect();
            add(
                "labels",
                "warn",
                format!("stale labels: {}", s.join("; ")),
                "hc label <terminal> bg=   (or stuck=) to clear one",
            );
        }
    }

    // Parent alerts off.
    if ctx.env.get("HERDR_NO_CHILD_ALERT").is_some() {
        add(
            "alerts",
            "warn",
            "HERDR_NO_CHILD_ALERT is set in this environment: parent alerts are off".into(),
            "unset HERDR_NO_CHILD_ALERT where the agent starts",
        );
    } else {
        add("alerts", "pass", "parent alerts are not disabled here".into(), "");
    }

    add("copilot-models", "skip", "Copilot model availability cannot be checked offline".into(), "");
    checks
}

/// `doctor --online`: this binary against the latest release. Never fails the doctor: no answer is a skip.
pub fn version_check(env: &Env) -> Check {
    let (status, message, fix) = match crate::selfupdate::latest_tag(env) {
        Ok(tag) => match cmp_version(tag.trim_start_matches('v'), VERSION) {
            Some(1) => ("warn", format!("hrdr {VERSION}; release {tag} is out"), "hrdr self-update"),
            _ => ("pass", format!("hrdr {VERSION} (latest release {tag})"), ""),
        },
        Err(e) => ("skip", format!("could not check for a newer release: {e}"), ""),
    };
    Check { id: "version".into(), status, message, fix: fix.into() }
}

pub fn exit_code(checks: &[Check]) -> i32 {
    if checks.iter().any(|c| c.status == "fail") {
        2
    } else if checks.iter().any(|c| c.status == "warn") {
        1
    } else {
        0
    }
}

pub fn main(argv: &[String], env: Env) -> i32 {
    let mut json_out = false;
    let mut online = false;
    let mut source = Source::Embedded;
    let mut i = 0;
    while i < argv.len() {
        match argv[i].as_str() {
            "--json" => json_out = true,
            "--online" => online = true,
            "--help" | "-h" => {
                crate::util::out("usage: hrdr doctor [--json] [--online] [--source <path to a herdr-tools clone>]\n  read-only health check; exit 0 all pass, 1 a warning, 2 a failure (or a usage error)\n  --online  also ask GitHub whether a newer herdr-tools release is out (the only check that uses the network)");
                return 0;
            }
            "--source" if i + 1 < argv.len() => {
                i += 1;
                source = Source::Dir(std::path::absolute(&argv[i]).unwrap_or_else(|_| PathBuf::from(&argv[i])));
            }
            _ => {
                crate::util::err("usage: hrdr doctor [--json] [--online] [--source <path to a herdr-tools clone>]");
                return 2;
            }
        }
        i += 1;
    }
    let version = online.then(|| version_check(&env));
    let ctx = Ctx::new(env, source);
    let mut checks = run_doctor(&ctx);
    checks.extend(version);
    let mut out = String::new();
    if json_out {
        let v: Vec<Value> = checks
            .iter()
            .map(|c| json!({"id": c.id, "status": c.status, "message": c.message, "fix": c.fix}))
            .collect();
        out.push_str(&serde_json::to_string_pretty(&v).unwrap_or_default());
        out.push('\n');
    } else {
        for c in &checks {
            let fix = if c.status == "pass" || c.status == "skip" || c.fix.is_empty() {
                String::new()
            } else {
                format!("  -- fix: {}", c.fix)
            };
            out.push_str(&format!("{:<4}  {}: {}{fix}\n", c.status.to_ascii_uppercase(), c.id, c.message));
        }
        let n = |s: &str| checks.iter().filter(|c| c.status == s).count();
        out.push_str(&format!("{} pass, {} warn, {} fail, {} skip\n", n("pass"), n("warn"), n("fail"), n("skip")));
    }
    use std::io::Write;
    let _ = std::io::stdout().write_all(out.as_bytes());
    exit_code(&checks)
}
