// `herdr-tools hook copilot <event>`: the Copilot CLI ledger, label and parent alert, with the stub hc. Replays real
// Copilot CLI 1.0.124 payloads (tests/fixtures/copilot-*.jsonl, captured live and sanitized) and synthetic cases.
mod common;
use common::*;
use serde_json::{json, Value};
use std::cell::Cell;
use std::fs;
use std::path::PathBuf;

const MAIN: &str = "main-session";

struct Cp {
    w: World,
    pdata: PathBuf,
    clock: Cell<u64>,
}

fn agent() -> Value {
    json!({"status": {"app": "claude-code", "state": "idle"}, "name": "parent"})
}
fn me() -> Value {
    json!({"parent": "t2k", "name": "cp-child"})
}

impl Cp {
    fn new() -> Cp {
        let w = World::new("cp");
        let pdata = w.root.join("pdata");
        w.conf(json!({"get": {"t9": me(), "*": agent()}}));
        Cp { w, pdata, clock: Cell::new(1_000_000) }
    }
    fn base(&self) -> EnvMap {
        self.w.env_with(&[("COPILOT_PLUGIN_DATA", &self.pdata.display().to_string()), ("HERDR_CHILD_DONE_SYNC", "1")])
    }
    fn ev(&self, event: &str, payload: &Value, extra: &[(&str, &str)]) -> Out {
        self.clock.set(self.clock.get() + 1000);
        let mut e = self.base();
        e.insert("HERDR_BG_NOW_MS".into(), self.clock.get().to_string());
        for (k, v) in extra {
            e.insert(k.to_string(), v.to_string());
        }
        self.w.run_env(&["hook", "copilot", event], &payload.to_string(), &e)
    }
    fn labels(&self) -> Vec<String> {
        self.w.of("label").into_iter().map(|a| a[1].strip_prefix("bg=").unwrap_or(&a[1]).to_string()).collect()
    }
    fn sends(&self) -> Vec<Vec<String>> {
        self.w.of("send")
    }
    fn ledger(&self) -> Value {
        read_json(self.pdata.join("ledger-t9.json"))
    }
    fn main(&self, extra: Value) -> Value {
        let mut o = json!({"sessionId": MAIN, "timestamp": self.clock.get(), "cwd": "/p"});
        for (k, v) in extra.as_object().unwrap() {
            o[k] = v.clone();
        }
        o
    }
    fn async_shell(&self, id: &str, args: Value) -> Value {
        let mut a = json!({"command": "sleep 99", "mode": "async", "detach": false});
        for (k, v) in args.as_object().unwrap() {
            a[k] = v.clone();
        }
        let result = json!({"resultType": "success", "textResultForLlm": format!("<command started in background with shellId: {id}>")});
        self.main(json!({"toolName": "bash", "toolArgs": a, "toolResult": result.to_string()}))
    }
    fn done(&self, id: &str) -> Value {
        self.main(json!({"message": format!("Shell command \"x\" (shellId: {id}) has completed successfully."), "notification_type": "shell_completed"}))
    }
}

fn keys(v: &Value) -> Vec<String> {
    v.as_object().unwrap().keys().cloned().collect()
}

fn fixture(name: &str) -> Vec<Value> {
    fs::read_to_string(repo(&format!("tests/fixtures/{name}")))
        .unwrap()
        .lines()
        .filter(|l| !l.is_empty())
        .map(parse)
        .collect()
}

// real Copilot CLI 1.0.124 sessions

