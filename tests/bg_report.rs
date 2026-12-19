// `herdr-tools hook bg-report`: the `bg` label writer, with the stub hc. Every case of the Node and bash suites.
mod common;
use common::*;
use serde_json::{json, Value};
use std::fs;

fn w() -> World {
    let w = World::new("bg");
    w.conf(json!({"get": {"t9": {"labels": {}}}}));
    w
}

fn hook(w: &World, payload: &str, extra: &[(&str, &str)]) -> Out {
    let mut e = vec![("HERDR_BG_NOW_MS", "2000")];
    e.extend_from_slice(extra);
    w.run(&["hook", "bg-report"], payload, &e)
}

fn hookv(w: &World, payload: &Value) -> Out {
    hook(w, &payload.to_string(), &[])
}

fn labels(w: &World) -> Vec<Vec<String>> {
    w.of("label")
}

/// The value of the last `label t9 bg=...` call.
fn last_value(w: &World) -> String {
    let l = labels(w).last().cloned().expect("a label call");
    assert_eq!(l[0], "t9");
    l[1].strip_prefix("bg=").unwrap().to_string()
}

fn last(w: &World) -> Value {
    parse(&last_value(w))
}

fn prev_label(w: &World, bg: &str) {
    w.conf(json!({"get": {"t9": {"labels": {"bg": bg}}}}));
}

fn payload() -> Value {
    json!({
        "hook_event_name": "Stop",
        "background_tasks": [
            {"id": "b1", "type": "shell", "status": "running", "description": "watch\nCI run", "command": "gh run watch"},
            {"id": "a1", "type": "subagent", "status": "running", "description": "explore repo", "agent_type": "Explore"},
            {"id": "m1", "type": "monitor", "status": "running", "command": "tail -f log"}
        ],
        "session_crons": [{"id": "c1", "schedule": "*/5 * * * *", "recurring": true, "prompt": "x"}]
    })
}

fn sub() -> Value {
    let mut p = payload();
    p["hook_event_name"] = json!("SubagentStop");
    p
}

// tasks present

#[test]
fn exit_0_no_output_label_written_with_v_at_and_3_tasks_since_now() {
    let w = w();
    let r = hookv(&w, &payload());
    assert_eq!(r.status, 0);
    assert_eq!(r.stdout + &r.stderr, "");
    let v = last(&w);
    assert_eq!(v["v"], 1);
    assert_eq!(v["at"], 2000);
    assert_eq!(v["tasks"].as_array().unwrap().len(), 3);
    assert!(v["tasks"].as_array().unwrap().iter().all(|t| t["since"] == 2000));
}

#[test]
fn desc_newline_collapsed() {
    let w = w();
    hookv(&w, &payload());
    assert_eq!(last(&w)["tasks"][0]["desc"], "watch CI run");
}

#[test]
fn no_description_a_generic_one_never_the_command_line_rb6() {
    let w = w();
    hookv(&w, &payload());
    assert_eq!(last(&w)["tasks"][2]["desc"], "background monitor");
}

#[test]
fn show_command_desc_falls_back_to_the_command() {
    let w = w();
    hook(&w, &payload().to_string(), &[("HERDR_BG_SHOW_COMMAND", "1")]);
    assert_eq!(last(&w)["tasks"][2]["desc"], "tail -f log");
}

#[test]
fn a_token_on_a_command_line_never_reaches_the_label_rb6() {
    let w = w();
    hookv(
        &w,
        &json!({"hook_event_name": "Stop", "background_tasks": [{"id": "x", "type": "shell", "command": "curl -H \"Authorization: Bearer x\" https://h"}], "session_crons": []}),
    );
    let v = last_value(&w);
    assert!(!v.contains("Authorization") && !v.contains("Bearer") && !v.contains("curl"), "{v}");
}

#[test]
fn name_is_used_when_there_is_no_description() {
    let w = w();
    hookv(
        &w,
        &json!({"hook_event_name": "Stop", "background_tasks": [{"id": "x", "type": "teammate", "name": "bob", "command": "secret"}], "session_crons": []}),
    );
    assert_eq!(last(&w)["tasks"][0]["desc"], "bob");
}

