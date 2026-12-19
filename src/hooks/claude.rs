// hooks/claude.rs: the Claude Code hooks.
//
// `herdr-tools hook bg-report` (Stop, SubagentStop, SessionEnd): mirror the session's background work into the hc
// terminal label `bg`. `herdr-tools hook child-done` (Stop): tell the parent terminal when this session has really
// finished. hc itself pushes only blocked/error/exit, not a plain finish, and a session waiting on background work
// looks finished to it. "Finished": the Stop payload lists no background tasks and no crons, no child terminal of
// this one is still working or blocked, and this turn did not already `hc send` the parent. At most one alert per
// prompt (prompt_id). No parent (top-level session): nothing.
// Never fails the session: exit 0, no output. Env: HC_TERMINAL_ID (required), HERDR_BG_HC (hc program),
// HERDR_BG_SHOW_COMMAND=1 (a task with no description shows its command line), HERDR_NO_CHILD_ALERT=1 (opt out),
// HERDR_CHILD_DONE_SYNC=1 and HERDR_BG_NOW_MS (tests).
use serde_json::{json, Value};
use std::io::{Read, Seek, SeekFrom};

use crate::alert::{alert_target, claim_once, deliver, mentions_hc_send, sent_to, set_drift};
use crate::env::Env;
use crate::fsx::with_lock;
use crate::label::build_bg;
use crate::proc::{hc, hc_json};
use crate::util::{as_num, clip, now_ms, parse_json, real_now_ms, tostr, Obj, LABEL_MAX};

use super::terminal_id;

/// The first value that is present and not null or false (the Node version's `pick`).
fn pick<'a>(vals: &[Option<&'a Value>]) -> Option<&'a Value> {
    vals.iter().flatten().find(|v| !v.is_null() && **v != &Value::Bool(false)).copied()
}

/// Description shown for a task: its description, else its name. The command line only on request: it can carry
/// tokens (curl -H "Authorization: ..."), and the label is drawn in the sidebar and copied into pokes.
fn desc_of(env: &Env, t: &Obj) -> String {
    let d = if env.is("HERDR_BG_SHOW_COMMAND", "1") {
        pick(&[t.get("description"), t.get("command"), t.get("name")]).map(tostr).unwrap_or_default()
    } else {
        match pick(&[t.get("description"), t.get("name")]) {
            Some(v) => tostr(v),
            None => {
                let ty = pick(&[t.get("type")]).map(tostr).unwrap_or_else(|| "task".into());
                format!("background {ty}")
            }
        }
    };
    clip(&d, 120)
}

fn objs(v: Option<&Value>) -> Vec<&Obj> {
    v.and_then(Value::as_array).map(|a| a.iter().filter_map(Value::as_object).collect()).unwrap_or_default()
}

pub fn bg_report(env: &Env, stdin: &str) {
    let Some(tid) = terminal_id(env) else { return };
    let Some(Value::Object(input)) = parse_json(stdin) else { return };
    let event = input.get("hook_event_name").and_then(Value::as_str).unwrap_or("");

    if event == "SessionEnd" {
        // Synchronous hook with a 1.5 s budget: remove the label before the session is gone.
        hc(env, &["label", &tid, "bg="], 1200);
        return;
    }
    if event != "Stop" && event != "SubagentStop" {
        return;
    }

    // A payload without the arrays is not "nothing running": Claude Code changed. Leave the label alone and say so.
    let missing: Vec<&str> = ["background_tasks", "session_crons"]
        .into_iter()
        .filter(|k| input.get(*k).is_none_or(Value::is_null))
        .collect();
    if !missing.is_empty() {
        let info = json!({"at": real_now_ms() as i64, "event": event, "missing": missing,
            "note": "Claude Code hook payload lacks these fields"});
        set_drift(env, "claude", Some(info));
        return;
    }
    set_drift(env, "claude", None);

    let now = now_ms(env);
    // Stop and SubagentStop run async and can overlap: hold a per-terminal lock across read and write, and never
    // replace a snapshot taken later than this one (`w` up to a minute ahead; more is clock trouble).
    with_lock(env, &format!("bg-{tid}"), 10000, 15000, || {
        let cur = hc_json(env, &["get", &tid, "--json"], 4000);
        let raw = cur.as_ref().and_then(|c| c.get("labels")).filter(|l| l.is_object()).and_then(|l| l.get("bg"));
        let prev: Obj =
            raw.and_then(Value::as_str).and_then(parse_json).and_then(|v| v.as_object().cloned()).unwrap_or_default();
        let pw = pick(&[prev.get("w")]).or(prev.get("at"));
        if let Some(pw) = as_num(pw) {
            if pw > now && pw - now < 60000.0 {
                return;
            }
        }
        // `at` means "the last turn ended here". A SubagentStop can come mid-turn, so it keeps the previous `at`.
        let at = if event == "SubagentStop" { as_num(prev.get("at")).map(f64::floor).unwrap_or(0.0) } else { now };

        let mut seen: Vec<(String, Option<Value>)> = Vec::new();
        for t in prev.get("tasks").and_then(Value::as_array).into_iter().flatten() {
            if let Some(t) = t.as_object() {
                if let Some(id) = t.get("id").filter(|v| !v.is_null()) {
                    let key = tostr(id);
                    let since = t.get("since").cloned();
                    match seen.iter_mut().find(|(k, _)| *k == key) {
                        Some(e) => e.1 = since,
                        None => seen.push((key, since)),
                    }
                }
            }
        }
        let tasks: Vec<Value> = objs(input.get("background_tasks"))
            .into_iter()
            .map(|t| {
                let id = tostr(t.get("id").unwrap_or(&Value::Null));
                let since = seen.iter().find(|(k, _)| *k == id).and_then(|(_, s)| s.clone()).filter(Value::is_number);
                let ty = pick(&[t.get("type")]).map(tostr).unwrap_or_else(|| "unknown".into());
                let mut o = Obj::new();
                o.insert("id".into(), json!(id));
                o.insert("type".into(), json!(ty));
                o.insert("desc".into(), json!(desc_of(env, t)));
                if let Some(a) = t.get("agent_type").filter(|v| !v.is_null()) {
                    o.insert("agent_type".into(), a.clone());
                }
                o.insert("since".into(), since.unwrap_or_else(|| crate::util::num_value(now)));
                Value::Object(o)
            })
            .collect();
        let crons: Vec<Value> = objs(input.get("session_crons"))
            .into_iter()
            .map(|c| {
                let mut o = Obj::new();
                o.insert("id".into(), json!(tostr(c.get("id").unwrap_or(&Value::Null))));
                o.insert("schedule".into(), c.get("schedule").cloned().unwrap_or(Value::Null));
                o.insert("recurring".into(), pick(&[c.get("recurring")]).cloned().unwrap_or(json!(false)));
                Value::Object(o)
            })
            .collect();
        let value = build_bg(&tasks, &crons, at, now, LABEL_MAX);
        hc(env, &["label", &tid, &format!("bg={value}")], 4000);
    });
}

