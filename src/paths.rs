// paths.rs: per-OS folders, worked out as strings for an injectable platform (the tests check all three OSes).
//   Linux:   data ~/.local/share, state ~/.local/state, config ~/.config (XDG_* override each)
//   macOS:   ~/Library/Application Support for all three (XDG_* still override)
//   Windows: data and state %LOCALAPPDATA%, config %APPDATA% (XDG_* still override)
// Callers add "herdr-tools".
use crate::env::{Env, Platform};

/// Join path parts with the platform's separator (a part that already ends in a separator is not doubled).
pub fn join(p: Platform, parts: &[&str]) -> String {
    let sep = p.sep();
    let mut out = String::new();
    for part in parts {
        if part.is_empty() {
            continue;
        }
        if out.is_empty() {
            out.push_str(part);
            continue;
        }
        let ends = out.ends_with('/') || (p.is_windows() && out.ends_with('\\'));
        if !ends {
            out.push(sep);
        }
        out.push_str(part.trim_start_matches(|c| c == '/' || (p.is_windows() && c == '\\')));
    }
    out
}

/// The user's home folder: $HOME on Unix, %USERPROFILE% on Windows (what Node's os.homedir() reads first).
pub fn home(env: &Env) -> String {
    let key = if env.platform().is_windows() { "USERPROFILE" } else { "HOME" };
    if let Some(h) = env.get(key) {
        return h.to_string();
    }
    #[allow(deprecated)]
    std::env::home_dir().map(|p| p.to_string_lossy().into_owned()).unwrap_or_else(|| ".".into())
}

pub struct BaseDirs {
    pub data: String,
    pub state: String,
    pub config: String,
}

pub fn base_dirs(env: &Env, home: &str) -> BaseDirs {
    let p = env.platform();
    let x = |k: &str| env.get(k).map(str::to_string);
    match p {
        Platform::Windows => {
            let local = x("LOCALAPPDATA").unwrap_or_else(|| join(p, &[home, "AppData", "Local"]));
            let roaming = x("APPDATA").unwrap_or_else(|| join(p, &[home, "AppData", "Roaming"]));
            BaseDirs {
                data: x("XDG_DATA_HOME").unwrap_or_else(|| local.clone()),
                state: x("XDG_STATE_HOME").unwrap_or(local),
                config: x("XDG_CONFIG_HOME").unwrap_or(roaming),
            }
        }
        Platform::Mac => {
            let lib = join(p, &[home, "Library", "Application Support"]);
            BaseDirs {
                data: x("XDG_DATA_HOME").unwrap_or_else(|| lib.clone()),
                state: x("XDG_STATE_HOME").unwrap_or_else(|| lib.clone()),
                config: x("XDG_CONFIG_HOME").unwrap_or(lib),
            }
        }
        Platform::Linux => BaseDirs {
            data: x("XDG_DATA_HOME").unwrap_or_else(|| join(p, &[home, ".local", "share"])),
            state: x("XDG_STATE_HOME").unwrap_or_else(|| join(p, &[home, ".local", "state"])),
            config: x("XDG_CONFIG_HOME").unwrap_or_else(|| join(p, &[home, ".config"])),
        },
    }
}

#[derive(Clone, Debug)]
#[allow(dead_code)]
/// herdr-tools's own folders and files (state, config, data), resolved for one environment.
pub struct ToolsPaths {
    pub data: String,
    pub state: String,
    pub config: String,
    pub drift: String,
    pub alerts: String,
    pub stuck_state: String,
    pub install: String,
    pub copilot: String,
    pub stuck_conf: String,
    /// Where the Node version kept its copy of the watcher (removed on uninstall when the record names it).
    pub legacy_watcher: String,
}

pub fn tools_paths(env: &Env) -> ToolsPaths {
    let p = env.platform();
    let h = home(env);
    let b = base_dirs(env, &h);
    let data = join(p, &[&b.data, "herdr-tools"]);
    let state = join(p, &[&b.state, "herdr-tools"]);
    let config = join(p, &[&b.config, "herdr-tools"]);
    ToolsPaths {
        drift: join(p, &[&state, "drift.json"]),
        alerts: join(p, &[&state, "child-alert.json"]),
        stuck_state: join(p, &[&state, "stuck.json"]),
        install: join(p, &[&state, "install.json"]),
        copilot: join(p, &[&state, "copilot"]),
        stuck_conf: join(p, &[&config, "stuck.env"]),
        legacy_watcher: join(p, &[&data, "watcher"]),
        data,
        state,
        config,
    }
}