#[test]
fn agent_type_only_on_the_subagent() {
    let w = w();
    hookv(&w, &payload());
    let v = last(&w);
    assert_eq!(v["tasks"][1]["agent_type"], "Explore");
    assert!(v["tasks"][0].get("agent_type").is_none());
}

#[test]
fn crons() {
    let w = w();
    hookv(&w, &payload());
    assert_eq!(last(&w)["crons"], json!([{"id": "c1", "schedule": "*/5 * * * *", "recurring": true}]));
}

#[test]
fn subagentstop_also_writes() {
    let w = w();
    hookv(&w, &sub());
    assert!(last_value(&w).starts_with('{'));
}

// removal and carry-over

#[test]
fn both_arrays_empty_bg_removed() {
    let w = w();
    hookv(&w, &json!({"hook_event_name": "Stop", "background_tasks": [], "session_crons": []}));
    assert_eq!(labels(&w), vec![vec!["t9".to_string(), "bg=".to_string()]]);
}

#[test]
fn since_carried_over_for_a_known_id_now_for_new_ids() {
    let w = w();
    prev_label(
        &w,
        &json!({"v": 1, "at": 1000, "tasks": [{"id": "b1", "type": "shell", "desc": "x", "since": 500}], "crons": []})
            .to_string(),
    );
    hookv(&w, &payload());
    let v = last(&w);
    let t = |id: &str| v["tasks"].as_array().unwrap().iter().find(|t| t["id"] == id).unwrap().clone();
    assert_eq!(t("b1")["since"], 500);
    assert_eq!(t("a1")["since"], 2000);
}

#[test]
fn garbage_previous_label_tolerated() {
    let w = w();
    prev_label(&w, "not json");
    hookv(&w, &payload());
    assert!(last_value(&w).starts_with('{'));
}

#[test]
fn odd_previous_labels_label_still_written_since_numeric() {
    for p in ["5", "[1]", r#"{"tasks":5}"#, r#"{"tasks":[1,null,{"id":"b1","since":"x"}]}"#] {
        let w = w();
        prev_label(&w, p);
        hookv(&w, &payload());
        assert!(last(&w)["tasks"].as_array().unwrap().iter().all(|t| t["since"] == 2000), "{p}");
    }
}

// truncation

#[test]
fn sixty_long_descriptions_under_3500_bytes_truncated() {
    let w = w();
    let tasks: Vec<Value> =
        (0..60).map(|i| json!({"id": format!("t{i}"), "type": "shell", "description": "d".repeat(200)})).collect();
    hookv(&w, &json!({"hook_event_name": "Stop", "background_tasks": tasks, "session_crons": []}));
    assert!(last_value(&w).len() <= 3500);
    assert_eq!(last(&w)["truncated"], true);
}

#[test]
fn a_long_desc_is_clipped_to_120() {
    let w = w();
    hookv(
        &w,
        &json!({"hook_event_name": "Stop", "background_tasks": [{"id": "x", "type": "shell", "description": "d".repeat(300)}], "session_crons": []}),
    );
    assert_eq!(last(&w)["tasks"][0]["desc"].as_str().unwrap().chars().count(), 120);
}

#[test]
fn four_hundred_tasks_the_newest_by_since_are_kept_and_it_fits_rb3() {
    let w = w();
    // since carried over from the previous label: task-i started at 1000+i, so the newest have the highest i.
    let prev: Vec<Value> =
        (0..400).map(|i| json!({"id": format!("task-{i}"), "type": "shell", "since": 1000 + i})).collect();
    prev_label(&w, &json!({"v": 1, "at": 1, "tasks": prev, "crons": []}).to_string());
    let tasks: Vec<Value> =
        (0..400).map(|i| json!({"id": format!("task-{i}"), "type": "shell", "description": "x"})).collect();
    hookv(&w, &json!({"hook_event_name": "Stop", "background_tasks": tasks, "session_crons": []}));
    let v = last(&w);
    assert!(last_value(&w).len() <= 3500);
    assert_eq!(v["truncated"], true);
    let mut kept: Vec<i64> =
        v["tasks"].as_array().unwrap().iter().map(|t| t["id"].as_str().unwrap()[5..].parse().unwrap()).collect();
    assert!(!kept.is_empty() && kept.len() < 400);
    kept.sort();
    assert_eq!(*kept.last().unwrap(), 399, "the newest task is kept");
    assert_eq!(kept[0], 400 - kept.len() as i64, "a contiguous block of the newest");
}

