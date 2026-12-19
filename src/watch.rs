// watch.rs: the stuck-session watcher: poke sessions whose background work has run suspiciously long.
//
// Reads the `bg` label (written by the herdr hooks and the pi extension) from every live hc terminal. A terminal with
// a task older than HERDR_STUCK_AFTER_MIN gets a prompt typed into it asking it to check that work (a hung monitor, a
// shell in an infinite loop) and stop it if stuck. Pokes repeat every HERDR_STUCK_EVERY_MIN, at most
// HERDR_STUCK_MAX_POKES times; then it escalates once: a message to the parent terminal, a `stuck` label (for
// sidebars) and a desktop notification. It never types into a terminal that is blocked, in a real turn, or not an
// agent (a plain shell would run the text).
//
// Usage: herdr-tools watch run|once|start|stop|restart|status|config
//   run      loop forever (what `start` runs inside an hc terminal)     once   one pass (cron, tests)
//   start    run `herdr-tools watch run` in a hidden hc terminal named stuck-watch (idempotent; replaces a watcher
//            of the bash or Node versions of this repo)                 stop   kill and remove that terminal
//   restart  stop + start      status  is it running (exit 1 if not)    config  print the effective settings as JSON
//
// Settings (env wins; else the config file <config dir>/herdr-tools/stuck.env, KEY=VALUE lines, parsed, never run):
//   HERDR_STUCK_AFTER_MIN=30 HERDR_STUCK_EVERY_MIN=30 HERDR_STUCK_MAX_POKES=3 HERDR_STUCK_POLL_S=60 (at least 5)
//   HERDR_STUCK_SCOPE=children|all  HERDR_STUCK_ONLY=t7,t9  HERDR_STUCK_INTERRUPT=1 (hc interrupt a stuck pi run)
//   HERDR_STUCK_NOTIFY_CMD=auto|none|toast|<program>  HERDR_STUCK_NOTIFY_TEXT=1 (task text in the notification)
//   HERDR_STUCK_STATE=<state dir>/herdr-tools/stuck.json   HERDR_STUCK_CONF (config file path)
//   HERDR_BG_HC=hc  HERDR_BG_NOW_MS (tests)
// Opt a terminal out with the label herdr.nopoke=1 (hc label <t> herdr.nopoke=1).
use serde_json::{json, Value};
use std::collections::HashSet;

use crate::env::{Env, Platform};
use crate::fsx::{read_json, write_json_atomic};
use crate::paths::{home, tools_paths};
use crate::proc::{hc, hc_json, resolve_program, run, self_exe, which};
use crate::util::{as_num, clock_hms, js_number, now_ms, num_str, parse_json, safe_addr, to_json, truthy, Obj};

pub const NAME: &str = "stuck-watch";
const USAGE: &str = "usage: herdr-tools watch run|once|start|stop|restart|status|config
  start    run the watcher in a hidden hc terminal named stuck-watch    stop     kill and remove it
  restart  stop, then start (after replacing the binary)                status   exit 0 running, 1 not
  once     one pass, then exit      run   loop (what start runs)        config   the effective settings as JSON
Settings: HERDR_STUCK_* in the environment or the stuck.env file that `config` names (plugins/herdr/README.md).";
const KEYS: [&str; 10] = [
    "HERDR_STUCK_AFTER_MIN",
    "HERDR_STUCK_EVERY_MIN",
    "HERDR_STUCK_MAX_POKES",
    "HERDR_STUCK_POLL_S",
    "HERDR_STUCK_SCOPE",
    "HERDR_STUCK_ONLY",
    "HERDR_STUCK_NOTIFY_CMD",
    "HERDR_STUCK_NOTIFY_TEXT",
    "HERDR_STUCK_STATE",
    "HERDR_STUCK_INTERRUPT",
];
const SEND_MS: u64 = 75000; // a hung `hc send` is killed after this; the poke is then not counted
const CALL_MS: u64 = 20000;

