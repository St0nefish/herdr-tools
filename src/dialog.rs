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
//
// Hidden lines. Claude Code writes "↑ 203 more lines" between the options and the key hints (captured). Every prompt it
// drew whole begins with a full-width rule and a title (" Bash command", " Tool use") in all captures, so a screen
// without them does not show the top. Copilot's dialogs begin with the box's top edge (captured); its source puts
// "↓ 9 more lines below · pgdn/space to view before approving" above the question, or a "pgup/pgdn ..." key hint.

use crate::util::sha256_hex;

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
    /// Where the prompt starts in `above`; None when its first line is not on the screen.
    top: Option<usize>,
    question: String,
    /// Option labels in order; the first is always the one-time "Yes", the last always "No".
    options: Vec<String>,
    /// Index of the highlighted option.
    pub marked: usize,
    /// Part of the request is not on the screen, so nobody reading the screen can judge it.
    pub hidden: bool,
    /// The screen down to the last option, for the parent to see.
    pub text: Vec<String>,
}

impl Dialog {
    pub fn last(&self) -> usize {
        self.options.len() - 1
    }
    /// The same prompt, whatever is highlighted. Claude Code's countdown ("will automatically block this request in
    /// 1:58") stands right above the question and goes away at the first key, which moves a prompt taller than the
    /// screen: the text is compared from the question up, as far as both screens show it.
    pub fn same(&self, o: &Dialog) -> bool {
        let (a, b) = (self.fixed(), o.fixed());
        let n = a.len().min(b.len());
        self.question == o.question
            && self.options == o.options
            && (n > 0 || a.len() == b.len())
            && a[a.len() - n..] == b[b.len() - n..]
    }
    /// Names what this prompt asks, so that an answer can say which prompt it was decided on: the request, the question
    /// and the options, as `same` compares them.
    pub fn id(&self) -> String {
        let parts = [self.fixed().join("\n"), self.question.clone(), self.options.join("\n")];
        sha256_hex(parts.join("\0").as_bytes())[..12].to_string()
    }
    /// The prompt's non-blank lines above the question, without the countdown (up to four lines when it wraps). What
    /// stands above the prompt is left out when its first line shows: the transcript there blinks and counts seconds.
    fn fixed(&self) -> Vec<&str> {
        let own = &self.above[self.top.unwrap_or(0)..];
        let mut v: Vec<&str> = own.iter().map(String::as_str).filter(|l| !l.trim().is_empty()).collect();
        let from = v.len().saturating_sub(4);
        if let Some(i) = v[from..].iter().position(|l| l.starts_with(" ⚠ Claude Code will automatically block")) {
            v.truncate(from + i);
        }
        v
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
    let keys: Vec<&str> = hints.trim().split(" · ").filter(|k| !scroll_hint(app, k)).collect();
    match (app, keys.as_slice()) {
        (App::Claude, ["tab to amend", .., "esc to cancel"]) => Some("No"),
        (App::Copilot, ["↑/↓ to navigate", "enter to select", "esc to cancel"]) => {
            Some("No, and tell Copilot what to do differently (Esc to stop)")
        }
        (App::Copilot, ["↑/↓ navigate", .., "enter select", "esc cancel"]) => Some("No (Esc)"),
        _ => None,
    }
}

/// Copilot's key hint when the request does not fit ("pgup/pgdn to scroll", "pgup/pgdn view 9 more to approve").
fn scroll_hint(app: App, key: &str) -> bool {
    app == App::Copilot && key.trim_start().starts_with("pgup/pgdn")
}

/// "↑ 203 more lines" (Claude Code), "↓ 9 more lines below · pgdn/space to scroll" (Copilot).
fn scroll_note(app: App, line: &str) -> bool {
    let t = line.trim();
    t.starts_with(['↑', '↓'])
        && match app {
            App::Claude => t.ends_with(" more lines") || t.ends_with(" more line"),
            App::Copilot => t.contains(" · pg"),
        }
}

/// The first line of the prompt, when it is on the screen: the last one that looks like it, as the transcript above may
/// hold others. Request text cannot pass for it: both programs indent or frame it.
fn prompt_top(app: App, above: &[&str]) -> Option<usize> {
    match app {
        App::Claude => above.windows(2).rposition(|w| {
            w[0].chars().count() >= 10
                && w[0].chars().all(|c| c == '─')
                && w[1].starts_with(' ')
                && !w[1].trim().is_empty()
        }),
        App::Copilot => above.iter().rposition(|l| l.starts_with('╭')),
    }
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
    while i > 0 && (lines[i - 1].trim().is_empty() || (app == App::Claude && scroll_note(app, lines[i - 1]))) {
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
    let first = prompt_top(app, &raw[..top]);
    let hidden = first.is_none()
        || lines[end..hints].iter().any(|l| !l.trim().is_empty()) // Claude Code's note: nothing else is let through
        || lines[hints].split(" · ").any(|k| scroll_hint(app, k))
        || (app == App::Copilot && above.iter().rev().find(|l| !l.trim().is_empty()).is_some_and(|l| scroll_note(app, l)));
    // Control characters could redraw the parent's own terminal.
    let plain = |l: &&str| l.trim_end().chars().filter(|c| !c.is_control()).collect::<String>();
    let text = raw[..end].iter().map(plain).skip_while(|l| l.trim().is_empty()).collect();
    Some(Dialog { above, top: first, question, options, marked: marked?, hidden, text })
}

#[cfg(test)]
mod tests {
    use super::*;

    // Captured with `hc read` from live Claude Code sessions (commands shortened).
    const CLAUDE: &str = "────────────\n Bash command\n Run shell command\n╌╌╌╌╌╌\n │ git push origin --delete old\n╌╌╌╌╌╌\n\n │ Hook PreToolUse:Bash requires confirmation for this command:\n plugin hooks.json to update hooks\n\n Do you want to proceed?\n ❯ 1. Yes\n   2. No\n\n tab to amend · ctrl+x r to report unwanted prompt · esc to cancel\n[hc] only its screen: it is blocked; history is not scrolled in this state\n";
    const CLAUDE3: &str = "────────────\n Bash command\n Rule Bash(gh release create*) from enterprise managed settings says to ask.\n\n Do you want to proceed?\n ❯ 1. Yes\n   2. Yes, and allow /data/workspace/agent-devbox access and hc send * and gh run * commands\n   3. No\n\n tab to amend · ctrl+x r to report unwanted prompt · esc to cancel\n";
    const CLAUDE_TALL: &str = " │ Dangerous rm operation\n ⚠ Claude Code will automatically block this request in 1:58, to avoid holding up an unattended session\n Do you want to proceed?\n   1. Yes\n ❯ 2. No\n ↑ 203 more lines\n tab to amend · ctrl+x ctrl+k twice to stop background agents · esc to cancel\n──────── add-claude-review-action ─\n";
    // Captured from a live Copilot CLI 1.0.129.
    const COPILOT: &str = "╭───────────╮\n│ Create the probe file │\n│ ╭─────────╮ │\n│ │ touch /tmp/lc-cp-probe      │ │\n│ ╰─────────╯ │\n│             │\n│ Do you want to run this command?   │\n│             │\n│ ❯ 1. Yes    │\n│   2. Yes, and don't ask again for `touch` in this repo (/data/workspace/herdr-tools)  │\n│   3. No, and tell Copilot what to do differently (Esc to stop)   │\n│             │\n│ ↑/↓ to navigate · enter to select · esc to cancel     │\n╰───────────╯\n";

    #[test]
    fn captured_prompts_are_recognised() {
        for (app, s, n, marked, hidden) in [
            (App::Claude, CLAUDE, 2, 0, false),
            (App::Claude, CLAUDE3, 3, 0, false),
            (App::Claude, CLAUDE_TALL, 2, 1, true),
            (App::Copilot, COPILOT, 3, 0, false),
        ] {
            let d = parse(app, s).unwrap_or_else(|| panic!("{s}"));
            assert_eq!((d.options.len(), d.marked, d.hidden), (n, marked, hidden), "{s}");
        }
        assert!(parse(App::Copilot, CLAUDE).is_none() && parse(App::Claude, COPILOT).is_none());
    }

    #[test]
    fn copilots_assisted_prompt_from_its_source() {
        let s = COPILOT.replace("No, and tell Copilot what to do differently (Esc to stop)", "No (Esc)").replace(
            "↑/↓ to navigate · enter to select · esc to cancel",
            "↑/↓ navigate · ctrl+e explain · enter select · esc cancel",
        );
        let d = parse(App::Copilot, &s).unwrap();
        assert_eq!((d.last(), d.hidden), (2, false));
        let s =
            s.replace("│ Do you want", "│ ↓ 9 more lines below · pgdn/space to view before approving │\n│ Do you want");
        assert!(parse(App::Copilot, &s).unwrap().hidden);
    }

    #[test]
    fn hidden_lines_are_noticed_in_each_form() {
        for (app, s, from, to) in [
            (App::Claude, CLAUDE, "   2. No\n", "   2. No\n ↑ 203 more lines\n"),
            (App::Claude, CLAUDE, "   2. No\n", "   2. No\n ↓ 1 more line\n"),
            // The top has scrolled off, and the request imitates it: request text is always indented or framed.
            (App::Claude, CLAUDE, "────────────\n Bash", " │ ────────────\n │ Bash"),
            (App::Copilot, COPILOT, "╭───────────╮\n", ""),
            (App::Copilot, COPILOT, "│ Do you", "│ 3 lines above · pgup to scroll up │\n│ ↑ 3 above · ↓ 1 more line below · pgdn/space to scroll │\n│ Do you"),
            (App::Copilot, COPILOT, " · enter to select", " · pgup/pgdn view 9 more to approve · enter to select"),
            (App::Copilot, COPILOT, "esc to cancel", "esc to cancel · pgup/pgdn to scroll"),
        ] {
            let t = s.replace(from, to);
            assert_ne!(t, s);
            assert!(parse(app, &t).unwrap_or_else(|| panic!("{t}")).hidden, "{t}");
        }
        // The words inside the request are not the program's own note.
        let s = CLAUDE.replace("push origin", "push origin\n │ ↑ 203 more lines\n │");
        assert!(!parse(App::Claude, &s).unwrap().hidden);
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
        // As captured: the first key removes the countdown, and the tall prompt slides down by the freed lines.
        let slid: String = std::iter::once(" │ ((fails == 0))")
            .chain(CLAUDE_TALL.lines().filter(|l| !l.contains('⚠')))
            .map(|l| format!("{l}\n").replace("203", "201"))
            .collect();
        assert!(a.same(&parse(App::Claude, &slid).unwrap()));
        assert!(!a.same(&parse(App::Claude, &CLAUDE_TALL.replace("Dangerous", "Other")).unwrap()));
    }

    /// The transcript above a prompt, holding an earlier rule and box, at two moments of its animation.
    const BEFORE: [&str; 2] = [
        "────────────\n Old title\n╭───────────╮\n│ old │\n╰───────────╯\n● Calling x…\n· Crafting… (27s · 1k tokens)\n",
        "────────────\n Old title\n╭───────────╮\n│ old │\n╰───────────╯\n  Calling x…\n✻ Crafting… (28s · 1k tokens)\n",
    ];

    #[test]
    fn the_transcript_above_the_prompt_does_not_count() {
        for (app, s, from) in [(App::Claude, CLAUDE, "--delete old"), (App::Copilot, COPILOT, "lc-cp-probe")] {
            let [a, b] = BEFORE.map(|t| parse(app, &format!("{t}{s}")).unwrap());
            assert!(a.same(&b) && a.id() == b.id(), "{s}");
            assert!(a.same(&parse(app, s).unwrap()) && a.id() == parse(app, s).unwrap().id(), "{s}");
            let other = parse(app, &format!("{}{}", BEFORE[0], s.replace(from, "other"))).unwrap();
            assert!(!a.same(&other) && a.id() != other.id(), "{s}");
        }
        // With no top on the screen every line may be the request's.
        let [a, b] =
            BEFORE.map(|t| parse(App::Claude, &format!("{}{CLAUDE_TALL}", &t[t.find('╰').unwrap()..])).unwrap());
        assert!(!a.same(&b));
    }

    #[test]
    fn the_id_covers_request_question_and_options_but_not_countdown_or_highlight() {
        let id = |app, s: &str| parse(app, s).unwrap_or_else(|| panic!("{s}")).id();
        let a = id(App::Claude, CLAUDE3);
        assert!(a.len() == 12 && a.bytes().all(|b| b.is_ascii_hexdigit()), "{a}");
        let counted = CLAUDE3.replace(
            "\n Do you want",
            " ⚠ Claude Code will automatically block this request in 1:58, to avoid holding up\n an unattended session\n Do you want",
        );
        assert_ne!(counted, CLAUDE3);
        assert_eq!(id(App::Claude, &counted), a);
        assert_eq!(id(App::Claude, &CLAUDE3.replace(" ❯ 1.", "   1.").replace("   3.", " ❯ 3.")), a);
        assert_ne!(id(App::Claude, &CLAUDE3.replace("gh release", "gh repo")), a);
        assert_ne!(id(App::Claude, &CLAUDE3.replace("hc send", "hc kill")), a);
        assert_ne!(id(App::Copilot, &COPILOT.replace("run this", "stop this")), id(App::Copilot, COPILOT));
    }
}
