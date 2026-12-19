// `herdr-tools doctor`: every check, exit codes, read-only.
mod common;
use common::*;
use serde_json::{json, Value};
use std::collections::BTreeMap;
use std::fs;

fn agent() -> Value {
    json!({"status_ms": 5, "labels": {}, "parent": null, "turn": 1, "status": {"app": "claude-code", "state": "idle"}})
}

/// A fully stubbed, fully installed world in which every check passes.
fn w() -> World {
    let w = World::new("doc");
    w.set(json!({"get": {"t9": agent()}, "ls": {"terminals": [{"address": "t9", "state": "live", "status": "idle"}]}}));
    let r = w.run(&["install", "--yes"], "", &[]);
    assert_eq!(r.status, 0, "{}{}", r.stdout, r.stderr);
    w.shipped_mods();
    fs::create_dir_all(w.dir("app").join("layouts")).unwrap();
    fs::write(
        w.dir("app").join("layouts").join("main-bg.json"),
        json!({"a": {"content": {"mod": "agents-bg"}}}).to_string(),
    )
    .unwrap();
    w.clear_log();
    w
}

struct D {
    status: i32,
    stdout: String,
    checks: BTreeMap<String, Value>,
}

fn doctor(w: &World, extra: &[(&str, &str)]) -> D {
    let r = w.run(&["doctor", "--json"], "", extra);
    let checks = parse(&r.stdout)
        .as_array()
        .unwrap()
        .iter()
        .map(|c| (c["id"].as_str().unwrap().to_string(), c.clone()))
        .collect();
    D { status: r.status, stdout: r.stdout, checks }
}

fn state(w: &World, extra: &[(&str, &str)]) -> BTreeMap<String, Value> {
    doctor(w, extra).checks
}

fn st(c: &Value) -> &str {
    c["status"].as_str().unwrap()
}
fn msg(c: &Value) -> &str {
    c["message"].as_str().unwrap()
}

// help

#[test]
fn every_command_answers_help_on_stdout_with_exit_0_and_a_bad_argument_with_exit_2() {
    let w = World::new("help");
    for args in [
        &["--help"][..],
        &["doctor", "--help"],
        &["watch", "--help"],
        &["check-upstream", "-h"],
        &["install", "--help"],
    ] {
        let r = w.run(args, "", &[]);
        assert_eq!(r.status, 0, "{args:?}: {}", r.stderr);
        assert!(r.stdout.starts_with("usage: herdr-tools"), "{args:?}: {}", r.stdout);
    }
    for args in [&["doctor", "--bogus"][..], &["watch", "bogus"], &["check-upstream", "x"], &["bogus"]] {
        let r = w.run(args, "", &[]);
        assert_eq!(r.status, 2, "{args:?}");
        assert!(r.stderr.contains("usage: herdr-tools"), "{args:?}: {}", r.stderr);
    }
}

// exit codes

#[test]
fn everything_good_exit_0_no_warn_or_fail() {
    let w = w();
    let r = doctor(&w, &[]);
    assert_eq!(r.status, 0, "{}", r.stdout);
    let bad: Vec<&Value> = r.checks.values().filter(|c| st(c) == "warn" || st(c) == "fail").collect();
    assert!(bad.is_empty(), "{bad:?}");
    assert_eq!(st(&r.checks["copilot-models"]), "skip");
    assert!(msg(&r.checks["herdr-tools"]).contains("plugin hooks run `herdr-tools` from the PATH"));
}

#[test]
fn human_output_one_line_per_check_then_a_summary() {
    let w = w();
    let r = w.run(&["doctor"], "", &[]);
    assert_eq!(r.status, 0, "{}", r.stdout);
    let lines: Vec<&str> = r.stdout.trim().lines().collect();
    assert!(lines[0].starts_with("PASS  tool-hc: "), "{}", lines[0]);
    let last = lines.last().unwrap();
    assert!(last.ends_with(" pass, 0 warn, 0 fail, 1 skip"), "{last}");
}

#[test]
fn a_drift_marker_warn_exit_1_lists_each_keys_note_and_missing_fields() {
    let w = w();
    fs::create_dir_all(w.dir("state").join("herdr-tools")).unwrap();
    fs::write(
        w.dir("state").join("herdr-tools").join("drift.json"),
        json!({"claude.stop": {"note": "Stop payload lost background_tasks", "missing": ["background_tasks"]}})
            .to_string(),
    )
    .unwrap();
    let r = doctor(&w, &[]);
    assert_eq!(r.status, 1);
    assert_eq!(st(&r.checks["drift"]), "warn");
    assert!(
        msg(&r.checks["drift"]).contains("claude.stop: Stop payload lost background_tasks; missing background_tasks")
    );
    assert!(!r.checks["drift"]["fix"].as_str().unwrap().is_empty());
}