#[test]
fn real_bg_shell_plus_a_subagent_label_while_the_shell_runs_cleared_after_one_alert_at_the_real_end() {
    let c = Cp::new();
    struct Step {
        event: String,
        sub: bool,
        labels: Vec<String>,
        sends: Vec<Vec<String>>,
    }
    let mut log = Vec::new();
    for s in fixture("copilot-1.0.124-bg-shell-and-subagent.jsonl") {
        c.w.clear_log();
        let event = s["event"].as_str().unwrap().to_string();
        c.ev(&event, &s["payload"], &[]);
        log.push(Step { event, sub: s["payload"].get("agentId").is_some(), labels: c.labels(), sends: c.sends() });
    }
    let stops: Vec<&Step> = log.iter().filter(|x| x.event == "agentStop" && !x.sub).collect();
    assert_eq!(stops.len(), 2);
    let first = parse(&stops[0].labels[0]);
    let t = &first["tasks"].as_array().unwrap();
    assert_eq!(t.len(), 1);
    assert_eq!(
        (t[0]["id"].as_str(), t[0]["type"].as_str(), t[0]["desc"].as_str()),
        (Some("shell-0"), Some("shell"), Some("Run sleep for 20 seconds in background"))
    );
    assert!(stops[0].sends.is_empty(), "no alert while the shell runs");
    assert_eq!(stops[1].labels, vec![String::new()], "label removed once the shell finished");
    assert_eq!(stops[1].sends.len(), 1, "one alert after the real end");
    assert_eq!(stops[1].sends[0][1], "Child cp-child ended its turn with nothing left running (it finished, or is waiting for your reply). More: herdr-tools agent read child cp-child. Reply: herdr-tools agent tell child cp-child \"<text>\"");
    let sub_stop = log.iter().find(|x| x.event == "agentStop" && x.sub).unwrap();
    assert!(sub_stop.labels.is_empty(), "a subagent's own agentStop is ignored");
    assert!(sub_stop.sends.is_empty());
    let end = log.last().unwrap();
    assert_eq!(end.event, "sessionEnd");
    assert_eq!(end.labels, vec![String::new()]);
    assert!(!c.pdata.join("ledger-t9.json").exists(), "ledger removed at sessionEnd");
}

#[test]
fn real_a_turn_that_ran_hc_send_parent_itself_no_alert_rc2() {
    let c = Cp::new();
    for s in fixture("copilot-1.0.124-reports-to-parent.jsonl") {
        c.ev(s["event"].as_str().unwrap(), &s["payload"], &[]);
    }
    assert!(c.sends().is_empty());
}

// ledger

#[test]
fn async_shell_then_agentstop_shell_in_the_label_completion_while_idle_rewrites_it() {
    let c = Cp::new();
    c.ev("userPromptSubmitted", &c.main(json!({})), &[]);
    c.ev("postToolUse", &c.async_shell("4", json!({"description": "watch CI"})), &[]);
    c.ev("agentStop", &c.main(json!({})), &[]);
    assert_eq!(parse(c.labels().last().unwrap())["tasks"][0]["desc"], "watch CI");
    c.w.clear_log();
    c.ev("notification", &c.done("4"), &[]);
    assert_eq!(c.labels(), vec![String::new()], "removed without waiting for another agentStop");
}

#[test]
fn subagent_start_stop_tracked_failed_subagent_is_dropped() {
    let c = Cp::new();
    c.ev("userPromptSubmitted", &c.main(json!({})), &[]);
    c.ev(
        "subagentStart",
        &c.main(json!({"agentId": "a1", "agentType": "explore", "agentName": "explore", "parentAgentId": MAIN})),
        &[],
    );
    assert_eq!(keys(&c.ledger()["agents"]), vec!["a1"]);
    c.ev(
        "postToolUseFailure",
        &c.main(json!({"toolName": "task", "toolArgs": {"description": "x"}, "error": "boom"})),
        &[],
    );
    assert_eq!(c.ledger()["agents"], json!({}));
}

#[test]
fn subagent_shown_with_its_type_while_it_runs_past_the_turn_end() {
    let c = Cp::new();
    c.ev("userPromptSubmitted", &c.main(json!({})), &[]);
    c.ev("subagentStart", &c.main(json!({"agentId": "a2", "agentType": "general-purpose", "agentName": "general-purpose", "parentAgentId": MAIN})), &[]);
    c.ev("agentStop", &c.main(json!({})), &[]);
    let t = parse(c.labels().last().unwrap())["tasks"][0].clone();
    assert_eq!(
        (t["id"].as_str(), t["type"].as_str(), t["agent_type"].as_str()),
        (Some("a2"), Some("subagent"), Some("general-purpose"))
    );
    assert!(c.sends().is_empty(), "no alert while a subagent runs");
    c.ev("subagentStop", &c.main(json!({"agentId": "a2", "agentType": "general-purpose", "parentAgentId": MAIN})), &[]);
    assert_eq!(c.labels().last().unwrap(), "");
}

