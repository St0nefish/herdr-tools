// agent.rs: `herdr-tools agent <verb>`, session-to-session messaging in relative terms. A session names its parent
// ("parent") or a child of its own by name; it never types a terminal address. The address of the caller comes from
// $HC_TERMINAL_ID, the parent and children from hc, and a target outside that tree is refused. This replaces handing
// sessions raw `hc`: a brief can no longer carry a stale or wrong address, because it carries none.
use serde_json::Value;
use std::io::Read;

use crate::env::Env;
use crate::hooks::terminal_id;
use crate::proc::{hc, hc_json, RunResult};
use crate::util::{err, out, safe_addr, truthy};

const USAGE: &str = "usage: herdr-tools agent <verb>
  spawn <name> \"<brief>\" [--cwd <dir>] [--ask \"<question>\"] [--brief-file <file>] [-- <program> [args...]]
                          start a child agent under this session (program defaults to claude). A long or multi-line brief goes to a
                          file the child reads (--brief-file <file>; `-` reads stdin). Its last message is typed into your prompt when it ends its turn
  tell parent|<child> <text...>
                          send a message to your parent, or to one of your children
  read <child>            print a child's screen and recent history
  ls                      your children and their status
  wait [<child>] [--timeout <seconds>]
                          wait for a child (or, with no name, the next news from any child); default 110 s
  close <child>           end a child and free its name
Never use a terminal address: say `parent`, or the child's name. Each verb takes --help.
Exit codes: 0 ok / finished; 2 usage error or refused; 3 wait timed out; 4 child is blocked (needs a person);
5 child exited.";

const HELP_SPAWN: &str = "usage: herdr-tools agent spawn <name> \"<brief>\" [--cwd <dir>] [--ask \"<question>\"] [--brief-file <file>] [--model m] [--approve smart|all|manual] [--allow rule] [--deny rule] [--no-defaults] [-- <program> [args...]]
  <name>: lowercase letters, digits, - and _ (1-32), not `parent`, not already used by a live session.
  <brief>: one quoted argument with the whole task; the child has none of your context. Long, multi-line, or one that
           starts with `--`: use --brief-file <file> (or `--brief-file -` with the text piped in).
  --ask:   what the child's last message must answer.
  --cwd:   the directory it works in (default: the current one).
  -- <program> [args...]: what to run instead of claude, for example `-- copilot` or `-- claude --model opus`.
  copilot children start in autopilot with `--model auto` and Copilot's smart (assisted) approval, answered for you.
  Change that with --model <m>, --approve smart|all|manual, --allow <rule> and --deny <rule> (Copilot rules such as
  `shell(git:*)`; repeatable), or start clean with --no-defaults. Your own flags after `--` (--model, --autopilot,
  --yolo ...) win over the matching default.
  Example: herdr-tools agent spawn fixer \"Fix the failing test in src/x.rs.\" --cwd /path/to/repo";
const HELP_TELL: &str = "usage: herdr-tools agent tell parent|<child> <text...>
  Sends the text (all remaining words, quote it if it has special characters) to your parent or to one of your
  children. Refused for anyone else, and for a session that is not an agent (text would run as a command).";
const HELP_READ: &str =
    "usage: herdr-tools agent read <child>   print a child's screen and its last 200 lines of history";
const HELP_LS: &str =
    "usage: herdr-tools agent ls   one line per child: name, then its status (idle, working, done, blocked, error, starting, not started, exited)";
const HELP_WAIT: &str = "usage: herdr-tools agent wait [<child>] [--timeout <seconds>]
  With a name: return when that child finishes (exit 0), needs a person (4), or exited (5); 3 if it is still working
  after the timeout (default 110 s, under the usual 120 s tool limit; just call it again). With no name: return on the
  next news from any of your children and list their status.
  When a child finishes you also get its last message in your prompt, so you rarely need to wait: do other work or end
  your turn instead.";
