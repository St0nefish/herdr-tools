// proc.rs: finding and starting programs without a shell. Every program runs from an argument vector; a timeout on
// every call (the child is killed when it passes); stdin is never shared with the caller. On Windows: PATH plus
// PATHEXT, no console windows, and a .cmd/.bat shim only through a strictly validated `cmd.exe /d /s /c` line.
use std::io::Read;
use std::process::{Command, Stdio};
use std::sync::mpsc;
use std::time::{Duration, Instant};

use crate::env::{Env, Platform};
use crate::paths::join;

#[cfg(windows)]
const CREATE_NO_WINDOW: u32 = 0x0800_0000;

fn ext_of(p: Platform, name: &str) -> &str {
    let base = name.rsplit(|c| c == '/' || (p.is_windows() && c == '\\')).next().unwrap_or(name);
    match base.rfind('.') {
        Some(i) if i > 0 => &base[i..],
        _ => "",
    }
}

/// A regular file this user may run (Unix: execute permission).
pub fn is_executable(f: &str) -> bool {
    let Ok(m) = std::fs::metadata(f) else { return false };
    if !m.is_file() {
        return false;
    }
    #[cfg(unix)]
    {
        let Ok(c) = std::ffi::CString::new(f) else { return false };
        // SAFETY: a valid NUL-terminated path; access() only reads it.
        unsafe { libc::access(c.as_ptr(), libc::X_OK) == 0 }
    }
    #[cfg(not(unix))]
    true
}

/// Find a program: a name with a folder is checked as is, a bare name in each absolute PATH folder. Windows adds the PATHEXT
/// extensions to a name without one. `exists` replaces the file-system check (tests of other platforms).
pub fn which_with(name: &str, env: &Env, exists: &dyn Fn(&str) -> bool) -> Option<String> {
    if name.is_empty() {
        return None;
    }
    let p = env.platform();
    let has_dir = name.contains('/') || (p.is_windows() && name.contains('\\'));
    let exts: Vec<String> = if p.is_windows() && ext_of(p, name).is_empty() {
        env.get("PATHEXT")
            .unwrap_or(".COM;.EXE;.BAT;.CMD")
            .split(';')
            .filter(|s| !s.is_empty())
            .map(String::from)
            .collect()
    } else {
        vec![String::new()]
    };
    if has_dir {
        return exts.iter().map(|e| format!("{name}{e}")).find(|f| exists(f));
    }
    let path = env.get("PATH").unwrap_or("");
    let sep = if p.is_windows() { ';' } else { ':' };
    // Only absolute folders: an empty, `.` or relative entry would find a program planted in the current folder (the
    // hooks run in the project).
    for d in path.split(sep).filter(|d| crate::paths::is_absolute(p, d)) {
        for e in &exts {
            let f = join(p, &[d, &format!("{name}{e}")]);
            if exists(&f) {
                return Some(f);
            }
        }
    }
    None
}

pub fn which(name: &str, env: &Env) -> Option<String> {
    which_with(name, env, &is_executable)
}

/// A program the hooks may start directly: found, and on Windows not a .cmd/.bat (those need a shell).
pub fn resolve_program(name: &str, env: &Env) -> Option<String> {
    resolve_program_with(name, env, &is_executable)
}

fn resolve_program_with(name: &str, env: &Env, exists: &dyn Fn(&str) -> bool) -> Option<String> {
    let f = which_with(name, env, exists)?;
    let lower = f.to_ascii_lowercase();
    if env.platform().is_windows() && (lower.ends_with(".cmd") || lower.ends_with(".bat")) {
        return None;
    }
    Some(f)
}

/// The hc program: $HERDR_BG_HC (tests), else `hc` on PATH.
pub fn hc_program(env: &Env) -> Option<String> {
    resolve_program(env.get("HERDR_BG_HC").unwrap_or("hc"), env)
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    Exe,
    Cmd,
    Ps1,
}

