// `hrdr watch`: pokes, escalation, quiet cases, settings and start/status, with the stub hc. Carries over the
// cases of the bash and Node suites, plus the hung-hc, poll-floor and failed-read cases.
mod common;
use common::*;
use serde_json::{json, Value};
use std::cell::RefCell;
use std::fs;
use std::path::PathBuf;

const MIN: u64 = 60000;
const T0: u64 = 10_000_000_000;

struct Sw {
    w: World,
    state: PathBuf,
    cur: RefCell<Value>,
}

fn parent_agent() -> Value {
    json!({"address": "t2k", "state": "live", "status": {"app": "claude-code", "state": "working"}})
}

impl Sw {
    fn new() -> Sw {
        let w = World::new("sw");
        let state = w.root.join("state.json");
        Sw { w, state, cur: RefCell::new(json!({})) }
    }
    fn base(&self) -> EnvMap {
        self.w.env_with(&[
            ("HERDR_STUCK_NOTIFY_CMD", &stub("notify")),
            ("HERDR_STUCK_STATE", &self.state.display().to_string()),
            ("HERDR_STUCK_AFTER_MIN", "30"),
            ("HERDR_STUCK_EVERY_MIN", "30"),
            ("HERDR_STUCK_MAX_POKES", "3"),
            ("HERDR_STUCK_CONF", &self.w.root.join("no-such.env").display().to_string()),
        ])
    }
    /// A live terminal t7 with one task; `hc ls` has no labels, `hc get` has labels and status.
    fn mk(&self, parent: Option<&str>, since: u64, extra: Value, ty: &str) {
        let bg = json!({"v": 1, "at": 10000000500u64, "tasks": [{"id": "a1", "type": ty, "desc": "gh run watch 9", "since": since}], "crons": []});
        let mut labels = json!({"bg": bg.to_string()});
        for (k, v) in extra.as_object().unwrap() {
            labels[k] = v.clone();
        }
        let c = json!({
            "ls": {"terminals": [{"address": "t7", "name": "worker", "state": "live", "parent": parent}]},
            "get": {
                "t2k": parent_agent(),
                "t7": {"address": "t7", "name": "worker", "state": "live", "parent": parent, "status": {"state": "done"},
                       "status_ms": 10000000400u64, "labels": labels}
            }
        });
        *self.cur.borrow_mut() = c.clone();
        self.w.conf(c);
    }
    fn mk1(&self, since: u64) {
        self.mk(Some("t2k"), since, json!({}), "monitor");
    }
    fn patch(&self, f: impl FnOnce(&mut Value)) {
        let mut c = self.cur.borrow_mut();
        f(&mut c);
        self.w.conf(c.clone());
    }
    fn status(&self, state: &str, ms: u64) {
        self.patch(|c| {
            c["get"]["t7"]["status"] = json!({"state": state});
            c["get"]["t7"]["status_ms"] = json!(ms);
        });
    }
    fn pass_at(&self, min: u64, extra: &[(&str, &str)]) -> Out {
        let mut e = self.base();
        e.insert("HERDR_BG_NOW_MS".into(), (T0 + min * MIN).to_string());
        for (k, v) in extra {
            e.insert(k.to_string(), v.to_string());
        }
        self.w.run_env(&["watch", "once"], "", &e)
    }
    fn to_escalation(&self, extra: &[(&str, &str)]) {
        for m in [31, 62, 93, 124] {
            self.pass_at(m, extra);
        }
    }
    fn count(&self, prefix: &[&str]) -> usize {
        self.w.count(prefix)
    }
    fn sends_to(&self, a: &str) -> Vec<Vec<String>> {
        self.w.calls().into_iter().filter(|c| c[0] == "send" && c[1] == a).collect()
    }
    fn state(&self) -> Value {
        read_json(&self.state)
    }
    fn pokes(&self) -> i64 {
        if !self.state.exists() {
            return 0;
        }
        self.state()["t7"]["pokes"].as_i64().unwrap_or(0)
    }
    fn watch(&self, sub: &str, extra: &[(&str, &str)]) -> Out {
        let mut e = self.base();
        for (k, v) in extra {
            e.insert(k.to_string(), v.to_string());
        }
        self.w.run_env(&["watch", sub], "", &e)
    }
}