const HELP_CLOSE: &str =
    "usage: herdr-tools agent close <child>   end a child (if running) and remove it, so its name can be used again";

/// Footer for a child whose program reports back by itself (claude, copilot, pi have Stop-style hooks).
const FOOTER_AUTO: &str =
    "You were started by a parent agent session. When you finish, your last message is delivered to it \
automatically: make it the answer or the result, and do not message anyone yourself. If you need an answer from your \
parent, end your turn with the question; the reply arrives as a new message. Do not start other agents unless this \
brief says so.";
/// Footer for any other program: it has no hook, so it must report itself.
const FOOTER_MANUAL: &str =
    "You were started by a parent agent session. When you finish, report once with: herdr-tools agent \
tell parent \"<your result>\" (say `parent`, never an address). Do not start other agents unless this brief says so.";

struct Me {
    id: String,
    parent: String,
}

struct Term {
    addr: String,
    name: String,
    /// "" when the terminal reports no agent status (still starting, or not an agent).
    status: String,
    live: bool,
    /// Turns the agent has run (hc `turn`); None when hc does not say.
    turn: Option<u64>,
}

impl Term {
    /// An agent that reports `idle` but has never run a turn: it is showing a startup dialog (Copilot's folder-trust
    /// prompt reports `idle`, not `blocked`) or has not taken its first prompt.
    fn not_started(&self) -> bool {
        self.live && self.status == "idle" && self.turn == Some(0)
    }
    fn label(&self) -> &str {
        if self.name.is_empty() {
            &self.addr
        } else {
            &self.name
        }
    }
    /// What `ls` and `wait` show.
    fn shown(&self) -> String {
        if !self.live {
            "exited".into()
        } else if self.status.is_empty() {
            "starting".into()
        } else if self.not_started() {
            "not started".into()
        } else {
            self.status.clone()
        }
    }
}

fn text(v: Option<&Value>) -> String {
    v.and_then(Value::as_str).unwrap_or("").to_string()
}

/// hc's error as one line: its JSON `error.message` (and hint), else stderr, else the exit code.
fn hc_err(what: &str, r: &RunResult) -> String {
    for s in [&r.stdout, &r.stderr] {
        if let Some(e) = crate::util::parse_json(s).as_ref().and_then(|v| v.get("error")) {
            let m = text(e.get("message"));
            if !m.is_empty() {
                let h = text(e.get("hint"));
                return format!("{what}: {m}{}", if h.is_empty() { String::new() } else { format!(" ({h})") });
            }
        }
    }
    let s = r.stderr.trim();
    if s.is_empty() {
        format!("{what} failed (exit {})", r.code)
    } else {
        format!("{what}: {s}")
    }
}

/// This terminal and its parent, from hc. A caller outside a terminal, or one hc does not know, is an error: nothing
/// is sent on a guess.
fn me(env: &Env) -> Result<Me, String> {
    let id = terminal_id(env)
        .ok_or("this only works inside a Herdr terminal ($HC_TERMINAL_ID unset or invalid, or hc not found)")?;
    let me = hc_json(env, &["get", &id, "--json"], 5000).ok_or_else(|| format!("hc does not know terminal {id}"))?;
    if me.get("state").and_then(Value::as_str).is_some_and(|s| s != "live") {
        return Err(format!("terminal {id} is not live"));
    }
    Ok(Me { id, parent: text(me.get("parent")) })
}

/// This terminal's children, live and finished.
fn children(env: &Env, id: &str) -> Result<Vec<Term>, String> {
    let ls = hc_json(env, &["ls", "--all", "--json"], 8000).ok_or("hc ls failed")?;
    let terms = ls.get("terminals").and_then(Value::as_array).ok_or("hc ls returned no terminals")?;
    Ok(terms
        .iter()
        .filter(|t| t.get("parent").and_then(Value::as_str) == Some(id))
        .map(|t| Term {
            addr: text(t.get("address")),
            name: text(t.get("name")),
            status: text(t.get("status")),
            live: t.get("state").and_then(Value::as_str).unwrap_or("live") == "live",
            turn: t.get("turn").and_then(Value::as_u64),
        })
        .filter(|c| safe_addr(&c.addr))
        .collect())
}