/// Where the output goes: stdout for the CLI, a buffer for the installer and doctor.
pub trait Out {
    fn line(&mut self, s: &str);
    fn err(&mut self, s: &str) {
        self.line(s);
    }
}

pub struct Stdout;
impl Out for Stdout {
    fn line(&mut self, s: &str) {
        use std::io::Write;
        let _ = writeln!(std::io::stdout(), "{s}");
    }
    fn err(&mut self, s: &str) {
        crate::util::err(s);
    }
}

#[derive(Default)]
pub struct Buf(pub Vec<String>);
impl Out for Buf {
    fn line(&mut self, s: &str) {
        self.0.push(s.to_string());
    }
}

pub struct Conf {
    pub env: Env,
    pub errors: Vec<String>,
    pub found: bool,
}

/// The config file: KEY=VALUE, `#` comments, optional double quotes. Only KEYS are read; the environment wins.
pub fn load_conf(file: &str, env: &Env) -> Conf {
    let mut out = env.clone();
    let mut errors = Vec::new();
    let Ok(text) = std::fs::read_to_string(file) else { return Conf { env: out, errors, found: false } };
    let lines: Vec<&str> =
        crate::util::strip_bom(&text).split('\n').map(|l| l.strip_suffix('\r').unwrap_or(l)).collect();
    for (i, line) in lines.iter().enumerate() {
        let Some(eq) = line.find('=') else {
            let t = line.trim();
            if !t.is_empty() && !t.starts_with('#') {
                errors.push(format!("line {}: no '='", i + 1));
            }
            continue;
        };
        let k: String = line[..eq].chars().filter(|c| !c.is_whitespace()).collect();
        if k.starts_with('#') {
            continue;
        }
        let mut v = line[eq + 1..].split('#').next().unwrap_or("").trim().to_string();
        if v.len() >= 2 && v.starts_with('"') && v.ends_with('"') {
            v = v[1..v.len() - 1].to_string();
        }
        if !KEYS.contains(&k.as_str()) {
            errors.push(format!("line {}: {k} is not a setting (ignored)", i + 1));
            continue;
        }
        if out.get(&k).is_none() {
            out.set(&k, &v);
        }
    }
    Conf { env: out, errors, found: true }
}

/// Whole numbers only (up to 9 digits), else the default.
fn int(v: Option<&str>, d: u64) -> u64 {
    match v {
        Some(s) if !s.is_empty() && s.len() <= 9 && s.bytes().all(|b| b.is_ascii_digit()) => s.parse().unwrap_or(d),
        _ => d,
    }
}

pub struct Settings {
    pub env: Env,
    pub conf: String,
    pub conf_found: bool,
    pub conf_errors: Vec<String>,
    pub after_min: u64,
    pub every_min: u64,
    pub max_pokes: u64,
    pub poll_s: u64,
    pub scope: String,
    pub only: Vec<String>,
    pub interrupt: bool,
    pub notify: String,
    pub notify_text: bool,
    pub state: String,
}

pub fn settings(base: &Env) -> Settings {
    let paths = tools_paths(base);
    let conf_file = base.get("HERDR_STUCK_CONF").map(str::to_string).unwrap_or(paths.stuck_conf);
    let c = load_conf(&conf_file, base);
    let e = c.env;
    let g = |k: &str| e.get(k).map(str::to_string);
    Settings {
        conf: conf_file,
        conf_found: c.found,
        conf_errors: c.errors,
        after_min: int(e.raw("HERDR_STUCK_AFTER_MIN"), 30),
        every_min: int(e.raw("HERDR_STUCK_EVERY_MIN"), 30),
        max_pokes: int(e.raw("HERDR_STUCK_MAX_POKES"), 3),
        poll_s: int(e.raw("HERDR_STUCK_POLL_S"), 60).max(5),
        scope: if e.is("HERDR_STUCK_SCOPE", "all") { "all".into() } else { "children".into() },
        only: g("HERDR_STUCK_ONLY")
            .unwrap_or_default()
            .split(',')
            .map(|s| s.trim().to_string())
            .filter(|s| !s.is_empty())
            .collect(),
        interrupt: e.is("HERDR_STUCK_INTERRUPT", "1"),
        notify: g("HERDR_STUCK_NOTIFY_CMD").unwrap_or_else(|| "auto".into()),
        notify_text: e.is("HERDR_STUCK_NOTIFY_TEXT", "1"),
        state: g("HERDR_STUCK_STATE").unwrap_or(paths.stuck_state),
        env: e,
    }
}

