// `herdr-tools install`: plans, idempotence, uninstall by record, conflicts, the layout clone, the pi extension, the
// watcher and list, against stub CLIs in a scratch world. (The Windows program rules are unit tests in src/proc.rs.)
mod common;
use common::*;
use serde_json::{json, Value};
use std::fs;
use std::path::PathBuf;

fn w() -> World {
    World::new("inst")
}

fn inst(w: &World, args: &[&str], extra: &[(&str, &str)]) -> Out {
    let mut a = vec!["install"];
    a.extend_from_slice(args);
    w.run(&a, "", extra)
}

fn json_out(w: &World, args: &[&str], extra: &[(&str, &str)]) -> (Out, Value) {
    let mut a = args.to_vec();
    a.push("--json");
    let r = inst(w, &a, extra);
    let j = parse(&r.stdout);
    (r, j)
}

fn mod_dir(w: &World, n: &str) -> PathBuf {
    w.dir("app").join("mods").join(n)
}
fn keys_file(w: &World) -> PathBuf {
    w.dir("app").join("keys.json")
}
fn rec_file(w: &World) -> PathBuf {
    w.dir("state").join("herdr-tools").join("install.json")
}
fn record(w: &World) -> Value {
    read_json(rec_file(w))
}
fn pi_file(w: &World) -> PathBuf {
    w.dir("pi").join("extensions").join("herdr-tools.ts")
}
fn skill_file(w: &World) -> PathBuf {
    w.dir("pi").join("skills").join("agent").join("SKILL.md")
}
fn status(j: &Value, c: &str) -> Vec<String> {
    j["results"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|r| r["component"] == c)
        .map(|r| r["status"].as_str().unwrap().to_string())
        .collect()
}
fn joined(w: &World, name: &str) -> Vec<String> {
    w.cli(name).iter().map(|a| a.join(" ")).collect()
}

/// sha256 of every non-generated file under a folder, keyed by relative path.
fn tree(dir: &std::path::Path) -> Vec<(String, Vec<u8>)> {
    fn walk(d: &std::path::Path, rel: &str, out: &mut Vec<(String, Vec<u8>)>) {
        let mut ents: Vec<_> = fs::read_dir(d).unwrap().flatten().collect();
        ents.sort_by_key(|e| e.file_name());
        for e in ents {
            let n = e.file_name().to_string_lossy().into_owned();
            let r = if rel.is_empty() { n.clone() } else { format!("{rel}/{n}") };
            if e.file_type().unwrap().is_dir() {
                walk(&e.path(), &r, out);
            } else if !(n.ends_with(".error") || ["gpui-kit.d.ts", "herdr.d.ts", "jsconfig.json"].contains(&n.as_str()))
            {
                out.push((r, fs::read(e.path()).unwrap()));
            }
        }
    }
    let mut out = Vec::new();
    walk(dir, "", &mut out);
    out
}

// plan and confirmation

#[test]
fn dry_run_prints_the_plan_and_changes_nothing() {
    let w = w();
    let before = w.snapshot();
    let r = inst(&w, &["--dry-run", "--yes"], &[]);
    assert_eq!(r.status, 0, "{}", r.stderr);
    assert_eq!(w.snapshot(), before);
    assert!(r.stdout.contains("Dry run"));
    assert!(r.stdout.contains("claude plugin marketplace add St0nefish/herdr-tools --scope user"));
    assert!(r.stdout.contains("claude plugin install herdr@herdr-tools --scope user"));
    assert!(r.stdout.contains("copilot plugin install herdr-copilot@herdr-tools"));
    assert_eq!(w.cli_count("claude", &["plugin", "install"]), 0);
    assert_eq!(w.cli_count("claude", &["plugin", "marketplace", "add"]), 0);
    assert_eq!(w.cli_count("copilot", &["plugin", "install"]), 0);
}

#[test]
fn no_terminal_and_no_yes_plan_only_says_to_rerun_with_yes() {
    let w = w();
    let before = w.snapshot();
    let r = inst(&w, &[], &[]);
    assert_eq!(r.status, 0);
    assert!(r.stdout.contains("re-run with --yes"));
    assert_eq!(w.snapshot(), before);
    assert_eq!(w.cli_count("claude", &["plugin", "install"]), 0);
}

#[test]
fn default_selection_never_includes_the_watcher_only_watcher_does() {
    let w = w();
    let (_, l) = json_out(&w, &["list"], &[]);
    let ids: Vec<(String, bool)> = l["components"]
        .as_array()
        .unwrap()
        .iter()
        .map(|c| (c["id"].as_str().unwrap().into(), c["default"].as_bool().unwrap()))
        .collect();
    assert_eq!(
        ids,
        [
            ("claude-plugin", true),
            ("copilot-plugin", true),
            ("mod-agents-bg", true),
            ("mod-sidebar-all", true),
            ("mod-picker-names", true),
            ("mod-new-menu-keys", true),
            ("pi-extension", true),
            ("pi-skill", true),
            ("watcher", false)
        ]
        .map(|(a, b)| (a.to_string(), b))
    );
    let r = inst(&w, &["--yes"], &[]);
    assert_eq!(r.status, 0, "{}{}", r.stdout, r.stderr);
    assert!(record(&w)["components"].get("watcher").is_none());
    assert!(w.of("run").is_empty());
    let d = inst(&w, &["--only", "watcher", "--dry-run"], &[]);
    assert!(d.stdout.contains("[watcher] run: herdr-tools watch start"), "{}", d.stdout);
}

#[test]
fn a_bad_component_name_or_option_is_an_error_exit_2() {
    let w = w();
    assert_eq!(inst(&w, &["--only", "nope"], &[]).status, 2);
    assert_eq!(inst(&w, &["--bogus"], &[]).status, 2);
    assert_eq!(inst(&w, &["--clone-layout", "a b"], &[]).status, 2);
    assert_eq!(inst(&w, &["--all-layout", "a b"], &[]).status, 2);
    assert_eq!(inst(&w, &["--all-layout", "../x", "--yes"], &[]).status, 2);
    assert_eq!(inst(&w, &["--source", "not a source"], &[]).status, 2);
    assert_eq!(inst(&w, &["--source", "-x"], &[]).status, 2);
}

#[test]
fn a_source_that_is_both_owner_repo_and_a_folder_here_is_refused() {
    let w = w();
    std::fs::create_dir_all(w.root.join("acme").join("tools")).unwrap();
    let r = inst(&w, &["--dry-run", "--source", "acme/tools"], &[]);
    assert_eq!(r.status, 2, "{}{}", r.stdout, r.stderr);
    assert!(
        r.stderr.contains("both an owner/repo and a folder here") && r.stderr.contains("./acme/tools"),
        "{}",
        r.stderr
    );
    let r = inst(&w, &["--dry-run", "--source", "./acme/tools"], &[]);
    assert!(!r.stderr.contains("both an owner/repo"), "{}", r.stderr);
    assert_eq!(inst(&w, &["--dry-run", "--source", "acme/other"], &[]).status, 0);
}

#[test]
fn help_prints_usage() {
    let w = w();
    let r = inst(&w, &["--help"], &[]);
    assert_eq!(r.status, 0);
    assert!(r.stdout.starts_with("usage: herdr-tools install"));
    assert!(r.stdout.contains("--all-layout <n>") && r.stdout.contains("mod-sidebar-all"), "{}", r.stdout);
}

// install, idempotence, uninstall

fn mutating(w: &World) -> usize {
    w.calls()
        .iter()
        .filter(|c| {
            (c[0] == "claude" || c[0] == "copilot")
                && (["install", "uninstall", "update"].contains(&c.get(2).map(String::as_str).unwrap_or(""))
                    || (c.get(2).map(String::as_str) == Some("marketplace")
                        && c.get(3).map(String::as_str) != Some("list")))
        })
        .count()
}

#[test]
fn full_install_then_a_second_run_is_up_to_date_and_calls_nothing() {
    let w = w();
    let r = inst(&w, &["--yes"], &[]);
    assert_eq!(r.status, 0, "{}{}", r.stdout, r.stderr);
    assert_eq!(w.cli_count("claude", &["plugin", "marketplace", "add"]), 1);
    assert!(joined(&w, "claude").contains(&"plugin marketplace add St0nefish/herdr-tools --scope user".to_string()));
    assert!(joined(&w, "claude").contains(&"plugin install herdr@herdr-tools --scope user".to_string()));
    assert!(joined(&w, "copilot").contains(&"plugin install herdr-copilot@herdr-tools".to_string()));
    for (src, name) in [
        ("agents-bg/mods/agents-bg", "agents-bg"),
        ("sidebar-all/mods/sidebar-all", "sidebar-all"),
        ("picker-names/mods/picker-names", "picker-names"),
        ("new-menu-keys/mods/new-menu-keys", "new-menu-keys"),
    ] {
        assert_eq!(tree(&mod_dir(&w, name)), tree(&repo(src)));
        assert!(record(&w)["components"][format!("mod-{name}")]["files"]["main.js"].is_string());
        assert!(w.cli("herdr-app").iter().any(|a| a[0] == "check" && a[1] == mod_dir(&w, name).display().to_string()));
    }
    assert_eq!(read_json(keys_file(&w)), json!({"global": {"ctrl-p": "mod.open:picker-names"}}));
    assert_eq!(fs::read(pi_file(&w)).unwrap(), fs::read(repo("pi/herdr-tools.ts")).unwrap());
    assert_eq!(fs::read(skill_file(&w)).unwrap(), fs::read(repo("pi/skills/agent/SKILL.md")).unwrap());
    let rec = record(&w);
    assert_eq!(rec["v"], 1);
    assert_eq!(rec["components"]["claude-plugin"]["marketplace_added"], true);
    assert_eq!(rec["repo_version"], env!("CARGO_PKG_VERSION"));

    let before = w.snapshot();
    let n = mutating(&w);
    let (again, j) = json_out(&w, &["--yes"], &[]);
    assert_eq!(again.status, 0, "{}", again.stdout);
    assert_eq!(w.snapshot(), before);
    assert_eq!(mutating(&w), n);
    assert!(j["plan"].as_array().unwrap().iter().all(|p| p.get("note").is_some()), "{}", j["plan"]);
    for id in [
        "claude-plugin",
        "copilot-plugin",
        "mod-agents-bg",
        "mod-sidebar-all",
        "mod-picker-names",
        "pi-extension",
        "pi-skill",
    ] {
        assert!(status(&j, id).iter().all(|s| s == "up-to-date"), "{id}: {:?}", status(&j, id));
    }
}