/// `~` and `~/x` (or `~\x`) expanded against home.
pub fn expand_tilde(p: Platform, s: &str, home: &str) -> String {
    if s == "~" {
        return home.to_string();
    }
    if let Some(rest) = s.strip_prefix("~/").or_else(|| s.strip_prefix("~\\")) {
        // Like Node's path.join on Windows: the result uses backslashes throughout.
        let rest = if p.is_windows() { rest.replace('/', "\\") } else { rest.to_string() };
        return join(p, &[home, &rest]);
    }
    s.to_string()
}

/// Is this an absolute path on that platform?
pub fn is_absolute(p: Platform, s: &str) -> bool {
    if p.is_windows() {
        let b = s.as_bytes();
        s.starts_with('\\') || s.starts_with('/') || (b.len() >= 3 && b[1] == b':' && (b[2] == b'\\' || b[2] == b'/'))
    } else {
        s.starts_with('/')
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn env(p: Platform, pairs: &[(&str, &str)]) -> Env {
        Env::from_pairs(pairs).with_platform(p)
    }

    #[test]
    fn linux_xdg_defaults_and_overrides() {
        let e = env(Platform::Linux, &[("HOME", "/home/u")]);
        let k = tools_paths(&e);
        assert_eq!(k.state, "/home/u/.local/state/herdr-tools");
        assert_eq!(k.data, "/home/u/.local/share/herdr-tools");
        assert_eq!(k.stuck_conf, "/home/u/.config/herdr-tools/stuck.env");
        assert_eq!(k.install, "/home/u/.local/state/herdr-tools/install.json");
        let e = env(Platform::Linux, &[("HOME", "/home/u"), ("XDG_STATE_HOME", "/s"), ("XDG_CONFIG_HOME", "/c")]);
        let k = tools_paths(&e);
        assert_eq!(k.drift, "/s/herdr-tools/drift.json");
        assert_eq!(k.stuck_conf, "/c/herdr-tools/stuck.env");
        // An empty XDG variable is unset (XDG spec; Node's `||`).
        let e = env(Platform::Linux, &[("HOME", "/home/u"), ("XDG_STATE_HOME", "")]);
        assert_eq!(tools_paths(&e).state, "/home/u/.local/state/herdr-tools");
    }

    #[test]
    fn macos_application_support() {
        let e = env(Platform::Mac, &[("HOME", "/Users/u")]);
        let k = tools_paths(&e);
        assert_eq!(k.state, "/Users/u/Library/Application Support/herdr-tools");
        assert_eq!(k.config, "/Users/u/Library/Application Support/herdr-tools");
        assert_eq!(k.copilot, "/Users/u/Library/Application Support/herdr-tools/copilot");
    }

    #[test]
    fn windows_localappdata_and_appdata() {
        let e = env(
            Platform::Windows,
            &[
                ("USERPROFILE", "C:\\Users\\u"),
                ("LocalAppData", "C:\\Users\\u\\AppData\\Local"),
                ("APPDATA", "C:\\Users\\u\\AppData\\Roaming"),
            ],
        );
        let k = tools_paths(&e);
        assert_eq!(k.state, "C:\\Users\\u\\AppData\\Local\\herdr-tools");
        assert_eq!(k.stuck_conf, "C:\\Users\\u\\AppData\\Roaming\\herdr-tools\\stuck.env");
        let e = env(Platform::Windows, &[("USERPROFILE", "C:\\Users\\u")]);
        assert_eq!(tools_paths(&e).data, "C:\\Users\\u\\AppData\\Local\\herdr-tools");
        assert_eq!(tools_paths(&e).config, "C:\\Users\\u\\AppData\\Roaming\\herdr-tools");
    }

    #[test]
    fn tilde_and_absolute() {
        assert_eq!(expand_tilde(Platform::Linux, "~/x", "/h"), "/h/x");
        assert_eq!(expand_tilde(Platform::Linux, "/a/~b", "/h"), "/a/~b");
        assert_eq!(expand_tilde(Platform::Windows, "~\\x", "C:\\h"), "C:\\h\\x");
        assert_eq!(expand_tilde(Platform::Windows, "~/.config/herdr-app", "C:\\h"), "C:\\h\\.config\\herdr-app");
        assert!(is_absolute(Platform::Windows, "C:\\x") && !is_absolute(Platform::Windows, "x\\y"));
        assert!(is_absolute(Platform::Linux, "/x") && !is_absolute(Platform::Linux, "St0nefish/herdr-tools"));
    }
}