#[test]
fn a_subagents_own_async_shell_goes_with_the_subagent() {
    let c = Cp::new();
    c.ev("userPromptSubmitted", &c.main(json!({})), &[]);
    c.ev(
        "subagentStart",
        &c.main(json!({"agentId": "a5", "agentType": "general-purpose", "parentAgentId": MAIN})),
        &[],
    );
    let mut s = c.async_shell("9", json!({}));
    s["sessionId"] = json!("a5");
    s["agentId"] = json!("a5");
    s["parentAgentId"] = json!(MAIN);
    c.ev("postToolUse", &s, &[]);
    assert_eq!(keys(&c.ledger()["shells"]), vec!["9"]);
    c.ev("subagentStop", &c.main(json!({"agentId": "a5", "parentAgentId": MAIN})), &[]);
    assert_eq!(c.ledger()["shells"], json!({}));
}

#[test]
fn stop_bash_and_stop_agent_remove_their_entries() {
    let c = Cp::new();
    c.ev("userPromptSubmitted", &c.main(json!({})), &[]);
    c.ev("postToolUse", &c.async_shell("7", json!({})), &[]);
    c.ev("subagentStart", &c.main(json!({"agentId": "a3", "agentType": "explore", "parentAgentId": MAIN})), &[]);
    c.ev(
        "postToolUse",
        &c.main(json!({"toolName": "stop_bash", "toolArgs": {"shellId": "7"}, "toolResult": "{}"})),
        &[],
    );
    c.ev(
        "postToolUse",
        &c.main(json!({"toolName": "stop_agent", "toolArgs": {"agent_id": "a3"}, "toolResult": "{}"})),
        &[],
    );
    assert_eq!((c.ledger()["shells"].clone(), c.ledger()["agents"].clone()), (json!({}), json!({})));
}

#[test]
fn stop_powershell_with_a_numeric_shell_id_removes_it() {
    let c = Cp::new();
    c.ev("userPromptSubmitted", &c.main(json!({})), &[]);
    c.ev("postToolUse", &c.async_shell("3", json!({})), &[]);
    c.ev(
        "postToolUse",
        &c.main(json!({"toolName": "stop_powershell", "toolArgs": {"shell_id": 3}, "toolResult": "{}"})),
        &[],
    );
    assert_eq!(c.ledger()["shells"], json!({}));
}

#[test]
fn powershell_async_shells_count_too() {
    let c = Cp::new();
    c.ev("userPromptSubmitted", &c.main(json!({})), &[]);
    c.ev(
        "postToolUse",
        &c.main(json!({"toolName": "powershell", "toolArgs": {"command": "Start-Sleep 99", "mode": "async"},
            "toolResult": {"resultType": "success", "textResultForLlm": "<command started in background with shellId: 2>"}})),
        &[],
    );
    assert_eq!(keys(&c.ledger()["shells"]), vec!["2"]);
}

#[test]
fn entries_older_than_the_ttl_are_dropped() {
    let c = Cp::new();
    c.ev("userPromptSubmitted", &c.main(json!({})), &[]);
    c.ev("postToolUse", &c.async_shell("1", json!({})), &[]);
    c.clock.set(c.clock.get() + 7 * 3_600_000);
    c.ev("agentStop", &c.main(json!({})), &[]);
    assert_eq!(c.labels().last().unwrap(), "");
    assert_eq!(c.sends().len(), 1);
}

#[test]
fn the_default_ttl_is_six_hours_kept_at_the_boundary_dropped_one_ms_after() {
    for (past, kept) in [(6 * 3_600_000, true), (6 * 3_600_000 + 1, false)] {
        let c = Cp::new();
        c.ev("userPromptSubmitted", &c.main(json!({})), &[]);
        c.ev("postToolUse", &c.async_shell("1", json!({})), &[]);
        let since = c.clock.get();
        c.clock.set(since + past - 1000); // ev adds 1000
        c.ev("agentStop", &c.main(json!({})), &[]);
        assert_eq!(c.labels().last().unwrap().contains("shell-1"), kept, "{past}");
    }
}

#[test]
fn session_start_drops_week_old_ledgers_of_other_terminals_only() {
    let c = Cp::new();
    fs::create_dir_all(&c.pdata).unwrap();
    let old = std::time::SystemTime::now() - std::time::Duration::from_secs(8 * 86_400);
    let recent = std::time::SystemTime::now() - std::time::Duration::from_secs(6 * 86_400);
    for (name, t) in [("ledger-t1.json", old), ("ledger-t2.json", recent), ("notes.json", old)] {
        fs::write(c.pdata.join(name), "{}").unwrap();
        fs::File::options().write(true).open(c.pdata.join(name)).unwrap().set_modified(t).unwrap();
    }
    c.ev("sessionStart", &c.main(json!({})), &[]);
    assert!(!c.pdata.join("ledger-t1.json").exists());
    assert!(c.pdata.join("ledger-t2.json").exists() && c.pdata.join("notes.json").exists());
    assert!(c.pdata.join("ledger-t9.json").exists());
}