/// A program the installer and doctor drive (claude, copilot, pi, herdr-app, hc).
#[derive(Clone, Debug)]
pub struct Tool {
    pub name: String,
    pub path: String,
    pub kind: Kind,
}

fn seam(name: &str) -> Option<&'static str> {
    Some(match name {
        "claude" => "HERDR_TOOLS_CLAUDE",
        "copilot" => "HERDR_TOOLS_COPILOT",
        "pi" => "HERDR_TOOLS_PI",
        "herdr-app" => "HERDR_TOOLS_HERDR_APP",
        "hc" => "HERDR_BG_HC",
        _ => return None,
    })
}

/// Find a tool. HERDR_TOOLS_<NAME> (debug builds only: a test seam) or HERDR_BG_HC (for hc) names another program in
/// its place. On Windows a PowerShell shim (`.ps1`) is found too, so the doctor can say why it will not run it.
pub fn find_tool_with(name: &str, env: &Env, exists: &dyn Fn(&str) -> bool) -> Option<Tool> {
    let p = env.platform();
    let target = seam(name)
        .and_then(|k| if k == "HERDR_BG_HC" { env.get(k) } else { env.test_seam(k) })
        .unwrap_or(name)
        .to_string();
    let mut f = which_with(&target, env, exists);
    if f.is_none() && p.is_windows() && ext_of(p, &target).is_empty() {
        f = which_with(&format!("{target}.ps1"), env, exists);
    }
    let f = f?;
    let lower = f.to_ascii_lowercase();
    let kind = if !p.is_windows() {
        Kind::Exe
    } else if lower.ends_with(".cmd") || lower.ends_with(".bat") {
        Kind::Cmd
    } else if lower.ends_with(".ps1") {
        Kind::Ps1
    } else {
        Kind::Exe
    };
    Some(Tool { name: name.to_string(), path: f, kind })
}

