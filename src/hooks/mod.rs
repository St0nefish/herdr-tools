// hooks: what the Claude Code and Copilot CLI plugins run. Every hook exits 0 and prints nothing, whatever happens:
// a hook must never fail or slow the agent's session (main.rs also swallows panics for these).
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