#[test]
fn the_ttl_can_be_changed() {
    let c = Cp::new();
    c.ev("userPromptSubmitted", &c.main(json!({})), &[]);
    c.ev("postToolUse", &c.async_shell("1", json!({})), &[]);
    c.clock.set(c.clock.get() + 2 * 3_600_000);
    c.ev("agentStop", &c.main(json!({})), &[("HERDR_COPILOT_TTL_H", "1")]);
    assert_eq!(c.labels().last().unwrap(), "");
}

#[test]
fn a_subagents_own_sessionstart_and_userpromptsubmitted_do_not_reset_the_main_ledger() {
    let c = Cp::new();
    c.ev("userPromptSubmitted", &c.main(json!({})), &[]);
    c.ev("postToolUse", &c.async_shell("3", json!({})), &[]);
    c.ev("sessionStart", &json!({"sessionId": "sub-1", "agentId": "sub-1", "parentAgentId": MAIN}), &[]);
    c.ev(
        "userPromptSubmitted",
        &json!({"sessionId": "sub-1", "agentId": "sub-1", "parentAgentId": MAIN, "prompt": "x"}),
        &[],
    );
    assert_eq!(keys(&c.ledger()["shells"]), vec!["3"]);
    assert_eq!(c.ledger()["turn"], 1);
}

#[test]
fn a_new_main_session_starts_a_clean_ledger_and_clears_the_label() {
    let c = Cp::new();
    c.ev("userPromptSubmitted", &c.main(json!({})), &[]);
    c.ev("postToolUse", &c.async_shell("3", json!({})), &[]);
    c.w.clear_log();
    c.ev("sessionStart", &json!({"sessionId": "other", "source": "new"}), &[]);
    assert_eq!(c.ledger()["shells"], json!({}));
    assert_eq!(c.labels(), vec![String::new()]);
}

#[test]
fn no_shell_id_in_an_async_result_a_drift_marker_nothing_tracked() {
    let c = Cp::new();
    c.ev("userPromptSubmitted", &c.main(json!({})), &[]);
    c.ev("postToolUse", &c.main(json!({"toolName": "bash", "toolArgs": {"command": "x", "mode": "async"}, "toolResult": "{\"textResultForLlm\":\"started\"}"})), &[]);
    assert_eq!(c.ledger()["shells"], json!({}));
    let d = read_json(c.w.dir("state").join("herdr-tools").join("drift.json"));
    assert!(d.get("copilot").is_some());
}

#[test]
fn a_completion_notification_without_a_shell_id_records_drift() {
    let c = Cp::new();
    c.ev("notification", &c.main(json!({"message": "done", "notification_type": "shell_completed"})), &[]);
    let d = read_json(c.w.dir("state").join("herdr-tools").join("drift.json"));
    assert_eq!(d["copilot"]["missing"], json!(["shellId in message"]));
}

#[test]
fn tool_args_as_a_json_string_are_read() {
    let c = Cp::new();
    c.ev("userPromptSubmitted", &c.main(json!({})), &[]);
    let args = json!({"command": "sleep 9", "mode": "async", "description": "str args"}).to_string();
    c.ev("postToolUse", &c.main(json!({"toolName": "bash", "toolArgs": args, "toolResult": "<command started in background with shellId: 6>"})), &[]);
    assert_eq!(c.ledger()["shells"]["6"]["desc"], "str args");
}

// label text

#[test]
fn no_description_generic_text_the_command_never_shown_rb6() {
    let c = Cp::new();
    c.ev("userPromptSubmitted", &c.main(json!({})), &[]);
    c.ev("postToolUse", &c.async_shell("1", json!({"command": "curl -H \"Authorization: Bearer x\" https://h"})), &[]);
    c.ev("agentStop", &c.main(json!({})), &[]);
    let l = c.labels().last().unwrap().clone();
    assert!(!l.contains("Bearer") && !l.contains("curl"));
    assert_eq!(parse(&l)["tasks"][0]["desc"], "background shell");
}