pub fn find_tool(name: &str, env: &Env) -> Option<Tool> {
    find_tool_with(name, env, &is_executable)
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Invocation {
    pub file: String,
    pub args: Vec<String>,
    /// Windows: pass `args` to cmd.exe as they are (already quoted), never re-quoted.
    pub verbatim: bool,
}

// cmd.exe sees other characters as syntax: an argument with anything outside this set is refused outright.
fn cmd_arg_ok(a: &str) -> bool {
    a.chars().all(|c| c.is_ascii_alphanumeric() || "@._:/\\ +=,-".contains(c))
}
fn cmd_path_bad(p: &str) -> bool {
    p.chars().any(|c| "\"%^&|<>!\r\n\0".contains(c))
}

/// How to start `tool args...` without a shell, or why it will not be started.
pub fn invocation(tool: Option<&Tool>, args: &[String]) -> Result<Invocation, String> {
    let Some(tool) = tool else { return Err("program not found".into()) };
    match tool.kind {
        Kind::Ps1 => Err(format!(
            "{} is a PowerShell script shim, which this tool will not run: put the .cmd shim of {} first on PATH",
            tool.path, tool.name
        )),
        Kind::Exe => Ok(Invocation { file: tool.path.clone(), args: args.to_vec(), verbatim: false }),
        Kind::Cmd => {
            if cmd_path_bad(&tool.path) {
                return Err(format!(
                    "refusing to run {} through cmd.exe: its path has a character cmd treats as syntax",
                    tool.path
                ));
            }
            let mut parts = vec![format!("\"{}\"", tool.path)];
            for a in args {
                if !cmd_arg_ok(a) {
                    return Err(format!(
                        "refusing to pass argument {} through cmd.exe (allowed: letters, digits, @ . _ : / \\ space + = , -)",
                        serde_json::to_string(a).unwrap_or_default()
                    ));
                }
                parts.push(if a.contains(' ') || a.is_empty() { format!("\"{a}\"") } else { a.clone() });
            }
            // /s strips exactly the outer pair of quotes, so a quoted program path keeps its own.
            Ok(Invocation {
                file: "cmd.exe".into(),
                args: vec!["/d".into(), "/s".into(), "/c".into(), format!("\"{}\"", parts.join(" "))],
                verbatim: true,
            })
        }
    }
}

#[derive(Clone, Debug, Default)]
pub struct RunResult {
    /// Exit code; -1 when it could not start, was killed, or died from a signal.
    pub code: i32,
    pub stdout: String,
    pub stderr: String,
    pub timed_out: bool,
}

impl RunResult {
    fn failed(msg: &str) -> RunResult {
        RunResult { code: -1, stderr: msg.to_string(), ..Default::default() }
    }
}

/// Test seams (debug builds only): HERDR_TEST_TIME_DIV=n divides every timeout by n; HERDR_TEST_TIMEOUT_MS caps it.
pub fn cap_timeout(ms: u64, env: &Env) -> u64 {
    let mut t = ms;
    if let Some(d) = env.test_seam("HERDR_TEST_TIME_DIV") {
        if d.len() <= 4 && !d.starts_with('0') && d.bytes().all(|b| b.is_ascii_digit()) {
            let d: u64 = d.parse().unwrap_or(1);
            t = t.div_ceil(d);
        }
    }
    if let Some(c) = env.test_seam("HERDR_TEST_TIMEOUT_MS") {
        if let Ok(c) = c.parse::<u64>() {
            t = t.min(c);
        }
    }
    t
}

fn command(file: &str, args: &[String], verbatim: bool) -> Command {
    #[cfg_attr(not(windows), allow(unused_mut))]
    let mut file = file.to_string();
    #[cfg(windows)]
    if verbatim && file.eq_ignore_ascii_case("cmd.exe") {
        if let Ok(spec) = std::env::var("ComSpec") {
            if std::path::Path::new(&spec).is_absolute() {
                file = spec;
            }
        }
    }
    let mut cmd = Command::new(&file);
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        cmd.creation_flags(CREATE_NO_WINDOW);
        if verbatim {
            for a in args {
                cmd.raw_arg(a);
            }
        } else {
            cmd.args(args);
        }
    }
    #[cfg(not(windows))]
    {
        let _ = verbatim;
        cmd.args(args);
    }
    cmd
}

fn reader<R: Read + Send + 'static>(r: Option<R>, tx: mpsc::Sender<(u8, Vec<u8>)>, which: u8) {
    if let Some(mut r) = r {
        std::thread::spawn(move || {
            let mut buf = Vec::new();
            let _ = r.read_to_end(&mut buf);
            let _ = tx.send((which, buf));
        });
    } else {
        let _ = tx.send((which, Vec::new()));
    }
}

/// Run a program and collect its output; never panics. `extra` is added to the inherited environment.
pub fn run(file: &str, args: &[String], verbatim: bool, timeout_ms: u64, extra: &[(String, String)]) -> RunResult {
    run_input(file, args, None, timeout_ms, extra, verbatim)
}