fn child_named<'a>(kids: &'a [Term], who: &str) -> Result<&'a Term, String> {
    // An exact name wins over an address; an empty target matches nothing (unnamed children have an empty name).
    let found = if who.is_empty() {
        None
    } else {
        kids.iter().find(|c| c.name == who).or_else(|| kids.iter().find(|c| c.addr == who))
    };
    found.ok_or_else(|| {
        let known: Vec<&str> = kids.iter().map(Term::label).collect();
        if known.is_empty() {
            format!(
                "{who:?} is not a child of this session (you have no children; start one with `herdr-tools agent spawn`)"
            )
        } else {
            format!("{who:?} is not a child of this session (your children: {})", known.join(", "))
        }
    })
}

fn valid_name(n: &str) -> bool {
    (1..=32).contains(&n.len())
        && !n.starts_with('-')
        && n != "parent" // `tell parent` always means the parent
        && n.chars().all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '-' || c == '_')
}

fn program_base(program: &str) -> &str {
    let base = program.rsplit(['/', '\\']).next().unwrap_or(program);
    base.strip_suffix(".exe").or_else(|| base.strip_suffix(".cmd")).unwrap_or(base)
}

fn program_reports_itself(program: &str) -> bool {
    matches!(program_base(program), "claude" | "copilot" | "pi")
}

/// How a copilot child's autopilot permission dialog ("Enable autopilot mode") is answered.
#[derive(Clone, Copy, PartialEq, Debug)]
enum Approve {
    /// "Use Allow All for this session"
    All,
    /// "Use Assisted Permissions for this session": Copilot's judge approves what it finds safe (the default).
    Smart,
    /// "Use Manual Approval for this session"
    Manual,
}

impl Approve {
    fn parse(s: &str) -> Option<Approve> {
        match s {
            "smart" => Some(Approve::Smart),
            "all" => Some(Approve::All),
            "manual" => Some(Approve::Manual),
            _ => None,
        }
    }
    /// Presses of `down` from the first choice (Allow All) to this one.
    fn downs(self) -> usize {
        match self {
            Approve::All => 0,
            Approve::Smart => 1,
            Approve::Manual => 2,
        }
    }
}

/// Flags added to a copilot child, and the answer to give its autopilot dialog (None: no autopilot, no dialog).
/// Standard mode: `--model auto` (Copilot picks the model) and `--autopilot` with Assisted Permissions ("smart
/// approve"), so a child does its work without asking. `--model <m>`, `--approve smart|all|manual` and `--no-defaults`
/// change that; `--allow` / `--deny` add Copilot rules (`shell(git:*)`, `write`) and nothing is added for cost. The
/// caller's own flags after `--` win: a `--model` there replaces the default model, and any mode or allow-all flag
/// (`--autopilot`, `--mode`, `--plan`, `--yolo`, `--allow-all`, `--allow-all-tools`) turns the autopilot default off.
fn copilot_flags(
    own: &[String],
    model: Option<String>,
    allow: &[String],
    deny: &[String],
    approve: Option<Approve>,
    none: bool,
) -> Result<(Vec<String>, Option<Approve>), String> {
    let has = |f: &str| own.iter().any(|a| a == f || a.starts_with(&format!("{f}=")));
    let own_mode =
        ["--autopilot", "--mode", "--plan", "--yolo", "--allow-all", "--allow-all-tools"].iter().any(|f| has(f));
    let mut v: Vec<String> = Vec::new();
    if let Some(m) = model {
        v.extend(["--model".into(), m]);
    } else if !none && !has("--model") {
        v.extend(["--model".into(), "auto".into()]);
    }
    let autopilot = !none && !own_mode;
    if approve.is_some() && !autopilot {
        return Err(
            "--approve applies to the standard autopilot start: drop --no-defaults and your own mode flags".into()
        );
    }
    if autopilot {
        v.push("--autopilot".into());
    }
    for r in allow {
        v.push(format!("--allow-tool={r}"));
    }
    for r in deny {
        v.push(format!("--deny-tool={r}"));
    }
    Ok((v, if autopilot { Some(approve.unwrap_or(Approve::Smart)) } else { None }))
}

