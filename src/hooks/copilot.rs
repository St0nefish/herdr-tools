// hooks/copilot.rs: the herdr hooks for GitHub Copilot CLI: `herdr-tools hook copilot <event>`.
//
// Copilot's agentStop payload carries no inventory of background work (Claude Code's Stop does), so this keeps a
// ledger per hc terminal from the events that start and end work, and writes the same `bg` label the Claude plugin
// writes (contract: plugins/herdr/README.md) when the main agent stops or when work ends while it is idle:
//   postToolUse bash|powershell, toolArgs.mode "async"   -> add shell <shellId> (id read from the tool result)
//   notification shell_completed|shell_detached_completed -> remove that shell ("(shellId: N)" in the message)
//   postToolUse stop_bash|stop_powershell|stop_agent      -> remove toolArgs.shellId / the agent id
//   subagentStart / subagentStop                          -> add / remove agent <agentId> (and its own shells)
//   postToolUseFailure task                               -> a failed subagent sends no stop: remove the newest one
//   agentStop (main agent only)                           -> write the label; if nothing is left, alert the parent
//   sessionStart / sessionEnd                             -> reset / remove label and ledger
// Entries older than HERDR_COPILOT_TTL_H (6) hours are dropped (a shell killed without a notification leaks till then).
// A subagent's own turns arrive as agentStop/userPromptSubmitted with its agentId as sessionId: ignored.
//
// Copilot hooks block the session, so this stays fast: one lock, one `hc label`; the parent alert (several hc calls
// and an `hc send` that can wait a minute) runs in a detached `herdr-tools hook copilot alert <key>`.
// Never fails the session: exit 0, no output. Env: HC_TERMINAL_ID (required), HERDR_BG_HC, HERDR_NO_CHILD_ALERT=1,
// HERDR_BG_SHOW_COMMAND=1, HERDR_COPILOT_TTL_H, HERDR_COPILOT_CAPTURE=<file> (append every payload: debugging only,
// payloads hold prompts and tool output), HERDR_CHILD_DONE_SYNC=1 and HERDR_BG_NOW_MS (tests).
use serde_json::{json, Value};
use std::path::PathBuf;

use crate::alert::{alert_target, claim_once, deliver, mentions_hc_send, sent_to, set_drift};
use crate::env::Env;
use crate::fsx::{read_json, with_lock, write_json_atomic};
use crate::label::build_bg;
use crate::paths::tools_paths;
use crate::proc::{hc, hc_program, self_exe, spawn_detached};
use crate::util::{
    as_num, clip, coalesce, js_keys, js_number_str, js_string, now_ms, num_value, parse_json, real_now_ms, to_json,
    truthy, Obj, LABEL_MAX,
};

use super::terminal_id;

const MAX_SENDS: usize = 20;
/// How much of the end of Copilot's events.jsonl is read to find the last assistant message.
const TAIL_BYTES: u64 = 8 << 20;

/// The child's final reply from a Copilot `events.jsonl` (one `{type, data}` object per line): the last
/// `assistant.message` with `data.phase == "final_answer"`, else the last `assistant.message` of any phase. Empty when
/// the file is missing, unreadable or holds no such message.
pub fn last_assistant_text(path: &str) -> String {
    use std::io::{Read, Seek, SeekFrom};
    let Ok(mut f) = std::fs::File::open(path) else { return String::new() };
    let size = f.metadata().map(|m| m.len()).unwrap_or(0);
    let start = size.saturating_sub(TAIL_BYTES);
    let mut buf = Vec::new();
    if f.seek(SeekFrom::Start(start)).is_err() || f.read_to_end(&mut buf).is_err() {
        return String::new();
    }
    let mut text = String::from_utf8_lossy(&buf).into_owned();
    if start > 0 {
        text = text.find('\n').map(|i| text[i + 1..].to_string()).unwrap_or_default();
    }
    let (mut fin, mut any) = (String::new(), String::new());
    for o in text.split('\n').filter_map(parse_json) {
        match o.get("type").and_then(Value::as_str) {
            // A new user message starts a new turn: an answer seen before it belongs to an earlier turn.
            Some("user.message") => {
                fin.clear();
                any.clear();
                continue;
            }
            Some("assistant.message") => {}
            _ => continue,
        }
        let Some(d) = o.get("data") else { continue };
        let Some(c) = d.get("content").and_then(Value::as_str).filter(|c| !c.trim().is_empty()) else { continue };
        any = c.to_string();
        if d.get("phase").and_then(Value::as_str) == Some("final_answer") {
            fin = c.to_string();
        }
    }
    if fin.is_empty() {
        any
    } else {
        fin
    }
}