impl Settings {
    pub fn to_json(&self) -> Value {
        json!({
            "conf": self.conf, "conf_found": self.conf_found, "conf_errors": self.conf_errors,
            "after_min": self.after_min, "every_min": self.every_min, "max_pokes": self.max_pokes,
            "poll_s": self.poll_s, "scope": self.scope, "only": self.only, "interrupt": self.interrupt,
            "notify": self.notify, "notify_text": self.notify_text, "state": self.state,
            "program": self_exe(),
            "hc": which(self.env.get("HERDR_BG_HC").unwrap_or("hc"), &self.env),
        })
    }
}

fn log(out: &mut dyn Out, msg: &str) {
    out.line(&format!("{} {msg}", clock_hms()));
}

/// Text that goes into another terminal's prompt: plain characters only, bounded.
pub fn clean(s: &str, n: usize) -> String {
    s.chars().map(|c| if c.is_ascii_alphanumeric() || " ._:/@+=,()-".contains(c) { c } else { '?' }).take(n).collect()
}

struct Task {
    id: String,
    since: f64,
    ty: String,
    desc: String,
    age_ms: f64,
}

fn summarize(tasks: &[Task]) -> String {
    let head: Vec<String> = tasks
        .iter()
        .take(3)
        .map(|t| {
            format!(
                "{}: {} ({}m)",
                t.ty,
                t.desc.chars().take(40).collect::<String>(),
                num_str((t.age_ms / 60000.0).floor())
            )
        })
        .collect();
    let mut s = head.join("; ");
    if tasks.len() > 3 {
        s.push_str(&format!("; +{} more", tasks.len() - 3));
    }
    s
}

/// A finite number, floored; else 0.
fn num(v: f64) -> f64 {
    if v.is_finite() {
        v.floor()
    } else {
        0.0
    }
}

/// osascript's arguments: the text arrives as argv, never inside the AppleScript source (no quoting to get wrong).
fn osascript_args(title: &str, body: &str) -> Vec<String> {
    [
        "-e",
        "on run argv",
        "-e",
        "display notification (item 2 of argv) with title (item 1 of argv)",
        "-e",
        "end run",
        title,
        body,
    ]
    .iter()
    .map(|x| x.to_string())
    .collect()
}