#[test]
fn crons_alone_over_the_limit_crons_cut_still_fits_never_null() {
    let w = w();
    let crons: Vec<Value> = (0..80)
        .map(|i| json!({"id": format!("cron-{i}-{}", "y".repeat(30)), "schedule": "*/5 * * * *", "recurring": true}))
        .collect();
    hookv(
        &w,
        &json!({"hook_event_name": "Stop", "background_tasks": [{"id": "b1", "type": "shell"}], "session_crons": crons}),
    );
    let v = last(&w);
    assert_eq!(v["truncated"], true);
    let n = v["crons"].as_array().unwrap().len();
    assert!(n > 0 && n < 80);
    assert!(last_value(&w).len() <= 3500);
}

// robustness

#[test]
fn a_200_kb_payload_still_writes_the_label() {
    let w = w();
    hookv(
        &w,
        &json!({"hook_event_name": "Stop", "last_assistant_message": "x".repeat(200000), "background_tasks": [{"id": "b1", "type": "shell", "description": "x"}], "session_crons": []}),
    );
    assert_eq!(last(&w)["tasks"][0]["id"], "b1");
}

#[test]
fn non_object_entries_skipped_control_chars_collapsed_a_non_array_crons_is_empty() {
    let w = w();
    hook(
        &w,
        r#"{"hook_event_name":"Stop","background_tasks":[1,"s",null,{"id":"b1","type":"shell","description":"a\u001b[31mb\u0007c"}],"session_crons":{"x":1}}"#,
        &[],
    );
    let v = last(&w);
    assert_eq!(v["tasks"].as_array().unwrap().len(), 1);
    assert_eq!(v["tasks"][0]["desc"], "a [31mb c");
    assert_eq!(v["crons"], json!([]));
}

#[test]
fn non_numeric_clock_falls_back_to_the_real_one() {
    let w = w();
    hook(&w, &payload().to_string(), &[("HERDR_BG_NOW_MS", "abc")]);
    assert!(last(&w)["at"].as_f64().unwrap() > 1.7e12);
}

#[test]
fn unset_hc_terminal_id_exit_0_silent_no_hc_call() {
    let w = w();
    let mut e = w.env_with(&[("HERDR_BG_NOW_MS", "2000")]);
    e.remove("HC_TERMINAL_ID");
    let r = w.run_env(&["hook", "bg-report"], &payload().to_string(), &e);
    assert_eq!(r.status, 0);
    assert_eq!(r.stdout + &r.stderr, "");
    assert!(w.calls().is_empty());
}

#[test]
fn an_id_that_looks_like_an_option_no_hc_call_r0c() {
    let w = w();
    hook(&w, &payload().to_string(), &[("HC_TERMINAL_ID", "-x")]);
    assert!(w.calls().is_empty());
}

#[test]
fn missing_hc_exit_0_silent() {
    let w = w();
    let nowhere = w.root.join("nonexistent").join("hc").display().to_string();
    let r = hook(&w, &payload().to_string(), &[("HERDR_BG_HC", &nowhere)]);
    assert_eq!(r.status, 0);
    assert_eq!(r.stdout + &r.stderr, "");
}

#[test]
fn bad_stdin_exit_0_silent() {
    let w = w();
    let r = hook(&w, "garbage{", &[]);
    assert_eq!(r.status, 0);
    assert_eq!(r.stdout + &r.stderr, "");
}

#[test]
fn a_description_with_quotes_percent_caret_and_spaces_arrives_byte_identical_r0() {
    let w = w();
    let d = r#"say "hi" 100% ^caret & 'q' $HOME %PATH% !x"#;
    hookv(
        &w,
        &json!({"hook_event_name": "Stop", "background_tasks": [{"id": "q", "type": "shell", "description": d}], "session_crons": []}),
    );
    assert_eq!(last(&w)["tasks"][0]["desc"], d);
}

// ordering