fn ledger_file(env: &Env, tid: &str) -> PathBuf {
    let dir = env.get("COPILOT_PLUGIN_DATA").map(str::to_string).unwrap_or_else(|| tools_paths(env).copilot);
    let safe: String =
        tid.chars().map(|c| if c.is_ascii_alphanumeric() || c == '_' || c == '-' { c } else { '_' }).collect();
    PathBuf::from(dir).join(format!("ledger-{safe}.json"))
}

/// Ledgers of terminals that never sent sessionEnd (Copilot killed, machine off) are dropped after a week, so the
/// folder does not collect one file per terminal for ever. Runs on sessionStart, once per session.
fn prune_ledgers(dir: &std::path::Path, keep: &std::path::Path) {
    let week = std::time::Duration::from_secs(7 * 86_400);
    for e in std::fs::read_dir(dir).into_iter().flatten().flatten() {
        let n = e.file_name().to_string_lossy().into_owned();
        let ours = n.starts_with("ledger-") && (n.ends_with(".json") || n.ends_with(".tmp"));
        let old = e.metadata().and_then(|m| m.modified()).ok().and_then(|t| t.elapsed().ok()).is_some_and(|a| a > week);
        if ours && old && e.path() != keep && e.file_type().is_ok_and(|t| t.is_file()) {
            let _ = std::fs::remove_file(e.path());
        }
    }
}

fn fresh(main: Value) -> Obj {
    let v = json!({"v": 1, "main": main, "turn": 0, "idle": false, "at": 0, "sends": [], "shells": {}, "agents": {}, "subs": []});
    v.as_object().cloned().unwrap_or_default()
}

fn load(env: &Env, tid: &str) -> Obj {
    let Some(Value::Object(mut l)) = read_json(ledger_file(env, tid)) else { return fresh(Value::Null) };
    if l.get("v") != Some(&json!(1)) {
        return fresh(Value::Null);
    }
    for k in ["shells", "agents"] {
        if !l.get(k).is_some_and(Value::is_object) {
            l.insert(k.into(), json!({}));
        }
    }
    for k in ["sends", "subs"] {
        if !l.get(k).is_some_and(Value::is_array) {
            l.insert(k.into(), json!([]));
        }
    }
    l
}

fn map<'a>(l: &'a Obj, k: &str) -> &'a Obj {
    static EMPTY: std::sync::OnceLock<Obj> = std::sync::OnceLock::new();
    l.get(k).and_then(Value::as_object).unwrap_or_else(|| EMPTY.get_or_init(Obj::new))
}

fn map_mut<'a>(l: &'a mut Obj, k: &str) -> &'a mut Obj {
    if !l.get(k).is_some_and(Value::is_object) {
        l.insert(k.into(), json!({}));
    }
    l.get_mut(k).and_then(Value::as_object_mut).expect("object")
}

fn arr<'a>(l: &'a Obj, k: &str) -> Vec<&'a Value> {
    l.get(k).and_then(Value::as_array).map(|a| a.iter().collect()).unwrap_or_default()
}

fn obj_args(a: Option<&Value>) -> Obj {
    match a {
        Some(Value::Object(o)) => o.clone(),
        Some(Value::String(s)) => match parse_json(s) {
            Some(Value::Object(o)) => o,
            _ => Obj::new(),
        },
        _ => Obj::new(),
    }
}

/// toolResult arrives as a JSON string ({"resultType":..,"textResultForLlm":..}) in Copilot 1.0.124; an object too.
fn result_text(r: Option<&Value>) -> String {
    let parsed;
    let o = match r {
        Some(Value::String(s)) => {
            parsed = parse_json(s).unwrap_or_else(|| Value::String(s.clone()));
            &parsed
        }
        Some(v) => v,
        None => return String::new(),
    };
    match o {
        Value::Object(m) => coalesce(&[m.get("textResultForLlm"), m.get("text")]).map(js_string).unwrap_or_default(),
        Value::String(s) => s.clone(),
        _ => String::new(),
    }
}