/// Why a copilot child is still idle at turn 0, from its screen: the two startup dialogs Copilot reports as `idle`.
fn startup_dialog_reason(screen: &str) -> &'static str {
    if screen.contains("trust the files in this folder") {
        "it is showing Copilot's folder-trust dialog, which a person has to answer (trusting a folder is not decided for you; to avoid it, run copilot once in that folder and choose \"remember\"). Afterwards Copilot asks for its autopilot permission choice: choose Assisted Permissions"
    } else if screen.contains("Enable autopilot mode") {
        "it is showing Copilot's autopilot permission choice, which could not be answered for you; choose Assisted Permissions"
    } else {
        "it is probably waiting on a startup dialog (Copilot's folder-trust prompt or its autopilot permission choice) that a person has to answer"
    }
}

/// The child `name` and the reason, if after a few seconds (HERDR_AGENT_SETTLE_S, default 12) it is still idle at turn
/// 0. Along the way it answers the autopilot dialog (`answer`) when the child's screen shows it. Returns None as soon
/// as the child has started a turn or reports another status, and at once if it cannot be found.
fn stuck_at_start(env: &Env, id: &str, name: &str, answer: Option<Approve>) -> Option<(Term, &'static str)> {
    let secs: u64 = env.get("HERDR_AGENT_SETTLE_S").and_then(|v| v.parse().ok()).unwrap_or(12);
    let (mut last, mut answered) = (None, answer.is_none());
    for i in 0..=secs {
        let kids = children(env, id).ok()?;
        let c = kids.into_iter().find(|c| c.name == name)?;
        // Not reporting a status yet (still starting) is not an answer: keep looking until the deadline.
        if !c.status.is_empty() && !c.not_started() {
            return None;
        }
        if !answered && c.not_started() {
            let screen = hc(env, &["read", &c.addr], 15000).stdout;
            if screen.contains("Enable autopilot mode") {
                let mut keys = vec!["keys", c.addr.as_str()];
                keys.extend(std::iter::repeat_n("down", answer.map_or(0, Approve::downs)));
                keys.push("enter");
                answered = hc(env, &keys, 15000).code == 0;
            }
        }
        last = Some(c);
        if i < secs {
            std::thread::sleep(std::time::Duration::from_secs(1));
        }
    }
    let c = last.filter(Term::not_started)?;
    let screen = hc(env, &["read", &c.addr], 15000).stdout;
    Some((c, startup_dialog_reason(&screen)))
}

/// A brief longer than this (bytes) goes to a file instead of the command line.
const INLINE_MAX: usize = 800;

/// Where the brief of the child `name` is kept: one file per name, removed by `close`.
fn brief_file(env: &Env, name: &str) -> String {
    crate::paths::join(env.platform(), &[&crate::paths::tools_paths(env).state, "briefs", &format!("{name}.md")])
}

fn no_extra(verb: &str, args: &[String], max: usize) -> Result<(), String> {
    match args.get(max..) {
        Some(extra) if !extra.is_empty() => {
            Err(format!("{verb}: unexpected extra words {:?} (quote text that has spaces)", extra.join(" ")))
        }
        _ => Ok(()),
    }
}