#[test]
fn subagentstop_keeps_the_previous_at_w_now() {
    let w = w();
    prev_label(&w, r#"{"v":1,"at":1500,"w":1500,"tasks":[{"id":"b1","type":"shell","since":500}],"crons":[]}"#);
    hookv(&w, &sub());
    let v = last(&w);
    assert_eq!(v["at"], 1500);
    assert_eq!(v["w"], 2000);
}

#[test]
fn subagentstop_with_no_previous_label_at_0() {
    let w = w();
    hookv(&w, &sub());
    assert_eq!(last(&w)["at"], 0);
}

#[test]
fn stop_at_equals_w_equals_now() {
    let w = w();
    hookv(&w, &payload());
    let v = last(&w);
    assert_eq!(v["at"], 2000);
    assert_eq!(v["w"], 2000);
}

#[test]
fn a_later_snapshot_already_written_no_overwrite() {
    let w = w();
    prev_label(&w, r#"{"v":1,"at":2500,"w":2500,"tasks":[],"crons":[{"id":"c"}]}"#);
    hookv(&w, &payload());
    assert!(labels(&w).is_empty());
}

#[test]
fn a_snapshot_dated_far_in_the_future_clock_trouble_is_replaced() {
    let w = w();
    prev_label(&w, r#"{"v":1,"at":99999999,"w":99999999,"tasks":[],"crons":[]}"#);
    hookv(&w, &payload());
    assert!(last_value(&w).starts_with('{'));
}

#[test]
fn two_overlapping_writers_with_a_slow_hc_the_later_w_is_never_overwritten_rb2() {
    let w = w();
    // The earlier writer's label call is slow; without the lock the later writer would land first and be overwritten.
    w.conf(json!({"store": true, "get": {"t9": {"labels": {}}}, "delay": [{"cmd": "label", "match": "\"w\":2000", "ms": 700}]}));
    let a = w.spawn(&["hook", "bg-report"], &payload().to_string(), &w.env_with(&[("HERDR_BG_NOW_MS", "2000")]));
    sleep_ms(150);
    let b = w.spawn(&["hook", "bg-report"], &payload().to_string(), &w.env_with(&[("HERDR_BG_NOW_MS", "3000")]));
    a.join().unwrap();
    b.join().unwrap();
    let bg = w.stored()["t9"]["bg"].as_str().unwrap().to_string();
    assert_eq!(parse(&bg)["w"], 3000);
}

// lock

#[cfg(unix)]
#[test]
fn a_lock_left_by_a_crashed_writer_is_taken_over_at_once_not_waited_out() {
    let w = w();
    // SAFETY: getuid() has no preconditions.
    let uid = unsafe { libc_getuid() };
    let dir = w.dir("run").join(format!("herdr-tools-{uid}"));
    fs::create_dir_all(&dir).unwrap();
    use std::os::unix::fs::PermissionsExt;
    fs::set_permissions(&dir, fs::Permissions::from_mode(0o700)).unwrap();
    let lock = dir.join("bg-t9.lock");
    fs::write(&lock, "dead").unwrap();
    let old = std::time::SystemTime::now() - std::time::Duration::from_secs(60);
    fs::File::options().write(true).open(&lock).unwrap().set_modified(old).unwrap();
    let t0 = std::time::Instant::now();
    hookv(&w, &payload());
    assert!(t0.elapsed().as_millis() < 5000, "took {:?}", t0.elapsed());
    assert!(last_value(&w).starts_with('{'));
    assert!(!lock.exists(), "released");
}

#[cfg(unix)]
extern "C" {
    #[link_name = "getuid"]
    fn libc_getuid() -> u32;
}

#[test]
fn a_held_fresh_lock_is_waited_for_then_the_write_still_happens() {
    // A live writer holds the lock: the hook waits (up to 10 s), and writes once it is released.
    let w = w();
    let lockdir = {
        #[cfg(unix)]
        {
            // SAFETY: getuid() has no preconditions.
            w.dir("run").join(format!("herdr-tools-{}", unsafe { libc_getuid() }))
        }
        #[cfg(not(unix))]
        {
            w.dir("run").join(format!("herdr-tools-{}", std::env::var("USERNAME").unwrap_or_else(|_| "user".into())))
        }
    };
    fs::create_dir_all(&lockdir).unwrap();
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        fs::set_permissions(&lockdir, fs::Permissions::from_mode(0o700)).unwrap();
    }
    let lock = lockdir.join("bg-t9.lock");
    fs::write(&lock, "alive").unwrap();
    let l2 = lock.clone();
    let rel = std::thread::spawn(move || {
        sleep_ms(600);
        let _ = fs::remove_file(l2);
    });
    let t0 = std::time::Instant::now();
    hookv(&w, &payload());
    rel.join().unwrap();
    assert!(t0.elapsed().as_millis() >= 500, "waited for the holder: {:?}", t0.elapsed());
    assert!(last_value(&w).starts_with('{'));
}

// drift (R-B4)

fn drift_file(w: &World) -> std::path::PathBuf {
    w.dir("state").join("herdr-tools").join("drift.json")
}

#[test]
fn a_payload_without_the_arrays_no_label_at_all_a_drift_marker_recorded() {
    let w = w();
    hookv(&w, &json!({"hook_event_name": "Stop", "background_tasks": []}));
    assert!(labels(&w).is_empty());
    let d = read_json(drift_file(&w));
    assert_eq!(d["claude"]["missing"], json!(["session_crons"]));
}

#[test]
fn a_good_payload_later_clears_the_marker() {
    let w = w();
    hookv(&w, &json!({"hook_event_name": "Stop"}));
    assert!(drift_file(&w).exists());
    hookv(&w, &payload());
    assert!(!drift_file(&w).exists());
}

// SessionEnd

#[test]
fn sessionend_removes_the_label() {
    let w = w();
    hookv(&w, &json!({"hook_event_name": "SessionEnd", "reason": "other"}));
    assert_eq!(labels(&w), vec![vec!["t9".to_string(), "bg=".to_string()]]);
}

#[test]
fn other_events_do_nothing() {
    let w = w();
    hookv(&w, &json!({"hook_event_name": "UserPromptSubmit", "background_tasks": [], "session_crons": []}));
    assert!(w.calls().is_empty());
}

// real Claude Code 2.1.352 payloads (R-B7)

fn fx(n: &str) -> String {
    fs::read_to_string(repo(&format!("tests/fixtures/claude-code-2.1.352-{n}.json"))).unwrap()
}

#[test]
fn real_stop_with_tasks_and_a_cron() {
    let w = w();
    hook(&w, &fx("stop-tasks"), &[]);
    let v = last(&w);
    let got: Vec<(String, String, String)> = v["tasks"]
        .as_array()
        .unwrap()
        .iter()
        .map(|t| {
            (t["id"].as_str().unwrap().into(), t["type"].as_str().unwrap().into(), t["desc"].as_str().unwrap().into())
        })
        .collect();
    assert_eq!(
        got,
        vec![
            ("a8278aa5a75f6f85a".into(), "subagent".into(), "Run echo hi".into()),
            ("bhnld1cie".into(), "shell".into(), "Sleep for 45 seconds in the background".into())
        ]
    );
    assert_eq!(v["tasks"][0]["agent_type"], "general-purpose");
    assert_eq!(v["crons"], json!([{"id": "172f4197", "schedule": "47 13 * * *", "recurring": false}]));
}

#[test]
fn real_stop_with_only_a_cron() {
    let w = w();
    hook(&w, &fx("stop-cron-only"), &[]);
    let v = last(&w);
    assert_eq!(v["tasks"], json!([]));
    assert_eq!(v["crons"].as_array().unwrap().len(), 1);
}

#[test]
fn real_subagentstop_keeps_at() {
    let w = w();
    prev_label(&w, &json!({"v": 1, "at": 1234, "w": 1234, "tasks": [], "crons": []}).to_string());
    hook(&w, &fx("subagentstop"), &[]);
    assert_eq!(last(&w)["at"], 1234);
    assert_eq!(last(&w)["tasks"].as_array().unwrap().len(), 2);
}

#[test]
fn real_sessionend_removes() {
    let w = w();
    hook(&w, &fx("sessionend"), &[]);
    assert_eq!(labels(&w), vec![vec!["t9".to_string(), "bg=".to_string()]]);
}