/// The id after the first "shellId:" that has one (`/shellId:\s*([A-Za-z0-9_-]+)/`).
pub fn shell_id_in(s: &str) -> Option<String> {
    let mut i = 0;
    while let Some(off) = s[i..].find("shellId:") {
        let mut j = i + off + "shellId:".len();
        while let Some(c) = s[j..].chars().next().filter(|c| c.is_whitespace()) {
            j += c.len_utf8();
        }
        let id: String = s[j..].chars().take_while(|c| c.is_ascii_alphanumeric() || *c == '_' || *c == '-').collect();
        if !id.is_empty() {
            return Some(id);
        }
        i += off + 1;
    }
    None
}

fn desc_of(env: &Env, args: &Obj, fallback: &str) -> String {
    if let Some(d) = args.get("description").and_then(Value::as_str).filter(|s| !s.is_empty()) {
        return clip(d, 120);
    }
    if env.is("HERDR_BG_SHOW_COMMAND", "1") {
        if let Some(c) = args.get("command").and_then(Value::as_str) {
            return clip(c, 120);
        }
    }
    fallback.to_string()
}

fn since_of(e: &Value) -> f64 {
    as_num(e.get("since")).unwrap_or(f64::NAN)
}

/// The label value for a ledger.
pub fn label_value(l: &Obj, now: f64) -> String {
    let mut tasks: Vec<(f64, Value)> = Vec::new();
    let shells = map(l, "shells");
    for id in js_keys(shells) {
        let s = &shells[&id];
        let desc = s.get("desc").filter(|d| truthy(Some(d))).cloned().unwrap_or(json!("background shell"));
        let since = s.get("since").cloned().unwrap_or(Value::Null);
        tasks.push((since_of(s), json!({"id": format!("shell-{id}"), "type": "shell", "desc": desc, "since": since})));
    }
    let agents = map(l, "agents");
    for id in js_keys(agents) {
        let a = &agents[&id];
        let ty = a.get("type").filter(|t| truthy(Some(t)));
        let desc = a.get("desc").filter(|d| truthy(Some(d))).or(ty).cloned().unwrap_or(json!("subagent"));
        let mut o = Obj::new();
        o.insert("id".into(), json!(id));
        o.insert("type".into(), json!("subagent"));
        o.insert("desc".into(), desc);
        if let Some(t) = ty {
            o.insert("agent_type".into(), t.clone());
        }
        o.insert("since".into(), a.get("since").cloned().unwrap_or(Value::Null));
        tasks.push((since_of(a), Value::Object(o)));
    }
    tasks.sort_by(|x, y| (x.0 - y.0).partial_cmp(&0.0).unwrap_or(std::cmp::Ordering::Equal));
    let tasks: Vec<Value> = tasks.into_iter().map(|t| t.1).collect();
    let at = as_num(l.get("at")).filter(|a| *a != 0.0 && !a.is_nan()).unwrap_or(0.0);
    build_bg(&tasks, &[], at, now, LABEL_MAX)
}

fn empty(l: &Obj) -> bool {
    map(l, "shells").is_empty() && map(l, "agents").is_empty()
}

/// Payload keys only a subagent's events carry.
const SUB_KEYS: [&str; 4] = ["agentId", "parentAgentId", "agent_id", "parent_agent_id"];

/// Is this payload from a subagent rather than the main agent?
fn from_subagent(l: &Obj, p: &Obj) -> bool {
    if SUB_KEYS.iter().any(|k| truthy(p.get(*k))) {
        return true;
    }
    match p.get("sessionId").and_then(Value::as_str) {
        Some(sid) => map(l, "agents").contains_key(sid) || arr(l, "subs").iter().any(|x| x.as_str() == Some(sid)),
        None => false,
    }
}

fn turn_key(l: &Obj) -> String {
    let main = match l.get("main") {
        None | Some(Value::Null) => String::new(),
        Some(v) => js_string(v),
    };
    let turn = l.get("turn").map(js_string).unwrap_or_else(|| "undefined".into());
    format!("{main}:{turn}")
}

fn drift(event: &str, missing: &str, note: &str) -> Value {
    json!({"at": real_now_ms() as i64, "event": event, "missing": [missing], "note": note})
}