fn spawn(env: &Env, args: &[String]) -> Result<i32, String> {
    let name = args.first().ok_or("spawn needs a name and a brief: spawn <name> \"<brief>\"")?;
    if !valid_name(name) {
        return Err(format!(
            "{name:?} is not a valid name: use 1-32 of a-z 0-9 - _, not starting with -, and not `parent`"
        ));
    }
    let (mut cwd, mut ask, mut file, mut brief, mut program) = (None, None, None, None, Vec::new());
    let (mut model, mut allow, mut deny, mut no_defaults): (Option<String>, Vec<String>, Vec<String>, bool) =
        (None, Vec::new(), Vec::new(), false);
    let mut approve: Option<Approve> = None;
    let mut i = 1;
    while i < args.len() {
        let a = args[i].as_str();
        match a {
            "--" => {
                program = args[i + 1..].to_vec();
                break;
            }
            "--no-defaults" => {
                no_defaults = true;
                i += 1;
            }
            "--cwd" | "--ask" | "--brief-file" | "--model" | "--allow" | "--deny" | "--approve" => {
                let v = match args.get(i + 1) {
                    Some(v) if !v.starts_with("--") => v.clone(),
                    _ => return Err(format!("{a} needs a value")),
                };
                match a {
                    "--cwd" => cwd = Some(v),
                    "--ask" => ask = Some(v),
                    "--model" => model = Some(v),
                    "--allow" => allow.push(v),
                    "--deny" => deny.push(v),
                    "--approve" => {
                        approve = Some(
                            Approve::parse(&v).ok_or(format!("--approve takes smart, all or manual, not {v:?}"))?,
                        )
                    }
                    _ => file = Some(v),
                }
                i += 2;
            }
            o if o.starts_with("--") => {
                return Err(format!(
                    "unknown option {o:?} (see: herdr-tools agent spawn --help). A brief that starts with -- must go in --brief-file"
                ))
            }
            _ => {
                if brief.is_some() {
                    return Err(format!(
                        "give the brief as ONE quoted argument; extra word {a:?} found. To run another program put it after `--`"
                    ));
                }
                brief = Some(a.to_string());
                i += 1;
            }
        }
    }
    let (brief, from_file) = match (brief, file) {
        (Some(_), Some(_)) => return Err("give the brief either as an argument or with --brief-file, not both".into()),
        (Some(b), None) => (b, false),
        (None, Some(f)) if f == "-" => {
            let mut s = String::new();
            std::io::stdin().read_to_string(&mut s).map_err(|e| format!("cannot read the brief from stdin: {e}"))?;
            (s, true)
        }
        (None, Some(f)) => {
            (std::fs::read_to_string(&f).map_err(|e| format!("cannot read --brief-file {f}: {e}"))?, true)
        }
        (None, None) => {
            return Err(
                "spawn needs a brief: spawn <name> \"<brief>\" (or --brief-file <file>; `--brief-file -` reads stdin)"
                    .into(),
            )
        }
    };
    if brief.trim().is_empty() {
        return Err("the brief is empty".into());
    }
    if program.is_empty() {
        program.push("claude".into());
    }
    let copilot = program_base(&program[0]) == "copilot";
    if !copilot && (model.is_some() || !allow.is_empty() || !deny.is_empty() || no_defaults || approve.is_some()) {
        return Err(
            "--model, --allow, --deny, --approve and --no-defaults set up a copilot child only; for another program put its own flags after `--`"
                .into(),
        );
    }
    let mut dialog_answer = None;
    if copilot {
        let (flags, answer) = copilot_flags(&program[1..], model, &allow, &deny, approve, no_defaults)?;
        dialog_answer = answer;
        program.splice(1..1, flags);
    }
    let me = me(env)?;
    if children(env, &me.id)?.iter().any(|c| c.live && c.name == *name) {
        return Err(format!("a child named {name:?} is already running: pick another name, or `close` it first"));
    }
    // A long, multi-line or file brief never goes on the command line (quoting, length limits, process listings): it is
    // written to a file and the child is told to read it. Only a short one-line brief travels as an argument.
    let mut prompt = if from_file || brief.len() > INLINE_MAX || brief.contains('\n') {
        let f = brief_file(env, name);
        crate::fsx::mkdirs(std::path::Path::new(&f).parent().unwrap_or(std::path::Path::new(".")))
            .and_then(|_| crate::fsx::write_atomic(&f, brief.as_bytes(), 0o600))
            .map_err(|e| format!("cannot write the brief file {f}: {e}"))?;
        format!("Your task is written in the file {f}. Read that file first, then do exactly what it says.")
    } else {
        brief
    };
    if let Some(q) = ask {
        prompt.push_str(&format!("\n\nYour last message must answer: {q}"));
    }
    let auto = program_reports_itself(&program[0]);
    prompt.push_str("\n\n");
    prompt.push_str(if auto { FOOTER_AUTO } else { FOOTER_MANUAL });
    let mut a: Vec<String> = vec!["run".into(), "--bg".into(), "--name".into(), name.clone()];
    if let Some(d) = cwd {
        a.push("--cwd".into());
        a.push(d);
    }
    // After `--` nothing is read as an hc option: a brief or program argument may start with a dash.
    a.push("--".into());
    // copilot takes its first prompt as `-i <prompt>`; claude and pi take it as the last argument.
    a.extend(program);
    if copilot {
        a.push("-i".into());
    }
    a.push(prompt);
    let refs: Vec<&str> = a.iter().map(String::as_str).collect();
    let r = hc(env, &refs, 90000); // a template launch waits up to 60 s for the child to be ready
    if r.code != 0 {
        let e = hc_err("hc run", &r);
        let clash = e.contains("name") && (e.contains("unique") || e.contains("exists") || e.contains("in use"));
        return Err(if clash { format!("{e}; pick another name") } else { e });
    }
    // hc reports whether the first task was typed into the child; if not it sits idle and nothing will come back.
    let sent = crate::util::parse_json(&r.stdout)
        .and_then(|v| v.get("first_message").cloned())
        .filter(|f| f.get("sent").and_then(Value::as_bool) == Some(false));
    if sent.is_some() {
        // hc's own reason names `hc send <address>`: say it in our terms instead.
        out(&format!(
            "started child {name}, but its brief was NOT delivered: it never reported ready (it may be showing a dialog, such as a trust prompt). Look with `herdr-tools agent read {name}`; once it is ready send the task with `herdr-tools agent tell {name} \"<brief>\"`, or `close {name}` and spawn again."
        ));
        return Ok(3);
    }
    // Copilot answers its folder-trust dialog with status `idle` and no turn: give it a moment, then say so.
    if copilot {
        if let Some((c, why)) = stuck_at_start(env, &me.id, name, dialog_answer) {
            out(&format!(
                "started child {name}, but it has not started its first turn: {why}. Look with `herdr-tools agent read {}`.",
                c.label()
            ));
            return Ok(3);
        }
    }
    out(&format!(
        "started child {name}. {} Carry on with other work or end your turn; do not poll.",
        if auto {
            "Its last message will be typed into your prompt when it finishes."
        } else {
            "It reports with `agent tell parent` when it finishes."
        }
    ));
    Ok(0)
}