#[test]
fn show_command_shows_the_command_when_there_is_no_description() {
    let c = Cp::new();
    c.ev("userPromptSubmitted", &c.main(json!({})), &[]);
    c.ev("postToolUse", &c.async_shell("1", json!({"command": "make watch"})), &[("HERDR_BG_SHOW_COMMAND", "1")]);
    c.ev("agentStop", &c.main(json!({})), &[]);
    assert_eq!(parse(c.labels().last().unwrap())["tasks"][0]["desc"], "make watch");
}

#[test]
fn a_description_with_quotes_percent_caret_and_spaces_arrives_byte_identical_r0() {
    let c = Cp::new();
    let d = r#"say "hi" 100% ^c & 'q' $HOME %PATH%"#;
    c.ev("userPromptSubmitted", &c.main(json!({})), &[]);
    c.ev("postToolUse", &c.async_shell("1", json!({"description": d})), &[]);
    c.ev("agentStop", &c.main(json!({})), &[]);
    assert_eq!(parse(c.labels().last().unwrap())["tasks"][0]["desc"], d);
}

#[test]
fn three_hundred_shells_the_label_stays_under_3500_bytes() {
    let c = Cp::new();
    c.ev("userPromptSubmitted", &c.main(json!({})), &[]);
    let mut shells = serde_json::Map::new();
    for i in 0..300u64 {
        shells.insert(i.to_string(), json!({"since": c.clock.get() + i, "detach": false, "desc": "x".repeat(50)}));
    }
    let l = json!({"v": 1, "main": MAIN, "turn": 1, "idle": false, "at": 0, "sends": [], "subs": [], "agents": {}, "shells": shells});
    fs::write(c.pdata.join("ledger-t9.json"), l.to_string()).unwrap();
    c.ev("agentStop", &c.main(json!({})), &[]);
    let v = c.labels().last().unwrap().clone();
    assert!(v.len() <= 3500);
    assert_eq!(parse(&v)["truncated"], true);
}

// parent alert

fn finish(c: &Cp, extra: &[(&str, &str)]) {
    c.ev("userPromptSubmitted", &c.main(json!({})), extra);
    c.ev("agentStop", &c.main(json!({})), extra);
}

#[test]
fn own_child_terminal_still_working_no_alert_rc1() {
    let c = Cp::new();
    c.w.conf(json!({"get": {"t9": me(), "*": agent()}, "ls": {"terminals": [{"address": "t3", "parent": "t9", "state": "live", "status": "working"}]}}));
    finish(&c, &[]);
    assert!(c.sends().is_empty());
}

#[test]
fn parent_is_a_plain_shell_no_alert() {
    let c = Cp::new();
    c.w.conf(json!({"get": {"t9": me(), "*": {"status": null}}}));
    finish(&c, &[]);
    assert!(c.sends().is_empty());
}

#[test]
fn no_child_alert_set_no_alert() {
    let c = Cp::new();
    finish(&c, &[("HERDR_NO_CHILD_ALERT", "1")]);
    assert!(c.sends().is_empty());
}

#[test]
fn a_second_agentstop_in_the_same_turn_still_one_alert() {
    let c = Cp::new();
    c.ev("userPromptSubmitted", &c.main(json!({})), &[]);
    c.ev("agentStop", &c.main(json!({})), &[]);
    c.ev("agentStop", &c.main(json!({})), &[]);
    assert_eq!(c.sends().len(), 1);
}

#[test]
fn hc_send_to_a_sibling_t2kx_does_not_count_as_reporting() {
    let c = Cp::new();
    c.ev("userPromptSubmitted", &c.main(json!({})), &[]);
    c.ev(
        "postToolUse",
        &c.main(json!({"toolName": "bash", "toolArgs": {"command": "hc send t2kx hi"}, "toolResult": "{}"})),
        &[],
    );
    c.ev("agentStop", &c.main(json!({})), &[]);
    assert_eq!(c.sends().len(), 1);
}