fn handle(env: &Env, event: &str, p: &Obj, tid: &str) {
    let now = now_ms(env);
    let ttl_h = env.raw("HERDR_COPILOT_TTL_H").map(js_number_str).filter(|n| *n > 0.0).unwrap_or(6.0);
    let ttl = ttl_h * 3_600_000.0;
    let file = ledger_file(env, tid);
    let mut alert_key: Option<String> = None;
    let mut drift_info: Option<Value> = None;

    // Copilot kills a hook after its timeoutSec (5): wait for the lock at most 2.5 s.
    with_lock(env, &format!("copilot-{tid}"), 2500, 8000, || {
        let mut l = load(env, tid);
        let mut label = false;
        let mut clear = false;
        let sub = from_subagent(&l, p);
        let sid = p.get("sessionId").and_then(Value::as_str).map(str::to_string);
        let main_v = l.get("main").cloned();
        let is_main = !sub
            && (main_v == Some(Value::Null)
                || sid.is_none()
                || sid.as_ref().is_some_and(|s| main_v.as_ref().and_then(Value::as_str) == Some(s.as_str())));
        let sid_v = sid.clone().map(Value::String).unwrap_or(Value::Null);
        let idle = |l: &Obj| truthy(l.get("idle"));

        match event {
            "sessionStart" => {
                if !sub {
                    l = fresh(sid_v.clone());
                    clear = true;
                    if let Some(dir) = file.parent() {
                        prune_ledgers(dir, &file);
                    }
                }
            }
            "userPromptSubmitted" => {
                if is_main {
                    if l.get("main") == Some(&Value::Null) {
                        l.insert("main".into(), sid_v.clone());
                    }
                    let t = as_num(l.get("turn")).unwrap_or(f64::NAN) + 1.0;
                    l.insert("turn".into(), num_value(t));
                    l.insert("sends".into(), json!([]));
                    l.insert("idle".into(), json!(false));
                }
            }
            "postToolUse" | "postToolUseFailure" => {
                let tool = p.get("toolName").map(js_string).unwrap_or_default();
                let args = obj_args(p.get("toolArgs"));
                if tool == "bash" || tool == "powershell" {
                    if let Some(c) = args.get("command").and_then(Value::as_str) {
                        let sends = l.get("sends").and_then(Value::as_array).map(Vec::len).unwrap_or(0);
                        if mentions_hc_send(c) && sends < MAX_SENDS {
                            let c: String = c.chars().take(2000).collect();
                            if let Some(Value::Array(a)) = l.get_mut("sends") {
                                a.push(json!(c));
                            }
                        }
                    }
                    if event == "postToolUse" && args.get("mode").and_then(Value::as_str) == Some("async") {
                        match shell_id_in(&result_text(p.get("toolResult"))) {
                            Some(id) => {
                                let owner = coalesce(&[p.get("agentId"), p.get("agent_id")])
                                    .filter(|v| v.is_string())
                                    .cloned()
                                    .unwrap_or(Value::Null);
                                let detach = truthy(args.get("detach"));
                                let desc =
                                    desc_of(env, &args, if detach { "detached shell" } else { "background shell" });
                                map_mut(&mut l, "shells").insert(
                                    id,
                                    json!({"since": num_value(now), "detach": detach, "owner": owner, "desc": desc}),
                                );
                                if idle(&l) {
                                    label = true;
                                }
                            }
                            None => {
                                drift_info = Some(drift(
                                    event,
                                    "shellId in toolResult",
                                    "Copilot async shell result has no shellId",
                                ))
                            }
                        }
                    }
                } else if tool == "stop_bash" || tool == "stop_powershell" {
                    if let Some(id) = coalesce(&[args.get("shellId"), args.get("shell_id")]).map(js_string) {
                        if map_mut(&mut l, "shells").shift_remove(&id).is_some() && idle(&l) {
                            label = true;
                        }
                    }
                } else if tool == "stop_agent" {
                    let id = coalesce(&[args.get("agent_id"), args.get("agentId"), args.get("id")]);
                    if let Some(id) = id.and_then(Value::as_str) {
                        if map_mut(&mut l, "agents").shift_remove(id).is_some() && idle(&l) {
                            label = true;
                        }
                    }
                } else if tool == "task" && event == "postToolUseFailure" {
                    // A subagent that failed sends no subagentStop. Its id is not in this payload: drop the newest.
                    let agents = map(&l, "agents");
                    let mut newest: Option<(String, f64)> = None;
                    for k in js_keys(agents) {
                        let s = since_of(&agents[&k]);
                        if newest.as_ref().is_none_or(|(_, n)| s > *n) {
                            newest = Some((k, s));
                        }
                    }
                    if let Some((k, _)) = newest {
                        map_mut(&mut l, "agents").shift_remove(&k);
                        if idle(&l) {
                            label = true;
                        }
                    }
                }
            }
            "notification" => {
                let ty = notification_type(p);
                let mid = ty.strip_prefix("shell_").and_then(|r| r.strip_suffix("completed"));
                if mid.is_some_and(|m| !m.contains(['\n', '\r', '\u{2028}', '\u{2029}'])) {
                    let msg = p.get("message").filter(|v| !v.is_null()).map(js_string).unwrap_or_default();
                    match shell_id_in(&msg) {
                        Some(id) => {
                            map_mut(&mut l, "shells").shift_remove(&id);
                            if idle(&l) {
                                label = true;
                            }
                        }
                        None => {
                            drift_info = Some(drift(
                                event,
                                "shellId in message",
                                &format!("Copilot {ty} notification has no shellId"),
                            ))
                        }
                    }
                }
            }
            "subagentStart" => {
                let id =
                    coalesce(&[p.get("agentId"), p.get("agent_id")]).and_then(Value::as_str).filter(|s| !s.is_empty());
                if let Some(id) = id.map(str::to_string) {
                    let ty = coalesce(&[p.get("agentType"), p.get("agent_type")]).and_then(Value::as_str).unwrap_or("");
                    let desc = ["agentDescription", "description", "agentName", "agentDisplayName"]
                        .iter()
                        .find_map(|k| p.get(*k).and_then(Value::as_str).filter(|s| !s.is_empty()))
                        .map(|d| clip(d, 120))
                        .unwrap_or_default();
                    map_mut(&mut l, "agents")
                        .insert(id.clone(), json!({"since": num_value(now), "type": ty, "desc": desc}));
                    let mut subs: Vec<Value> =
                        arr(&l, "subs").into_iter().filter(|x| x.as_str() != Some(&id)).cloned().collect();
                    subs.push(json!(id));
                    let skip = subs.len().saturating_sub(50);
                    l.insert("subs".into(), Value::Array(subs.split_off(skip)));
                }
            }
            "subagentStop" => {
                let id = coalesce(&[p.get("agentId"), p.get("agent_id")]).and_then(Value::as_str).map(str::to_string);
                if let Some(id) = &id {
                    if map_mut(&mut l, "agents").shift_remove(id).is_some() && idle(&l) {
                        label = true;
                    }
                    // A finished subagent's own async shells: no completion notification is promised for them. Drop
                    // them rather than hold the parent alert until the TTL.
                    let owned: Vec<String> = map(&l, "shells")
                        .iter()
                        .filter(|(_, e)| e.get("owner").and_then(Value::as_str) == Some(id))
                        .map(|(k, _)| k.clone())
                        .collect();
                    for k in owned {
                        map_mut(&mut l, "shells").shift_remove(&k);
                        if idle(&l) {
                            label = true;
                        }
                    }
                }
            }
            "agentStop" => {
                if is_main {
                    if l.get("main") == Some(&Value::Null) {
                        l.insert("main".into(), sid_v.clone());
                    }
                    l.insert("idle".into(), json!(true));
                    l.insert("at".into(), num_value(now));
                    let tp = p.get("transcriptPath").and_then(Value::as_str).unwrap_or("");
                    l.insert("transcript".into(), json!(tp));
                    label = true;
                }
            }
            "sessionEnd" => {
                if is_main {
                    let _ = std::fs::remove_file(&file);
                    hc(env, &["label", tid, "bg="], 2000);
                }
                return;
            }
            _ => return,
        }

        // Leaked entries (a shell killed without a notification, a subagent that never stopped).
        for k in ["shells", "agents"] {
            let stale: Vec<String> = map(&l, k)
                .iter()
                .filter(|(_, e)| !e.is_object() || !as_num(e.get("since")).is_some_and(|s| now - s <= ttl))
                .map(|(id, _)| id.clone())
                .collect();
            for id in stale {
                map_mut(&mut l, k).shift_remove(&id);
                if idle(&l) {
                    label = true;
                }
            }
        }
        let _ = write_json_atomic(&file, &Value::Object(l.clone()));
        if clear {
            hc(env, &["label", tid, "bg="], 2000);
        } else if label {
            hc(env, &["label", tid, &format!("bg={}", label_value(&l, now))], 2000);
        }
        if event == "agentStop" && empty(&l) {
            alert_key = Some(turn_key(&l));
        }
    });

    if let Some(d) = drift_info {
        set_drift(env, "copilot", Some(d));
    }
    if let Some(key) = alert_key {
        if env.get("HERDR_NO_CHILD_ALERT").is_none() {
            if env.get("HERDR_CHILD_DONE_SYNC").is_some() {
                alert(env, tid, &key);
            } else if let Some(me) = self_exe() {
                spawn_detached(&me, &["hook".into(), "copilot".into(), "alert".into(), key]);
            }
        }
    }
}