const TAIL_BYTES: u64 = 8 << 20;

/// A real prompt (typed, pasted or sent with hc), not a tool result or a meta entry.
fn is_prompt(o: &Value) -> bool {
    let Some(o) = o.as_object() else { return false };
    let t = crate::util::truthy;
    if o.get("type").and_then(Value::as_str) != Some("user") || t(o.get("isSidechain")) || t(o.get("isMeta")) {
        return false;
    }
    let Some(m) = o.get("message").and_then(Value::as_object) else { return false };
    match m.get("content") {
        Some(Value::String(_)) => true,
        Some(Value::Array(a)) => {
            let ty = |b: &Value| b.get("type").and_then(Value::as_str).map(str::to_string);
            a.iter().any(|b| ty(b).as_deref() == Some("text"))
                && !a.iter().any(|b| ty(b).as_deref() == Some("tool_result"))
        }
        _ => false,
    }
}

/// Shell commands this turn ran: tool calls with a string `command` after the last prompt in the transcript.
pub fn turn_commands(transcript: Option<&Value>) -> Vec<String> {
    let Some(path) = transcript.and_then(Value::as_str).filter(|s| !s.is_empty()) else { return vec![] };
    let Ok(mut f) = std::fs::File::open(path) else { return vec![] };
    let size = f.metadata().map(|m| m.len()).unwrap_or(0);
    let start = size.saturating_sub(TAIL_BYTES);
    let mut buf = Vec::new();
    if f.seek(SeekFrom::Start(start)).is_err() || f.read_to_end(&mut buf).is_err() {
        return vec![];
    }
    let mut text = String::from_utf8_lossy(&buf).into_owned();
    if start > 0 {
        text = match text.find('\n') {
            Some(i) => text[i + 1..].to_string(),
            None => String::new(),
        };
    }
    let entries: Vec<Option<Value>> = text.split('\n').map(parse_json).collect();
    let last = entries.iter().rposition(|o| o.as_ref().is_some_and(is_prompt));
    let from = last.map(|i| i + 1).unwrap_or(0);
    let mut cmds = Vec::new();
    for o in entries[from..].iter().flatten() {
        let Some(o) = o.as_object() else { continue };
        if o.get("type").and_then(Value::as_str) != Some("assistant") || crate::util::truthy(o.get("isSidechain")) {
            continue;
        }
        let Some(content) = o.get("message").and_then(|m| m.get("content")).and_then(Value::as_array) else { continue };
        for b in content {
            if b.get("type").and_then(Value::as_str) != Some("tool_use") {
                continue;
            }
            if let Some(c) = b.get("input").and_then(|i| i.get("command")).and_then(Value::as_str) {
                if mentions_hc_send(c) {
                    cmds.push(c.to_string());
                }
            }
        }
    }
    cmds
}

pub fn child_done(env: &Env, stdin: &str) {
    if env.get("HERDR_NO_CHILD_ALERT").is_some() {
        return;
    }
    let Some(tid) = terminal_id(env) else { return };
    let Some(Value::Object(input)) = parse_json(stdin) else { return };
    if input.get("hook_event_name").and_then(Value::as_str) != Some("Stop") {
        return;
    }
    // Pending work, or a payload without the arrays (Claude Code changed): stay quiet.
    let (Some(bt), Some(sc)) =
        (input.get("background_tasks").and_then(Value::as_array), input.get("session_crons").and_then(Value::as_array))
    else {
        return;
    };
    if !bt.is_empty() || !sc.is_empty() {
        return;
    }
    let reported = |who: &[&str]| sent_to(&turn_commands(input.get("transcript_path")), who);
    let Some(target) = alert_target(env, &tid, &reported) else { return };
    if let Some(pid) = input.get("prompt_id").and_then(Value::as_str).filter(|s| !s.is_empty()) {
        if !claim_once(env, &format!("claude:{tid}"), pid) {
            return;
        }
    }
    deliver(env, &target.parent, &target.msg, false);
}
