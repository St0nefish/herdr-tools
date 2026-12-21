// `herdr-tools hook session-context` (Claude SessionStart) and the Copilot sessionStart output: the Herdr context
// goes out as one JSON object, only inside herdr, whatever the stdin.
mod common;
use common::*;
use serde_json::{json, Value};

fn w() -> World {
    let w = World::new("sc");
    w.conf(json!({"get": {"t9": {"parent": "t2k", "name": "kid"}, "*": {"name": "x"}}}));
    w
}

fn run(w: &World, args: &[&str], input: &str, extra: &[(&str, &str)]) -> Out {
    let r = w.run(args, input, extra);
    assert_eq!(r.status, 0);
    assert_eq!(r.stderr, "");
    r
}

fn context(stdout: &str) -> String {
    let v: Value = serde_json::from_str(stdout).expect("stdout is one JSON object");
    let o = v["hookSpecificOutput"].as_object().expect("hookSpecificOutput");
    assert_eq!(o.len(), 2, "{o:?}");
    assert_eq!(o["hookEventName"], "SessionStart");
    assert_eq!(v.as_object().unwrap().len(), 1);
    o["additionalContext"].as_str().unwrap().to_string()
}

/// Every fact, with the agent skill named `skill` and never the other agent's name (`herdr:agent` contains `agent`,
/// so the Copilot text is checked for the bare name between backticks followed by " skill").
fn has_all_facts(c: &str, tid: &str, skill: &str) {
    assert!(c.contains(&format!("use the `{skill}` skill (")), "wrong skill name in {c}");
    if skill == "agent" {
        assert!(!c.contains("herdr:agent"), "Claude-only skill name in the Copilot text: {c}");
    }
    let first = format!("terminal address is {tid} (env HC_TERMINAL_ID)");
    for k in [
        first.as_str(),
        "no HERDR_ENV",
        "`hc --skill`",
        "`herdr-app --skill`",
        "`herdr-tools agent",
        "never raw `hc`",
        "ignore `herdr --skill`",
    ] {
        assert!(c.contains(k), "missing {k:?} in {c}");
    }
}