/// `last_assistant_text`, retried for a moment: Copilot writes its transcript in batches, after the agentStop hook has
/// returned, so the detached alert can start before the final message is on disk (seen live with Copilot 1.0.129).
fn last_assistant_text_waiting(env: &Env, path: &str) -> String {
    let tries = if env.get("HERDR_CHILD_DONE_SYNC").is_some() { 3 } else { 40 };
    for i in 0..tries {
        let t = last_assistant_text(path);
        if !t.is_empty() || !std::path::Path::new(path).exists() {
            return t;
        }
        if i + 1 < tries {
            std::thread::sleep(std::time::Duration::from_millis(100));
        }
    }
    String::new()
}

/// The parent alert, run detached: only if the turn that stopped is still the latest and nothing started since.
fn alert(env: &Env, tid: &str, key: &str) {
    let l = load(env, tid);
    if !truthy(l.get("idle")) || !empty(&l) || turn_key(&l) != key {
        return;
    }
    let sends: Vec<String> = arr(&l, "sends").into_iter().map(js_string).collect();
    let reported = |who: &[&str]| sent_to(&sends, who);
    let last = match l.get("transcript").and_then(Value::as_str) {
        Some(t) if !t.is_empty() => last_assistant_text_waiting(env, t),
        _ => String::new(),
    };
    let Some(target) = alert_target(env, tid, &last, &reported) else { return };
    if !claim_once(env, &format!("copilot:{tid}"), key) {
        return;
    }
    deliver(env, &target.parent, &target.msg, true);
}