fn has_label(s: &Sw, f: impl Fn(&[String]) -> bool) -> bool {
    s.w.calls().iter().any(|c| c[0] == "label" && f(c))
}

// cadence

#[test]
fn a_run_to_escalation_then_one_shot_then_cleanup() {
    let s = Sw::new();
    s.mk1(T0);
    s.pass_at(29, &[]);
    assert_eq!(s.count(&["send"]), 0, "younger than 30m: no poke");
    s.pass_at(31, &[]);
    assert_eq!(s.sends_to("t7").len(), 1);
    assert!(s.sends_to("t7")[0][2].contains("stuck-check 1/3"));
    assert!(s.sends_to("t7")[0][2].contains("monitor: gh run watch 9"));
    s.pass_at(40, &[]);
    assert_eq!(s.count(&["send"]), 1, "10m later: no second poke yet");
    s.pass_at(62, &[]);
    assert_eq!(s.count(&["send"]), 2);
    assert!(s.sends_to("t7")[1][2].contains("stuck-check 2/3"));
    s.pass_at(93, &[]);
    assert_eq!(s.count(&["send"]), 3, "third poke");
    s.pass_at(100, &[]);
    assert_eq!(s.count(&["send"]), 3, "before the next interval: nothing");
    assert_eq!(s.count(&["label"]), 0);
    s.pass_at(124, &[]);
    assert_eq!(s.sends_to("t2k").len(), 1);
    assert!(s.sends_to("t2k")[0][2].starts_with("t7 (worker) still has long-running"));
    assert!(has_label(&s, |c| c[1] == "t7"
        && c[2].starts_with("stuck=")
        && c[2][6..].bytes().all(|b| b.is_ascii_digit())));
    assert_eq!(s.count(&["notify"]), 1, "after max pokes: escalates to parent, label, desktop notice");
    s.pass_at(160, &[]);
    s.pass_at(200, &[]);
    assert_eq!(s.sends_to("t2k").len(), 1);
    assert_eq!(s.count(&["notify"]), 1);
    assert_eq!(s.sends_to("t7").len(), 3, "escalation is one-shot");
    // cleanup: the work ended
    s.mk1(T0 + 500 * MIN);
    s.pass_at(230, &[]);
    assert!(has_label(&s, |c| c[1] == "t7" && c[2] == "stuck="), "stuck label cleared");
    assert_eq!(s.state(), json!({}), "state forgotten");
}

// quiet

#[test]
fn blocked_terminal_no_poke() {
    let s = Sw::new();
    s.mk1(T0);
    s.status("blocked", 10000000400);
    s.pass_at(40, &[]);
    assert_eq!(s.count(&["send"]), 0);
}

#[test]
fn real_turn_running_status_newer_than_label_no_poke() {
    let s = Sw::new();
    s.mk1(T0);
    s.status("working", 10000000900);
    s.pass_at(40, &[]);
    assert_eq!(s.count(&["send"]), 0);
}

#[test]
fn working_only_on_background_work_poked() {
    let s = Sw::new();
    s.mk1(T0);
    s.status("working", 10000000300);
    s.pass_at(40, &[]);
    assert_eq!(s.count(&["send"]), 1);
}

#[test]
fn nopoke_label_no_poke() {
    let s = Sw::new();
    s.mk(Some("t2k"), T0, json!({"herdr.nopoke": "1"}), "monitor");
    s.pass_at(40, &[]);
    assert_eq!(s.count(&["send"]), 0);
}

#[test]
fn top_level_session_scope_children_no_poke() {
    let s = Sw::new();
    s.mk(None, T0, json!({}), "monitor");
    s.pass_at(40, &[]);
    assert_eq!(s.count(&["send"]), 0);
}

