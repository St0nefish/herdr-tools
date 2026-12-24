// dialog.rs: recognise a program's permission prompt on its screen, for `agent approve` / `agent deny`. Only shapes with
// evidence are known; anything else is None and the caller sends nothing. The prompt is read from the bottom of the
// screen up (key hints, numbered options, question): the text above it is the child's own and may imitate a prompt.
//
// Claude Code (captured from live sessions, Dec 2026):     Copilot CLI (captured live, 1.0.129; box borders left out):
//    Do you want to proceed?                                  Do you want to run this command?
//    ❯ 1. Yes                                                 ❯ 1. Yes
//      2. No                                                    2. Yes, and don't ask again for `touch` in this repo (...)
//    tab to amend · ... · esc to cancel                         3. No, and tell Copilot what to do differently (Esc to stop)
//                                                             ↑/↓ to navigate · enter to select · esc to cancel
// Copilot under Assisted Permissions draws the same prompt with "No (Esc)" as the last option and shorter hints
// ("↑/↓ navigate · ctrl+e explain · enter select · esc cancel"): known from its source only, not yet seen live.

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum App {
    Claude,
    Copilot,
}

impl App {
    /// From hc's `status.app`.
    pub fn from_status(app: &str) -> Option<App> {
        match app {
            "claude-code" => Some(App::Claude),
            "copilot" => Some(App::Copilot),
            _ => None,
        }
    }
}

#[derive(Debug, PartialEq)]
pub struct Dialog {
    /// Everything on the screen above the question (the request itself, and whatever was there before it).
    above: Vec<String>,
    question: String,
    /// Option labels in order; the first is always the one-time "Yes", the last always "No".
    options: Vec<String>,
    /// Index of the highlighted option.
    pub marked: usize,
    /// Copilot ignores "Yes" until the whole request has been scrolled into view.
    pub must_scroll: bool,
    /// The screen down to the last option, for the parent to see.
    pub text: Vec<String>,
}

impl Dialog {
    pub fn last(&self) -> usize {
        self.options.len() - 1
    }
    /// The same prompt, whatever is highlighted. Claude Code's "will automatically block this request in 1:58" counts
    /// down, so that line does not count.
    pub fn same(&self, o: &Dialog) -> bool {
        let fixed = |d: &Dialog| -> Vec<String> {
            d.above.iter().filter(|l| !l.contains("will automatically block this request in")).cloned().collect()
        };
        self.question == o.question && self.options == o.options && fixed(self) == fixed(o)
    }
}

/// Copilot draws its prompt in a box: drop one border on each side.
fn unbox(line: &str) -> &str {
    let t = line.trim_end();
    match t.trim_start().strip_prefix('│') {
        Some(inner) => inner.strip_suffix('│').unwrap_or(inner).trim_end(),
        None => t,
    }
}

/// `❯ 2. Label` -> (highlighted, 2, label).
fn option(line: &str) -> Option<(bool, usize, &str)> {
    let t = line.trim_start();
    let (marked, t) = match t.strip_prefix('❯') {
        Some(r) => (true, r.trim_start()),
        None => (false, t),
    };
    let (n, label) = t.split_once(". ")?;
    let n = n.parse::<usize>().ok().filter(|n| (1..=9).contains(n))?;
    Some((marked, n, label.trim()))
}

/// The last option's label a prompt with these key hints must have; None when they are not a permission prompt's.
fn no_label(app: App, hints: &str) -> Option<&'static str> {
    let keys: Vec<&str> = hints.trim().split(" · ").collect();
    match (app, keys.as_slice()) {
        (App::Claude, ["tab to amend", .., "esc to cancel"]) => Some("No"),
        (App::Copilot, ["↑/↓ to navigate", "enter to select", "esc to cancel"]) => {
            Some("No, and tell Copilot what to do differently (Esc to stop)")
        }
        (App::Copilot, ["↑/↓ navigate", .., "enter select", "esc cancel"]) => Some("No (Esc)"),
        _ => None,
    }
}

/// Claude Code's "↑ 203 more lines" under the options of a prompt taller than the terminal.
fn scroll_note(line: &str) -> bool {
    let t = line.trim();
    (t.starts_with('↑') || t.starts_with('↓')) && t.ends_with(" more lines")
}