/// `herdr-tools hook copilot <event>` (stdin: the payload), or `... alert <key>` (the detached worker).
pub fn run(env: &Env, event: &str, extra: Option<&str>, read_stdin: impl FnOnce() -> String) {
    if event == "alert" {
        if let Some(tid) = terminal_id(env) {
            alert(env, &tid, extra.unwrap_or(""));
        }
        return;
    }
    let raw = read_stdin();
    let tid = env.get("HC_TERMINAL_ID");
    if let Some(cap) = env.get("HERDR_COPILOT_CAPTURE") {
        let info = json!({
            "tid": tid, "hc": hc_program(env).is_some(),
            "root": env.raw("COPILOT_PLUGIN_ROOT"), "data": env.raw("COPILOT_PLUGIN_DATA"),
        });
        let payload = parse_json(&raw).unwrap_or_else(|| json!(raw));
        let line = json!({"event": event, "at": real_now_ms() as i64, "info": info, "payload": payload});
        append_private(cap, &format!("{}\n", to_json(&line)));
    }
    let Some(tid) = terminal_id(env) else { return };
    let payload = parse_json(&raw);
    // sessionStart output first, before the slow ledger work (lock wait, hc) can eat the hook's 5 s: Copilot consumes
    // only `additionalContext` (docs.github.com hooks-configuration). The main session only (a subagent's start
    // carries an agent id); an unreadable payload is a main session, like the Claude hook that ignores stdin.
    if event == "sessionStart" {
        let sub =
            payload.as_ref().and_then(Value::as_object).is_some_and(|p| SUB_KEYS.iter().any(|k| truthy(p.get(*k))));
        if !sub {
            crate::util::out(&json!({"additionalContext": super::session_context(&tid, "agent")}).to_string());
        }
    }
    let Some(Value::Object(p)) = payload else { return };
    // `permissionRequest` fires before Copilot's rules engine runs (docs.github.com hooks-configuration), so it also
    // fires for a command `--allow-tool` pre-allows: no alert from it. The `notification` of type `permission_prompt`
    // is emitted only when a person is really asked (captured live, Copilot 1.0.129: 5 ms after the permissionRequest
    // of a command that needed approval, absent for a pre-allowed one).
    let prompt = event == "notification" && notification_type(&p) == "permission_prompt";
    if prompt || event == "preToolUse" {
        if env.get("HERDR_NO_CHILD_ALERT").is_none() {
            if let Some(ask) = blocked_ask(event, &p) {
                crate::hooks::claude::send_blocked(env, &tid, &ask);
            }
        }
        return;
    }
    handle(env, event, &p, &tid);
}