/// Desktop notification. auto: notify-send (Linux), osascript (macOS), nothing on Windows; toast: a Windows toast
/// through PowerShell; none: nothing; anything else: a program run as `<program> <title> <body>`.
fn notify(s: &Settings, title: &str, body: &str) {
    let env = &s.env;
    let mode = s.notify.as_str();
    let plat = Platform::host();
    let args = |v: &[&str]| v.iter().map(|x| x.to_string()).collect::<Vec<_>>();
    if mode == "none" {
        return;
    }
    if mode == "auto" || mode == "notify-send" || mode == "osascript" {
        if plat == Platform::Mac && mode != "notify-send" {
            if let Some(osa) = resolve_program("osascript", env) {
                run(&osa, &osascript_args(title, body), false, 10000, &[]);
            }
            return;
        }
        if plat.is_windows() || mode == "osascript" {
            return;
        }
        if let Some(ns) = resolve_program("notify-send", env) {
            // `--`: GLib reads options anywhere on the line, and the body can start with `-` (task text).
            run(&ns, &args(&["--", title, body]), false, 10000, &[]);
        }
        return;
    }
    if mode == "toast" {
        if !plat.is_windows() {
            return;
        }
        let Some(ps) = resolve_program("powershell.exe", env).or_else(|| resolve_program("pwsh.exe", env)) else {
            return;
        };
        // Title and body travel in the environment, so nothing in them is parsed as PowerShell.
        let script = [
            "[Windows.UI.Notifications.ToastNotificationManager, Windows.UI.Notifications, ContentType = WindowsRuntime] > $null",
            "$t = [Windows.UI.Notifications.ToastNotificationManager]::GetTemplateContent([Windows.UI.Notifications.ToastTemplateType]::ToastText02)",
            "$n = $t.GetElementsByTagName('text'); $n.Item(0).AppendChild($t.CreateTextNode($env:HERDR_NOTIFY_TITLE)) > $null",
            "$n.Item(1).AppendChild($t.CreateTextNode($env:HERDR_NOTIFY_BODY)) > $null",
            "$id = '{1AC14E77-02E7-4E5D-B744-2EB1AE5198B7}\\WindowsPowerShell\\v1.0\\powershell.exe'",
            "[Windows.UI.Notifications.ToastNotificationManager]::CreateToastNotifier($id).Show([Windows.UI.Notifications.ToastNotification]::new($t))",
        ]
        .join("; ");
        let extra = [
            ("HERDR_NOTIFY_TITLE".to_string(), title.to_string()),
            ("HERDR_NOTIFY_BODY".to_string(), body.to_string()),
        ];
        run(&ps, &args(&["-NoProfile", "-NonInteractive", "-Command", &script]), false, 15000, &extra);
        return;
    }
    if let Some(p) = resolve_program(mode, env) {
        run(&p, &args(&[title, body]), false, 10000, &[]);
    }
}

fn is_agent(env: &Env, addr: &str) -> bool {
    hc_json(env, &["get", addr, "--json"], CALL_MS)
        .and_then(|p| p.get("status").and_then(Value::as_object).map(|s| truthy(s.get("app"))))
        .unwrap_or(false)
}

