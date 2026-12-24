// hrdr (herdr-tools): Herdr tooling for coding agents in one program. The Claude Code and Copilot CLI plugins call its `hook`
// subcommands from PATH; `agent` talks to a session's parent and children; `watch` is the stuck-session watcher;
// `install`, `doctor`, `self-update` and `check-upstream` set up, update and check a machine. No runtime (Node, Python,
// bash, jq) is needed.
mod agent;
mod alert;
mod composer;
mod dialog;
mod doctor;
mod env;
mod fsx;
mod hooks;
mod install;
mod label;
mod legacy;
mod paths;
mod proc;
mod selfupdate;
mod tools;
mod upstream;
mod util;
mod watch;

use std::io::Read;

use env::Env;

const USAGE: &str = "usage: hrdr <command>
  hook bg-report | child-done | child-blocked | session-context
                                        Claude Code hooks (payload on stdin; always exit 0; silent, except
                                        session-context, which prints the Herdr context inside herdr)
  hook copilot <event>                  Copilot CLI hooks (agentStop, subagentStart, subagentStop, notification,
                                        postToolUse, postToolUseFailure, sessionStart (also prints the Herdr context),
                                        sessionEnd, userPromptSubmitted, preToolUse)
  agent spawn|tell|read|ls|wait|approve|deny|close   talk to this session's parent and children by relative name, no terminal addresses
  watch run|once|start|stop|restart|status|config
                                        the stuck-session watcher
  install [install|uninstall|list] [options]
                                        install the plugins, mods and pi extension (--help for the options)
  uninstall [options], list             the same as install uninstall / install list
  doctor [--json] [--online] [--source <clone>]
                                        read-only health check (--online: is a newer release out?)
  self-update [--check] [--to <v>] [--dry-run] [--yes] [--and-install]
                                        replace this binary with the latest GitHub release
  check-upstream [--source <clone>]     has a shipped Herdr mod our clones were cut from changed?
  version                               print the version
Each command takes --help. Exit codes: 0 ok; 2 usage error; doctor 1 warnings, 2 failures; install 1 an error or
conflict; watch status 1 not running; check-upstream 3 a shipped mod changed; self-update 1 an error, 10 (--check)
a newer release exists; hooks always 0.";

fn read_stdin() -> String {
    let mut b = Vec::new();
    let _ = std::io::stdin().read_to_end(&mut b);
    String::from_utf8_lossy(&b).into_owned()
}

/// Hooks never fail the session: no output, exit 0, even on a panic.
fn hook(args: &[String], env: &Env) -> i32 {
    std::panic::set_hook(Box::new(|_| {}));
    let _ = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| match args.first().map(String::as_str) {
        Some("bg-report") => hooks::claude::bg_report(env, &read_stdin()),
        Some("child-done") => hooks::claude::child_done(env, &read_stdin()),
        Some("session-context") => hooks::claude::session_context(env, &read_stdin()),
        Some("child-blocked") => hooks::claude::child_blocked(env, &read_stdin()),
        Some("copilot") => {
            let event = args.get(1).map(String::as_str).unwrap_or("");
            hooks::copilot::run(env, event, args.get(2).map(String::as_str), read_stdin);
        }
        _ => {}
    }));
    0
}

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let env = Env::from_process();
    let cmd = args.first().map(String::as_str).unwrap_or("");
    let rest = args.get(1..).unwrap_or(&[]).to_vec();
    if let Some(code) = legacy::start(cmd, &args) {
        std::process::exit(code);
    }
    let code = match cmd {
        "hook" => hook(&rest, &env),
        "agent" => agent::main(&rest, &env),
        "watch" => watch::main(rest.first().map(String::as_str).unwrap_or(""), &env, &mut watch::Stdout),
        "install" => {
            if cfg!(windows) {
                if let Ok(exe) = std::env::current_exe() {
                    selfupdate::cleanup_old(&exe);
                }
            }
            install::main(&rest, env)
        }
        "self-update" => selfupdate::main(&rest, env),
        "uninstall" | "list" => {
            let mut a = vec![cmd.to_string()];
            a.extend(rest);
            install::main(&a, env)
        }
        "doctor" => doctor::main(&rest, env),
        "check-upstream" => {
            let source = match rest.as_slice() {
                [] => tools::Source::Embedded,
                [h] if h == "--help" || h == "-h" => {
                    crate::util::out("usage: hrdr check-upstream [--source <path to a herdr-tools clone>]\n  exit 0: the shipped Herdr mods our clones were cut from are unchanged (or Herdr is not here); 3: one changed");
                    std::process::exit(0);
                }
                [flag, p] if flag == "--source" => {
                    tools::Source::Dir(std::path::absolute(p).unwrap_or_else(|_| std::path::PathBuf::from(p)))
                }
                _ => {
                    crate::util::err("usage: hrdr check-upstream [--source <path to a herdr-tools clone>]");
                    std::process::exit(2);
                }
            };
            let ctx = tools::Ctx::new(env, source);
            upstream::check(&ctx, &mut watch::Stdout)
        }
        "version" | "--version" | "-V" => {
            crate::util::out(&format!("{} {}", legacy::name(), tools::VERSION));
            0
        }
        "help" | "--help" | "-h" => {
            crate::util::out(USAGE);
            0
        }
        _ => {
            crate::util::err(USAGE);
            2
        }
    };
    std::process::exit(code);
}