#[test]
fn a_send_to_the_parent_in_an_earlier_turn_does_not_silence_this_turns_alert() {
    let c = Cp::new();
    c.ev("userPromptSubmitted", &c.main(json!({})), &[]);
    c.ev(
        "postToolUse",
        &c.main(json!({"toolName": "bash", "toolArgs": {"command": "hc send t2k 'started'"}, "toolResult": "{}"})),
        &[],
    );
    c.ev("postToolUse", &c.async_shell("5", json!({})), &[]);
    c.ev("agentStop", &c.main(json!({})), &[]);
    c.ev("userPromptSubmitted", &c.main(json!({"prompt": "<system_notification>"})), &[]);
    c.ev("notification", &c.done("5"), &[]);
    c.ev("agentStop", &c.main(json!({})), &[]);
    assert_eq!(c.sends().len(), 1);
}

#[test]
fn hc_send_wait_parent_counts_as_reporting() {
    let c = Cp::new();
    c.ev("userPromptSubmitted", &c.main(json!({})), &[]);
    c.ev(
        "postToolUse",
        &c.main(json!({"toolName": "bash", "toolArgs": {"command": "hc send --wait t2k 'done'"}, "toolResult": "{}"})),
        &[],
    );
    c.ev("agentStop", &c.main(json!({})), &[]);
    assert!(c.sends().is_empty());
}

#[test]
fn detached_the_hook_returns_at_once_the_alert_still_arrives_rc4() {
    let c = Cp::new();
    c.w.conf(json!({"get": {"t9": me(), "*": agent()}, "delay": [{"cmd": "send", "match": "finished", "ms": 1500}]}));
    c.ev("userPromptSubmitted", &c.main(json!({})), &[("HERDR_CHILD_DONE_SYNC", "")]);
    let t0 = std::time::Instant::now();
    c.ev("agentStop", &c.main(json!({})), &[("HERDR_CHILD_DONE_SYNC", "")]);
    assert!(t0.elapsed().as_millis() < 1400, "agentStop hook returned before the slow send");
    for _ in 0..80 {
        if !c.sends().is_empty() {
            break;
        }
        sleep_ms(100);
    }
    assert_eq!(c.sends().len(), 1);
    sleep_ms(1600); // let the detached worker finish before the world is removed
}

fn events(c: &Cp, lines: &[Value]) -> String {
    let f = c.w.root.join("events.jsonl");
    let body: String = lines.iter().map(|l| format!("{l}\n")).collect();
    fs::write(&f, body).unwrap();
    f.display().to_string()
}

fn msg(phase: Option<&str>, content: &str) -> Value {
    let mut d = json!({"messageId": "m", "content": content});
    if let Some(p) = phase {
        d["phase"] = json!(p);
    }
    json!({"type": "assistant.message", "data": d, "id": "e", "timestamp": "2026-01-01T00:00:00Z"})
}

fn stop_with(c: &Cp, transcript: &str) {
    c.ev("userPromptSubmitted", &c.main(json!({})), &[]);
    c.ev("agentStop", &c.main(json!({"transcriptPath": transcript, "stopReason": "end_turn"})), &[]);
}

#[test]
fn the_alert_quotes_the_final_answer_from_the_transcript() {
    let c = Cp::new();
    let t = events(
        &c,
        &[
            json!({"type": "user.message", "data": {"content": "go"}}),
            msg(Some("commentary"), "working on it"),
            msg(Some("final_answer"), "All done: 3 files changed."),
            json!({"type": "session.idle", "data": {}}),
        ],
    );
    stop_with(&c, &t);
    let s = c.sends();
    assert_eq!(s.len(), 1);
    assert!(
        s[0][1].contains("\"All done: 3 files changed.\" More: herdr-tools agent read child cp-child"),
        "{:?}",
        s[0]
    );
    assert!(!s[0][1].contains("working on it"));
}

#[test]
fn a_long_final_answer_is_cut_at_1500() {
    let c = Cp::new();
    let t = events(&c, &[msg(Some("final_answer"), &"x".repeat(1600))]);
    stop_with(&c, &t);
    let m = c.sends()[0][1].clone();
    assert!(m.contains(&format!("\"{}\" [cut]", "x".repeat(1500))), "{m}");
}

#[test]
fn without_a_final_answer_the_last_assistant_message_is_quoted() {
    let c = Cp::new();
    let t = events(
        &c,
        &[msg(None, "first"), msg(Some("commentary"), "second"), json!({"type": "tool.execution_complete"})],
    );
    stop_with(&c, &t);
    let m = c.sends()[0][1].clone();
    assert!(m.contains("\"second\""), "{m}");
}