#[test]
fn scope_all_top_level_session_poked() {
    let s = Sw::new();
    s.mk(None, T0, json!({}), "monitor");
    s.pass_at(40, &[("HERDR_STUCK_SCOPE", "all")]);
    assert_eq!(s.count(&["send"]), 1);
}

#[test]
fn undelivered_poke_is_not_counted() {
    let s = Sw::new();
    s.mk1(T0);
    s.patch(|c| c["fail"] = json!({"send": true}));
    s.pass_at(40, &[]);
    assert_eq!(s.pokes(), 0);
}

#[test]
fn bad_hc_ls_output_quiet_exit_0() {
    let s = Sw::new();
    s.mk1(T0);
    s.patch(|c| c["ls"] = json!("not json"));
    let r = s.pass_at(40, &[]);
    assert_eq!(r.status, 0);
    assert_eq!(s.count(&["send"]), 0);
}

// escalation without a parent

#[test]
fn no_parent_label_and_desktop_notice_only() {
    let s = Sw::new();
    s.mk(None, T0, json!({}), "monitor");
    s.to_escalation(&[("HERDR_STUCK_SCOPE", "all")]);
    assert_eq!(s.count(&["send"]), 3);
    assert_eq!(s.count(&["notify"]), 1);
    assert!(has_label(&s, |c| c.get(2).is_some_and(|x| x.starts_with("stuck="))));
}

#[test]
fn the_notification_names_the_session_not_the_task_text_unless_asked() {
    let s = Sw::new();
    s.mk1(T0);
    s.to_escalation(&[]);
    let n: Vec<Vec<String>> = s.w.calls().into_iter().filter(|c| c[0] == "notify").collect();
    assert_eq!(n[0][1], "herdr: t7 (worker) may be stuck");
    assert!(!n[0][2].contains("gh run watch"), "{:?}", n[0]);
    let s = Sw::new();
    s.mk1(T0);
    s.to_escalation(&[("HERDR_STUCK_NOTIFY_TEXT", "1")]);
    let n: Vec<Vec<String>> = s.w.calls().into_iter().filter(|c| c[0] == "notify").collect();
    assert!(n[0][2].contains("gh run watch"));
}

#[cfg(target_os = "linux")]
#[test]
fn auto_notification_on_linux_passes_the_text_after_a_double_dash() {
    // notify-send (GLib) reads options anywhere on its line: task text starting with `-` must stay text.
    let s = Sw::new();
    let bin = s.w.root.join("bin");
    fs::create_dir_all(&bin).unwrap();
    fs::copy(stub("notify"), bin.join("notify-send")).unwrap();
    let path = format!("{}:{}", bin.display(), s.w.env["PATH"]);
    s.mk(Some("t2k"), T0, json!({}), "--wait");
    s.to_escalation(&[("HERDR_STUCK_NOTIFY_CMD", "auto"), ("HERDR_STUCK_NOTIFY_TEXT", "1"), ("PATH", &path)]);
    let n: Vec<Vec<String>> = s.w.calls().into_iter().filter(|c| c[0] == "notify-send").collect();
    assert_eq!(n.len(), 1, "{n:?}");
    assert_eq!(n[0][1], "--");
    assert!(n[0][3].starts_with("--wait"), "{:?}", n[0]);
}

// pi interrupt

#[test]
fn pi_run_option_off_parent_told_how_to_interrupt_no_interrupt_sent() {
    let s = Sw::new();
    s.mk(Some("t2k"), T0, json!({}), "turn");
    s.to_escalation(&[]);
    assert_eq!(s.count(&["interrupt"]), 0);
    assert!(s.sends_to("t2k")[0][2].contains("hc interrupt t7 stops the running tool call"));
}

#[test]
fn pi_run_option_on_interrupts_once_tells_the_child_and_the_parent() {
    let s = Sw::new();
    s.mk(Some("t2k"), T0, json!({}), "turn");
    s.to_escalation(&[("HERDR_STUCK_INTERRUPT", "1")]);
    assert_eq!(s.count(&["interrupt"]), 1);
    assert!(s.sends_to("t7").iter().any(|c| c[2].contains("interrupted by the stuck watcher")));
    assert!(s.sends_to("t2k")[0][2].contains("watcher interrupted the run"));
}

