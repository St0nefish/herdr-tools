// hooks: what the Claude Code and Copilot CLI plugins run. Every hook exits 0, whatever happens, and prints nothing
// (the one exception: the session-context hooks print their context JSON, only inside herdr): a hook must never fail
// or slow the agent's session (main.rs also swallows panics for these).
pub mod claude;
pub mod copilot;

use crate::env::Env;
use crate::proc::hc_program;
use crate::util::safe_addr;

/// $HC_TERMINAL_ID when it is a plain terminal address and hc can be found; None means "do nothing".
pub fn terminal_id(env: &Env) -> Option<String> {
    let tid = env.get("HC_TERMINAL_ID")?;
    if !safe_addr(tid) || hc_program(env).is_none() {
        return None;
    }
    Some(tid.to_string())
}

/// The Herdr context a session starts with (Claude `hook session-context`, Copilot `sessionStart`): its own terminal
/// address and where to read the current manuals. One place, so both agents get the same words; only the name of the
/// agent skill differs (Claude: `herdr:agent`, the plugin-namespaced name; Copilot: `agent`).
pub fn session_context(tid: &str, skill: &str) -> String {
    format!(
        "Herdr: your herdr terminal address is {tid} (env HC_TERMINAL_ID); there is no HERDR_ENV.\n\
         To start, read, message or wait on other terminals, run `hc --skill` for the current manual.\n\
         For the window's spaces and tabs, run `herdr-app --skill`.\n\
         The old `herdr` TUI and its HERDR_* integration are gone: ignore `herdr --skill` and `herdr agent` output.\n\
         For other Claude/agent sessions (your parent, children, peers) use the `{skill}` skill \
         (`hrdr agent tell|read|ls|spawn|wait|approve|deny|close`), never raw `hc`."
    )
}