/// One pass over the live terminals.
pub fn pass(s: &Settings, out: &mut dyn Out) {
    let env = &s.env;
    let Some(Value::Object(ls)) = hc_json(env, &["ls", "--json"], CALL_MS) else { return };
    let addrs: Vec<Value> = ls
        .get("terminals")
        .and_then(Value::as_array)
        .map(|a| a.as_slice())
        .unwrap_or(&[])
        .iter()
        .filter_map(Value::as_object)
        .filter(|t| t.get("state").and_then(Value::as_str) == Some("live"))
        .filter(|t| s.scope == "all" || t.get("parent").is_some_and(|p| !p.is_null()))
        .filter(|t| {
            s.only.is_empty() || t.get("address").and_then(Value::as_str).is_some_and(|a| s.only.iter().any(|o| o == a))
        })
        .map(|t| t.get("address").cloned().unwrap_or(Value::Null))
        .collect();
    let now = now_ms(env);
    let mut state: Obj = read_json(&s.state).and_then(|v| v.as_object().cloned()).unwrap_or_default();
    let mut keep: HashSet<String> = HashSet::new();
    let after = s.after_min as f64 * 60000.0;
    let every = s.every_min as f64 * 60000.0;

    for a in addrs {
        let Some(a) = a.as_str().filter(|a| safe_addr(a)).map(str::to_string) else { continue };
        let t = hc_json(env, &["get", &a, "--json"], CALL_MS);
        // A failed read is not "the work ended": keep the record as it is (no count reset, no stuck label cleared).
        let Some(Value::Object(t)) = t else {
            if state.contains_key(&a) {
                keep.insert(a);
            }
            continue;
        };
        let Some(labels) = t.get("labels").and_then(Value::as_object) else { continue };
        if labels.contains_key("herdr.nopoke") {
            continue;
        }
        let Some(Value::Object(bg)) = labels.get("bg").and_then(Value::as_str).and_then(parse_json) else { continue };
        let tasks: Vec<Task> = bg
            .get("tasks")
            .and_then(Value::as_array)
            .map(|a| a.as_slice())
            .unwrap_or(&[])
            .iter()
            .filter_map(Value::as_object)
            .filter_map(|x| {
                let since = as_num(x.get("since"))?;
                if now - since < after {
                    return None;
                }
                Some(Task {
                    id: match x.get("id") {
                        Some(Value::String(s)) => s.clone(),
                        Some(v) => to_json(v),
                        None => "null".into(),
                    },
                    since: since.floor(),
                    ty: x
                        .get("type")
                        .filter(|v| !v.is_null())
                        .map(crate::util::js_string)
                        .unwrap_or_else(|| "task".into()),
                    desc: x.get("desc").filter(|v| !v.is_null()).map(crate::util::js_string).unwrap_or_default(),
                    age_ms: now - since,
                })
            })
            .collect();
        if tasks.is_empty() {
            continue;
        }
        keep.insert(a.clone());
        let name = clean(&t.get("name").filter(|v| !v.is_null()).map(crate::util::js_string).unwrap_or_default(), 32);
        let parent = t.get("parent").and_then(Value::as_str).unwrap_or("").to_string();
        // A task is its id plus its start: pi numbers its runs from 1 again in every new process.
        let mut ids: Vec<String> = tasks.iter().map(|x| format!("{}@{}", x.id, num_str(x.since))).collect();
        ids.sort();
        let sstate = t
            .get("status")
            .and_then(Value::as_object)
            .map(|st| st.get("state").filter(|v| !v.is_null()).map(crate::util::js_string).unwrap_or_default())
            .unwrap_or_default();
        // Only an agent at rest or working only on background work: not blocked/errored, not in a real turn (status
        // changed after the label was written), and not a plain shell (the agent exited; typed text would run).
        if !["idle", "done", "working"].contains(&sstate.as_str()) {
            continue;
        }
        if sstate == "working" && num(js_number(t.get("status_ms"))) > num(js_number(bg.get("at"))) {
            continue;
        }

        let prev: Obj = state.get(&a).and_then(Value::as_object).cloned().unwrap_or_default();
        let prev_ids: Vec<String> = prev
            .get("ids")
            .and_then(Value::as_array)
            .map(|v| v.iter().map(crate::util::js_string).collect())
            .unwrap_or_default();
        let fresh = ids.iter().any(|id| !prev_ids.contains(id));
        let mut pokes = if fresh { 0.0 } else { num(as_num(prev.get("pokes")).unwrap_or(0.0)) };
        let mut last = if fresh { 0.0 } else { num(as_num(prev.get("last_ms")).unwrap_or(0.0)) };
        let mut escalated = !fresh && prev.get("escalated") == Some(&json!(true));
        let summary = clean(&summarize(&tasks), 160);
        let who = if name.is_empty() { a.clone() } else { format!("{a} ({name})") };
        let maxp = s.max_pokes as f64;

        if pokes < maxp && (pokes == 0.0 || now - last >= every) {
            let msg = format!(
                "[herdr stuck-check {}/{}] Background work has run a long time: {summary}. Check whether each item is still making progress (read its output). Stop anything hung or looping and carry on; if all is fine reply 'ok' in one line.",
                num_str(pokes + 1.0),
                s.max_pokes
            );
            let r = hc(env, &["send", &a, &msg], SEND_MS);
            if r.code != 0 {
                log(out, &format!("poke to {a} not delivered{}", if r.timed_out { " (hc timed out)" } else { "" }));
                continue;
            }
            pokes += 1.0;
            last = now;
            log(out, &format!("poked {a} ({}/{}): {summary}", num_str(pokes), s.max_pokes));
        } else if pokes >= maxp && !escalated && now - last >= every {
            hc(env, &["label", &a, &format!("stuck={}", num_str(now))], CALL_MS);
            // A long pi run (task type "turn"): a tool call that never returns cannot be steered, but hc interrupt
            // stops it.
            let mut hint = String::new();
            if tasks.iter().any(|x| x.ty == "turn") {
                hint = format!(" It is a pi run: hc interrupt {a} stops the running tool call.");
                if s.interrupt && hc(env, &["interrupt", &a], CALL_MS).code == 0 {
                    hint = " The stuck watcher interrupted the run.".into();
                    let m = format!("[herdr stuck-check] Your run was interrupted by the stuck watcher after {} stuck-checks: {summary}. Decide what to do next: retry with a shorter limit, skip it, or report.", s.max_pokes);
                    hc(env, &["send", &a, &m], SEND_MS);
                    log(out, &format!("interrupted {a}"));
                }
            }
            // Only to an agent parent: in a plain shell the text would run as a command.
            if !parent.is_empty() && safe_addr(&parent) && is_agent(env, &parent) {
                let m = format!(
                    "{who} still has long-running background work after {} stuck-checks: {summary}.{hint} Look: hc read {a}",
                    s.max_pokes
                );
                hc(env, &["send", &parent, &m], SEND_MS);
            }
            let body = if s.notify_text {
                summary.clone()
            } else {
                format!("{who}: background work over {} min. hc read {a}", s.after_min)
            };
            notify(s, &format!("herdr: {who} may be stuck"), &body);
            escalated = true;
            log(out, &format!("escalated {a}: {summary}"));
        }
        state.insert(
            a.clone(),
            json!({"ids": ids, "pokes": pokes as i64, "last_ms": num_value_i(last), "escalated": escalated}),
        );
    }

    // Work that ended (or terminals that went away): forget them and clear their stuck label.
    let gone: Vec<String> = state.keys().filter(|a| !keep.contains(*a)).cloned().collect();
    for a in gone {
        let esc = state.get(&a).and_then(Value::as_object).is_some_and(|o| o.get("escalated") == Some(&json!(true)));
        if esc && safe_addr(&a) {
            hc(env, &["label", &a, "stuck="], CALL_MS);
        }
        state.shift_remove(&a);
    }
    let _ = write_json_atomic(&s.state, &Value::Object(state));
}