#[test]
fn non_pi_task_monitor_never_interrupted() {
    let s = Sw::new();
    s.mk1(T0);
    s.to_escalation(&[("HERDR_STUCK_INTERRUPT", "1")]);
    assert_eq!(s.count(&["interrupt"]), 0);
}

// allowlist

#[test]
fn only_excludes_other_terminals() {
    let s = Sw::new();
    s.mk1(T0);
    s.pass_at(40, &[("HERDR_STUCK_ONLY", "t9,t3")]);
    assert_eq!(s.count(&["send"]), 0);
}

#[test]
fn only_includes_a_listed_terminal() {
    let s = Sw::new();
    s.mk1(T0);
    s.pass_at(40, &[("HERDR_STUCK_ONLY", "t9,t7")]);
    assert_eq!(s.count(&["send"]), 1);
}

// config file

fn confs(s: &Sw) -> (String, String) {
    let conf = s.w.root.join("stuck.env");
    let conf2 = s.w.root.join("stuck2.env");
    fs::write(&conf, "# comment\nHERDR_STUCK_ONLY = \"t9,t3\"\nPATH=/evil\nHERDR_STUCK_AFTER_MIN=30\n").unwrap();
    // A Windows editor's byte order mark and CRLF line ends.
    fs::write(&conf2, "\u{feff}HERDR_STUCK_AFTER_MIN=99\r\n").unwrap();
    (conf.display().to_string(), conf2.display().to_string())
}

#[test]
fn config_file_only_quoted_spaced_is_honoured() {
    let s = Sw::new();
    let (c, _) = confs(&s);
    s.mk1(T0);
    s.pass_at(40, &[("HERDR_STUCK_CONF", &c)]);
    assert_eq!(s.count(&["send"]), 0);
}

#[test]
fn environment_wins_over_the_config_file() {
    let s = Sw::new();
    let (c, _) = confs(&s);
    s.mk1(T0);
    s.pass_at(40, &[("HERDR_STUCK_CONF", &c), ("HERDR_STUCK_ONLY", "t7")]);
    assert_eq!(s.count(&["send"]), 1);
}

#[test]
fn config_after_min_raises_the_threshold_bom_and_crlf_line_ends_too() {
    let s = Sw::new();
    let (_, c2) = confs(&s);
    s.mk1(T0);
    s.pass_at(40, &[("HERDR_STUCK_CONF", &c2), ("HERDR_STUCK_AFTER_MIN", "")]);
    assert_eq!(s.count(&["send"]), 0);
}

#[test]
fn keys_outside_the_allowlist_are_ignored_and_reported() {
    let s = Sw::new();
    let (c, _) = confs(&s);
    let r = s.watch("config", &[("HERDR_STUCK_CONF", &c)]);
    let j = parse(&r.stdout);
    assert_eq!(j["only"], json!(["t9", "t3"]));
    assert!(j["conf_errors"].as_array().unwrap().iter().any(|e| e.as_str().unwrap().contains("PATH is not a setting")));
    assert!(!r.stdout.contains("/evil\""), "PATH not taken");
}

#[test]
fn the_file_is_parsed_never_run_a_dollar_paren_value_is_plain_text() {
    let s = Sw::new();
    let evil = s.w.root.join("evil.env");
    let pwned = s.w.root.join("pwned");
    fs::write(
        &evil,
        format!("HERDR_STUCK_SCOPE=$(touch {})\nHERDR_STUCK_AFTER_MIN=`touch {}`\n", pwned.display(), pwned.display()),
    )
    .unwrap();
    s.mk1(T0);
    s.pass_at(40, &[("HERDR_STUCK_CONF", &evil.display().to_string()), ("HERDR_STUCK_AFTER_MIN", "")]);
    assert!(!pwned.exists());
    assert_eq!(s.count(&["send"]), 1, "bad values: defaults");
}

