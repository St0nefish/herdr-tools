// composer.rs: read Claude Code's input box and slash menu from a screen, for `agent slash`. Shapes captured with
// `hc read` from a live Claude Code 2.1.358 (Dec 2026); the screen is plain text, so there are no colours to go by.
//
//     ❯ /effort                 Set the model's effort level      <- the menu, above the box; `❯` is what Enter picks
//       /code-review            3 free /ultrareview · ...
//   ──────────────────────────
//   ❯ /effort                                                     <- the box: between the last two full-width rules
//   ──────────────────────────
//     -- INSERT -- ⏵⏵ auto mode on (shift+tab to cycle)           <- footer
//
// A picker or dialog (`/effort` + Enter, a permission prompt) has no such box: None.

/// Footer lines (status line, mode line) under the box.
const FOOTER_MAX: usize = 6;

#[derive(Debug, PartialEq)]
pub struct Composer {
    /// What the box holds after `❯`, wrapped lines joined with a space.
    pub text: String,
    /// The command the slash menu has highlighted (`/name`, or `/name (alias)`), when a menu is up.
    pub highlighted: Option<String>,
}

impl Composer {
    /// Whether the box holds exactly `want`. Spaces are not compared: where a long line wraps they are lost.
    pub fn holds(&self, want: &str) -> bool {
        let squash = |s: &str| s.chars().filter(|c| !c.is_whitespace()).collect::<String>();
        squash(&self.text) == squash(want)
    }
    /// Whether Enter would run the command `/name`: the menu highlights it by name, by alias, or as `plugin:name`.
    pub fn picks(&self, name: &str) -> bool {
        let Some(h) = &self.highlighted else { return false };
        h.split_whitespace()
            .map(|w| w.trim_matches(['(', ')', ',']).trim_start_matches('/'))
            .any(|w| w == name || w.rsplit_once(':').is_some_and(|(_, short)| short == name))
    }
}

fn rule(line: &str) -> bool {
    line.chars().take_while(|c| *c == '─').count() >= 10
}

/// The input box at the bottom of `screen`, if there is one.
pub fn parse(screen: &str) -> Option<Composer> {
    let lines: Vec<&str> = screen.lines().map(str::trim_end).filter(|l| !l.starts_with("[hc] ")).collect();
    let bottom = lines.iter().rposition(|l| rule(l))?;
    if lines[bottom + 1..].iter().filter(|l| !l.trim().is_empty()).count() > FOOTER_MAX {
        return None;
    }
    let top = lines[..bottom].iter().rposition(|l| rule(l))?;
    let (first, more) = lines[top + 1..bottom].split_first()?;
    let mut text = first.strip_prefix('❯')?.trim().to_string();
    for l in more {
        text.push(' ');
        text.push_str(l.trim());
    }
    // The menu is the unbroken block right above the box; its lines are indented, unlike the transcript's `❯`.
    let highlighted = lines[..top]
        .iter()
        .rev()
        .take_while(|l| !l.is_empty())
        .find_map(|l| l.strip_prefix("  ❯ /"))
        .map(|l| format!("/{}", l.split("  ").next().unwrap_or(l)));
    Some(Composer { text: text.trim().to_string(), highlighted })
}

/// The `hc keys` names that type `text`, one per character. Err is the first character no key name types: `hc keys`
/// takes letters (capitals as `shift+x`; a bare `A` arrives as `a`), digits, space and ' , - . / ; = [ \ ] `.
pub fn keys(text: &str) -> Result<Vec<String>, char> {
    text.chars()
        .map(|c| match c {
            ' ' => Ok("space".to_string()),
            'A'..='Z' => Ok(format!("shift+{}", c.to_ascii_lowercase())),
            'a'..='z' | '0'..='9' | '\'' | ',' | '-' | '.' | '/' | ';' | '=' | '[' | '\\' | ']' | '`' => {
                Ok(c.to_string())
            }
            _ => Err(c),
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    const R: &str = "────────────────────";

    fn screen(menu: &str, boxed: &str) -> String {
        format!("❯ /earlier\n● OK\n\n{menu}{R}\n{boxed}\n{R}\n  status\n  -- INSERT -- ⏵⏵ auto mode on\n")
    }

    #[test]
    fn the_box_and_the_highlighted_menu_entry_are_read() {
        let c = parse(&screen("", "❯\u{a0}")).unwrap();
        assert_eq!((c.text.as_str(), c.highlighted), ("", None));
        let menu = "  ❯ /effort                 Set the effort level\n    /code-review            Review\n";
        let c = parse(&screen(menu, "❯\u{a0}/effort")).unwrap();
        assert!(c.holds("/effort") && c.picks("effort"), "{c:?}");
        assert!(!c.picks("code-review") && !c.picks("eff"), "{c:?}");
    }

    #[test]
    fn aliases_and_plugin_names_are_picked_and_partial_names_are_not() {
        let c = parse(&screen("  ❯ /exit (quit)     Exit the CLI\n", "❯ /quit")).unwrap();
        assert!(c.picks("quit") && c.picks("exit") && !c.picks("qui"), "{c:?}");
        let c = parse(&screen("  ❯ /session:session-end   Wrap up\n", "❯ /session-end")).unwrap();
        assert!(c.picks("session-end") && !c.picks("session"), "{c:?}");
        let c = parse(&screen("  ❯ /copy     Copy\n    /compact     Compact\n", "❯ /co")).unwrap();
        assert!(!c.picks("co") && !c.picks("compact"), "{c:?}");
    }

    #[test]
    fn a_wrapped_line_is_one_text_and_a_stray_character_is_seen() {
        let c = parse(&screen("", "❯ /btw one two\n  three")).unwrap();
        assert!(c.holds("/btw one two three"), "{c:?}");
        assert!(!parse(&screen("", "❯ /efforto")).unwrap().holds("/effort"));
    }

    #[test]
    fn a_picker_a_search_or_a_shell_has_no_box() {
        let picker = "❯ /effort\n▔▔▔▔▔▔▔▔▔▔▔▔\n  Effort\n  enter to save · esc to cancel\n";
        assert_eq!(parse(picker), None);
        assert_eq!(parse(&format!("{R}\n  Search prompts\n  ⌕ abc\n  esc to cancel\n")), None);
        assert_eq!(parse("$ ls\nsrc\n"), None);
        // A box far up the screen is scrollback text, not the box.
        assert_eq!(parse(&format!("{R}\n❯ \n{R}\n1\n2\n3\n4\n5\n6\n7\n")), None);
    }

    #[test]
    fn only_characters_hc_can_type_become_keys() {
        assert_eq!(keys("/a B1").unwrap(), ["/", "a", "space", "shift+b", "1"]);
        for c in ['!', ':', '_', '"', '?', '@', 'é', '\n'] {
            assert_eq!(keys(&format!("/x {c}")), Err(c));
        }
    }
}
