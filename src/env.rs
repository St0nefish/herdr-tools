// env.rs: the process environment as a value (so path and program logic can be tested with another OS's rules),
// and the platform those rules come from.
use std::collections::BTreeMap;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Platform {
    Linux,
    Mac,
    Windows,
}

impl Platform {
    pub fn host() -> Platform {
        if cfg!(windows) {
            Platform::Windows
        } else if cfg!(target_os = "macos") {
            Platform::Mac
        } else {
            Platform::Linux
        }
    }
    pub fn is_windows(self) -> bool {
        self == Platform::Windows
    }
    pub fn sep(self) -> char {
        if self.is_windows() {
            '\\'
        } else {
            '/'
        }
    }
}

/// Environment variables. On Windows names are matched case-insensitively, like the OS does.
#[derive(Clone, Debug, Default)]
pub struct Env {
    vars: BTreeMap<String, String>,
    pub platform: Option<Platform>,
}

impl Env {
    pub fn from_process() -> Env {
        let vars =
            std::env::vars_os().filter_map(|(k, v)| Some((k.into_string().ok()?, v.into_string().ok()?))).collect();
        Env { vars, platform: None }
    }

    #[cfg_attr(not(test), allow(dead_code))]
    pub fn from_pairs(pairs: &[(&str, &str)]) -> Env {
        Env { vars: pairs.iter().map(|(k, v)| (k.to_string(), v.to_string())).collect(), platform: None }
    }

    #[cfg_attr(not(test), allow(dead_code))]
    pub fn with_platform(mut self, p: Platform) -> Env {
        self.platform = Some(p);
        self
    }

    pub fn platform(&self) -> Platform {
        self.platform.unwrap_or_else(Platform::host)
    }

    /// The value, if set (possibly empty).
    pub fn raw(&self, key: &str) -> Option<&str> {
        if let Some(v) = self.vars.get(key) {
            return Some(v);
        }
        if self.platform().is_windows() {
            return self.vars.iter().find(|(k, _)| k.eq_ignore_ascii_case(key)).map(|(_, v)| v.as_str());
        }
        None
    }

    /// The value if set and not empty (JavaScript's `env.X || default`).
    pub fn get(&self, key: &str) -> Option<&str> {
        self.raw(key).filter(|v| !v.is_empty())
    }

    pub fn set(&mut self, key: &str, val: &str) {
        self.vars.insert(key.to_string(), val.to_string());
    }

    pub fn is(&self, key: &str, want: &str) -> bool {
        self.raw(key) == Some(want)
    }

    /// A test seam (a stand-in program, a shorter timeout): read in debug builds, which is what the test suites run,
    /// and ignored by a release build, so a stray variable cannot swap a program or a timeout under a user.
    pub fn test_seam(&self, key: &str) -> Option<&str> {
        if cfg!(debug_assertions) {
            self.get(key)
        } else {
            None
        }
    }
}