// sanitizing

#[test]
fn task_text_reaches_the_prompt_with_only_plain_characters() {
    let s = Sw::new();
    s.mk1(T0);
    s.patch(|c| {
        c["get"]["t7"]["name"] = json!("evil\nname$(x)");
        c["get"]["t7"]["labels"]["bg"] = json!(json!({"v": 1, "at": 10000000500u64, "tasks": [{"id": "a", "type": "shell", "desc": "rm -rf /; `id` \u{1b}[31m", "since": 10000000000u64}], "crons": []}).to_string());
    });
    s.pass_at(40, &[]);
    let sends = s.sends_to("t7");
    assert_eq!(sends.len(), 1);
    assert!(!sends[0][2].contains('`') && !sends[0][2].contains('$') && !sends[0][2].contains("rm -rf /;"));
}

#[test]
fn unsafe_terminal_address_is_skipped() {
    let s = Sw::new();
    s.mk1(T0);
    s.patch(|c| c["ls"] = json!({"terminals": [{"address": "t7;x", "name": "w", "state": "live", "parent": "t2k"}]}));
    s.pass_at(40, &[]);
    assert_eq!(s.count(&["send"]), 0);
}

#[test]
fn an_address_that_looks_like_an_option_is_skipped() {
    let s = Sw::new();
    s.mk1(T0);
    s.patch(|c| c["ls"] = json!({"terminals": [{"address": "-x", "name": "w", "state": "live", "parent": "t2k"}]}));
    s.pass_at(40, &[]);
    assert!(s.w.calls().iter().all(|c| !c.contains(&"-x".to_string())));
}

// plain shells

#[test]
fn agent_gone_no_status_plain_shell_no_poke() {
    let s = Sw::new();
    s.mk1(T0);
    s.patch(|c| c["get"]["t7"]["status"] = Value::Null);
    s.pass_at(40, &[]);
    assert_eq!(s.count(&["send"]), 0);
}

#[test]
fn parent_is_a_plain_shell_no_escalation_typed_into_it() {
    let s = Sw::new();
    s.mk1(T0);
    s.patch(|c| c["get"]["t2k"] = json!({"address": "t2k", "state": "live", "status": null}));
    s.to_escalation(&[]);
    assert_eq!(s.sends_to("t2k").len(), 0);
    assert_eq!(s.count(&["notify"]), 1);
}

// identity and addresses

#[test]
fn same_task_id_new_start_counts_from_1_again() {
    let s = Sw::new();
    s.mk1(T0);
    s.to_escalation(&[]);
    s.mk1(T0 + 200 * MIN);
    s.pass_at(240, &[]);
    s.pass_at(260, &[]);
    let sends = s.sends_to("t7");
    assert_eq!(sends.len(), 4);
    assert!(sends[3][2].contains("stuck-check 1/3") && sends[3][2].contains("(40m)"), "{}", sends[3][2]);
}

#[test]
fn ip_named_machine_address_poked_hc_reading_stdin_does_not_eat_the_next_address() {
    let s = Sw::new();
    s.mk1(T0);
    s.patch(|c| {
        c["ls"] = json!({"terminals": [{"address": "10.0.0.5/t7", "name": "w", "state": "live", "parent": "t2k"}, {"address": "t8", "name": "w2", "state": "live", "parent": "t2k"}]});
        c["get"]["*"] = c["get"]["t7"].clone();
    });
    s.pass_at(40, &[]);
    assert_eq!(s.sends_to("10.0.0.5/t7").len(), 1);
    assert_eq!(s.sends_to("t8").len(), 1);
}

// settings are numbers, never code

#[test]
fn non_numeric_settings_defaults_nothing_evaluated() {
    let s = Sw::new();
    let pwned = s.w.root.join("pwned");
    s.mk1(T0);
    s.pass_at(
        40,
        &[("HERDR_STUCK_AFTER_MIN", &format!("a[$(touch {})]", pwned.display())), ("HERDR_STUCK_MAX_POKES", "x")],
    );
    assert!(!pwned.exists());
    assert_eq!(s.count(&["send"]), 1);
    assert!(s.sends_to("t7")[0][2].contains("stuck-check 1/3"));
}