fn tell(env: &Env, args: &[String]) -> Result<i32, String> {
    let who = args.first().ok_or("tell needs a target and text: tell parent|<child> <text>")?;
    if args.len() < 2 {
        return Err("tell needs the text to send: tell parent|<child> <text>".into());
    }
    let msg = args[1..].join(" ");
    let me = me(env)?;
    let (target, label) = if who == "parent" {
        if me.parent.is_empty() || !safe_addr(&me.parent) {
            return Err("this session has no parent (it was not started by another session)".into());
        }
        // Text typed into a plain shell would run as a command: only agents (they report a status) are written to.
        let p =
            hc_json(env, &["get", &me.parent, "--json"], 5000).ok_or("your parent is gone (hc does not know it)")?;
        if !p.get("status").and_then(|s| s.get("app")).is_some_and(|a| truthy(Some(a))) {
            return Err(
                "your parent is not an agent session (no agent status): text sent there would run as a shell command"
                    .into(),
            );
        }
        (me.parent.clone(), "parent".to_string())
    } else {
        let kids = children(env, &me.id)?;
        let c = child_named(&kids, who)?;
        if !c.live {
            return Err(format!(
                "{} has exited: nothing to tell (use `close {}` to free its name)",
                c.label(),
                c.label()
            ));
        }
        if c.status == "blocked" {
            return Err(format!(
                "{} is blocked: it needs a person (a permission or a question). Tell your own user; do not try to answer for it",
                c.label()
            ));
        }
        if c.not_started() {
            return Err(format!(
                "{} has not started its first turn yet: it may be showing a startup dialog (Copilot's folder-trust prompt reports idle). Look with `read {}`; a person has to answer such a dialog",
                c.label(),
                c.label()
            ));
        }
        if c.status.is_empty() {
            return Err(format!(
                "{} has not reported an agent status yet (still starting, or not an agent): wait a moment and try again",
                c.label()
            ));
        }
        (c.addr.clone(), c.label().to_string())
    };
    let r = hc(env, &["send", &target, "--", &msg], 90000);
    if r.code != 0 {
        return Err(hc_err("hc send", &r));
    }
    out(&format!("sent to {label}"));
    Ok(0)
}