fn num_value_i(f: f64) -> Value {
    crate::util::num_value(f)
}

#[derive(Debug, PartialEq, Eq)]
pub enum Running {
    /// This repo's watcher (`herdr-tools watch run`).
    Tools(String),
    /// The bash version of this repo.
    LegacyBash,
    /// The Node version of this repo.
    LegacyNode,
}

fn base_name(s: &str) -> &str {
    s.rsplit(['/', '\\']).next().unwrap_or(s)
}

/// What runs as the terminal named stuck-watch.
pub fn running(env: &Env) -> Option<Running> {
    let t = hc_json(env, &["get", NAME, "--json"], CALL_MS)?;
    if t.get("state").and_then(Value::as_str) != Some("live") {
        return None;
    }
    let argv: Vec<String> = t.get("argv")?.as_array()?.iter().map(crate::util::js_string).collect();
    if argv.iter().any(|x| x.ends_with("herdr-stuck-watch.sh")) {
        return Some(Running::LegacyBash);
    }
    if argv.iter().any(|x| x.ends_with("herdr-stuck-watch.mjs")) {
        return Some(Running::LegacyNode);
    }
    let prog = argv.iter().position(|x| {
        let b = base_name(x).to_ascii_lowercase();
        b == "herdr-tools" || b == "herdr-tools.exe"
    })?;
    if argv.get(prog + 1).map(String::as_str) == Some("watch") && argv.get(prog + 2).map(String::as_str) == Some("run")
    {
        return Some(Running::Tools(argv[prog].clone()));
    }
    None
}

pub fn stop(env: &Env) {
    hc(env, &["kill", NAME], CALL_MS);
    hc(env, &["rm", NAME], CALL_MS);
}