#[test]
fn ctrl_p_bound_to_something_else_warn_conflict_exit_1() {
    let w = w();
    fs::write(w.dir("app").join("keys.json"), r#"{"global":{"ctrl-p":"other.thing"}}"#).unwrap();
    let r = doctor(&w, &[]);
    assert_eq!(r.status, 1);
    assert_eq!(st(&r.checks["keys"]), "warn");
    assert!(msg(&r.checks["keys"]).contains("conflict"));
}

#[test]
fn ctrl_p_absent_warn() {
    let w = w();
    fs::write(w.dir("app").join("keys.json"), r#"{"global":{}}"#).unwrap();
    assert_eq!(st(&state(&w, &[])["keys"]), "warn");
}

#[test]
fn a_failing_check_hc_missing_is_exit_2_even_with_warnings_elsewhere() {
    let w = w();
    let r = doctor(&w, &[("HERDR_BG_HC", "no-such-hc-binary")]);
    assert_eq!(r.status, 2);
    assert_eq!(st(&r.checks["tool-hc"]), "fail");
    assert_eq!(st(&r.checks["hc-ls"]), "skip");
}

// individual checks

#[test]
fn hc_and_herdr_app_older_than_tested_warn() {
    let w = w();
    w.set(json!({"herdr-app": {"version": "herdr-app 0.1.2"}}));
    assert_eq!(st(&state(&w, &[])["tool-herdr-app"]), "warn");
}

#[test]
fn hc_get_without_the_fields_fail_status_null_pass_with_a_note_outside_hc_skip() {
    let w = w();
    w.set(json!({"get": {"t9": {"labels": {}, "parent": null, "turn": 1, "status": null}}}));
    let s = state(&w, &[]);
    assert_eq!(st(&s["hc-get"]), "fail");
    assert!(msg(&s["hc-get"]).contains("status_ms"));
    let mut a = agent();
    a["status"] = Value::Null;
    w.set(json!({"get": {"t9": a}}));
    let s = state(&w, &[]);
    assert_eq!(st(&s["hc-get"]), "pass");
    assert!(msg(&s["hc-get"]).contains("status is null"));
    let mut e = w.env.clone();
    e.remove("HC_TERMINAL_ID");
    let r = w.run_env(&["doctor", "--json"], "", &e);
    assert_eq!(parse(&r.stdout).as_array().unwrap().iter().find(|c| c["id"] == "hc-get").unwrap()["status"], "skip");
}

#[test]
fn hc_ls_without_terminals_fail() {
    let w = w();
    w.set(json!({"get": {"t9": agent()}, "ls": {"nothing": []}}));
    assert_eq!(st(&state(&w, &[])["hc-ls"]), "fail");
}

#[test]
fn plugins_not_installed_disabled_and_wrong_version_warn_absent_cli_skips() {
    let w = w();
    let _ = fs::remove_file(format!("{}.claude.state.json", w.conf_file.display()));
    let _ = fs::remove_file(format!("{}.copilot.state.json", w.conf_file.display()));
    let s = state(&w, &[]);
    assert_eq!(st(&s["plugin-claude"]), "warn");
    assert!(msg(&s["plugin-claude"]).contains("not installed"));
    assert_eq!(st(&s["plugin-copilot"]), "warn");
    w.set(json!({"claude": {"initial": {"plugins": [{"id": "herdr@herdr-tools", "version": "0.1.0", "enabled": true}], "marketplaces": []}}}));
    let m = msg(&state(&w, &[])["plugin-claude"]).to_string();
    assert!(m.contains("0.1.0") && m.contains("this herdr-tools is"), "{m}");
    w.set(json!({"claude": {"initial": {"plugins": [{"id": "herdr@herdr-tools", "version": env!("CARGO_PKG_VERSION"), "enabled": false}], "marketplaces": []}}}));
    assert!(msg(&state(&w, &[])["plugin-claude"]).contains("disabled"));
    let s = state(&w, &[("HERDR_TOOLS_CLAUDE", "no-such-claude"), ("HERDR_TOOLS_COPILOT", "no-such-copilot")]);
    assert_eq!(st(&s["plugin-claude"]), "skip");
    assert_eq!(st(&s["plugin-copilot"]), "skip");
}

#[test]
fn copilot_plugin_is_matched_by_its_whole_id_like_the_installer_does() {
    // A plugin whose id only starts with ours (a fork's marketplace) is not ours: it must neither stand in for the
    // real one nor hide it.
    let w = w();
    let _ = fs::remove_file(format!("{}.copilot.state.json", w.conf_file.display()));
    let fork = json!({"id": "herdr-copilot@herdr-tools-dev", "version": "0.1.0", "enabled": false});
    let ours = json!({"id": "herdr-copilot@herdr-tools", "version": env!("CARGO_PKG_VERSION"), "enabled": true});
    w.set(json!({"copilot": {"initial": {"plugins": [fork, ours], "marketplaces": ["herdr-tools"]}}}));
    let s = state(&w, &[]);
    assert_eq!(st(&s["plugin-copilot"]), "pass", "{}", msg(&s["plugin-copilot"]));
    let _ = fs::remove_file(format!("{}.copilot.state.json", w.conf_file.display()));
    w.set(json!({"copilot": {"initial": {"plugins": [fork], "marketplaces": []}}}));
    assert!(msg(&state(&w, &[])["plugin-copilot"]).contains("not installed"));
}

#[test]
fn mods_edited_copy_warns_an_error_file_fails_a_failing_check_fails_no_layout_warns() {
    let w = w();
    let f = w.dir("app").join("mods").join("picker-names").join("main.js");
    let mut t = fs::read_to_string(&f).unwrap();
    t.push_str("\n// edit\n");
    fs::write(&f, t).unwrap();
    assert_eq!(st(&state(&w, &[])["mod-picker-names"]), "warn");
    let err = w.dir("app").join("mods").join("agents-bg").join("main.js.error");
    fs::write(&err, "boom").unwrap();
    assert_eq!(st(&state(&w, &[])["mod-agents-bg"]), "fail");
    fs::remove_file(&err).unwrap();
    w.set(json!({"herdr-app": {"check_fail": true}}));
    assert_eq!(st(&state(&w, &[])["mod-agents-bg"]), "fail");
    w.set(json!({"herdr-app": {}}));
    fs::remove_file(w.dir("app").join("layouts").join("main-bg.json")).unwrap();
    assert_eq!(st(&state(&w, &[])["layout"]), "warn");
    fs::remove_dir_all(w.dir("app").join("mods").join("picker-names")).unwrap();
    assert_eq!(st(&state(&w, &[])["mod-picker-names"]), "warn");
}

#[test]
fn no_app_home_mod_checks_skip() {
    let w = w();
    let s = state(&w, &[("HERDR_APP_HOME", "")]);
    assert_eq!(st(&s["mod-agents-bg"]), "skip");
    assert_eq!(st(&s["keys"]), "skip");
}

#[test]
fn upstream_drift_warn_with_its_output() {
    let w = w();
    fs::write(w.dir("app").join("mods").join("agents").join("main.js"), "// changed by Herdr").unwrap();
    let s = state(&w, &[]);
    assert_eq!(st(&s["upstream"]), "warn");
    assert!(msg(&s["upstream"]).contains("DRIFT agents-bg"));
}

#[test]
fn check_upstream_command_exit_3_on_drift_0_when_current() {
    let w = w();
    let r = w.run(&["check-upstream"], "", &[]);
    assert_eq!(r.status, 0, "{}", r.stdout);
    assert!(r.stdout.contains("ok    agents-bg") && r.stdout.contains("ok    picker-names"), "{}", r.stdout);
    fs::write(w.dir("app").join("mods").join("picker").join("main.js"), "// changed").unwrap();
    fs::remove_file(w.dir("app").join("mods").join("workspace-chrome").join("search.svg")).unwrap();
    let r = w.run(&["check-upstream", "--source", REPO], "", &[]);
    assert_eq!(r.status, 3);
    assert!(r.stdout.contains("DRIFT picker-names: shipped mods/picker/main.js changed"), "{}", r.stdout);
    assert!(r.stdout.contains("git merge-file"));
    assert!(r.stdout.contains("borrowed shipped asset mods/workspace-chrome/search.svg is gone"));
    let r = w.run(&["check-upstream"], "", &[("HERDR_APP_HOME", &w.root.join("nowhere").display().to_string())]);
    assert_eq!(r.status, 0);
    assert!(r.stdout.starts_with("skip:"));
}

#[test]
fn watcher_running_from_another_binary_warns_this_one_passes_old_ones_warn_bad_settings_warn_bad_state_warns() {
    let w = w();
    let running = |argv: Value| json!({"get": {"t9": agent(), "stuck-watch": {"state": "live", "argv": argv}}, "ls": {"terminals": [{"address": "t9", "state": "live"}]}});
    w.set(running(json!(["/x/herdr-tools", "watch", "run"])));
    let s = state(&w, &[]);
    assert_eq!(st(&s["watcher"]), "warn");
    assert!(msg(&s["watcher"]).contains("not this herdr-tools"));
    w.set(running(json!([BIN, "watch", "run"])));
    let s = state(&w, &[]);
    assert_eq!(st(&s["watcher"]), "pass");
    assert!(msg(&s["watcher"]).contains("running"));
    w.set(running(json!(["node", "/x/watcher/scripts/herdr-stuck-watch.mjs", "run"])));
    assert_eq!(st(&state(&w, &[])["watcher"]), "warn");
    fs::create_dir_all(w.dir("config").join("herdr-tools")).unwrap();
    fs::write(w.dir("config").join("herdr-tools").join("stuck.env"), "this line has no equals\n").unwrap();
    assert_eq!(st(&state(&w, &[])["watcher-config"]), "warn");
    fs::remove_file(w.dir("config").join("herdr-tools").join("stuck.env")).unwrap();
    fs::create_dir_all(w.dir("state").join("herdr-tools")).unwrap();
    fs::write(w.dir("state").join("herdr-tools").join("stuck.json"), "{nope").unwrap();
    assert_eq!(st(&state(&w, &[])["watcher-config"]), "warn");
}

#[test]
fn watcher_not_running_is_fine() {
    let w = w();
    let s = state(&w, &[]);
    assert_eq!(st(&s["watcher"]), "pass");
    assert!(msg(&s["watcher"]).contains("not running"));
}

#[test]
fn pi_extension_counted_once_twice_or_none_warns_old_pi_warns() {
    let w = w();
    let ext = w.dir("pi").join("extensions");
    assert_eq!(st(&state(&w, &[])["pi"]), "pass");
    fs::write(ext.join("copy.ts"), "// herdr-tools for pi").unwrap();
    let s = state(&w, &[]);
    assert_eq!(st(&s["pi"]), "warn");
    assert!(msg(&s["pi"]).contains("2 extensions"));
    fs::remove_file(ext.join("copy.ts")).unwrap();
    fs::remove_file(ext.join("herdr-tools.ts")).unwrap();
    assert_eq!(st(&state(&w, &[])["pi"]), "warn");
    fs::copy(repo("pi/herdr-tools.ts"), ext.join("herdr-tools.ts")).unwrap();
    w.set(json!({"pi": {"version": "1.2.0"}}));
    assert_eq!(st(&state(&w, &[])["pi"]), "warn");
    assert_eq!(st(&state(&w, &[("HERDR_TOOLS_PI", "no-such-pi")])["pi"]), "pass");
}

#[test]
fn pi_skill_missing_warns_and_names_the_fix() {
    let w = w();
    assert_eq!(st(&state(&w, &[])["pi"]), "pass");
    fs::remove_file(w.dir("pi").join("skills").join("agent").join("SKILL.md")).unwrap();
    let s = state(&w, &[]);
    assert_eq!(st(&s["pi"]), "warn");
    assert!(msg(&s["pi"]).contains("pi skill"), "{}", msg(&s["pi"]));
    assert!(s["pi"].to_string().contains("--only pi-skill"), "{}", s["pi"]);
}

#[test]
fn stale_labels_bg_on_a_terminal_with_no_agent_stuck_while_the_watcher_is_down() {
    let w = w();
    let mut t3 = agent();
    t3["status"] = Value::Null;
    t3["labels"] = json!({"bg": "{}"});
    let mut t4 = agent();
    t4["labels"] = json!({"stuck": "5"});
    w.set(json!({
        "get": {"t9": agent(), "t3": t3, "t4": t4},
        "ls": {"terminals": [{"address": "t9", "state": "live"}, {"address": "t3", "state": "live"}, {"address": "t4", "state": "live"}, {"address": "t5", "state": "exited"}]}
    }));
    let c = state(&w, &[])["labels"].clone();
    assert_eq!(st(&c), "warn");
    assert!(msg(&c).contains("t3: bg label but no agent"));
    assert!(msg(&c).contains("t4: stuck label but the watcher is not running"));
    assert!(!msg(&c).contains("t9") && !msg(&c).contains("t5"));
}

#[test]
fn labels_at_most_50_terminals_are_read() {
    let w = w();
    let terminals: Vec<Value> = (0..70).map(|i| json!({"address": format!("t{}", i + 10), "state": "live"})).collect();
    w.set(json!({"get": {"*": agent()}, "ls": {"terminals": terminals}}));
    w.clear_log();
    assert_eq!(st(&state(&w, &[])["labels"]), "pass");
    let n = w
        .of("get")
        .iter()
        .filter(|a| a[0].strip_prefix('t').and_then(|x| x.parse::<u32>().ok()).is_some_and(|x| (10..80).contains(&x)))
        .count();
    assert_eq!(n, 50);
}

#[test]
fn no_child_alert_set_warn() {
    let w = w();
    assert_eq!(st(&state(&w, &[("HERDR_NO_CHILD_ALERT", "1")])["alerts"]), "warn");
    assert_eq!(st(&state(&w, &[])["alerts"]), "pass");
}

#[test]
fn herdr_tools_missing_from_path_fails_loudly() {
    let w = w();
    let empty = w.root.join("empty");
    fs::create_dir_all(&empty).unwrap();
    let s = state(&w, &[("PATH", &empty.display().to_string())]);
    assert_eq!(st(&s["herdr-tools"]), "fail");
    assert!(msg(&s["herdr-tools"]).contains("not on PATH"));
}

#[cfg(unix)]
#[test]
fn another_herdr_tools_version_first_on_path_warns() {
    use std::os::unix::fs::PermissionsExt;
    let w = w();
    let fake = w.root.join("oldkit");
    fs::create_dir_all(&fake).unwrap();
    let exe = fake.join("herdr-tools");
    fs::write(&exe, "#!/bin/sh\necho herdr-tools 0.0.1\n").unwrap();
    fs::set_permissions(&exe, fs::Permissions::from_mode(0o755)).unwrap();
    let s = state(&w, &[("PATH", &fake.display().to_string())]);
    assert_eq!(st(&s["herdr-tools"]), "warn");
    assert!(msg(&s["herdr-tools"]).contains("0.0.1"));
}

// read-only

#[test]
fn doctor_writes_nothing_and_calls_no_mutating_command() {
    let w = w();
    let before = w.snapshot();
    w.clear_log();
    let r = w.run(&["doctor"], "", &[]);
    assert_eq!(r.status, 0, "{}", r.stdout);
    assert_eq!(w.snapshot(), before);
    let bad: Vec<Vec<String>> = w
        .calls()
        .into_iter()
        .filter(|c| {
            (c[0] == "claude" || c[0] == "copilot")
                && c.get(1).map(String::as_str) == Some("plugin")
                && c.get(2).map(String::as_str) != Some("list")
                && !(c.get(2).map(String::as_str) == Some("marketplace")
                    && c.get(3).map(String::as_str) == Some("list"))
        })
        .collect();
    assert!(bad.is_empty(), "{bad:?}");
    for c in ["label", "send", "run", "kill", "rm"] {
        assert!(w.of(c).is_empty(), "{c}");
    }
    assert!(w.cli("herdr-app").iter().all(|a| a[0] != "do"));
}

#[test]
fn a_drifted_and_conflicted_world_is_still_not_modified() {
    let w = w();
    fs::write(w.dir("app").join("keys.json"), r#"{"global":{"ctrl-p":"x"}}"#).unwrap();
    fs::create_dir_all(w.dir("state").join("herdr-tools")).unwrap();
    fs::write(w.dir("state").join("herdr-tools").join("drift.json"), r#"{"k":{"note":"n"}}"#).unwrap();
    let before = w.snapshot();
    assert_eq!(w.run(&["doctor"], "", &[]).status, 1);
    assert_eq!(w.snapshot(), before);
}

#[test]
fn an_unknown_argument_is_a_usage_error() {
    let w = w();
    assert_eq!(w.run(&["doctor", "--nope"], "", &[]).status, 2);
}