/// `run`, with `input` written to the child's stdin (then closed): a secret goes there, never into the arguments,
/// which other users can read.
pub fn run_input(
    file: &str,
    args: &[String],
    input: Option<&[u8]>,
    timeout_ms: u64,
    extra: &[(String, String)],
    verbatim: bool,
) -> RunResult {
    let mut cmd = command(file, args, verbatim);
    cmd.stdin(if input.is_some() { Stdio::piped() } else { Stdio::null() })
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    for (k, v) in extra {
        cmd.env(k, v);
    }
    let mut child = match cmd.spawn() {
        Ok(c) => c,
        Err(e) => return RunResult::failed(&format!("{file}: {e}")),
    };
    if let (Some(data), Some(mut si)) = (input, child.stdin.take()) {
        let data = data.to_vec();
        std::thread::spawn(move || {
            use std::io::Write;
            let _ = si.write_all(&data);
        });
    }
    let (tx, rx) = mpsc::channel();
    reader(child.stdout.take(), tx.clone(), 1);
    reader(child.stderr.take(), tx, 2);
    let deadline = Instant::now() + Duration::from_millis(timeout_ms);
    let mut nap = Duration::from_millis(1);
    let mut timed_out = false;
    let status = loop {
        match child.try_wait() {
            Ok(Some(s)) => break Some(s),
            Ok(None) => {}
            Err(_) => break None,
        }
        let now = Instant::now();
        if now >= deadline {
            let _ = child.kill();
            let _ = child.wait();
            timed_out = true;
            break None;
        }
        std::thread::sleep(nap.min(deadline - now));
        nap = (nap * 2).min(Duration::from_millis(20));
    };
    // A grandchild can keep the pipes open: wait for the output a short while, not forever.
    let mut out = RunResult { code: status.and_then(|s| s.code()).unwrap_or(-1), timed_out, ..Default::default() };
    let until = Instant::now() + Duration::from_millis(if timed_out { 200 } else { 2000 });
    for _ in 0..2 {
        let left = until.saturating_duration_since(Instant::now());
        match rx.recv_timeout(left) {
            Ok((1, b)) => out.stdout = String::from_utf8_lossy(&b).into_owned(),
            Ok((_, b)) => out.stderr = String::from_utf8_lossy(&b).into_owned(),
            Err(_) => break,
        }
    }
    out
}

/// The one exception to "stdin is never shared": run a program in the foreground on this terminal (stdin, stdout and
/// stderr inherited), for a step the user asked to see and answer (`self-update --and-install`). Killed after
/// `timeout_ms`; returns its exit code (-1 when it could not start, was killed or died from a signal).
pub fn run_attached(file: &str, args: &[String], timeout_ms: u64, extra: &[(&str, &str)]) -> i32 {
    let mut cmd = Command::new(file);
    cmd.args(args).stdin(Stdio::inherit()).stdout(Stdio::inherit()).stderr(Stdio::inherit());
    cmd.envs(extra.iter().copied());
    let mut child = match cmd.spawn() {
        Ok(c) => c,
        Err(_) => return -1,
    };
    let deadline = Instant::now() + Duration::from_millis(timeout_ms);
    loop {
        match child.try_wait() {
            Ok(Some(s)) => return s.code().unwrap_or(-1),
            Ok(None) if Instant::now() < deadline => std::thread::sleep(Duration::from_millis(50)),
            _ => {
                let _ = child.kill();
                let _ = child.wait();
                return -1;
            }
        }
    }
}

/// Run an installer/doctor tool (resolved by `invocation`).
pub fn run_tool(
    tool: Option<&Tool>,
    args: &[String],
    timeout_ms: u64,
    env: &Env,
    extra: &[(String, String)],
) -> RunResult {
    match invocation(tool, args) {
        Err(e) => RunResult::failed(&e),
        Ok(inv) => run(&inv.file, &inv.args, inv.verbatim, cap_timeout(timeout_ms, env), extra),
    }
}

/// Run hc (resolved from HERDR_BG_HC or PATH); a missing hc is a failed call.
pub fn hc(env: &Env, args: &[&str], timeout_ms: u64) -> RunResult {
    match hc_program(env) {
        None => RunResult::failed("hc not found"),
        Some(f) => {
            let args: Vec<String> = args.iter().map(|s| s.to_string()).collect();
            run(&f, &args, false, cap_timeout(timeout_ms, env), &[])
        }
    }
}

/// `hc <args> --json` parsed, when it exits 0.
pub fn hc_json(env: &Env, args: &[&str], timeout_ms: u64) -> Option<serde_json::Value> {
    let r = hc(env, args, timeout_ms);
    if r.code == 0 {
        crate::util::parse_json(&r.stdout)
    } else {
        None
    }
}