#[test]
fn uninstall_removes_only_what_the_record_lists() {
    let w = w();
    inst(&w, &["--yes"], &[]);
    fs::write(mod_dir(&w, "agents-bg").join("my-notes.txt"), "mine").unwrap();
    fs::write(mod_dir(&w, "agents-bg").join("main.js.error"), "generated").unwrap();
    fs::create_dir_all(mod_dir(&w, "other-mod")).unwrap();
    fs::write(mod_dir(&w, "other-mod").join("main.js"), "x").unwrap();
    let mut k = read_json(keys_file(&w));
    k["global"]["alt-9"] = json!("space.select:9");
    fs::write(keys_file(&w), k.to_string()).unwrap();
    fs::write(w.dir("pi").join("extensions").join("other.ts"), "// other").unwrap();

    let r = inst(&w, &["uninstall", "--yes"], &[]);
    assert_eq!(r.status, 0, "{}{}", r.stdout, r.stderr);
    let mut left: Vec<String> = fs::read_dir(mod_dir(&w, "agents-bg"))
        .unwrap()
        .flatten()
        .map(|e| e.file_name().to_string_lossy().into())
        .collect();
    left.sort();
    assert_eq!(left, ["main.js.error", "my-notes.txt"]);
    assert!(!mod_dir(&w, "picker-names").exists());
    assert!(mod_dir(&w, "other-mod").join("main.js").exists());
    assert_eq!(read_json(keys_file(&w)), json!({"global": {"alt-9": "space.select:9"}}));
    assert!(!pi_file(&w).exists());
    assert!(w.dir("pi").join("extensions").join("other.ts").exists());
    assert!(joined(&w, "claude").contains(&"plugin uninstall herdr@herdr-tools --scope user".to_string()));
    assert!(joined(&w, "claude").contains(&"plugin marketplace remove herdr-tools".to_string()));
    assert!(joined(&w, "copilot").contains(&"plugin uninstall herdr-copilot@herdr-tools".to_string()));
    assert!(!rec_file(&w).exists());
}

#[test]
fn the_top_level_uninstall_command_and_the_flag_work_too() {
    let w = w();
    inst(&w, &["--yes", "--only", "pi-extension"], &[]);
    let r = w.run(&["uninstall", "--yes"], "", &[]);
    assert_eq!(r.status, 0, "{}", r.stdout);
    assert!(!pi_file(&w).exists());
    inst(&w, &["--yes", "--only", "pi-extension"], &[]);
    let r = inst(&w, &["--uninstall", "--yes"], &[]);
    assert_eq!(r.status, 0, "{}", r.stdout);
    assert!(!pi_file(&w).exists());
}

#[test]
fn uninstall_with_nothing_recorded_says_so() {
    let w = w();
    let r = inst(&w, &["uninstall", "--yes"], &[]);
    assert_eq!(r.status, 0);
    assert!(r.stdout.contains("nothing recorded as installed by this tool"));
}

#[test]
fn a_marketplace_that_was_already_there_is_not_removed() {
    let w = w();
    w.set(json!({"claude": {"initial": {"plugins": [], "marketplaces": ["herdr-tools"]}}}));
    inst(&w, &["--yes", "--only", "claude-plugin"], &[]);
    assert_eq!(w.cli_count("claude", &["plugin", "marketplace", "add"]), 0);
    assert_eq!(record(&w)["components"]["claude-plugin"]["marketplace_added"], false);
    inst(&w, &["uninstall", "--yes", "--only", "claude-plugin"], &[]);
    assert_eq!(w.cli_count("claude", &["plugin", "uninstall"]), 1);
    assert_eq!(w.cli_count("claude", &["plugin", "marketplace", "remove"]), 0);
}

#[test]
fn uninstall_keeps_a_mod_file_the_user_edited_and_force_removes_it() {
    let w = w();
    inst(&w, &["--yes", "--only", "mod-agents-bg"], &[]);
    let f = mod_dir(&w, "agents-bg").join("main.js");
    let mut t = fs::read_to_string(&f).unwrap();
    t.push_str("\n// mine\n");
    fs::write(&f, t).unwrap();
    let r = inst(&w, &["uninstall", "--yes"], &[]);
    assert_eq!(r.status, 0, "{}", r.stdout);
    assert!(r.stdout.contains("kept 1 edited file"), "{}", r.stdout);
    assert!(f.exists());
    assert!(!mod_dir(&w, "agents-bg").join("mod.json").exists());
    assert!(record(&w)["components"].get("mod-agents-bg").is_some());
    inst(&w, &["uninstall", "--yes", "--force"], &[]);
    assert!(!mod_dir(&w, "agents-bg").exists());
    assert!(!rec_file(&w).exists());
}

#[test]
fn uninstall_never_touches_what_the_record_does_not_list() {
    let w = w();
    fs::create_dir_all(w.dir("pi").join("extensions")).unwrap();
    fs::copy(repo("pi/herdr-tools.ts"), pi_file(&w)).unwrap();
    w.set(json!({"claude": {"initial": {"plugins": [{"id": "herdr@herdr-tools", "version": env!("CARGO_PKG_VERSION"), "enabled": true}], "marketplaces": ["herdr-tools"]}}}));
    let r = inst(&w, &["uninstall", "--yes", "--only", "claude-plugin,pi-extension"], &[]);
    assert_eq!(r.status, 0, "{}", r.stdout);
    assert!(r.stdout.contains("not by this tool") || r.stdout.contains("not installed by this tool"));
    assert!(pi_file(&w).exists());
    assert_eq!(w.cli_count("claude", &["plugin", "uninstall"]), 0);
}