#[test]
fn inside_herdr_prints_one_json_object_with_every_fact() {
    let w = w();
    let r = run(&w, &["hook", "session-context"], r#"{"hook_event_name":"SessionStart"}"#, &[]);
    assert!(r.stdout.ends_with('\n') && r.stdout.trim_end().lines().count() == 1, "{:?}", r.stdout);
    has_all_facts(&context(&r.stdout), "t9", "herdr:agent");
}

#[test]
fn the_address_is_the_real_one_not_a_constant() {
    let w = w();
    let r = run(&w, &["hook", "session-context"], "{}", &[("HC_TERMINAL_ID", "t42")]);
    let c = context(&r.stdout);
    has_all_facts(&c, "t42", "herdr:agent");
    assert!(!c.contains("t9"));
}

#[test]
fn a_child_session_gets_it_too_and_so_does_a_top_level_one() {
    // The stub's `hc get t9` says it has a parent: a handler that suppressed the context for children (by asking hc)
    // would print nothing here. The second world has no parent.
    let w = w();
    has_all_facts(&context(&run(&w, &["hook", "session-context"], "{}", &[]).stdout), "t9", "herdr:agent");
    let top = World::new("sc-top");
    top.conf(json!({"get": {"t9": {"name": "lead"}}}));
    has_all_facts(&context(&run(&top, &["hook", "session-context"], "{}", &[]).stdout), "t9", "herdr:agent");
}

#[test]
fn a_valid_address_but_no_hc_prints_nothing() {
    // Intended: the context points at `hc`, so with no hc to run the shared terminal_id check says "not herdr".
    let w = w();
    let r = run(&w, &["hook", "session-context"], "{}", &[("HERDR_BG_HC", "no-such-hc-binary")]);
    assert_eq!(r.stdout, "");
    let r = run(&w, &["hook", "copilot", "sessionStart"], "{}", &[("HERDR_BG_HC", "no-such-hc-binary")]);
    assert_eq!(r.stdout, "");
}

#[test]
fn empty_and_garbage_stdin_still_work() {
    let w = w();
    for input in ["", "garbage{", "[1,2]", "null"] {
        let r = run(&w, &["hook", "session-context"], input, &[]);
        has_all_facts(&context(&r.stdout), "t9", "herdr:agent");
    }
}

#[test]
fn outside_herdr_prints_nothing() {
    let w = w();
    let mut e = w.env_with(&[]);
    e.remove("HC_TERMINAL_ID");
    let r = w.run_env(&["hook", "session-context"], "{}", &e);
    assert_eq!((r.status, r.stdout.as_str(), r.stderr.as_str()), (0, "", ""));
}

#[test]
fn an_invalid_terminal_id_prints_nothing_and_is_never_echoed() {
    let w = w();
    for bad in ["../x", "/t", "t9; rm -rf /", "t9;x", "$(id)", "-x", ""] {
        let r = run(&w, &["hook", "session-context"], "{}", &[("HC_TERMINAL_ID", bad)]);
        assert_eq!(r.stdout, "", "{bad:?}");
    }
}

#[test]
fn copilot_session_start_prints_additional_context_and_keeps_its_ledger() {
    let w = w();
    let pdata = w.root.join("pdata");
    let p = pdata.display().to_string();
    let r = run(
        &w,
        &["hook", "copilot", "sessionStart"],
        &json!({"sessionId": "s1", "cwd": "/p"}).to_string(),
        &[("COPILOT_PLUGIN_DATA", &p)],
    );
    let v: Value = serde_json::from_str(&r.stdout).expect("one JSON object");
    assert_eq!(v.as_object().unwrap().len(), 1, "only additionalContext is consumed: {v}");
    has_all_facts(v["additionalContext"].as_str().unwrap(), "t9", "agent");
    assert!(pdata.join("ledger-t9.json").exists(), "the ledger is still written");
}

#[test]
fn copilot_prints_only_for_the_main_session_start_inside_herdr() {
    let w = w();
    let p = w.root.join("pdata").display().to_string();
    let env = [("COPILOT_PLUGIN_DATA", p.as_str())];
    let sub = json!({"sessionId": "s2", "agentId": "s2", "parentAgentId": "s1"}).to_string();
    assert_eq!(run(&w, &["hook", "copilot", "sessionStart"], &sub, &env).stdout, "");
    let other = json!({"sessionId": "s1"}).to_string();
    for ev in ["userPromptSubmitted", "agentStop", "sessionEnd"] {
        assert_eq!(run(&w, &["hook", "copilot", ev], &other, &env).stdout, "", "{ev}");
    }
    let bad = [("HC_TERMINAL_ID", "t9;x"), env[0]];
    assert_eq!(run(&w, &["hook", "copilot", "sessionStart"], &other, &bad).stdout, "");
}

#[test]
fn copilot_prints_for_an_empty_or_unparsable_payload_too() {
    let w = w();
    let p = w.root.join("pdata").display().to_string();
    for input in ["", "garbage{", "[1]", "null"] {
        let r = run(&w, &["hook", "copilot", "sessionStart"], input, &[("COPILOT_PLUGIN_DATA", &p)]);
        let v: Value = serde_json::from_str(&r.stdout).unwrap_or_else(|e| panic!("{input:?}: {e}: {:?}", r.stdout));
        has_all_facts(v["additionalContext"].as_str().unwrap(), "t9", "agent");
    }
}

#[test]
fn the_two_agents_differ_only_in_the_skill_name() {
    let w = w();
    let c = context(&run(&w, &["hook", "session-context"], "{}", &[]).stdout);
    let p = w.root.join("pdata").display().to_string();
    let r = run(&w, &["hook", "copilot", "sessionStart"], "{}", &[("COPILOT_PLUGIN_DATA", &p)]);
    let v: Value = serde_json::from_str(&r.stdout).unwrap();
    assert_eq!(v["additionalContext"].as_str().unwrap(), c.replace("`herdr:agent`", "`agent`"));
}