/// Start a program that outlives this process (hooks must return at once). False if it could not start.
/// Unix: a new session, so the hook's process group and terminal signals do not reach it. Windows: detached, its own
/// process group, no console, and out of the caller's job object when the job allows it.
pub fn spawn_detached(file: &str, args: &[String]) -> bool {
    let mut cmd = Command::new(file);
    cmd.args(args).stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null());
    #[cfg(unix)]
    {
        use std::os::unix::process::CommandExt;
        // SAFETY: setsid() is async-signal-safe and touches no memory of this process.
        unsafe {
            cmd.pre_exec(|| {
                libc::setsid();
                Ok(())
            });
        }
        cmd.spawn().is_ok()
    }
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        const DETACHED_PROCESS: u32 = 0x0000_0008;
        const CREATE_NEW_PROCESS_GROUP: u32 = 0x0000_0200;
        const CREATE_BREAKAWAY_FROM_JOB: u32 = 0x0100_0000;
        let base = DETACHED_PROCESS | CREATE_NEW_PROCESS_GROUP | CREATE_NO_WINDOW;
        // CreateProcess passes on every inheritable handle, and this process's own stdin/stdout/stderr (the host's
        // pipes) are inheritable: the worker would hold the host's stdout open, and the host waits for its EOF, so
        // the hook would not return until the worker ended. Stop them being inherited first (the worker gets NUL).
        no_inherit_std_handles();
        cmd.creation_flags(base | CREATE_BREAKAWAY_FROM_JOB);
        if cmd.spawn().is_ok() {
            return true;
        }
        cmd.creation_flags(base);
        cmd.spawn().is_ok()
    }
    #[cfg(not(any(unix, windows)))]
    {
        cmd.spawn().is_ok()
    }
}

#[cfg(windows)]
fn no_inherit_std_handles() {
    use std::ffi::c_void;
    #[link(name = "kernel32")]
    extern "system" {
        fn GetStdHandle(which: u32) -> *mut c_void;
        fn SetHandleInformation(handle: *mut c_void, mask: u32, flags: u32) -> i32;
    }
    const HANDLE_FLAG_INHERIT: u32 = 1;
    // STD_INPUT_HANDLE, STD_OUTPUT_HANDLE, STD_ERROR_HANDLE
    for which in [-10i32 as u32, -11i32 as u32, -12i32 as u32] {
        // SAFETY: plain Win32 calls on this process's own standard handles; a null or invalid handle makes
        // SetHandleInformation fail, which is harmless here.
        unsafe {
            let h = GetStdHandle(which);
            if !h.is_null() && h as isize != -1 {
                SetHandleInformation(h, HANDLE_FLAG_INHERIT, 0);
            }
        }
    }
}

