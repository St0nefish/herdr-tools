// The plugins hold no code: their hooks run `herdr-tools` from PATH. Versions agree with the crate; every JSON file the
// repo ships parses; nothing in the plugins is a symlink.
mod common;
use common::*;
use serde_json::{json, Value};
use std::fs;
use std::path::Path;

const COPILOT_EVENTS: [&str; 11] = [
    "sessionStart",
    "sessionEnd",
    "userPromptSubmitted",
    "postToolUse",
    "postToolUseFailure",
    "notification",
    "subagentStart",
    "subagentStop",
    "agentStop",
    "permissionRequest",
    "preToolUse",
];

#[test]
fn claude_hooks_run_herdr_tools_in_exec_form() {
    let j = read_json(repo("plugins/herdr/hooks/hooks.json"));
    let mut seen = Vec::new();
    for (event, groups) in j["hooks"].as_object().unwrap() {
        for g in groups.as_array().unwrap() {
            for h in g["hooks"].as_array().unwrap() {
                assert_eq!(h["type"], "command");
                assert_eq!(h["command"], "herdr-tools", "{event}: no shell, no interpreter, found on PATH");
                let args: Vec<&str> = h["args"].as_array().unwrap().iter().map(|a| a.as_str().unwrap()).collect();
                assert_eq!(args[0], "hook");
                assert!(["bg-report", "child-done", "child-blocked", "session-context"].contains(&args[1]), "{args:?}");
                assert_eq!(args.len(), 2);
                seen.push(format!("{event}:{}", args[1]));
            }
        }
    }
    seen.sort();
    assert_eq!(
        seen,
        [
            "PermissionRequest:child-blocked",
            "PreToolUse:child-blocked",
            "SessionEnd:bg-report",
            "SessionStart:session-context",
            "Stop:bg-report",
            "Stop:child-done",
            "SubagentStop:bg-report"
        ]
    );
    assert_eq!(j["hooks"]["PermissionRequest"][0]["matcher"], "*");
    assert_eq!(j["hooks"]["PreToolUse"][0]["matcher"], "AskUserQuestion");
    // SessionEnd is synchronous with a short budget; the others are async.
    assert!(j["hooks"]["SessionEnd"][0]["hooks"][0].get("async").is_none());
    assert_eq!(j["hooks"]["Stop"][0]["hooks"][0]["async"], true);
    // SessionStart is synchronous: its output is the point.
    let ss = &j["hooks"]["SessionStart"][0]["hooks"][0];
    assert!(ss.get("async").is_none(), "{ss}");
    assert_eq!(ss["args"], json!(["hook", "session-context"]));
    assert_eq!(ss["timeout"], 5);
}

#[test]
fn copilot_hooks_run_herdr_tools_for_each_event_on_both_shells() {
    let j = read_json(repo("plugins/herdr-copilot/hooks/hooks.json"));
    assert_eq!(j["version"], 1);
    let hooks = j["hooks"].as_object().unwrap();
    let mut events: Vec<&str> = hooks.keys().map(String::as_str).collect();
    events.sort();
    let mut want = COPILOT_EVENTS.to_vec();
    want.sort();
    assert_eq!(events, want);
    for (event, list) in hooks {
        for h in list.as_array().unwrap() {
            // A failing preToolUse hook denies the tool call, so the two blocked-alert hooks always exit 0.
            let (bash, ps) = match event.as_str() {
                "permissionRequest" | "preToolUse" => (" || true", "; exit 0"),
                _ => ("", ""),
            };
            assert_eq!(h["bash"], format!("herdr-tools hook copilot {event}{bash}"));
            assert_eq!(h["powershell"], format!("herdr-tools hook copilot {event}{ps}"));
            assert!(h["timeoutSec"].as_u64().unwrap() <= 5);
        }
    }
    assert_eq!(hooks["preToolUse"][0]["matcher"], "ask_user");
    assert_eq!(hooks["postToolUse"][0]["matcher"], "bash|powershell|stop_bash|stop_powershell|task|stop_agent");
}