// The record is a plain file: whatever it names, uninstall stays inside the mod folder and the app home's keys.json.
#[test]
fn uninstall_never_follows_a_tampered_record_outside_the_mod_folder() {
    let w = w();
    inst(&w, &["--yes", "--only", "mod-agents-bg,mod-picker-names"], &[]);
    let victim = w.dir("app").join("victim.txt");
    fs::write(&victim, "precious").unwrap();
    let other = w.dir("home").join("other.json");
    fs::write(&other, r#"{"global":{"ctrl-p":"mod.open:picker-names"}}"#).unwrap();
    let mut rec = record(&w);
    let h = sha2_free::sha256_hex(b"precious");
    rec["components"]["mod-agents-bg"]["files"]["../../victim.txt"] = json!(h);
    rec["components"]["mod-agents-bg"]["files"]["..\\..\\victim.txt"] = json!(h);
    rec["components"]["mod-picker-names"]["keys"]["file"] = json!(other.display().to_string());
    fs::write(rec_file(&w), rec.to_string()).unwrap();
    for force in [false, true] {
        let mut a = vec!["uninstall", "--yes"];
        if force {
            a.push("--force");
        }
        let (r, j) = json_out(&w, &a, &[]);
        assert_eq!(r.status, 1, "{}", r.stdout);
        assert_eq!(fs::read_to_string(&victim).unwrap(), "precious");
        assert!(other.exists(), "a keys file the record names elsewhere is not touched");
        let msgs: Vec<String> =
            j["results"].as_array().unwrap().iter().map(|x| x["message"].as_str().unwrap().to_string()).collect();
        assert!(msgs.iter().any(|m| m.contains("victim.txt") && m.contains("not removed")), "{msgs:?}");
        assert!(msgs.iter().any(|m| m.contains("other.json") && m.contains("not touched")), "{msgs:?}");
    }
    assert!(!mod_dir(&w, "agents-bg").join("main.js").exists(), "its own files still go");
}

#[cfg(unix)]
#[test]
fn uninstall_leaves_a_mod_folder_that_became_a_symlink_alone() {
    let w = w();
    inst(&w, &["--yes", "--only", "mod-agents-bg"], &[]);
    let clone = w.root.join("my-clone");
    fs::rename(mod_dir(&w, "agents-bg"), &clone).unwrap();
    std::os::unix::fs::symlink(&clone, mod_dir(&w, "agents-bg")).unwrap();
    let r = inst(&w, &["uninstall", "--yes", "--force"], &[]);
    assert_eq!(r.status, 1, "{}", r.stdout);
    assert!(clone.join("main.js").exists() && clone.join("mod.json").exists(), "the linked clone keeps its files");
}

#[test]
fn update_a_recorded_mod_whose_repo_copy_changed_is_copied_only_with_update() {
    let w = w();
    inst(&w, &["--yes", "--only", "mod-agents-bg"], &[]);
    let f = mod_dir(&w, "agents-bg").join("main.js");
    let repo_js = fs::read_to_string(&f).unwrap();
    fs::write(&f, "// older version\n").unwrap();
    let mut rec = record(&w);
    use sha2_free::sha256_hex;
    rec["components"]["mod-agents-bg"]["files"]["main.js"] = json!(sha256_hex(b"// older version\n"));
    fs::write(rec_file(&w), rec.to_string()).unwrap();
    let r = inst(&w, &["--yes", "--only", "mod-agents-bg"], &[]);
    assert!(r.stdout.contains("update available") && r.stdout.contains("--update"), "{}", r.stdout);
    assert_eq!(fs::read_to_string(&f).unwrap(), "// older version\n");
    assert_eq!(inst(&w, &["--yes", "--update", "--only", "mod-agents-bg"], &[]).status, 0);
    assert_eq!(fs::read_to_string(&f).unwrap(), repo_js);
}

#[test]
fn update_runs_the_update_commands_for_an_installed_plugin() {
    let w = w();
    w.set(json!({"claude": {"initial": {"plugins": [{"id": "herdr@herdr-tools", "version": "0.4.0", "enabled": true}], "marketplaces": ["herdr-tools"]}}}));
    let r1 = inst(&w, &["--yes", "--only", "claude-plugin"], &[]);
    assert!(r1.stdout.contains("re-run with --update"), "{}", r1.stdout);
    assert_eq!(w.cli_count("claude", &["plugin", "update"]), 0);
    inst(&w, &["--yes", "--update", "--only", "claude-plugin"], &[]);
    assert!(joined(&w, "claude").contains(&"plugin marketplace update herdr-tools".to_string()));
    assert!(joined(&w, "claude").contains(&"plugin update herdr@herdr-tools --scope user".to_string()));
}

#[test]
fn a_failing_cli_call_is_an_error_exit_1_and_stops_that_component() {
    let w = w();
    w.set(json!({"claude": {"fail": {"plugin install": true}}}));
    let (r, j) = json_out(&w, &["--yes", "--only", "claude-plugin"], &[]);
    assert_eq!(r.status, 1);
    assert!(j["results"]
        .as_array()
        .unwrap()
        .iter()
        .any(|x| x["status"] == "error" && x["message"].as_str().unwrap().contains("plugin install")));
}

#[test]
fn copilot_runs_without_auto_update() {
    // The copilot stub refuses `plugin` commands unless COPILOT_AUTO_UPDATE=false.
    let w = w();
    let r = inst(&w, &["--yes", "--only", "copilot-plugin"], &[]);
    assert_eq!(r.status, 0, "{}", r.stdout);
    assert!(joined(&w, "copilot").contains(&"plugin install herdr-copilot@herdr-tools".to_string()));
}

#[test]
fn source_a_path_is_made_absolute_and_must_be_a_herdr_tools_clone() {
    let w = w();
    let r = inst(&w, &["--yes", "--only", "claude-plugin", "--source", REPO], &[]);
    assert_eq!(r.status, 0, "{}", r.stdout);
    // On Windows a "/x/y" path has no drive, so it is made absolute against the current drive.
    assert!(w
        .cli("claude")
        .iter()
        .any(|a| a[2] == "add" && (a[3] == REPO || (cfg!(windows) && a[3].ends_with(&REPO.replace('/', "\\"))))));
    let empty = w.root.join("empty");
    fs::create_dir_all(&empty).unwrap();
    let bad = inst(&w, &["--yes", "--only", "copilot-plugin", "--source", &empty.display().to_string()], &[]);
    assert_eq!(bad.status, 1);
    assert!(bad.stdout.contains("not a herdr-tools clone"), "{}", bad.stdout);
}

#[test]
fn source_a_clone_also_supplies_the_mod_files() {
    // A clone given with --source is where the mods come from; the binary's own copy otherwise.
    let w = w();
    let clone = w.root.join("clone");
    for rel in
        ["agents-bg/mods/agents-bg", "picker-names/mods/picker-names", "agents-bg/upstream", "picker-names/upstream"]
    {
        let dst = rel.split('/').fold(clone.clone(), |p, s| p.join(s));
        fs::create_dir_all(&dst).unwrap();
        for e in fs::read_dir(repo(rel)).unwrap().flatten() {
            if e.file_type().unwrap().is_file() {
                fs::copy(e.path(), dst.join(e.file_name())).unwrap();
            }
        }
    }
    fs::create_dir_all(clone.join("pi")).unwrap();
    fs::write(clone.join("pi").join("herdr-tools.ts"), "// herdr-tools for pi (clone copy)\n").unwrap();
    fs::copy(repo("picker-names/keys.json"), clone.join("picker-names").join("keys.json")).unwrap();
    fs::write(clone.join("agents-bg/mods/agents-bg/main.js"), "// the clone's own agents-bg\n").unwrap();
    let c = clone.display().to_string();
    let r = inst(&w, &["--yes", "--only", "mod-agents-bg,pi-extension", "--source", &c], &[]);
    assert_eq!(r.status, 0, "{}", r.stdout);
    assert_eq!(fs::read_to_string(mod_dir(&w, "agents-bg").join("main.js")).unwrap(), "// the clone's own agents-bg\n");
    assert_eq!(fs::read_to_string(pi_file(&w)).unwrap(), "// herdr-tools for pi (clone copy)\n");
    // Without --source the binary's copy differs from what is installed now: an update, not a conflict.
    let r = inst(&w, &["--yes", "--only", "mod-agents-bg"], &[]);
    assert!(r.stdout.contains("update available"), "{}", r.stdout);
}

// missing tools and app home

#[test]
fn a_missing_tool_skips_its_component_with_a_reason() {
    let w = w();
    let (r, j) = json_out(
        &w,
        &["--yes"],
        &[("HERDR_TOOLS_CLAUDE", "no-such-claude-binary"), ("HERDR_TOOLS_PI", "no-such-pi-binary")],
    );
    assert_eq!(r.status, 0, "{}", r.stdout);
    assert_eq!(status(&j, "claude-plugin"), ["skipped"]);
    let msg = j["results"].as_array().unwrap().iter().find(|x| x["component"] == "claude-plugin").unwrap()["message"]
        .as_str()
        .unwrap()
        .to_string();
    assert!(msg.contains("claude not found"), "{msg}");
    assert_eq!(status(&j, "pi-extension"), ["skipped"]);
    assert!(!pi_file(&w).exists());
    assert!(mod_dir(&w, "agents-bg").exists());
}

#[test]
fn app_home_from_the_home_line_of_herdr_app_help_tilde_expanded() {
    let w = w();
    w.set(json!({"herdr-app": {"home_line": "Home: ~/.config/herdr-app (HERDR_APP_HOME picks another)."}}));
    let (_, j) = json_out(&w, &["list"], &[("HERDR_APP_HOME", "")]);
    assert_eq!(j["app_home"], w.dir("home").join(".config").join("herdr-app").display().to_string());
    let app = w.dir("app").display().to_string();
    w.set(json!({"herdr-app": {"home_line": format!("Home: {app} (HERDR_APP_HOME picks another).")}}));
    assert_eq!(json_out(&w, &["list"], &[("HERDR_APP_HOME", "")]).1["app_home"], json!(app));
}

#[test]
fn the_default_config_herdr_app_is_used_only_when_it_exists() {
    let w = w();
    assert_eq!(json_out(&w, &["list"], &[("HERDR_APP_HOME", "")]).1["app_home"], Value::Null);
    let d = w.dir("home").join(".config").join("herdr-app");
    fs::create_dir_all(&d).unwrap();
    assert_eq!(json_out(&w, &["list"], &[("HERDR_APP_HOME", "")]).1["app_home"], json!(d.display().to_string()));
}

#[test]
fn app_home_not_found_mods_skipped_with_how_to_set_it_never_guessed() {
    let w = w();
    let (r, j) = json_out(&w, &["--yes", "--only", "mod-agents-bg,mod-picker-names"], &[("HERDR_APP_HOME", "")]);
    assert_eq!(r.status, 0);
    assert_eq!(status(&j, "mod-agents-bg"), ["skipped"]);
    assert!(j["results"][0]["message"].as_str().unwrap().contains("HERDR_APP_HOME"));
    assert!(!w.dir("home").join(".config").exists());
}

// mods and keys.json

#[test]
fn a_different_mod_folder_that_is_not_ours_is_refused_without_force() {
    let w = w();
    fs::create_dir_all(mod_dir(&w, "agents-bg")).unwrap();
    fs::write(mod_dir(&w, "agents-bg").join("main.js"), "// somebody else's").unwrap();
    let before = w.snapshot();
    let (r, j) = json_out(&w, &["--yes", "--only", "mod-agents-bg"], &[]);
    assert_eq!(r.status, 1);
    assert_eq!(status(&j, "mod-agents-bg"), ["conflict"]);
    assert_eq!(w.snapshot(), before);
    let (f, _) = json_out(&w, &["--yes", "--only", "mod-agents-bg", "--force"], &[]);
    assert_eq!(f.status, 0, "{}", f.stdout);
    assert_eq!(tree(&mod_dir(&w, "agents-bg")), tree(&repo("agents-bg/mods/agents-bg")));
}

#[test]
fn a_conflict_fails_a_plan_only_run_whether_or_not_other_steps_are_planned() {
    // Exit 1 on a conflict must not depend on whether something else happens to be planned beside it.
    let w = w();
    fs::create_dir_all(mod_dir(&w, "agents-bg")).unwrap();
    fs::write(mod_dir(&w, "agents-bg").join("main.js"), "// somebody else's").unwrap();
    let before = w.snapshot();
    for args in [
        &["--dry-run", "--only", "mod-agents-bg"][..],
        &["--dry-run", "--only", "mod-agents-bg,pi-extension"],
        &["--only", "mod-agents-bg,pi-extension"],
    ] {
        let (r, j) = json_out(&w, args, &[]);
        assert_eq!(r.status, 1, "{args:?}: {}", r.stdout);
        assert_eq!(status(&j, "mod-agents-bg"), ["conflict"], "{args:?}");
    }
    assert_eq!(w.snapshot(), before);
    let (r, _) = json_out(&w, &["--dry-run", "--only", "pi-extension"], &[]);
    assert_eq!(r.status, 0, "a clean plan is still 0: {}", r.stdout);
}

#[test]
fn a_file_where_the_mod_folder_should_be_is_a_conflict() {
    let w = w();
    fs::create_dir_all(w.dir("app").join("mods")).unwrap();
    fs::write(mod_dir(&w, "agents-bg"), "x").unwrap();
    let (r, j) = json_out(&w, &["--yes", "--only", "mod-agents-bg"], &[]);
    assert_eq!(r.status, 1);
    assert_eq!(status(&j, "mod-agents-bg"), ["conflict"]);
}

#[test]
fn an_identical_mod_already_there_is_up_to_date_and_adopted_into_the_record() {
    let w = w();
    let dst = mod_dir(&w, "picker-names");
    fs::create_dir_all(&dst).unwrap();
    for e in fs::read_dir(repo("picker-names/mods/picker-names")).unwrap().flatten() {
        if e.file_type().unwrap().is_file() {
            fs::copy(e.path(), dst.join(e.file_name())).unwrap();
        }
    }
    let (r, j) = json_out(&w, &["--yes", "--only", "mod-picker-names"], &[]);
    assert_eq!(r.status, 0, "{}", r.stdout);
    assert!(status(&j, "mod-picker-names").contains(&"up-to-date".to_string()));
    assert!(record(&w)["components"]["mod-picker-names"]["files"]["main.js"].is_string());
}

#[test]
fn generated_files_in_the_installed_mod_do_not_count_as_a_difference() {
    let w = w();
    inst(&w, &["--yes", "--only", "mod-picker-names"], &[]);
    fs::write(mod_dir(&w, "picker-names").join("herdr.d.ts"), "x").unwrap();
    fs::write(mod_dir(&w, "picker-names").join("main.js.error"), "x").unwrap();
    let (_, j) = json_out(&w, &["--yes", "--only", "mod-picker-names"], &[]);
    assert_eq!(j["plan"], json!([]));
}

#[test]
fn a_failing_herdr_app_check_after_copy_is_an_error() {
    let w = w();
    w.set(json!({"herdr-app": {"check_fail": true}}));
    let (r, j) = json_out(&w, &["--yes", "--only", "mod-agents-bg"], &[]);
    assert_eq!(r.status, 1);
    assert!(j["results"]
        .as_array()
        .unwrap()
        .iter()
        .any(|x| x["status"] == "error" && x["message"].as_str().unwrap().contains("herdr-app check")));
}

#[test]
fn keys_json_merge_keeps_every_other_binding_and_their_order_2_space_json_with_a_newline() {
    let w = w();
    fs::write(keys_file(&w), r#"{"global":{"alt-1":"a","ctrl-1":"b"},"mod":{"z":"1","a":"2"}}"#).unwrap();
    let r = inst(&w, &["--yes", "--only", "mod-picker-names"], &[]);
    assert_eq!(r.status, 0, "{}", r.stdout);
    let text = fs::read_to_string(keys_file(&w)).unwrap();
    assert_eq!(
        text,
        "{\n  \"global\": {\n    \"alt-1\": \"a\",\n    \"ctrl-1\": \"b\",\n    \"ctrl-p\": \"mod.open:picker-names\"\n  },\n  \"mod\": {\n    \"z\": \"1\",\n    \"a\": \"2\"\n  }\n}\n"
    );
}

#[test]
fn keys_json_ctrl_p_bound_elsewhere_is_never_changed_not_even_with_force() {
    let w = w();
    let orig = r#"{"global":{"ctrl-p":"something.else"}}"#;
    fs::write(keys_file(&w), orig).unwrap();
    for extra in [vec![], vec!["--force"]] {
        let mut a = vec!["--yes", "--only", "mod-picker-names"];
        a.extend(extra);
        let (r, j) = json_out(&w, &a, &[]);
        assert_eq!(r.status, 1, "{}", r.stdout);
        assert!(status(&j, "mod-picker-names").contains(&"conflict".to_string()));
        let m = j["results"].as_array().unwrap().iter().find(|x| x["status"] == "conflict").unwrap()["message"]
            .as_str()
            .unwrap()
            .to_string();
        assert!(m.contains("\"ctrl-p\": \"mod.open:picker-names\""), "{m}");
        assert_eq!(fs::read_to_string(keys_file(&w)).unwrap(), orig);
    }
    assert!(mod_dir(&w, "picker-names").join("main.js").exists(), "the mod itself is still installed");
}

#[test]
fn keys_json_saved_with_a_byte_order_mark_is_merged() {
    // Notepad and PowerShell 5 write UTF-8 with a BOM; serde_json alone rejects it.
    let w = w();
    fs::write(keys_file(&w), "\u{feff}{\"global\":{\"alt-1\":\"a\"}}\r\n").unwrap();
    let r = inst(&w, &["--yes", "--only", "mod-picker-names"], &[]);
    assert_eq!(r.status, 0, "{}", r.stdout);
    let k = read_json(keys_file(&w));
    assert_eq!(k["global"]["ctrl-p"], "mod.open:picker-names");
    assert_eq!(k["global"]["alt-1"], "a");
}

#[test]
fn keys_json_that_does_not_parse_is_left_alone() {
    let w = w();
    fs::write(keys_file(&w), "{ not json").unwrap();
    let r = inst(&w, &["--yes", "--only", "mod-picker-names"], &[]);
    assert_eq!(r.status, 1);
    assert_eq!(fs::read_to_string(keys_file(&w)).unwrap(), "{ not json");
}

#[test]
fn uninstall_removes_the_binding_only_while_it_is_still_what_we_added() {
    let w = w();
    inst(&w, &["--yes", "--only", "mod-picker-names"], &[]);
    let mut k = read_json(keys_file(&w));
    k["global"]["ctrl-p"] = json!("my.own");
    fs::write(keys_file(&w), k.to_string()).unwrap();
    inst(&w, &["uninstall", "--yes"], &[]);
    assert_eq!(read_json(keys_file(&w))["global"]["ctrl-p"], "my.own");
}

#[test]
fn uninstall_of_a_keys_json_this_tool_created_removes_the_file() {
    let w = w();
    inst(&w, &["--yes", "--only", "mod-picker-names"], &[]);
    inst(&w, &["uninstall", "--yes"], &[]);
    assert!(!keys_file(&w).exists());
}

#[test]
fn an_already_bound_picker_key_is_not_recorded_as_ours() {
    let w = w();
    fs::write(keys_file(&w), r#"{"global":{"ctrl-p":"mod.open:picker-names"}}"#).unwrap();
    inst(&w, &["--yes", "--only", "mod-picker-names"], &[]);
    inst(&w, &["uninstall", "--yes"], &[]);
    assert_eq!(read_json(keys_file(&w))["global"]["ctrl-p"], "mod.open:picker-names");
}

#[cfg(unix)]
#[test]
fn keys_json_keeps_its_mode() {
    use std::os::unix::fs::PermissionsExt;
    let w = w();
    fs::write(keys_file(&w), r#"{"global":{}}"#).unwrap();
    fs::set_permissions(keys_file(&w), fs::Permissions::from_mode(0o640)).unwrap();
    inst(&w, &["--yes", "--only", "mod-picker-names"], &[]);
    assert_eq!(fs::metadata(keys_file(&w)).unwrap().permissions().mode() & 0o777, 0o640);
}

// layout clone

fn layout() -> Value {
    json!({"nodes": [
        {"content": {"mod": "sheet-side", "props": {"part": "top"}}},
        {"content": {"mod": "sheet-side", "props": {"part": "agents"}}},
        {"children": [{"content": {"mod": "agents"}}, {"content": {"mod": "files"}}]}
    ]})
}
fn lw() -> World {
    let w = w();
    w.set(json!({"herdr-app": {"layout": layout()}}));
    w
}
fn do_calls(w: &World) -> Vec<Vec<String>> {
    w.cli("herdr-app").into_iter().filter(|a| a[0] == "do").collect()
}
fn layout_file(w: &World) -> PathBuf {
    w.dir("app").join("layouts").join("main-bg.json")
}

#[test]
fn by_default_the_layout_is_not_touched_the_manual_step_is_printed() {
    let w = lw();
    let r = inst(&w, &["--yes", "--only", "mod-agents-bg"], &[]);
    assert!(r.stdout.contains("herdr-app do layout.clone"));
    assert!(do_calls(&w).is_empty());
}

#[test]
fn clone_layout_without_yes_does_nothing() {
    let w = lw();
    inst(&w, &["--yes", "--only", "mod-agents-bg"], &[]);
    let r = inst(&w, &["--only", "mod-agents-bg", "--clone-layout", "main"], &[]);
    assert!(r.stdout.contains("needs --yes"), "{}", r.stdout);
    assert!(do_calls(&w).is_empty());
    assert!(!layout_file(&w).exists());
}

#[test]
fn clone_layout_with_dry_run_does_nothing() {
    let w = lw();
    inst(&w, &["--dry-run", "--yes", "--only", "mod-agents-bg", "--clone-layout", "main"], &[]);
    assert!(do_calls(&w).is_empty());
}

#[test]
fn clone_layout_with_yes_clones_as_name_bg_and_rewrites_the_agents_nodes() {
    let w = lw();
    let r = inst(&w, &["--yes", "--only", "mod-agents-bg", "--clone-layout", "main"], &[]);
    assert_eq!(r.status, 0, "{}", r.stdout);
    assert!(r.stdout.contains("switches the window"));
    assert_eq!(
        do_calls(&w),
        vec![vec!["do".to_string(), "layout.clone".into(), json!({"name": "main", "as": "main-bg"}).to_string()]]
    );
    assert_eq!(
        read_json(layout_file(&w)),
        json!({"nodes": [
            {"content": {"mod": "sheet-side", "props": {"part": "top"}}},
            {"content": {"mod": "agents-bg"}},
            {"children": [{"content": {"mod": "agents-bg"}}, {"content": {"mod": "files"}}]}
        ]})
    );
    assert_eq!(record(&w)["components"]["mod-agents-bg"]["layout"]["replaced"], 2);
    let again = inst(&w, &["--yes", "--only", "mod-agents-bg", "--clone-layout", "main"], &[]);
    assert_eq!(do_calls(&w).len(), 1);
    assert!(again.stdout.contains("already uses agents-bg"));
}

// sidebar-all: the mod and the --all-layout clone

fn all_layout_file(w: &World) -> PathBuf {
    w.dir("app").join("layouts").join("main-all.json")
}

/// A stub `layout.clone` source with the split sidebar: top, the sidebar-lists column (spaces, agents), foot.
fn split_layout() -> Value {
    json!({"id": "root", "children": [
        {"id": "sidebar", "type": "column", "children": [
            {"id": "sidebar-top", "type": "block", "content": {"mod": "sheet-side", "props": {"part": "top"}}},
            {"id": "sidebar-lists", "type": "column", "children": [
                {"id": "spaces", "type": "block", "content": {"mod": "sheet-side", "props": {"part": "spaces"}}, "size": {"weight": 1}},
                {"id": "agents", "type": "block", "content": {"mod": "sheet-side", "props": {"part": "agents"}}, "size": {"weight": 2}}]},
            {"id": "sidebar-foot", "type": "block", "content": {"mod": "sheet-side", "props": {"part": "foot"}}}]},
        {"id": "main", "type": "block", "content": {"mod": "panes"}}]})
}

fn aw() -> World {
    let w = w();
    w.set(json!({"herdr-app": {"layout": split_layout()}}));
    w
}

fn clone_arg(name: &str, as_: &str) -> Vec<String> {
    vec!["do".to_string(), "layout.clone".into(), json!({"name": name, "as": as_}).to_string()]
}

fn lists_block() -> Value {
    json!({"id": "lists", "type": "block", "content": {"mod": "sidebar-all"}, "size": {"weight": 1}, "min": 90})
}

#[test]
fn sidebar_all_mod_dry_run_install_rerun_and_uninstall() {
    let w = w();
    let r = inst(&w, &["--dry-run", "--only", "mod-sidebar-all"], &[]);
    assert_eq!(r.status, 0, "{}", r.stdout);
    assert!(r.stdout.contains("[mod-sidebar-all]"), "{}", r.stdout);
    assert!(!mod_dir(&w, "sidebar-all").exists());
    assert!(!w.dir("app").join("layouts").exists());
    let r = inst(&w, &["--yes", "--only", "mod-sidebar-all"], &[]);
    assert_eq!(r.status, 0, "{}{}", r.stdout, r.stderr);
    assert_eq!(tree(&mod_dir(&w, "sidebar-all")), tree(&repo("sidebar-all/mods/sidebar-all")));
    assert!(mod_dir(&w, "sidebar-all").join("main.js").is_file());
    assert!(!mod_dir(&w, "agents-bg").exists(), "only the named mod");
    assert!(w
        .cli("herdr-app")
        .iter()
        .any(|a| a[0] == "check" && a[1] == mod_dir(&w, "sidebar-all").display().to_string()));
    assert!(record(&w)["components"]["mod-sidebar-all"]["files"]["main.js"].is_string());
    let before = w.snapshot();
    let (again, j) = json_out(&w, &["--yes", "--only", "mod-sidebar-all"], &[]);
    assert_eq!(again.status, 0);
    assert_eq!(status(&j, "mod-sidebar-all").last().unwrap(), "up-to-date");
    assert_eq!(w.snapshot(), before);
    let r = inst(&w, &["uninstall", "--yes", "--only", "mod-sidebar-all"], &[]);
    assert_eq!(r.status, 0, "{}", r.stdout);
    assert!(!mod_dir(&w, "sidebar-all").exists());
    assert!(!rec_file(&w).exists() || record(&w)["components"].get("mod-sidebar-all").is_none());
}

#[test]
fn sidebar_all_an_edited_file_is_a_conflict_and_is_kept_on_uninstall() {
    let w = w();
    inst(&w, &["--yes", "--only", "mod-sidebar-all"], &[]);
    let f = mod_dir(&w, "sidebar-all").join("main.js");
    fs::write(&f, "// mine\n").unwrap();
    let r = inst(&w, &["--yes", "--only", "mod-sidebar-all"], &[]);
    assert!(r.stdout.contains("conflict") || r.stdout.contains("edited"), "{}", r.stdout);
    inst(&w, &["uninstall", "--yes", "--only", "mod-sidebar-all"], &[]);
    assert_eq!(fs::read_to_string(&f).unwrap(), "// mine\n");
}

#[test]
fn sidebar_all_update_of_a_recorded_copy_whose_repo_copy_changed_is_copied_only_with_update() {
    let w = w();
    inst(&w, &["--yes", "--only", "mod-sidebar-all"], &[]);
    let f = mod_dir(&w, "sidebar-all").join("main.js");
    let repo_js = fs::read_to_string(&f).unwrap();
    fs::write(&f, "// older version\n").unwrap();
    let mut rec = record(&w);
    rec["components"]["mod-sidebar-all"]["files"]["main.js"] = json!(sha2_free::sha256_hex(b"// older version\n"));
    fs::write(rec_file(&w), rec.to_string()).unwrap();
    let r = inst(&w, &["--yes", "--only", "mod-sidebar-all"], &[]);
    assert!(r.stdout.contains("update available") && r.stdout.contains("--update"), "{}", r.stdout);
    assert_eq!(fs::read_to_string(&f).unwrap(), "// older version\n");
    assert_eq!(inst(&w, &["--yes", "--update", "--only", "mod-sidebar-all"], &[]).status, 0);
    assert_eq!(fs::read_to_string(&f).unwrap(), repo_js);
}

#[test]
fn all_layout_hint_names_the_manual_route_and_the_flag_and_touches_nothing() {
    let w = aw();
    let r = inst(&w, &["--yes", "--only", "mod-sidebar-all"], &[]);
    assert!(
        r.stdout.contains("herdr-tools install --only mod-sidebar-all --all-layout <your layout> --yes"),
        "{}",
        r.stdout
    );
    // The jq patch is not embedded in the binary and `jq -f f file > file` would truncate: neither is suggested.
    assert!(!r.stdout.contains("layout.patch.jq") && !r.stdout.contains("jq -f"), "{}", r.stdout);
    assert!(do_calls(&w).is_empty());
    assert!(!all_layout_file(&w).exists());
}

#[test]
fn all_layout_without_yes_refuses_and_with_dry_run_does_nothing() {
    let w = aw();
    inst(&w, &["--yes", "--only", "mod-sidebar-all"], &[]);
    let r = inst(&w, &["--only", "mod-sidebar-all", "--all-layout", "main"], &[]);
    assert!(r.stdout.contains("--all-layout main needs --yes"), "{}", r.stdout);
    assert!(do_calls(&w).is_empty());
    assert!(!all_layout_file(&w).exists());
    let r = inst(&w, &["--dry-run", "--yes", "--only", "mod-sidebar-all", "--all-layout", "main"], &[]);
    assert_eq!(r.status, 0, "{}", r.stdout);
    assert!(do_calls(&w).is_empty());
    assert!(!all_layout_file(&w).exists());
}

#[test]
fn all_layout_with_yes_clones_as_name_all_with_one_lists_block_and_the_rest_unchanged() {
    let w = aw();
    let r = inst(&w, &["--yes", "--only", "mod-sidebar-all", "--all-layout", "main"], &[]);
    assert_eq!(r.status, 0, "{}", r.stdout);
    assert!(r.stdout.contains("switches the window"), "{}", r.stdout);
    assert_eq!(do_calls(&w), vec![clone_arg("main", "main-all")]);
    let got = read_json(all_layout_file(&w));
    let mut want = split_layout();
    want["children"][0]["children"][1]["children"] = json!([lists_block()]);
    assert_eq!(got, want);
    let n = serde_json::to_string(&got).unwrap().matches("\"id\":\"lists\"").count();
    assert_eq!(n, 1);
    assert!(!serde_json::to_string(&got).unwrap().contains("\"part\":\"agents\""));
    let rec = &record(&w)["components"]["mod-sidebar-all"]["layout"];
    assert_eq!(rec["as"], "main-all");
    assert_eq!(rec["name"], "main");
    assert!(mod_dir(&w, "sidebar-all").is_dir());
    // The user's other layouts are not created or touched.
    assert!(!layout_file(&w).exists());
}

#[test]
fn all_layout_works_on_a_real_main_bg_layout_like_the_jq_patch() {
    let w = w();
    let text = fs::read_to_string(repo("tests/fixtures/layouts/main-bg.json")).unwrap();
    w.set(json!({"herdr-app": {"layout": serde_json::from_str::<Value>(&text).unwrap()}}));
    let r = inst(&w, &["--yes", "--only", "mod-sidebar-all", "--all-layout", "main"], &[]);
    assert_eq!(r.status, 0, "{}", r.stdout);
    assert_eq!(
        read_json(all_layout_file(&w)),
        serde_json::from_str::<Value>(&fs::read_to_string(repo("tests/fixtures/layouts/main-bg.all.json")).unwrap())
            .unwrap()
    );
}

#[test]
fn all_layout_rerun_is_up_to_date_and_never_doubles_the_block() {
    let w = aw();
    inst(&w, &["--yes", "--only", "mod-sidebar-all"], &[]);
    inst(&w, &["--yes", "--only", "mod-sidebar-all", "--all-layout", "main"], &[]);
    let first = fs::read(all_layout_file(&w)).unwrap();
    let (r, j) = json_out(&w, &["--yes", "--only", "mod-sidebar-all", "--all-layout", "main"], &[]);
    assert_eq!(r.status, 0, "{}", r.stdout);
    assert_eq!(status(&j, "mod-sidebar-all").last().unwrap(), "up-to-date");
    assert!(r.stdout.contains("already uses sidebar-all"));
    assert_eq!(do_calls(&w).len(), 1);
    assert_eq!(fs::read(all_layout_file(&w)).unwrap(), first);
}

#[test]
fn all_layout_an_existing_patched_file_is_up_to_date_an_unpatched_one_is_not_overwritten() {
    let w = aw();
    inst(&w, &["--yes", "--only", "mod-sidebar-all"], &[]);
    fs::create_dir_all(w.dir("app").join("layouts")).unwrap();
    let mut patched = split_layout();
    patched["children"][0]["children"][1]["children"] = json!([lists_block()]);
    fs::write(all_layout_file(&w), patched.to_string()).unwrap();
    let (_, j) = json_out(&w, &["--yes", "--only", "mod-sidebar-all", "--all-layout", "main"], &[]);
    assert_eq!(status(&j, "mod-sidebar-all").last().unwrap(), "up-to-date");
    assert!(do_calls(&w).is_empty());
    fs::write(all_layout_file(&w), "{\"mine\":true}").unwrap();
    let (_, j) = json_out(&w, &["--yes", "--only", "mod-sidebar-all", "--all-layout", "main"], &[]);
    assert_eq!(status(&j, "mod-sidebar-all").last().unwrap(), "skipped");
    let msg = j["results"].as_array().unwrap().last().unwrap()["message"].as_str().unwrap().to_string();
    assert!(msg.contains("does not use sidebar-all") && msg.contains("layout.switch"), "{msg}");
    assert!(!msg.contains("jq -f") && !msg.contains("layout.patch.jq"), "{msg}");
    assert_eq!(fs::read_to_string(all_layout_file(&w)).unwrap(), "{\"mine\":true}");
    assert!(do_calls(&w).is_empty());
}

#[test]
fn all_layout_refuses_a_source_layout_it_cannot_handle_before_cloning() {
    // terminals / win98 style layouts have no sidebar-lists column: no clone (it would switch the window).
    let w = aw();
    inst(&w, &["--yes", "--only", "mod-sidebar-all"], &[]);
    fs::create_dir_all(w.dir("app").join("layouts")).unwrap();
    fs::copy(repo("tests/fixtures/layouts/terminals.json"), w.dir("app").join("layouts").join("terminals.json"))
        .unwrap();
    let (r, j) = json_out(&w, &["--yes", "--only", "mod-sidebar-all", "--all-layout", "terminals"], &[]);
    assert_eq!(status(&j, "mod-sidebar-all").last().unwrap(), "error", "{}", r.stdout);
    assert_ne!(r.status, 0, "the user asked for this layout explicitly: {}", r.stdout);
    assert!(r.stdout.contains("cannot be turned into the all-in-one sidebar"), "{}", r.stdout);
    assert!(r.stdout.contains("no single sidebar-lists column"), "{}", r.stdout);
    assert!(do_calls(&w).is_empty());
    assert!(!w.dir("app").join("layouts").join("terminals-all.json").exists());
}

#[test]
fn all_layout_a_clone_that_turns_out_unpatchable_is_an_error_names_the_way_back_and_is_recorded() {
    // The source layout is not a file we can read (a shipped one): the clone is made, then found unpatchable.
    for (layout, why) in [
        (json!({"id": "root", "children": [{"id": "x"}]}), "no single sidebar-lists column"),
        (
            json!({"id": "root", "children": [{"id": "sidebar-lists", "children": [{"id": "spaces"}, {"id": "files"}]}]}),
            "does not hold the spaces and agents blocks",
        ),
    ] {
        let w = w();
        inst(&w, &["--yes", "--only", "mod-sidebar-all"], &[]);
        w.set(json!({"herdr-app": {"layout": layout.clone()}}));
        let (r, j) = json_out(&w, &["--yes", "--only", "mod-sidebar-all", "--all-layout", "terminals"], &[]);
        assert_eq!(status(&j, "mod-sidebar-all").last().unwrap(), "error", "{}", r.stdout);
        assert_ne!(r.status, 0, "{}", r.stdout);
        assert!(r.stdout.contains(why), "{}", r.stdout);
        assert!(r.stdout.contains("unpatched clone"), "{}", r.stdout);
        let msg = j["results"].as_array().unwrap().last().unwrap()["message"].as_str().unwrap().to_string();
        assert!(msg.contains("herdr-app do layout.switch '{\"name\":\"terminals\"}'"), "the way back is named: {msg}");
        assert_eq!(do_calls(&w).len(), 1);
        let cloned = w.dir("app").join("layouts").join("terminals-all.json");
        assert_eq!(read_json(&cloned), layout, "left as the plain clone");
        let rec = &record(&w)["components"]["mod-sidebar-all"]["layout"];
        assert_eq!(rec["as"], "terminals-all");
        assert_eq!(rec["patched"], false);
        assert_eq!(rec["file"], cloned.display().to_string());
        // A re-run says what it is instead of just "exists".
        let (r, j) = json_out(&w, &["--yes", "--only", "mod-sidebar-all", "--all-layout", "terminals"], &[]);
        assert_eq!(status(&j, "mod-sidebar-all").last().unwrap(), "skipped", "{}", r.stdout);
        assert!(r.stdout.contains("does not use sidebar-all") && r.stdout.contains("layout.switch"), "{}", r.stdout);
        assert_eq!(do_calls(&w).len(), 1, "no second clone");
        // Uninstall names the unpatched clone and leaves it.
        let r = inst(&w, &["uninstall", "--yes", "--only", "mod-sidebar-all"], &[]);
        assert!(r.stdout.contains("terminals-all") && r.stdout.contains("unpatched"), "{}", r.stdout);
        assert!(cloned.exists());
    }
}

#[test]
fn all_layout_a_clone_that_left_no_readable_file_is_an_error_with_the_way_back_and_is_recorded() {
    for conf in [json!({"layout_none": true}), json!({"layout_raw": "{ not json"})] {
        let w = aw();
        inst(&w, &["--yes", "--only", "mod-sidebar-all"], &[]);
        w.set(json!({"herdr-app": conf}));
        let (r, j) = json_out(&w, &["--yes", "--only", "mod-sidebar-all", "--all-layout", "main"], &[]);
        assert_eq!(status(&j, "mod-sidebar-all").last().unwrap(), "error", "{}", r.stdout);
        assert_ne!(r.status, 0);
        assert!(r.stdout.contains("unpatched clone") && r.stdout.contains("layout.switch"), "{}", r.stdout);
        assert!(!r.stdout.contains("jq -f"), "{}", r.stdout);
        let rec = &record(&w)["components"]["mod-sidebar-all"]["layout"];
        assert_eq!((rec["as"].as_str(), rec["patched"].as_bool()), (Some("main-all"), Some(false)), "{rec}");
    }
}

#[test]
fn all_layout_success_is_recorded_as_patched_and_uninstall_leaves_the_clone_with_a_note() {
    let w = aw();
    inst(&w, &["--yes", "--only", "mod-sidebar-all", "--all-layout", "main"], &[]);
    assert_eq!(record(&w)["components"]["mod-sidebar-all"]["layout"]["patched"], true);
    let before = fs::read(all_layout_file(&w)).unwrap();
    let r = inst(&w, &["uninstall", "--yes", "--only", "mod-sidebar-all"], &[]);
    assert_eq!(r.status, 0, "{}", r.stdout);
    assert!(
        r.stdout.contains("the layout main-all this tool cloned stays") && r.stdout.contains("main-all.json"),
        "{}",
        r.stdout
    );
    assert!(!r.stdout.contains("unpatched"), "{}", r.stdout);
    assert_eq!(fs::read(all_layout_file(&w)).unwrap(), before, "the layout file stays");
    assert!(!mod_dir(&w, "sidebar-all").exists());
}

#[test]
fn all_layout_a_failing_layout_clone_such_as_an_unknown_layout_is_an_error() {
    let w = aw();
    inst(&w, &["--yes", "--only", "mod-sidebar-all"], &[]);
    w.set(json!({"herdr-app": {"layout": split_layout(), "fail": {"do layout.clone": true}}}));
    let (r, j) = json_out(&w, &["--yes", "--only", "mod-sidebar-all", "--all-layout", "nope"], &[]);
    assert_eq!(r.status, 1, "{}", r.stdout);
    assert_eq!(status(&j, "mod-sidebar-all").last().unwrap(), "error");
    assert!(r.stdout.contains("layout.clone failed"), "{}", r.stdout);
    assert!(!w.dir("app").join("layouts").join("nope-all.json").exists());
}

#[test]
fn all_layout_is_only_acted_on_when_the_sidebar_all_mod_is_selected_and_says_so_otherwise() {
    let ignored = |r: &Out, why: &str| {
        assert_eq!(r.status, 0, "{}", r.stdout);
        assert!(r.stdout.contains("--all-layout main was ignored") && r.stdout.contains(why), "{}", r.stdout);
        assert!(r.stdout.contains("No layout was cloned"), "{}", r.stdout);
    };
    let w = aw();
    let r = inst(&w, &["--yes", "--only", "mod-agents-bg", "--all-layout", "main"], &[]);
    ignored(&r, "mod-sidebar-all is not selected");
    let r = inst(&w, &["--yes", "--skip", "mod-sidebar-all", "--all-layout", "main"], &[]);
    ignored(&r, "mod-sidebar-all is not selected");
    inst(&w, &["--yes", "--only", "mod-sidebar-all"], &[]);
    let r = inst(&w, &["uninstall", "--yes", "--only", "mod-sidebar-all", "--all-layout", "main"], &[]);
    ignored(&r, "uninstall never clones");
    assert!(do_calls(&w).is_empty());
    assert!(!all_layout_file(&w).exists());
    // No herdr-app on the PATH: the mod is skipped and the flag says it did nothing.
    let w = aw();
    let r = w.run(
        &["install", "--yes", "--only", "mod-sidebar-all", "--all-layout", "main"],
        "",
        &[("HERDR_TOOLS_HERDR_APP", "no-such-herdr-app")],
    );
    assert!(r.stdout.contains("--all-layout main was ignored") && r.stdout.contains("herdr-app"), "{}", r.stdout);
    assert!(!all_layout_file(&w).exists());
}

#[test]
fn all_layout_and_clone_layout_in_one_run_make_both_clones_independently() {
    let w = aw();
    let r = inst(
        &w,
        &["--yes", "--only", "mod-agents-bg,mod-sidebar-all", "--clone-layout", "main", "--all-layout", "main"],
        &[],
    );
    assert_eq!(r.status, 0, "{}", r.stdout);
    let calls = do_calls(&w);
    assert_eq!(calls.len(), 2, "{calls:?}");
    assert!(calls.contains(&clone_arg("main", "main-bg")) && calls.contains(&clone_arg("main", "main-all")));
    let bg = read_json(layout_file(&w));
    let all = read_json(all_layout_file(&w));
    assert_eq!(bg["children"][0]["children"][1]["children"][1]["content"], json!({"mod": "agents-bg"}));
    assert_eq!(bg["children"][0]["children"][1]["children"].as_array().unwrap().len(), 2, "split layout stays split");
    assert_eq!(all["children"][0]["children"][1]["children"], json!([lists_block()]));
    assert!(!serde_json::to_string(&bg).unwrap().contains("sidebar-all"));
    assert!(!serde_json::to_string(&all).unwrap().contains("agents-bg"));
    let rec = record(&w);
    assert_eq!(rec["components"]["mod-agents-bg"]["layout"]["as"], "main-bg");
    assert_eq!(rec["components"]["mod-sidebar-all"]["layout"]["as"], "main-all");
}

// pi extension

#[test]
fn pi_copied_into_pi_coding_agent_dir_extensions_identical_is_up_to_date() {
    let w = w();
    assert_eq!(inst(&w, &["--yes", "--only", "pi-extension"], &[]).status, 0);
    assert!(!fs::symlink_metadata(pi_file(&w)).unwrap().file_type().is_symlink());
    assert!(inst(&w, &["--yes", "--only", "pi-extension"], &[]).stdout.contains("up to date"));
}

#[cfg(unix)]
#[test]
fn pi_a_different_file_or_a_foreign_symlink_is_refused_without_force() {
    let w = w();
    let ext = w.dir("pi").join("extensions");
    fs::create_dir_all(&ext).unwrap();
    fs::write(pi_file(&w), "// mine").unwrap();
    let (r, _) = json_out(&w, &["--yes", "--only", "pi-extension"], &[]);
    assert_eq!(r.status, 1);
    assert_eq!(fs::read_to_string(pi_file(&w)).unwrap(), "// mine");
    fs::remove_file(pi_file(&w)).unwrap();
    let other = w.root.join("elsewhere.ts");
    fs::write(&other, "// elsewhere").unwrap();
    std::os::unix::fs::symlink(&other, pi_file(&w)).unwrap();
    let (s, j) = json_out(&w, &["--yes", "--only", "pi-extension"], &[]);
    assert_eq!(s.status, 1);
    assert!(j["results"][0]["message"].as_str().unwrap().contains("symlink"));
    assert_eq!(fs::read_to_string(&other).unwrap(), "// elsewhere");
    assert_eq!(json_out(&w, &["--yes", "--only", "pi-extension", "--force"], &[]).0.status, 0);
    assert!(!fs::symlink_metadata(pi_file(&w)).unwrap().file_type().is_symlink());
    assert_eq!(fs::read_to_string(&other).unwrap(), "// elsewhere", "the link target is not written through");
}

#[cfg(unix)]
#[test]
fn pi_a_symlink_to_this_repos_file_counts_as_installed() {
    let w = w();
    fs::create_dir_all(w.dir("pi").join("extensions")).unwrap();
    std::os::unix::fs::symlink(repo("pi/herdr-tools.ts"), pi_file(&w)).unwrap();
    let r = inst(&w, &["--yes", "--only", "pi-extension"], &[]);
    assert_eq!(r.status, 0);
    assert!(r.stdout.contains("linked to the repo"), "{}", r.stdout);
    assert!(fs::symlink_metadata(pi_file(&w)).unwrap().file_type().is_symlink());
}

#[test]
fn pi_warns_when_another_extension_also_contains_our_marker() {
    let w = w();
    let ext = w.dir("pi").join("extensions");
    fs::create_dir_all(&ext).unwrap();
    fs::write(ext.join("old-copy.ts"), "// herdr-tools for pi\n").unwrap();
    let r = inst(&w, &["--yes", "--only", "pi-extension"], &[]);
    assert!(
        r.stdout.contains("warning: ") && r.stdout.contains("old-copy.ts") && r.stdout.contains("twice"),
        "{}",
        r.stdout
    );
}

#[test]
fn pi_uninstall_keeps_a_copy_that_was_edited() {
    let w = w();
    inst(&w, &["--yes", "--only", "pi-extension"], &[]);
    let mut t = fs::read_to_string(pi_file(&w)).unwrap();
    t.push_str("// edit");
    fs::write(pi_file(&w), t).unwrap();
    inst(&w, &["uninstall", "--yes"], &[]);
    assert!(pi_file(&w).exists());
}

#[cfg(unix)]
#[test]
fn pi_uninstall_never_removes_a_symlink_put_in_place_of_its_copy() {
    let w = w();
    inst(&w, &["--yes", "--only", "pi-extension"], &[]);
    let real = w.root.join("my-herdr-tools.ts");
    fs::copy(pi_file(&w), &real).unwrap();
    fs::remove_file(pi_file(&w)).unwrap();
    std::os::unix::fs::symlink(&real, pi_file(&w)).unwrap();
    for force in [false, true] {
        let mut a = vec!["uninstall", "--yes"];
        if force {
            a.push("--force");
        }
        inst(&w, &a, &[]);
        assert!(fs::symlink_metadata(pi_file(&w)).unwrap().file_type().is_symlink(), "force={force}");
        assert!(real.exists());
    }
}

#[test]
fn pi_an_edited_copy_this_tool_installed_is_updated_only_with_update() {
    let w = w();
    inst(&w, &["--yes", "--only", "pi-extension"], &[]);
    fs::write(pi_file(&w), "// older\n").unwrap();
    let mut rec = record(&w);
    rec["components"]["pi-extension"]["sha256"] = json!(sha2_free::sha256_hex(b"// older\n"));
    fs::write(rec_file(&w), rec.to_string()).unwrap();
    assert!(inst(&w, &["--yes", "--only", "pi-extension"], &[]).stdout.contains("update available"));
    assert_eq!(inst(&w, &["--yes", "--update", "--only", "pi-extension"], &[]).status, 0);
    assert_eq!(fs::read(pi_file(&w)).unwrap(), fs::read(repo("pi/herdr-tools.ts")).unwrap());
}

// watcher

#[test]
fn watcher_install_starts_it_and_uninstall_stops_it_and_touches_nothing_else() {
    let w = w();
    let r = inst(&w, &["--yes", "--only", "watcher"], &[]);
    assert_eq!(r.status, 0, "{}{}", r.stdout, r.stderr);
    assert_eq!(w.of("run").len(), 1, "hc run once");
    assert!(w.of("run")[0].ends_with(&["watch".to_string(), "run".to_string()]));
    assert!(record(&w)["components"].get("watcher").is_some());
    fs::create_dir_all(w.dir("data").join("herdr-tools")).unwrap();
    fs::write(w.dir("data").join("herdr-tools").join("keep.txt"), "x").unwrap();
    let u = inst(&w, &["uninstall", "--yes"], &[]);
    assert_eq!(u.status, 0, "{}{}", u.stdout, u.stderr);
    assert!(w.dir("data").join("herdr-tools").join("keep.txt").exists());
    assert!(!w.of("kill").is_empty());
    assert!(!rec_file(&w).exists());
}

#[test]
fn watcher_uninstall_removes_the_node_versions_copy_when_the_record_names_it() {
    let w = w();
    let old = w.dir("data").join("herdr-tools").join("watcher");
    fs::create_dir_all(old.join("scripts")).unwrap();
    fs::write(old.join("scripts").join("herdr-stuck-watch.mjs"), "//").unwrap();
    fs::write(w.dir("data").join("herdr-tools").join("keep.txt"), "x").unwrap();
    fs::create_dir_all(w.dir("state").join("herdr-tools")).unwrap();
    let rec = json!({"v": 1, "repo_version": "0.5.0", "components": {"watcher": {"at": "x", "dir": old.display().to_string()}}});
    fs::write(rec_file(&w), rec.to_string()).unwrap();
    let u = inst(&w, &["uninstall", "--yes"], &[]);
    assert_eq!(u.status, 0, "{}", u.stdout);
    assert!(!old.exists());
    assert!(w.dir("data").join("herdr-tools").join("keep.txt").exists());
}

#[test]
fn watcher_uninstall_never_removes_a_watcher_folder_the_record_names_elsewhere() {
    let w = w();
    let elsewhere = w.dir("home").join("watcher");
    fs::create_dir_all(&elsewhere).unwrap();
    fs::write(elsewhere.join("mine.txt"), "x").unwrap();
    fs::create_dir_all(w.dir("state").join("herdr-tools")).unwrap();
    let rec = json!({"v": 1, "components": {"watcher": {"at": "x", "dir": elsewhere.display().to_string()}}});
    fs::write(rec_file(&w), rec.to_string()).unwrap();
    inst(&w, &["uninstall", "--yes", "--force"], &[]);
    assert!(elsewhere.join("mine.txt").exists());
}

#[test]
fn a_running_watcher_is_up_to_date_and_update_restarts_it() {
    let w = w();
    w.set(json!({"get": {"stuck-watch": {"state": "live", "argv": ["/x/herdr-tools", "watch", "run"]}}}));
    let r = inst(&w, &["--yes", "--only", "watcher"], &[]);
    assert!(r.stdout.contains("already running"), "{}", r.stdout);
    assert!(w.of("run").is_empty());
    let r = inst(&w, &["--yes", "--only", "watcher", "--update"], &[]);
    assert_eq!(r.status, 0, "{}", r.stdout);
    assert_eq!(w.of("kill").len(), 1);
}

// pi skill

#[test]
fn pi_skill_is_copied_idempotent_and_uninstall_removes_only_its_own_copy() {
    let w = w();
    assert_eq!(inst(&w, &["--yes", "--only", "pi-skill"], &[]).status, 0);
    assert_eq!(fs::read(skill_file(&w)).unwrap(), fs::read(repo("pi/skills/agent/SKILL.md")).unwrap());
    assert!(record(&w)["components"]["pi-skill"]["sha256"].is_string());
    assert!(inst(&w, &["--yes", "--only", "pi-skill"], &[]).stdout.contains("up to date"));
    assert_eq!(inst(&w, &["uninstall", "--yes", "--only", "pi-skill"], &[]).status, 0);
    assert!(!skill_file(&w).exists());
    assert!(!skill_file(&w).parent().unwrap().exists(), "the empty agent folder goes too");
    assert!(!rec_file(&w).exists() || record(&w)["components"].get("pi-skill").is_none());
    // An edited copy is kept on uninstall.
    inst(&w, &["--yes", "--only", "pi-skill"], &[]);
    fs::write(skill_file(&w), "// mine").unwrap();
    let r = inst(&w, &["uninstall", "--yes", "--only", "pi-skill"], &[]);
    assert_eq!(r.status, 0, "{}", r.stdout);
    assert_eq!(fs::read_to_string(skill_file(&w)).unwrap(), "// mine");
}

#[test]
fn pi_skill_a_foreign_file_is_refused_without_force_and_list_reports_it() {
    let w = w();
    fs::create_dir_all(skill_file(&w).parent().unwrap()).unwrap();
    fs::write(skill_file(&w), "mine").unwrap();
    let (r, _) = json_out(&w, &["--yes", "--only", "pi-skill"], &[]);
    assert_eq!(r.status, 1);
    assert_eq!(fs::read_to_string(skill_file(&w)).unwrap(), "mine");
    let (_, l) = json_out(&w, &["list"], &[]);
    let c = l["components"].as_array().unwrap().iter().find(|c| c["id"] == "pi-skill").unwrap().clone();
    assert_eq!(c["installed"], true);
    assert_eq!(c["target"], skill_file(&w).display().to_string());
    assert_eq!(c["detail"], "differs from the repo");
    assert_eq!(json_out(&w, &["--yes", "--only", "pi-skill", "--force"], &[]).0.status, 0);
    assert_eq!(fs::read(skill_file(&w)).unwrap(), fs::read(repo("pi/skills/agent/SKILL.md")).unwrap());
}

// list and wrappers

#[test]
fn list_json_tool_default_installed_and_target_for_every_component() {
    let w = w();
    inst(&w, &["--yes", "--only", "mod-agents-bg,mod-sidebar-all,pi-extension"], &[]);
    let (_, l) = json_out(&w, &["list"], &[]);
    let by = |id: &str| l["components"].as_array().unwrap().iter().find(|c| c["id"] == id).unwrap().clone();
    assert_eq!(by("mod-agents-bg")["installed"], true);
    assert_eq!(by("mod-agents-bg")["recorded"], true);
    assert_eq!(by("mod-sidebar-all")["installed"], true);
    assert_eq!(by("mod-sidebar-all")["recorded"], true);
    assert_eq!(by("mod-picker-names")["installed"], false);
    assert_eq!(by("pi-extension")["target"], pi_file(&w).display().to_string());
    assert_eq!(by("claude-plugin")["installed"], false);
    assert!(inst(&w, &["--list"], &[]).stdout.contains("claude-plugin"));
    assert!(w.run(&["list"], "", &[]).stdout.contains("claude-plugin"));
}

#[test]
fn json_one_object_with_command_dry_run_plan_results() {
    let w = w();
    let (_, j) = json_out(&w, &["--dry-run"], &[]);
    assert_eq!(j.as_object().unwrap().keys().cloned().collect::<Vec<_>>(), ["command", "dry_run", "plan", "results"]);
    assert_eq!(j["dry_run"], true);
    assert!(j["plan"]
        .as_array()
        .unwrap()
        .iter()
        .any(|p| p["component"] == "claude-plugin" && p["action"].as_str().unwrap().contains("marketplace add")));
}

#[test]
fn install_doctor_runs_the_doctor() {
    let w = w();
    let r = inst(&w, &["doctor", "--json"], &[]);
    assert!(parse(&r.stdout).is_array());
}

mod sha2_free {
    pub fn sha256_hex(data: &[u8]) -> String {
        use sha2::{Digest, Sha256};
        Sha256::digest(data).iter().map(|b| format!("{b:02x}")).collect()
    }
}