fn read(env: &Env, args: &[String]) -> Result<i32, String> {
    let who = args.first().ok_or("read needs a child: read <child>")?;
    no_extra("read", args, 1)?;
    let me = me(env)?;
    let addr = child_named(&children(env, &me.id)?, who)?.addr.clone();
    let r = hc(env, &["read", &addr, "--lines", "200"], 15000);
    if r.code != 0 {
        return Err(hc_err("hc read", &r));
    }
    out(r.stdout.trim_end());
    Ok(0)
}

fn ls(env: &Env, args: &[String]) -> Result<i32, String> {
    no_extra("ls", args, 0)?;
    let me = me(env)?;
    let kids = children(env, &me.id)?;
    if kids.is_empty() {
        out("no children");
    }
    for c in kids {
        out(&format!("{}\t{}", c.label(), c.shown()));
    }
    Ok(0)
}

fn close(env: &Env, args: &[String]) -> Result<i32, String> {
    let who = args.first().ok_or("close needs a child: close <child>")?;
    no_extra("close", args, 1)?;
    let me = me(env)?;
    let kids = children(env, &me.id)?;
    let c = child_named(&kids, who)?;
    if c.live {
        let r = hc(env, &["kill", &c.addr], 15000);
        if r.code != 0 {
            return Err(hc_err("hc kill", &r));
        }
    }
    let r = hc(env, &["rm", &c.addr], 15000);
    if r.code != 0 {
        return Err(hc_err("hc rm", &r));
    }
    if !c.name.is_empty() {
        let _ = std::fs::remove_file(brief_file(env, &c.name));
    }
    out(&format!("closed {}", c.label()));
    Ok(0)
}

fn ended(r: &RunResult) -> Option<bool> {
    crate::util::parse_json(&r.stdout).and_then(|v| v.get("ended").and_then(Value::as_bool))
}

