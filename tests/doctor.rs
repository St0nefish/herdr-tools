// `hrdr doctor`: every check, exit codes, read-only.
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
        assert!(r.stdout.starts_with("usage: hrdr"), "{args:?}: {}", r.stdout);
    }
    for args in [&["doctor", "--bogus"][..], &["watch", "bogus"], &["check-upstream", "x"], &["bogus"]] {
        let r = w.run(args, "", &[]);
        assert_eq!(r.status, 2, "{args:?}");
        assert!(r.stderr.contains("usage: hrdr"), "{args:?}: {}", r.stderr);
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
    assert_eq!(st(&r.checks["mod-sidebar-all"]), "pass");
    assert_eq!(st(&r.checks["layout-all"]), "skip", "the all-in-one sidebar is optional: info, never a warning");
    assert!(msg(&r.checks["hrdr"]).contains("plugin hooks run `hrdr` from the PATH"));
}

#[test]
fn human_output_one_line_per_check_then_a_summary() {
    let w = w();
    let r = w.run(&["doctor"], "", &[]);
    assert_eq!(r.status, 0, "{}", r.stdout);
    let lines: Vec<&str> = r.stdout.trim().lines().collect();
    assert!(lines[0].starts_with("PASS  tool-hc: "), "{}", lines[0]);
    let last = lines.last().unwrap();
    assert!(last.ends_with(" pass, 0 warn, 0 fail, 2 skip"), "{last}");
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
    assert!(m.contains("0.1.0") && m.contains("this hrdr is"), "{m}");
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
fn sidebar_all_mod_checks_like_the_other_mods() {
    let w = w();
    let dir = w.dir("app").join("mods").join("sidebar-all");
    let f = dir.join("main.js");
    let orig = fs::read_to_string(&f).unwrap();
    fs::write(&f, format!("{orig}\n// edit\n")).unwrap();
    assert_eq!(st(&state(&w, &[])["mod-sidebar-all"]), "warn");
    fs::write(&f, &orig).unwrap();
    fs::write(dir.join("main.js.error"), "boom").unwrap();
    assert_eq!(st(&state(&w, &[])["mod-sidebar-all"]), "fail");
    fs::remove_file(dir.join("main.js.error")).unwrap();
    w.set(json!({"herdr-app": {"check_fail": true}}));
    assert_eq!(st(&state(&w, &[])["mod-sidebar-all"]), "fail");
    w.set(json!({"herdr-app": {}}));
    fs::remove_dir_all(&dir).unwrap();
    // Not installed and no layout uses it: the mode is optional, so it is information (exit 0), not a warning.
    let r = doctor(&w, &[]);
    assert_eq!(st(&r.checks["mod-sidebar-all"]), "skip", "{}", r.stdout);
    assert!(msg(&r.checks["mod-sidebar-all"]).contains("not installed"));
    assert!(r.checks["mod-sidebar-all"]["fix"].as_str().unwrap_or("").contains("mod-sidebar-all"));
    assert_eq!(r.status, 0, "{}", r.stdout);
}

#[test]
fn sidebar_all_not_installed_is_a_fail_when_a_layout_has_its_block() {
    let w = w();
    fs::remove_dir_all(w.dir("app").join("mods").join("sidebar-all")).unwrap();
    fs::write(
        w.dir("app").join("layouts").join("main-all.json"),
        json!({"a": {"children": [{"content": {"mod": "sidebar-all"}}]}}).to_string(),
    )
    .unwrap();
    let r = doctor(&w, &[]);
    assert_eq!(st(&r.checks["mod-sidebar-all"]), "fail", "{}", r.stdout);
    assert!(msg(&r.checks["mod-sidebar-all"]).contains("main-all.json"), "{}", msg(&r.checks["mod-sidebar-all"]));
    assert_eq!(r.status, 2, "{}", r.stdout);
    // And the layout going away makes it optional again.
    fs::remove_file(w.dir("app").join("layouts").join("main-all.json")).unwrap();
    assert_eq!(st(&state(&w, &[])["mod-sidebar-all"]), "skip");
}

#[test]
fn layout_check_needs_neither_agents_bg_nor_sidebar_all_to_pass_but_one_of_them() {
    let w = w();
    let layouts = w.dir("app").join("layouts");
    fs::remove_file(layouts.join("main-bg.json")).unwrap();
    // No layout uses either: warn.
    assert_eq!(st(&state(&w, &[])["layout"]), "warn");
    // An all-in-one-only user has no agents-bg layout and must not get a warning (or exit 1).
    fs::write(
        layouts.join("main-all.json"),
        json!({"a": {"children": [{"content": {"mod": "sidebar-all"}}]}}).to_string(),
    )
    .unwrap();
    let r = doctor(&w, &[]);
    assert_eq!(st(&r.checks["layout"]), "pass", "{}", r.stdout);
    assert_eq!(r.status, 0, "{}", r.stdout);
}

#[test]
fn upstream_drift_of_sidebar_all_only_counts_when_that_mod_is_installed() {
    let w = w();
    let f = w.dir("app").join("mods").join("sheet-side").join("sidebar.js");
    fs::write(&f, "// changed by Herdr").unwrap();
    // Installed: its base drifted, so the doctor warns.
    let s = state(&w, &[]);
    assert_eq!(st(&s["upstream"]), "warn");
    // Not installed: the same drift is none of the user's business (check-upstream itself still reports it).
    fs::remove_dir_all(w.dir("app").join("mods").join("sidebar-all")).unwrap();
    let r = doctor(&w, &[]);
    assert_eq!(st(&r.checks["upstream"]), "pass", "{}", r.stdout);
    assert_eq!(r.status, 0, "{}", r.stdout);
    assert!(w.run(&["check-upstream"], "", &[]).stdout.contains("DRIFT sidebar-all"));
}

#[test]
fn layout_all_passes_when_a_layout_uses_sidebar_all_otherwise_it_is_a_skip_with_the_hint() {
    let w = w();
    let s = state(&w, &[]);
    assert_eq!(st(&s["layout-all"]), "skip");
    assert!(msg(&s["layout-all"]).contains("sidebar-all"), "{}", msg(&s["layout-all"]));
    assert!(s["layout-all"]["fix"].as_str().unwrap_or("").contains("--all-layout"), "{}", s["layout-all"]);
    // The split layout alone does not count, and does not turn the agents-bg check off.
    assert_eq!(st(&s["layout"]), "pass");
    fs::write(
        w.dir("app").join("layouts").join("main-all.json"),
        json!({"a": {"children": [{"content": {"mod": "sidebar-all"}}]}}).to_string(),
    )
    .unwrap();
    let r = doctor(&w, &[]);
    assert_eq!(st(&r.checks["layout-all"]), "pass");
    assert!(msg(&r.checks["layout-all"]).contains("main-all.json"), "{}", msg(&r.checks["layout-all"]));
    assert_eq!(r.status, 0, "{}", r.stdout);
    // Only the agents-bg layout removed: the all-in-one layout is enough for `layout`, and layout-all is unaffected.
    fs::remove_file(w.dir("app").join("layouts").join("main-bg.json")).unwrap();
    let s = state(&w, &[]);
    assert_eq!(st(&s["layout"]), "pass");
    assert_eq!(st(&s["layout-all"]), "pass");
}

#[test]
fn no_app_home_mod_checks_skip() {
    let w = w();
    let s = state(&w, &[("HERDR_APP_HOME", "")]);
    assert_eq!(st(&s["mod-agents-bg"]), "skip");
    assert_eq!(st(&s["mod-sidebar-all"]), "skip");
    assert_eq!(st(&s["layout-all"]), "skip");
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
fn upstream_also_entries_are_checked_and_name_the_drifted_file() {
    let w = w();
    let r = w.run(&["check-upstream"], "", &[]);
    assert_eq!(r.status, 0, "{}", r.stdout);
    for f in ["sheet-side/spaces.js", "sheet-side/sidebar.js", "agents/main.js"] {
        assert!(r.stdout.contains(&format!("ok    sidebar-all: shipped mods/{f} unchanged")), "{f}: {}", r.stdout);
    }
    // The shipped agents file is a base of agents-bg and (an `also` entry) of sidebar-all: both report it.
    let a = w.dir("app").join("mods").join("agents").join("main.js");
    let orig = fs::read(&a).unwrap();
    fs::write(&a, "// changed by Herdr").unwrap();
    let r = w.run(&["check-upstream"], "", &[]);
    assert!(r.stdout.contains("DRIFT agents-bg: shipped mods/agents/main.js"), "{}", r.stdout);
    assert!(r.stdout.contains("DRIFT sidebar-all: shipped mods/agents/main.js changed"), "{}", r.stdout);
    fs::write(&a, orig).unwrap();
    // Only the second shipped file of sidebar-all moved.
    let f = w.dir("app").join("mods").join("sheet-side").join("sidebar.js");
    fs::write(&f, "// changed by Herdr").unwrap();
    let r = w.run(&["check-upstream"], "", &[]);
    assert_eq!(r.status, 3, "{}", r.stdout);
    assert!(r.stdout.contains("DRIFT sidebar-all: shipped mods/sheet-side/sidebar.js changed"), "{}", r.stdout);
    assert!(
        r.stdout.contains("git merge-file sidebar-all/mods/sidebar-all/sidebar.js sidebar-all/upstream/"),
        "names the clone file and its base: {}",
        r.stdout
    );
    assert!(!r.stdout.contains("DRIFT sidebar-all: shipped mods/sheet-side/spaces.js"));
    assert!(r.stdout.contains("ok    sidebar-all: shipped mods/sheet-side/spaces.js"));
    assert!(!r.stdout.contains("DRIFT agents-bg"), "{}", r.stdout);
    // A shipped file that is gone.
    fs::remove_file(&f).unwrap();
    let r = w.run(&["check-upstream"], "", &[]);
    assert_eq!(r.status, 3);
    assert!(
        r.stdout.contains("DRIFT sidebar-all: shipped mod file") && r.stdout.contains("sidebar.js"),
        "{}",
        r.stdout
    );
}

#[test]
fn upstream_also_entry_formats_base_default_not_an_object_and_old_files_without_also() {
    let w = w();
    // A clone with one folder whose origin.json has `also` entries: explicit base, default base, a non-object.
    let clone = w.root.join("clone");
    let up = clone.join("fx").join("upstream");
    fs::create_dir_all(&up).unwrap();
    let shipped = w.dir("app").join("mods").join("sheet-side");
    fs::write(shipped.join("one.js"), "one").unwrap();
    fs::write(shipped.join("two.js"), "two").unwrap();
    fs::write(up.join("main.js"), "one").unwrap();
    fs::write(up.join("two.js"), "two").unwrap();
    fs::write(up.join("other-name.js"), "three").unwrap();
    fs::write(shipped.join("three.js"), "three").unwrap();
    let origin = |also: Value| json!({"shipped": "sheet-side", "file": "one.js", "base": "upstream/main.js", "clone": "fx/c.js", "herdr_app": "9.9", "assets": [], "also": also});
    let write = |o: Value| fs::write(up.join("origin.json"), o.to_string()).unwrap();
    // (the top-level entry reads `base` too, as an also entry does: it is upstream/main.js here; the unused upstream/one.js is only a decoy)
    fs::write(up.join("one.js"), "one").unwrap();
    write(origin(json!([
        {"shipped": "sheet-side", "file": "two.js", "clone": "fx/d.js"},
        {"shipped": "sheet-side", "file": "three.js", "base": "upstream/other-name.js", "clone": "fx/e.js"}
    ])));
    let c = clone.display().to_string();
    let r = w.run(&["check-upstream", "--source", &c], "", &[]);
    assert!(r.stdout.contains("ok    fx: shipped mods/sheet-side/one.js unchanged"), "{}", r.stdout);
    assert!(
        r.stdout.contains("ok    fx: shipped mods/sheet-side/two.js unchanged"),
        "default base upstream/<file>: {}",
        r.stdout
    );
    assert!(r.stdout.contains("ok    fx: shipped mods/sheet-side/three.js unchanged"), "explicit base: {}", r.stdout);
    assert_eq!(r.status, 0, "{}", r.stdout);
    fs::write(shipped.join("three.js"), "CHANGED").unwrap();
    let r = w.run(&["check-upstream", "--source", &c], "", &[]);
    assert!(r.stdout.contains("DRIFT fx: shipped mods/sheet-side/three.js changed"), "explicit base: {}", r.stdout);
    assert!(r.stdout.contains("cp ") && r.stdout.contains("other-name.js"), "names the base file: {}", r.stdout);
    assert_eq!(r.status, 3);
    fs::write(shipped.join("three.js"), "three").unwrap();
    // A malformed entry is a drift, not a crash and not silently skipped.
    write(origin(json!(["x"])));
    let r = w.run(&["check-upstream", "--source", &c], "", &[]);
    assert_eq!(r.status, 3, "{}", r.stdout);
    assert!(r.stdout.contains("DRIFT fx") && r.stdout.contains("not an object"), "{}", r.stdout);
    // An `also` that is not an array is a drift too, not silently ignored.
    for bad in [json!("x"), json!({"shipped": "sheet-side", "file": "two.js"}), json!(7)] {
        write(origin(bad));
        let r = w.run(&["check-upstream", "--source", &c], "", &[]);
        assert_eq!(r.status, 3, "{}", r.stdout);
        assert!(r.stdout.contains("DRIFT fx") && r.stdout.contains("\"also\" is not an array"), "{}", r.stdout);
    }
    // An origin.json without `also` (the old format) works as before.
    let mut o = origin(json!([]));
    o.as_object_mut().unwrap().remove("also");
    write(o);
    let r = w.run(&["check-upstream", "--source", &c], "", &[]);
    assert_eq!(r.status, 0, "{}", r.stdout);
    assert!(r.stdout.contains("ok    fx:"), "{}", r.stdout);
}

#[test]
fn check_upstream_command_exit_3_on_drift_0_when_current() {
    let w = w();
    let r = w.run(&["check-upstream"], "", &[]);
    assert_eq!(r.status, 0, "{}", r.stdout);
    assert!(
        r.stdout.contains("ok    agents-bg")
            && r.stdout.contains("ok    picker-names")
            && r.stdout.contains("ok    sidebar-all"),
        "{}",
        r.stdout
    );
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
    assert!(msg(&s["watcher"]).contains("not this hrdr"));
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
    assert_eq!(st(&s["hrdr"]), "fail");
    assert!(msg(&s["hrdr"]).contains("not on PATH"));
}

#[cfg(unix)]
#[test]
fn another_herdr_tools_version_first_on_path_warns() {
    use std::os::unix::fs::PermissionsExt;
    let w = w();
    let fake = w.root.join("oldkit");
    fs::create_dir_all(&fake).unwrap();
    let exe = fake.join("hrdr");
    fs::write(&exe, "#!/bin/sh\necho hrdr 0.0.1\n").unwrap();
    fs::set_permissions(&exe, fs::Permissions::from_mode(0o755)).unwrap();
    let s = state(&w, &[("PATH", &fake.display().to_string())]);
    assert_eq!(st(&s["hrdr"]), "warn");
    assert!(msg(&s["hrdr"]).contains("0.0.1"));
}

#[cfg(unix)]
#[test]
fn the_old_name_on_path_warns_until_it_is_deleted() {
    let w = w();
    assert!(!state(&w, &[]).contains_key("old-name"));
    let dir = w.root.join("oldname");
    fs::create_dir_all(&dir).unwrap();
    let old = dir.join("herdr-tools");
    fs::copy(BIN, &old).unwrap();
    let s = state(&w, &[("PATH", &format!("{}:{}", w.env["PATH"], dir.display()))]);
    assert_eq!((st(&s["old-name"]), st(&s["hrdr"])), ("warn", "pass"));
    assert!(msg(&s["old-name"]).contains(&old.display().to_string()));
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