#[test]
fn odd_state_file_values_nothing_evaluated_treated_as_zero() {
    let s = Sw::new();
    let pwned = s.w.root.join("pwned2");
    s.mk1(T0);
    fs::write(&s.state, json!({"t7": {"ids": ["a1@10000000000"], "pokes": format!("a[$(touch {})]", pwned.display()), "last_ms": "x", "escalated": "yes"}}).to_string()).unwrap();
    s.pass_at(40, &[]);
    assert!(!pwned.exists());
    assert_eq!(s.count(&["send"]), 1);
}

#[test]
fn poll_interval_has_a_floor_of_5_s_rw5() {
    let s = Sw::new();
    for (v, want) in [("1", 5), ("0", 5), ("abc", 60), ("7", 7)] {
        let r = s.watch("config", &[("HERDR_STUCK_POLL_S", v)]);
        assert_eq!(parse(&r.stdout)["poll_s"], want, "POLL_S={v}");
    }
}

// hung and failing hc (R-W1, R-W4)

#[test]
fn a_hung_hc_send_is_killed_by_the_watchers_own_timeout_and_the_poke_is_not_counted() {
    let s = Sw::new();
    s.mk1(T0);
    s.patch(|c| c["hang"] = json!({"send": true}));
    let t0 = std::time::Instant::now();
    let r = s.pass_at(40, &[("HERDR_TEST_TIME_DIV", "40")]); // hc send killed after 75 s / 40
    assert_eq!(r.status, 0);
    assert!(t0.elapsed().as_secs() < 15, "returned");
    assert!(r.stdout.contains("not delivered (hc timed out)"), "{}", r.stdout);
    assert_eq!(s.pokes(), 0);
    // The hung hc itself is gone, not just abandoned.
    let pid = fs::read_to_string(format!("{}.hang.pid", s.w.conf_file.display())).expect("the stub hung");
    #[cfg(target_os = "linux")]
    assert!(!std::path::Path::new(&format!("/proc/{}", pid.trim())).exists(), "hung hc {pid} still running");
    let _ = pid;
}

#[test]
fn a_failed_hc_get_keeps_the_record_no_count_reset_no_stuck_label_cleared() {
    let s = Sw::new();
    s.mk1(T0);
    s.to_escalation(&[]);
    let before = s.state()["t7"].clone();
    assert_eq!(before["escalated"], true);
    s.w.clear_log();
    s.patch(|c| c["get"]["t7"] = Value::Null);
    s.pass_at(130, &[]);
    assert_eq!(s.state()["t7"], before);
    assert_eq!(s.count(&["label"]), 0);
}

// start / status