fn wait(env: &Env, args: &[String]) -> Result<i32, String> {
    let (mut who, mut secs, mut i) = (None, 110u64, 0);
    while i < args.len() {
        match args[i].as_str() {
            "--timeout" => {
                secs =
                    args.get(i + 1).and_then(|s| s.parse::<u64>().ok()).ok_or("--timeout needs a number of seconds")?;
                i += 2;
            }
            o if o.starts_with("--") => return Err(format!("unknown option {o:?}")),
            w if who.is_none() => {
                who = Some(w.to_string());
                i += 1;
            }
            w => return Err(format!("wait: unexpected extra word {w:?}")),
        }
    }
    if secs > 86_400 {
        return Err("--timeout is at most 86400 seconds".into());
    }
    let me = me(env)?;
    let secs_s = secs.to_string();
    let budget = (secs + 20) * 1000;
    let Some(who) = who else {
        let r = hc(env, &["wait", "--children", "any", "--timeout", &secs_s, "--json"], budget);
        if r.code != 0 {
            return Err(hc_err("hc wait", &r));
        }
        let kids = children(env, &me.id)?;
        if kids.is_empty() {
            out("no children");
        }
        for c in kids {
            out(&format!("{}\t{}", c.label(), c.shown()));
        }
        return Ok(if ended(&r) == Some(false) { 3 } else { 0 });
    };
    let kids = children(env, &me.id)?;
    let c = child_named(&kids, &who)?;
    let (label, addr) = (c.label().to_string(), c.addr.clone());
    if !c.live {
        out(&format!("{label} exited"));
        return Ok(5);
    }
    let r = hc(env, &["wait", &addr, "--timeout", &secs_s, "--json"], budget);
    if r.code != 0 {
        return Err(hc_err("hc wait", &r));
    }
    // Classify from the terminal's state now, not from hc wait's reason.
    let now = children(env, &me.id)?;
    let c = now.iter().find(|t| t.addr == addr);
    match (ended(&r), c) {
        (_, Some(c)) if !c.live => {
            out(&format!("{label} exited"));
            Ok(5)
        }
        (_, Some(c)) if c.status == "blocked" => {
            out(&format!(
                "{label} is blocked: it needs a person (a permission or a question). Tell your own user; do not try to answer for it"
            ));
            Ok(4)
        }
        (_, Some(c)) if c.not_started() => {
            out(&format!(
                "{label} has not started its first turn: it may be showing a startup dialog (Copilot's folder-trust prompt reports idle). Look with `herdr-tools agent read {label}`; a person has to answer such a dialog"
            ));
            Ok(3)
        }
        (Some(false), _) => {
            out(&format!("{label} is still working after {secs} s: call wait again, or do other work"));
            Ok(3)
        }
        // hc also ends a wait when a message arrives for the caller: the child is not done yet.
        (_, Some(c)) if c.status == "working" || c.status.is_empty() => {
            out(&format!("{label} is still {}: hc woke this wait early (a message may have arrived for you). Call wait again, or do other work", c.shown()));
            Ok(3)
        }
        (_, Some(c)) if c.status == "error" => {
            out(&format!("{label} hit an error: read it with `herdr-tools agent read {label}`"));
            Ok(5)
        }
        _ => {
            out(&format!(
                "{label} finished: its last message is in your prompt; more with `herdr-tools agent read {label}`"
            ));
            Ok(0)
        }
    }
}

pub fn main(args: &[String], env: &Env) -> i32 {
    let verb = args.first().map(String::as_str).unwrap_or("");
    let rest = args.get(1..).unwrap_or(&[]);
    if matches!(verb, "" | "--help" | "-h" | "help") {
        out(USAGE);
        return if verb.is_empty() { 2 } else { 0 };
    }
    if rest.first().is_some_and(|a| a == "--help" || a == "-h") {
        let h = match verb {
            "spawn" => Some(HELP_SPAWN),
            "tell" => Some(HELP_TELL),
            "read" => Some(HELP_READ),
            "ls" => Some(HELP_LS),
            "wait" => Some(HELP_WAIT),
            "close" => Some(HELP_CLOSE),
            _ => None,
        };
        if let Some(h) = h {
            out(h);
            return 0;
        }
    }
    let r = match verb {
        "spawn" => spawn(env, rest),
        "tell" => tell(env, rest),
        "read" => read(env, rest),
        "ls" => ls(env, rest),
        "wait" => wait(env, rest),
        "close" => close(env, rest),
        _ => Err(format!("unknown verb {verb:?}\n{USAGE}")),
    };
    match r {
        Ok(c) => c,
        Err(e) => {
            err(&format!("herdr-tools agent: {e}"));
            2
        }
    }
}