/// The `notification_type` of a notification payload (either spelling), empty when absent.
fn notification_type(p: &Obj) -> String {
    coalesce(&[p.get("notification_type"), p.get("notificationType")]).map(js_string).unwrap_or_default()
}

/// What a blocked Copilot child asks a person: a permission prompt (`notification` of type `permission_prompt`: message,
/// e.g. "Run command: touch /tmp/x"), or the
/// ask_user question form (`preToolUse` for the ask_user tool: toolArgs.message and a schema whose properties may
/// carry an `enum` of choices). None for any other tool.
fn blocked_ask(event: &str, p: &Obj) -> Option<String> {
    use crate::hooks::claude::{quoted, SUMMARY_MAX};
    use crate::util::flat;
    let tool = p.get("toolName").and_then(Value::as_str).unwrap_or("");
    match event {
        "notification" => {
            let msg = flat(p.get("message").and_then(Value::as_str).unwrap_or(""), SUMMARY_MAX);
            let msg = msg.trim_end_matches('.');
            Some(if msg.is_empty() {
                "it asks permission".into()
            } else {
                format!("it asks permission: {}", quoted(msg, SUMMARY_MAX))
            })
        }
        "preToolUse" if tool == "ask_user" => {
            let args = p.get("toolArgs")?;
            let q = quoted(args.get("message").and_then(Value::as_str)?, SUMMARY_MAX);
            let choices: Vec<String> = args
                .get("requestedSchema")
                .and_then(|s| s.get("properties"))
                .and_then(Value::as_object)
                .and_then(|props| props.values().find_map(|v| v.get("enum").and_then(Value::as_array)))
                .map(|e| e.iter().filter_map(Value::as_str).map(|l| flat(l, 80).replace('"', "'")).collect())
                .unwrap_or_default();
            let mut s = format!("it asks: {q}");
            if !choices.is_empty() {
                s.push_str(&format!(" Options: {}", choices.join(" | ")));
            }
            Some(s.trim_end_matches('.').to_string())
        }
        _ => None,
    }
}

fn append_private(file: &str, text: &str) {
    use std::io::Write;
    let mut o = std::fs::OpenOptions::new();
    o.append(true).create(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        o.mode(0o600);
    }
    if let Ok(mut f) = o.open(file) {
        let _ = f.write_all(text.as_bytes());
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn shell_ids() {
        assert_eq!(shell_id_in("<command started in background with shellId: 0>").as_deref(), Some("0"));
        assert_eq!(shell_id_in("Shell command \"x\" (shellId: 5) has completed").as_deref(), Some("5"));
        assert_eq!(shell_id_in("shellId: !! then shellId:x-1").as_deref(), Some("x-1"));
        assert_eq!(shell_id_in("started"), None);
    }

    #[test]
    fn labels_order_by_since_and_keep_js_key_order_on_ties() {
        let l: Obj = serde_json::from_str(
            r#"{"v":1,"at":5,"shells":{"b":{"since":3,"desc":""},"10":{"since":2},"2":{"since":2,"desc":"two"}},
                "agents":{"a1":{"since":1,"type":"explore","desc":""}}}"#,
        )
        .unwrap();
        let v: Value = serde_json::from_str(&label_value(&l, 9.0)).unwrap();
        let ids: Vec<&str> = v["tasks"].as_array().unwrap().iter().map(|t| t["id"].as_str().unwrap()).collect();
        assert_eq!(ids, ["a1", "shell-2", "shell-10", "shell-b"]);
        assert_eq!(v["tasks"][0]["desc"], "explore");
        assert_eq!(v["tasks"][0]["agent_type"], "explore");
        assert_eq!(v["tasks"][3]["desc"], "background shell");
        assert_eq!(v["at"], 5);
        assert_eq!(v["w"], 9);
    }
}