#[test]
fn an_answer_from_an_earlier_turn_is_not_quoted() {
    let c = Cp::new();
    let t = events(
        &c,
        &[
            json!({"type": "user.message", "data": {"content": "first"}}),
            msg(Some("final_answer"), "old answer"),
            json!({"type": "user.message", "data": {"content": "second"}}),
        ],
    );
    stop_with(&c, &t);
    let m = c.sends()[0][1].clone();
    assert!(!m.contains("old answer") && !m.contains("Its last message"), "{m}");
}

#[test]
fn a_transcript_written_after_the_hook_returned_is_still_quoted() {
    // Copilot flushes events.jsonl in batches after the agentStop hook has returned (seen live): the alert waits for it.
    let c = Cp::new();
    let t = events(&c, &[json!({"type": "user.message", "data": {"content": "go"}})]);
    let (path, line) = (t.clone(), format!("{}\n", msg(Some("final_answer"), "late pong")));
    let h = std::thread::spawn(move || {
        std::thread::sleep(std::time::Duration::from_millis(60));
        use std::io::Write;
        fs::OpenOptions::new().append(true).open(path).unwrap().write_all(line.as_bytes()).unwrap();
    });
    stop_with(&c, &t);
    h.join().unwrap();
    let m = c.sends()[0][1].clone();
    assert!(m.contains("\"late pong\""), "{m}");
}

#[test]
fn a_missing_or_garbage_transcript_gives_an_alert_without_a_quote() {
    let c = Cp::new();
    stop_with(&c, &c.w.root.join("nope.jsonl").display().to_string());
    let m = c.sends()[0][1].clone();
    assert!(!m.contains("Its last message"), "{m}");
    assert!(
        m.starts_with(
            "Child cp-child ended its turn with nothing left running (it finished, or is waiting for your reply)."
        ),
        "{m}"
    );
    let c = Cp::new();
    let f = c.w.root.join("garbage.jsonl");
    fs::write(&f, "not json\n{\"type\":\n\u{0}\u{1}\n").unwrap();
    stop_with(&c, &f.display().to_string());
    assert!(!c.sends()[0][1].contains("Its last message"));
}

#[test]
fn a_turn_that_ran_agent_tell_parent_still_sends_the_final_alert() {
    let c = Cp::new();
    c.ev("userPromptSubmitted", &c.main(json!({})), &[]);
    c.ev(
        "postToolUse",
        &c.main(json!({"toolName": "bash", "toolArgs": {"command": "herdr-tools agent tell parent hi"}, "toolResult": "{}"})),
        &[],
    );
    c.ev("agentStop", &c.main(json!({})), &[]);
    assert_eq!(c.sends().len(), 1, "a mid-turn note must not cancel the final report");
}

// alert worker

#[test]
fn the_detached_worker_rechecks_work_started_since_or_a_newer_turn_means_no_alert() {
    let c = Cp::new();
    c.ev("userPromptSubmitted", &c.main(json!({})), &[]);
    c.ev("postToolUse", &c.async_shell("8", json!({})), &[]);
    c.w.run_env(&["hook", "copilot", "alert", &format!("{MAIN}:1")], "", &c.base());
    assert!(c.sends().is_empty(), "work in the ledger");
    c.ev("notification", &c.done("8"), &[]);
    c.ev("agentStop", &c.main(json!({})), &[]);
    c.w.clear_log();
    c.w.run_env(&["hook", "copilot", "alert", &format!("{MAIN}:0")], "", &c.base());
    assert!(c.sends().is_empty(), "stale turn key");
}

// inert

#[test]
fn no_hc_terminal_id_or_an_unsafe_one_no_hc_call_no_ledger_r0c() {
    let c = Cp::new();
    let mut e = c.base();
    e.remove("HC_TERMINAL_ID");
    c.w.run_env(&["hook", "copilot", "agentStop"], &c.main(json!({})).to_string(), &e);
    c.ev("agentStop", &c.main(json!({})), &[("HC_TERMINAL_ID", "-x")]);
    assert!(c.w.calls().is_empty());
    assert!(!c.pdata.exists());
}

#[test]
fn bad_stdin_and_unknown_events_exit_0_silent() {
    let c = Cp::new();
    for (e, input) in [("agentStop", "garbage{"), ("somethingNew", "{}"), ("", "{}")] {
        let r = c.w.run_env(&["hook", "copilot", e], input, &c.base());
        assert_eq!(r.status, 0);
        assert_eq!(r.stdout + &r.stderr, "");
    }
}