/// This program's own path (detached workers and the watcher run it again).
pub fn self_exe() -> Option<String> {
    std::env::current_exe().ok().map(|p| p.to_string_lossy().into_owned())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::HashSet;

    // Windows program rules with the platform injected (the same cases the Node suite had).
    fn win() -> (Env, HashSet<&'static str>) {
        let files: HashSet<&str> = [
            "C:\\npm\\claude.cmd",
            "C:\\bin\\copilot.exe",
            "C:\\ps\\pi.ps1",
            "C:\\Program Files (x86)\\x\\herdr app.cmd",
            "C:\\bin\\hc.exe",
            "C:\\bin\\hcbat.bat",
        ]
        .into_iter()
        .collect();
        let env = Env::from_pairs(&[("Path", "C:\\nope;C:\\npm;C:\\bin;C:\\ps"), ("PATHEXT", ".com;.exe;.bat;.cmd")])
            .with_platform(Platform::Windows);
        (env, files)
    }

    #[test]
    fn which_path_pathext_case_insensitive_keys() {
        let (env, files) = win();
        let ex = |f: &str| files.contains(f);
        assert_eq!(which_with("claude", &env, &ex).as_deref(), Some("C:\\npm\\claude.cmd"));
        assert_eq!(which_with("copilot", &env, &ex).as_deref(), Some("C:\\bin\\copilot.exe"));
        assert_eq!(which_with("pi", &env, &ex), None, "pi.ps1 is not in PATHEXT");
        assert_eq!(which_with("C:\\bin\\copilot", &env, &ex).as_deref(), Some("C:\\bin\\copilot.exe"));
        assert_eq!(which_with("", &env, &ex), None);
    }

    #[test]
    fn relative_path_entries_are_skipped() {
        let env = Env::from_pairs(&[("PATH", ".:bin::./x:/usr/bin")]).with_platform(Platform::Linux);
        let ex = |f: &str| f.ends_with("/hc");
        assert_eq!(which_with("hc", &env, &ex).as_deref(), Some("/usr/bin/hc"));
        let env = Env::from_pairs(&[("PATH", ".:bin")]).with_platform(Platform::Linux);
        assert_eq!(which_with("hc", &env, &ex), None);
        let env =
            Env::from_pairs(&[("Path", ".;bin;C:bin;C:\\bin"), ("PATHEXT", ".exe")]).with_platform(Platform::Windows);
        assert_eq!(which_with("hc", &env, &|f: &str| f.ends_with("hc.exe")).as_deref(), Some("C:\\bin\\hc.exe"));
    }

    #[test]
    fn find_tool_kinds() {
        let (env, files) = win();
        let ex = |f: &str| files.contains(f);
        assert_eq!(find_tool_with("claude", &env, &ex).unwrap().kind, Kind::Cmd);
        assert_eq!(find_tool_with("copilot", &env, &ex).unwrap().kind, Kind::Exe);
        let p = find_tool_with("pi", &env, &ex).unwrap();
        assert_eq!(p.kind, Kind::Ps1);
        let e = invocation(Some(&p), &["--version".into()]).unwrap_err();
        assert!(e.contains("PowerShell") && e.contains(".cmd"), "{e}");
        assert!(find_tool_with("nothing", &env, &ex).is_none());
    }

    #[test]
    fn exe_runs_directly() {
        let (env, files) = win();
        let ex = |f: &str| files.contains(f);
        let t = find_tool_with("copilot", &env, &ex);
        let inv = invocation(t.as_ref(), &["plugin".into(), "list".into()]).unwrap();
        assert_eq!(
            inv,
            Invocation {
                file: "C:\\bin\\copilot.exe".into(),
                args: vec!["plugin".into(), "list".into()],
                verbatim: false
            }
        );
    }

    fn sv(a: &[&str]) -> Vec<String> {
        a.iter().map(|s| s.to_string()).collect()
    }

    #[test]
    fn cmd_shim_runs_through_cmd_with_quoted_args() {
        let (env, files) = win();
        let ex = |f: &str| files.contains(f);
        let c = find_tool_with("claude", &env, &ex);
        let inv =
            invocation(c.as_ref(), &sv(&["plugin", "marketplace", "add", "St0nefish/herdr-tools", "--scope", "user"]))
                .unwrap();
        assert_eq!(inv.file, "cmd.exe");
        assert_eq!(inv.args[..3], sv(&["/d", "/s", "/c"])[..]);
        assert!(inv.verbatim);
        assert_eq!(
            inv.args[3],
            "\"\"C:\\npm\\claude.cmd\" plugin marketplace add St0nefish/herdr-tools --scope user\""
        );
        let sp = invocation(c.as_ref(), &sv(&["plugin", "marketplace", "add", "C:\\my repos\\herdr-tools"])).unwrap();
        assert_eq!(sp.args[3], "\"\"C:\\npm\\claude.cmd\" plugin marketplace add \"C:\\my repos\\herdr-tools\"\"");
        let mut env2 = env.clone();
        env2.set("HERDR_TOOLS_HERDR_APP", "C:\\Program Files (x86)\\x\\herdr app.cmd");
        let h = find_tool_with("herdr-app", &env2, &ex);
        let spaced = invocation(h.as_ref(), &sv(&["check", "D:\\mods\\a"])).unwrap();
        assert_eq!(spaced.args[3], "\"\"C:\\Program Files (x86)\\x\\herdr app.cmd\" check D:\\mods\\a\"");
    }

    #[test]
    fn shell_metacharacters_are_refused_for_cmd() {
        let (env, files) = win();
        let ex = |f: &str| files.contains(f);
        let c = find_tool_with("claude", &env, &ex).unwrap();
        for bad in ["a\"b", "50%", "a^b", "a&b", "a|b", "a<b", "a>b", "a!b", "$(x)", "a;b", "a\nb", "`x`"] {
            let e = invocation(Some(&c), &sv(&["plugin", "install", bad])).unwrap_err();
            assert!(e.contains("refusing to pass argument"), "{bad}: {e}");
        }
        let evil = Tool { path: "C:\\x\"&calc.cmd".into(), ..c };
        assert!(invocation(Some(&evil), &[]).is_err());
    }

    #[test]
    fn hooks_never_start_a_cmd_shim() {
        let (env, files) = win();
        let ex = |f: &str| files.contains(f);
        assert_eq!(which_with("hcbat", &env, &ex).as_deref(), Some("C:\\bin\\hcbat.bat"));
        assert_eq!(resolve_program_with("hcbat", &env, &ex), None);
        assert_eq!(resolve_program_with("claude", &env, &ex), None, "claude.cmd");
        assert_eq!(resolve_program_with("C:\\npm\\CLAUDE.CMD", &env, &|f| f == "C:\\npm\\CLAUDE.CMD"), None);
        assert_eq!(resolve_program_with("hc", &env, &ex).as_deref(), Some("C:\\bin\\hc.exe"));
    }

    #[test]
    fn same_tool_on_linux_needs_no_shim() {
        let env = Env::from_pairs(&[("PATH", "/bin:/usr/bin")]).with_platform(Platform::Linux);
        let t = find_tool_with("sh", &env, &|f| f == "/bin/sh");
        let inv = invocation(t.as_ref(), &sv(&["-c", "a b;c"])).unwrap();
        assert_eq!(inv, Invocation { file: "/bin/sh".into(), args: sv(&["-c", "a b;c"]), verbatim: false });
    }

    #[test]
    fn seams_name_a_program() {
        let env = Env::from_pairs(&[("PATH", "/bin"), ("HERDR_TOOLS_CLAUDE", "/t/stub-claude")])
            .with_platform(Platform::Linux);
        let t = find_tool_with("claude", &env, &|f| f == "/t/stub-claude").unwrap();
        assert_eq!(t.path, "/t/stub-claude");
        assert!(find_tool_with("claude", &env, &|_| false).is_none());
    }

    #[test]
    fn timeouts_are_capped_by_the_test_seams() {
        let e = Env::from_pairs(&[("HERDR_TEST_TIME_DIV", "40")]);
        assert_eq!(cap_timeout(75000, &e), 1875);
        let e = Env::from_pairs(&[("HERDR_TEST_TIME_DIV", "0")]);
        assert_eq!(cap_timeout(75000, &e), 75000);
        let e = Env::from_pairs(&[("HERDR_TEST_TIMEOUT_MS", "100")]);
        assert_eq!(cap_timeout(75000, &e), 100);
    }

    #[cfg(unix)]
    #[test]
    fn run_kills_a_hung_program_at_its_timeout() {
        let t0 = Instant::now();
        let r = run("/bin/sleep", &["5".into()], false, 200, &[]);
        assert!(r.timed_out && r.code == -1);
        assert!(t0.elapsed() < Duration::from_secs(3));
        let r = run("/nonexistent/x", &[], false, 200, &[]);
        assert_eq!(r.code, -1);
    }
}