#[test]
fn start_runs_this_binary_as_watch_run_in_a_hidden_hc_terminal_rw7() {
    let s = Sw::new();
    s.mk1(T0);
    s.watch("start", &[]);
    let r = s.w.of("run");
    let r = r.first().expect("hc run called");
    assert_eq!(r[..6], ["--bg", "--no-notify", "--outlive-parent", "--name", "stuck-watch", "--cwd"].map(String::from));
    assert_eq!(r[6], s.w.dir("home").display().to_string());
    let exe = fs::canonicalize(BIN).unwrap().display().to_string();
    let exe = exe.strip_prefix(r"\\?\").map(str::to_string).unwrap_or(exe); // Windows: canonicalize gives a verbatim path
    assert_eq!(r[7..], ["--".to_string(), exe, "watch".into(), "run".into()]);
    assert!(!r.contains(&"--keep".to_string()));
}

#[test]
fn a_shell_that_holds_the_name_is_not_a_running_watcher() {
    let s = Sw::new();
    s.patch(|c| c["get"] = json!({"stuck-watch": {"state": "live", "argv": ["/usr/bin/zsh"]}}));
    assert_eq!(s.watch("status", &[]).status, 1);
}

#[test]
fn the_watcher_itself_is_running() {
    let s = Sw::new();
    s.patch(|c| c["get"] = json!({"stuck-watch": {"state": "live", "argv": ["/x/bin/hrdr", "watch", "run"]}}));
    assert_eq!(s.watch("status", &[]).status, 0);
    // Started before the rename: still ours, so no second one is started beside it.
    s.patch(|c| c["get"] = json!({"stuck-watch": {"state": "live", "argv": ["/x/bin/herdr-tools", "watch", "run"]}}));
    assert_eq!(s.watch("status", &[]).status, 0);
    s.patch(|c| c["get"] = json!({"stuck-watch": {"state": "live", "argv": ["C:\\x\\hrdr.exe", "watch", "run"]}}));
    assert_eq!(s.watch("status", &[]).status, 0);
    s.patch(|c| c["get"] = json!({"stuck-watch": {"state": "exited", "argv": ["/x/bin/herdr-tools", "watch", "run"]}}));
    assert_eq!(s.watch("status", &[]).status, 1, "an exited terminal is not running");
}

#[test]
fn start_when_already_running_no_second_terminal() {
    let s = Sw::new();
    s.patch(|c| c["get"] = json!({"stuck-watch": {"state": "live", "argv": ["/x/herdr-tools", "watch", "run"]}}));
    s.w.clear_log();
    s.watch("start", &[]);
    assert_eq!(s.count(&["run"]), 0);
}

#[test]
fn start_stops_an_old_bash_watcher_first_then_starts_rw6() {
    let s = Sw::new();
    s.patch(|c| {
        c["get"] = json!({"stuck-watch": {"state": "live", "argv": ["bash", "/x/herdr-stuck-watch.sh", "run"]}})
    });
    s.w.clear_log();
    let r = s.watch("start", &[]);
    assert!(r.stdout.contains("stopped the old bash stuck-watch"), "{}", r.stdout);
    let order: Vec<String> =
        s.w.calls().into_iter().map(|c| c[0].clone()).filter(|c| ["kill", "rm", "run"].contains(&c.as_str())).collect();
    assert_eq!(order, ["kill", "rm", "run"]);
    assert_eq!(s.watch("status", &[]).status, 1, "the old watcher does not count as running");
}

#[test]
fn start_stops_an_old_node_watcher_first_then_starts() {
    let s = Sw::new();
    s.patch(|c| c["get"] = json!({"stuck-watch": {"state": "live", "argv": ["node", "/x/watcher/scripts/herdr-stuck-watch.mjs", "run"]}}));
    s.w.clear_log();
    let r = s.watch("start", &[]);
    assert!(r.stdout.contains("stopped the old node stuck-watch"), "{}", r.stdout);
    let order: Vec<String> =
        s.w.calls().into_iter().map(|c| c[0].clone()).filter(|c| ["kill", "rm", "run"].contains(&c.as_str())).collect();
    assert_eq!(order, ["kill", "rm", "run"]);
    let st = s.watch("status", &[]);
    assert_eq!(st.status, 1);
    assert!(st.stdout.contains("old node"));
}

#[test]
fn a_failing_hc_run_is_an_error() {
    let s = Sw::new();
    s.patch(|c| c["fail"] = json!({"run": true}));
    let r = s.watch("start", &[]);
    assert_eq!(r.status, 1);
    assert!(r.stderr.contains("hc run failed"));
}

#[test]
fn stop_kills_and_removes_the_terminal() {
    let s = Sw::new();
    let r = s.watch("stop", &[]);
    assert_eq!(r.status, 0);
    assert_eq!(s.w.of("kill"), vec![vec!["stuck-watch".to_string()]]);
    assert_eq!(s.w.of("rm"), vec![vec!["stuck-watch".to_string()]]);
}

#[test]
fn unknown_subcommand_is_a_usage_error() {
    let s = Sw::new();
    assert_eq!(s.watch("bogus", &[]).status, 2);
}