#[test]
fn capture_appends_every_payload_owner_only() {
    let c = Cp::new();
    let cap = c.w.root.join("cap.jsonl");
    c.ev("agentStop", &c.main(json!({})), &[("HERDR_COPILOT_CAPTURE", &cap.display().to_string())]);
    let line = parse(fs::read_to_string(&cap).unwrap().lines().next().unwrap());
    assert_eq!(line["event"], "agentStop");
    assert_eq!(line["info"]["tid"], "t9");
    assert_eq!(line["payload"]["sessionId"], MAIN);
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        assert_eq!(fs::metadata(&cap).unwrap().permissions().mode() & 0o777, 0o600);
    }
}

// blocked alert (the permission_prompt notification, and preToolUse for ask_user): what a person is being asked, typed
// into the parent. permissionRequest fires before Copilot's rules engine, also for pre-allowed tools: never an alert.

fn blocked(c: &Cp, event: &str, payload: Value) {
    c.ev(event, &payload, &[]);
}

fn prompt(c: &Cp) -> Value {
    // captured live, Copilot 1.0.129, `touch /tmp/lc-cp-probe` without an allow rule
    c.main(json!({"message": "Run command: touch /tmp/x", "title": "Permission needed", "hook_event_name": "Notification", "notification_type": "permission_prompt"}))
}

#[test]
fn a_permission_prompt_tells_the_parent_what_is_asked() {
    let c = Cp::new();
    blocked(&c, "notification", prompt(&c));
    let s = c.sends();
    assert_eq!(s.len(), 1, "{s:?}");
    assert_eq!(s[0][0], "t2k");
    assert!(
        s[0][1].starts_with("Child cp-child is blocked: it asks permission: \"Run command: touch /tmp/x\". (The quoted text is the child's")
            && s[0][1].contains("herdr-tools agent approve child cp-child"),
        "{:?}",
        s[0]
    );
}

#[test]
fn a_permission_request_alone_is_no_alert_because_a_rule_may_allow_it() {
    let c = Cp::new();
    // captured live: `sleep 20` under --allow-tool 'shell(sleep:*)' raised this, and no notification followed
    blocked(
        &c,
        "permissionRequest",
        c.main(json!({"hookName": "permissionRequest", "toolName": "bash", "toolInput": {"command": "sleep 20"}, "permissionSuggestions": []})),
    );
    assert!(c.sends().is_empty(), "{:?}", c.sends());
}

#[test]
fn other_notifications_are_no_blocked_alert() {
    let c = Cp::new();
    for ty in ["elicitation_dialog", "agent_idle", "shell_completed", ""] {
        blocked(&c, "notification", c.main(json!({"message": "Run command: x", "notification_type": ty})));
    }
    assert!(c.sends().is_empty(), "{:?}", c.sends());
}

#[test]
fn ask_user_tells_the_parent_the_question_and_choices_and_other_tools_are_ignored() {
    let c = Cp::new();
    let args = json!({"message": "Which \"color\"?", "requestedSchema": {"properties": {"color": {"type": "string", "enum": ["Red", "Blue"]}}}});
    blocked(&c, "preToolUse", c.main(json!({"toolName": "ask_user", "toolArgs": args})));
    blocked(&c, "preToolUse", c.main(json!({"toolName": "bash", "toolArgs": {"command": "ls"}})));
    // Another tool whose arguments also carry a `message` is not a question for a person.
    blocked(&c, "preToolUse", c.main(json!({"toolName": "report_progress", "toolArgs": {"message": "50% done"}})));
    let s = c.sends();
    assert_eq!(s.len(), 1, "{s:?}");
    assert!(s[0][1].contains("it asks: \"Which 'color'?\" Options: Red | Blue. (The quoted"), "{:?}", s[0]);
    assert!(s[0][1].contains("The question is for your user") && !s[0][1].contains("approve"), "{:?}", s[0]);
}

#[test]
fn the_blocked_hooks_stay_silent_without_a_parent_or_when_opted_out() {
    let c = Cp::new();
    let p = prompt(&c);
    c.ev("notification", &p, &[("HERDR_NO_CHILD_ALERT", "1")]);
    assert!(c.sends().is_empty());
    c.w.set(json!({"get": {"t9": {"name": "cp-child"}, "*": {}}}));
    c.ev("notification", &p, &[]);
    assert!(c.sends().is_empty());
}