#[test]
fn every_copilot_event_is_handled_silently() {
    let w = World::new("mf");
    for e in COPILOT_EVENTS {
        let r = w.run(&["hook", "copilot", e], "{}", &[]);
        // sessionStart alone prints (its additionalContext); see tests/session_context.rs.
        if e == "sessionStart" {
            assert!(r.stdout.starts_with("{\"additionalContext\":"), "{}", r.stdout);
            assert_eq!((r.status, r.stderr.as_str()), (0, ""));
            continue;
        }
        assert_eq!((r.status, r.stdout.as_str(), r.stderr.as_str()), (0, "", ""), "{e}");
    }
    for a in [&["hook"][..], &["hook", "nope"], &["hook", "bg-report"], &["hook", "child-done"]] {
        let r = w.run(a, "", &[]);
        assert_eq!((r.status, r.stdout.as_str(), r.stderr.as_str()), (0, "", ""), "{a:?}");
    }
}

#[test]
fn plugin_and_package_versions_match_the_crate() {
    let v = env!("CARGO_PKG_VERSION");
    for f in ["plugins/herdr/.claude-plugin/plugin.json", "plugins/herdr-copilot/plugin.json", "package.json"] {
        assert_eq!(read_json(repo(f))["version"], v, "{f}");
    }
    let r = World::new("mf").run(&["version"], "", &[]);
    assert_eq!(r.stdout.trim(), format!("herdr-tools {v}"));
}

#[test]
fn the_plugins_hold_no_code_and_no_symlinks() {
    fn walk(d: &Path, out: &mut Vec<String>) {
        for e in fs::read_dir(d).unwrap().flatten() {
            let ft = e.file_type().unwrap();
            assert!(!ft.is_symlink(), "symlink: {}", e.path().display());
            if ft.is_dir() {
                walk(&e.path(), out);
            } else {
                out.push(e.path().strip_prefix(REPO).unwrap().to_string_lossy().replace('\\', "/"));
            }
        }
    }
    let mut files = Vec::new();
    walk(&repo("plugins"), &mut files);
    files.sort();
    assert_eq!(
        files,
        [
            "plugins/herdr-copilot/README.md",
            "plugins/herdr-copilot/hooks/hooks.json",
            "plugins/herdr-copilot/plugin.json",
            "plugins/herdr-copilot/skills/agent/SKILL.md",
            "plugins/herdr/.claude-plugin/plugin.json",
            "plugins/herdr/README.md",
            "plugins/herdr/hooks/hooks.json",
            "plugins/herdr/skills/agent/SKILL.md",
        ]
    );
}

#[test]
fn every_json_file_in_the_repo_parses() {
    fn walk(d: &Path, n: &mut usize) {
        for e in fs::read_dir(d).unwrap().flatten() {
            let name = e.file_name().to_string_lossy().into_owned();
            if [".git", "target", "node_modules"].contains(&name.as_str()) {
                continue;
            }
            let p = e.path();
            if e.file_type().unwrap().is_dir() {
                walk(&p, n);
            } else if name.ends_with(".json") {
                *n += 1;
                let t = fs::read_to_string(&p).unwrap();
                assert!(serde_json::from_str::<Value>(&t).is_ok(), "bad JSON: {}", p.display());
            }
        }
    }
    let mut n = 0;
    walk(Path::new(REPO), &mut n);
    assert!(n >= 10, "{n}");
}

#[test]
fn both_marketplaces_list_their_plugin() {
    let c = read_json(repo(".claude-plugin/marketplace.json"));
    assert_eq!(c["name"], "herdr-tools");
    assert_eq!(c["plugins"][0]["source"], "./plugins/herdr");
    let g = read_json(repo(".github/plugin/marketplace.json"));
    assert_eq!(g["name"], "herdr-tools");
    assert_eq!(g["plugins"][0]["source"], "./plugins/herdr-copilot");
}