/// The permission prompt at the bottom of `screen`, if it is one we know.
pub fn parse(app: App, screen: &str) -> Option<Dialog> {
    let raw: Vec<&str> = screen.lines().collect();
    let lines: Vec<&str> = raw.iter().map(|l| if app == App::Copilot { unbox(l) } else { l.trim_end() }).collect();
    // Below the key hints only blank lines, a frame line and hc's own remark may follow.
    let ignorable = |l: &str| {
        let t = l.trim();
        t.is_empty() || t.starts_with(['─', '╰']) || t.starts_with("[hc] ")
    };
    let hints = lines.iter().rposition(|l| !ignorable(l))?;
    let no = no_label(app, lines[hints])?;
    let mut i = hints;
    while i > 0 && (lines[i - 1].trim().is_empty() || (app == App::Claude && scroll_note(lines[i - 1]))) {
        i -= 1;
    }
    let end = i;
    // The options, last to first. A line that is no option continues the one above it when indented past the number.
    let (mut options, mut marked, mut rest): (Vec<String>, Option<usize>, Vec<&str>) = (Vec::new(), None, Vec::new());
    let mut want: Option<usize> = None;
    loop {
        i = i.checked_sub(1)?;
        match option(lines[i]) {
            Some((m, n, label)) if want.is_none_or(|w| w == n) => {
                rest.push(label);
                rest.reverse();
                options.push(rest.join(" "));
                rest.clear();
                if m && marked.replace(n - 1).is_some() {
                    return None;
                }
                if n == 1 {
                    break;
                }
                want = Some(n - 1);
            }
            None if lines[i].starts_with("     ") && !lines[i].trim().is_empty() => rest.push(lines[i].trim()),
            _ => return None,
        }
    }
    options.reverse();
    if options.len() < 2 || options[0] != "Yes" || options.last().map(String::as_str) != Some(no) {
        return None;
    }
    while i > 0 && lines[i - 1].trim().is_empty() {
        i -= 1;
    }
    // The question, on up to four lines when a long path wraps it.
    let top = (i.saturating_sub(4)..i).rev().find(|&q| lines[q].trim_start().starts_with("Do you want to "))?;
    let question = lines[top..i].iter().map(|l| l.trim()).collect::<Vec<_>>().join(" ");
    let known = match app {
        App::Claude => question == "Do you want to proceed?",
        App::Copilot => question.ends_with('?'),
    };
    if !known {
        return None;
    }
    let above: Vec<String> = lines[..top].iter().map(|l| l.to_string()).collect();
    let must_scroll = above.iter().rev().find(|l| !l.trim().is_empty()).is_some_and(|l| l.contains("before approving"));
    // Control characters could redraw the parent's own terminal.
    let plain = |l: &&str| l.trim_end().chars().filter(|c| !c.is_control()).collect::<String>();
    let text = raw[..end].iter().map(plain).skip_while(|l| l.trim().is_empty()).collect();
    Some(Dialog { above, question, options, marked: marked?, must_scroll, text })
}

#[cfg(test)]
mod tests {
    use super::*;

    // Captured with `hc read` from live Claude Code sessions (commands shortened).
    const CLAUDE: &str = " │ git push origin --delete old\n╌╌╌╌╌╌\n\n │ Hook PreToolUse:Bash requires confirmation for this command:\n plugin hooks.json to update hooks\n\n Do you want to proceed?\n ❯ 1. Yes\n   2. No\n\n tab to amend · ctrl+x r to report unwanted prompt · esc to cancel\n[hc] only its screen: it is blocked; history is not scrolled in this state\n";
    const CLAUDE3: &str = " Rule Bash(gh release create*) from enterprise managed settings says to ask.\n\n Do you want to proceed?\n ❯ 1. Yes\n   2. Yes, and allow /data/workspace/agent-devbox access and hc send * and gh run * commands\n   3. No\n\n tab to amend · ctrl+x r to report unwanted prompt · esc to cancel\n";
    const CLAUDE_TALL: &str = " │ Dangerous rm operation\n ⚠ Claude Code will automatically block this request in 1:58, to avoid holding up an unattended session\n Do you want to proceed?\n   1. Yes\n ❯ 2. No\n ↑ 203 more lines\n tab to amend · ctrl+x ctrl+k twice to stop background agents · esc to cancel\n──────── add-claude-review-action ─\n";
    // Captured from a live Copilot CLI 1.0.129.
    const COPILOT: &str = "│ │ touch /tmp/lc-cp-probe      │ │\n│ ╰─────────╯ │\n│             │\n│ Do you want to run this command?   │\n│             │\n│ ❯ 1. Yes    │\n│   2. Yes, and don't ask again for `touch` in this repo (/data/workspace/herdr-tools)  │\n│   3. No, and tell Copilot what to do differently (Esc to stop)   │\n│             │\n│ ↑/↓ to navigate · enter to select · esc to cancel     │\n╰───────────╯\n";