/// Start the watcher in a hidden hc terminal; 0 on success.
pub fn start(s: &Settings, out: &mut dyn Out) -> i32 {
    let env = &s.env;
    match running(env) {
        Some(Running::Tools(_)) => {
            out.line("stuck-watch already running");
            return 0;
        }
        Some(Running::LegacyBash) => {
            stop(env);
            out.line("stopped the old bash stuck-watch");
        }
        Some(Running::LegacyNode) => {
            stop(env);
            out.line("stopped the old node stuck-watch");
        }
        None => {}
    }
    let Some(me) = self_exe() else {
        out.err("stuck-watch: cannot find this program's own path");
        return 1;
    };
    let h = home(env);
    let r = hc(
        env,
        &["run", "--bg", "--no-notify", "--outlive-parent", "--name", NAME, "--cwd", &h, "--", &me, "watch", "run"],
        CALL_MS,
    );
    if r.code != 0 {
        let why = if r.stderr.trim().is_empty() { r.code.to_string() } else { r.stderr.trim().to_string() };
        out.err(&format!("stuck-watch: hc run failed: {why}"));
        return 1;
    }
    out.line("stuck-watch started");
    0
}

/// `herdr-tools watch <cmd>`; returns the exit code.
pub fn main(cmd: &str, env: &Env, out: &mut dyn Out) -> i32 {
    let s = settings(env);
    match cmd {
        "once" => {
            pass(&s, out);
            0
        }
        "run" => {
            log(
                out,
                &format!(
                    "stuck-watch started: after={}m every={}m max={} scope={} poll={}s",
                    s.after_min, s.every_min, s.max_pokes, s.scope, s.poll_s
                ),
            );
            loop {
                if std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| pass(&s, &mut Stdout))).is_err() {
                    log(out, "pass failed");
                }
                std::thread::sleep(std::time::Duration::from_secs(s.poll_s));
            }
        }
        "start" => start(&s, out),
        "stop" => {
            stop(&s.env);
            out.line("stuck-watch stopped");
            0
        }
        "restart" => {
            stop(&s.env);
            start(&s, out)
        }
        "status" => match running(&s.env) {
            Some(Running::Tools(p)) => {
                out.line(&format!("stuck-watch running (hc read {NAME}; program {p})"));
                0
            }
            Some(Running::LegacyBash) => {
                out.line("the old bash stuck-watch is running: run herdr-tools watch restart");
                1
            }
            Some(Running::LegacyNode) => {
                out.line("the old node stuck-watch is running: run herdr-tools watch restart");
                1
            }
            None => {
                out.line("stuck-watch not running");
                1
            }
        },
        "config" => {
            out.line(&serde_json::to_string_pretty(&s.to_json()).unwrap_or_default());
            0
        }
        "--help" | "-h" | "help" => {
            out.line(USAGE);
            0
        }
        _ => {
            out.err(USAGE);
            2
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn clean_keeps_plain_characters_only() {
        assert_eq!(clean("rm -rf /; `id` $(x)\u{1b}", 60), "rm -rf /? ?id? ?(x)?");
        assert_eq!(clean("évil", 3), "?vi");
    }

    #[test]
    fn osascript_gets_the_text_as_argv_not_as_script() {
        let evil = "\" & (do shell script \"touch /tmp/x\") & \"";
        let a = osascript_args("herdr: t7 may be stuck", evil);
        assert_eq!(a.len(), 8);
        assert_eq!(a[6..], ["herdr: t7 may be stuck".to_string(), evil.to_string()]);
        assert!(a[..6].iter().all(|x| !x.contains("touch") && !x.contains("t7")));
    }

    #[test]
    fn running_kinds() {
        // Parsing only; `running` itself needs hc.
        assert_eq!(base_name("/x/y/herdr-tools"), "herdr-tools");
        assert_eq!(base_name("C:\\b\\herdr-tools.exe"), "herdr-tools.exe");
    }

    #[test]
    fn int_settings() {
        assert_eq!(int(Some("7"), 60), 7);
        assert_eq!(int(Some("abc"), 60), 60);
        assert_eq!(int(Some(""), 60), 60);
        assert_eq!(int(Some("1234567890"), 60), 60);
        assert_eq!(int(None, 3), 3);
    }
}