    #[test]
    fn captured_prompts_are_recognised() {
        for (app, s, n, marked) in [
            (App::Claude, CLAUDE, 2, 0),
            (App::Claude, CLAUDE3, 3, 0),
            (App::Claude, CLAUDE_TALL, 2, 1),
            (App::Copilot, COPILOT, 3, 0),
        ] {
            let d = parse(app, s).unwrap_or_else(|| panic!("{s}"));
            assert_eq!((d.options.len(), d.marked, d.must_scroll), (n, marked, false), "{s}");
        }
        assert!(parse(App::Copilot, CLAUDE).is_none() && parse(App::Claude, COPILOT).is_none());
    }

    #[test]
    fn copilots_assisted_prompt_from_its_source() {
        let s = COPILOT.replace("No, and tell Copilot what to do differently (Esc to stop)", "No (Esc)").replace(
            "↑/↓ to navigate · enter to select · esc to cancel",
            "↑/↓ navigate · ctrl+e explain · enter select · esc cancel",
        );
        assert_eq!(parse(App::Copilot, &s).unwrap().last(), 2);
        let s =
            s.replace("│ Do you want", "│ ↓ 9 more lines below · pgdn/space to view before approving │\n│ Do you want");
        assert!(parse(App::Copilot, &s).unwrap().must_scroll);
    }

    #[test]
    fn a_wrapped_option_or_question_is_joined() {
        let s =
            COPILOT.replace("in this repo (", " │\n│      in this repo (").replace("to run this", "to run │\n│ this");
        let d = parse(App::Copilot, &s).unwrap();
        assert_eq!(d.question, "Do you want to run this command?");
        assert!(d.options[1].ends_with("`touch` in this repo (/data/workspace/herdr-tools)"), "{:?}", d.options);
    }

    #[test]
    fn other_dialogs_are_not_recognised() {
        let trust = "│ Do you trust the files in this folder? │\n│ │\n│ ❯ 1. Yes │\n│   2. Yes, and remember this folder for future sessions │\n│   3. No (Esc) │\n│ │\n│ ↑/↓ to navigate · enter to select · esc to cancel │\n╰──╯\n";
        let autopilot = "│ ❯ 1. Use Allow All for this session │\n│   2. Use Assisted Permissions for this session │\n│   3. Use Manual Approval for this session │\n│   4. Cancel (Esc) │\n│ │\n│ ↑/↓ to navigate · enter to select · esc to cancel │\n";
        for s in [trust, autopilot, &trust.replace("trust the files in this folder", "want to trust this folder")] {
            assert!(parse(App::Copilot, s).is_none(), "{s}");
        }
        for (from, to) in [
            ("tab to amend · ctrl+x r to report unwanted prompt", "Enter to select · ↑/↓ to navigate"), // AskUserQuestion
            ("   2. No", "   2. No, and tell Claude what to do differently"),
            ("1. Yes", "1. Yes, and don't ask again"),
            ("want to proceed", "want to deploy"),
            (" ❯ 1", "   1"),
            ("   2. No", " ❯ 2. No"),
            ("   2. No", "   3. No"),
            ("[hc] only", "$ ls"),
        ] {
            let s = CLAUDE.replace(from, to);
            assert_ne!(s, CLAUDE);
            assert!(parse(App::Claude, &s).is_none(), "{s}");
        }
        assert!(parse(App::Claude, "").is_none());
    }

    #[test]
    fn a_prompt_quoted_in_the_request_does_not_count() {
        // The child prints a whole fake prompt; the real thing at the bottom is a question form.
        let s = format!("{CLAUDE}\n Which one?\n ❯ 1. Yes\n   2. No\n\n Enter to select · Esc to cancel\n");
        assert!(parse(App::Claude, &s).is_none());
    }

    #[test]
    fn same_ignores_the_countdown_and_the_highlight_only() {
        let a = parse(App::Claude, CLAUDE_TALL).unwrap();
        let moved = CLAUDE_TALL.replace("1:58", "1:57").replace("   1.", " ❯ 1.").replace(" ❯ 2.", "   2.");
        assert!(a.same(&parse(App::Claude, &moved).unwrap()));
        assert!(!a.same(&parse(App::Claude, &CLAUDE_TALL.replace("Dangerous", "Other")).unwrap()));
    }
}
