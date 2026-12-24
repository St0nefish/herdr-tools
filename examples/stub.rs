// stub: the stand-in programs the tests run in place of hc, claude, copilot, herdr-app, pi and a notifier. One
// binary; the tests link it under each name and it acts by the name it was started as (argv[0]). Built by
// `cargo test` (it is an example, so `cargo install` never installs it).
//
// Every call is appended to $STUB_LOG as a JSON array: hc logs its bare arguments, the others ["<name>", ...args].
// Behaviour comes from the JSON file $STUB_CONF, re-read on every call:
//   hc:   get:   {"<addr>": <object | raw string | null (fails)>, "*": default}
//         ls:    <object | raw string>   (absent: `hc ls` fails)
//         ls_seq: [<object>, ...]        (answers `hc ls` one per call, the last repeats; $STUB_CONF.lsn counts)
//         wait, read, run: <object | raw string> printed by `hc wait` / `hc read` / `hc run` (absent: nothing)
//         read_seq: ["text", ...]        (answers `hc read` one per call, the last repeats; $STUB_CONF.readn counts;
//                                         with --lines it shows the current one again and does not count)
//         read_lines: "text"             (answers `hc read ... --lines <n>`: history plus screen)
//         err:   {"run": "text"}         (stderr text when that subcommand is made to fail)
//         fail:  {"send": true, ...}     (that subcommand exits 1)
//         hang:  {"send": true, ...}     (that subcommand hangs: writes its pid to $STUB_CONF.hang.pid, exits after
//                                         hang_max_s, default 30 s, so a caller that fails to kill it leaves no straggler)
//         delay: [{"cmd": "label", "match": "\"w\":2000", "ms": 600}] (sleep first when an argument contains match)
//         store: true                    (`label` writes go to $STUB_CONF.labels.json and `get` returns them)
//   <name> (claude, copilot, herdr-app, pi): {version, plugin_version, fail: {"<subcommand words>": true},
//         initial: {plugins: [...], marketplaces: [...]}, home_line, check_fail, layout, layout_raw (written verbatim), layout_none (write no file)}
// Plugin state lives in $STUB_CONF.<name>.state.json, so install/uninstall change what `plugin list` says.
use serde_json::{json, Value};
use std::fs;
use std::io::{Read, Write};
use std::path::Path;
use std::time::Duration;

fn env(k: &str) -> String {
    std::env::var(k).unwrap_or_default()
}

fn log(entry: &Value) {
    if let Ok(mut f) = fs::OpenOptions::new().append(true).create(true).open(env("STUB_LOG")) {
        let _ = f.write_all(format!("{entry}\n").as_bytes());
    }
}

fn read(p: &str) -> Option<Value> {
    serde_json::from_str(&fs::read_to_string(p).ok()?).ok()
}

fn out(s: &str) {
    let mut o = std::io::stdout();
    let _ = o.write_all(s.as_bytes());
    let _ = o.flush();
}

fn main() {
    let mut argv = std::env::args();
    let arg0 = argv.next().unwrap_or_default();
    let args: Vec<String> = argv.collect();
    let file = Path::new(&arg0).file_name().map(|f| f.to_string_lossy().into_owned()).unwrap_or_default();
    let name = file.strip_suffix(".exe").unwrap_or(&file).to_string();
    let code = match name.as_str() {
        "hc" => hc(&args),
        "notify" => {
            let mut e = vec![json!("notify")];
            e.extend(args.iter().map(|a| json!(a)));
            log(&Value::Array(e));
            0
        }
        n => cli(n, &args),
    };
    std::process::exit(code);
}

fn hc(args: &[String]) -> i32 {
    if args.first().map(String::as_str) == Some("--version") {
        out("hc 0.1.23\n");
        return 0;
    }
    let conf = read(&env("STUB_CONF")).unwrap_or(json!({}));
    let cmd = args.first().cloned().unwrap_or_default();
    let store_file = format!("{}.labels.json", env("STUB_CONF"));
    log(&json!(args));
    // A real hc may read stdin: this one drains it, so a caller that shares its stdin would lose data.
    if cmd == "send" {
        let mut sink = Vec::new();
        let _ = std::io::stdin().read_to_end(&mut sink);
    }
    if conf["hang"][&cmd] == json!(true) {
        // Record who hangs (tests check the caller killed it), and give up on our own after a bounded time so a
        // broken caller never leaves a stub running after the tests.
        let _ = std::fs::write(format!("{}.hang.pid", env("STUB_CONF")), std::process::id().to_string());
        let limit = conf["hang_max_s"].as_u64().unwrap_or(30);
        std::thread::sleep(Duration::from_secs(limit));
        return 1;
    }
    if let Some(d) = conf["delay"].as_array().and_then(|a| {
        a.iter().find(|x| x["cmd"] == json!(cmd) && args.iter().any(|g| g.contains(x["match"].as_str().unwrap_or(""))))
    }) {
        std::thread::sleep(Duration::from_millis(d["ms"].as_u64().unwrap_or(0)));
    }
    if conf["fail"][&cmd] == json!(true) {
        if let Some(m) = conf["err"][&cmd].as_str() {
            eprintln!("{m}");
        }
        return 1;
    }
    let store = conf["store"] == json!(true);
    match cmd.as_str() {
        "get" => {
            let addr = args.get(1).cloned().unwrap_or_default();
            let get = conf["get"].as_object().cloned().unwrap_or_default();
            let v =
                if get.contains_key(&addr) { get[&addr].clone() } else { get.get("*").cloned().unwrap_or(Value::Null) };
            match v {
                Value::Null => return 3,
                Value::String(s) => out(&s),
                mut o => {
                    if store {
                        if let Some(Value::Object(s)) = read(&store_file).and_then(|st| st.get(&addr).cloned()) {
                            if !o["labels"].is_object() {
                                o["labels"] = json!({});
                            }
                            for (k, v) in s {
                                o["labels"][k] = v;
                            }
                        }
                    }
                    out(&o.to_string());
                }
            }
        }
        // wait / read: print the configured answer (`wait`: an object or raw string; `read`: text).
        "read" if conf["read_lines"].is_string() && args.iter().any(|a| a == "--lines") => {
            out(conf["read_lines"].as_str().unwrap_or(""));
        }
        "read" if conf["read_seq"].is_array() => {
            let counter = format!("{}.readn", env("STUB_CONF"));
            let n: usize = fs::read_to_string(&counter).ok().and_then(|t| t.trim().parse().ok()).unwrap_or(0);
            if !args.iter().any(|a| a == "--lines") {
                let _ = fs::write(&counter, (n + 1).to_string());
            }
            let seq = conf["read_seq"].as_array().unwrap();
            out(seq[n.min(seq.len() - 1)].as_str().unwrap_or(""));
        }
        "wait" | "read" | "run" => match &conf[cmd.as_str()] {
            Value::Null => {}
            Value::String(t) => out(t),
            v => out(&v.to_string()),
        },
        // ls_seq: [answer, answer, ...] one per call (the last repeats), for tests that need `hc ls` to change over time.
        "ls" if conf["ls_seq"].is_array() => {
            let counter = format!("{}.lsn", env("STUB_CONF"));
            let n: usize = fs::read_to_string(&counter).ok().and_then(|t| t.trim().parse().ok()).unwrap_or(0);
            let _ = fs::write(&counter, (n + 1).to_string());
            let seq = conf["ls_seq"].as_array().unwrap();
            out(&seq[n.min(seq.len() - 1)].to_string());
        }
        "ls" => match &conf["ls"] {
            Value::Null => return 1,
            Value::String(s) => out(s),
            v => out(&v.to_string()),
        },
        "label" if store => {
            let mut s = read(&store_file).unwrap_or(json!({}));
            let addr = args.get(1).cloned().unwrap_or_default();
            if !s[&addr].is_object() {
                s[&addr] = json!({});
            }
            for kv in args.iter().skip(2) {
                let (k, v) = kv.split_once('=').unwrap_or((kv, ""));
                let m = s[&addr].as_object_mut().unwrap();
                if v.is_empty() {
                    m.shift_remove(k);
                } else {
                    m.insert(k.to_string(), json!(v));
                }
            }
            let _ = fs::write(&store_file, s.to_string());
        }
        _ => {}
    }
    0
}

fn cli(name: &str, args: &[String]) -> i32 {
    let conf = read(&env("STUB_CONF")).and_then(|c| c.get(name).cloned()).unwrap_or(json!({}));
    let mut e = vec![json!(name)];
    e.extend(args.iter().map(|a| json!(a)));
    log(&Value::Array(e));
    let state_file = format!("{}.{name}.state.json", env("STUB_CONF"));
    let load = || {
        read(&state_file).unwrap_or_else(|| {
            json!({"plugins": conf["initial"]["plugins"].as_array().cloned().unwrap_or_default(),
                   "marketplaces": conf["initial"]["marketplaces"].as_array().cloned().unwrap_or_default()})
        })
    };
    let save = |s: &Value| {
        let _ = fs::write(&state_file, s.to_string());
    };
    let words = args.iter().filter(|a| !a.starts_with('-')).take(3).cloned().collect::<Vec<_>>().join(" ");
    if conf["fail"].as_object().is_some_and(|f| f.keys().any(|k| words.starts_with(k.as_str()))) {
        eprintln!("{name}: forced failure for {words}");
        return 1;
    }
    if name == "copilot" && args.first().map(String::as_str) == Some("plugin") && env("COPILOT_AUTO_UPDATE") != "false"
    {
        eprintln!("copilot stub: COPILOT_AUTO_UPDATE must be false");
        return 9;
    }
    if args.first().map(String::as_str) == Some("--version") {
        let dflt = match name {
            "claude" => "2.1.352 (Claude Code)",
            "copilot" => "GitHub Copilot CLI 1.0.124.",
            "pi" => "1.10.0",
            "herdr-app" => "herdr-app 0.1.21",
            _ => "0.0.0",
        };
        out(&format!("{}\n", conf["version"].as_str().unwrap_or(dflt)));
        return 0;
    }
    let a = |i: usize| args.get(i).map(String::as_str).unwrap_or("");
    if name == "claude" || name == "copilot" {
        if a(0) != "plugin" {
            return 0;
        }
        let mut s = load();
        let id = if name == "claude" { "herdr@herdr-tools" } else { "herdr-copilot@herdr-tools" };
        let ver = conf["plugin_version"].as_str().unwrap_or(env!("CARGO_PKG_VERSION")).to_string();
        match (a(1), a(2)) {
            ("list", _) => {
                if name == "claude" {
                    out(&format!("{}\n", s["plugins"]));
                } else {
                    let mut t = String::from(
                        "Built-in plugins:\n  \u{2022} computer-use (v0.1.102) [disabled]\n\nInstalled plugins:\n",
                    );
                    for p in s["plugins"].as_array().cloned().unwrap_or_default() {
                        // Copilot CLI 1.0.129 marks nothing on an enabled plugin; a disabled one is assumed to read
                        // like a disabled built-in.
                        let en = if p["enabled"] == json!(false) { " [disabled]" } else { "" };
                        t.push_str(&format!(
                            "  \u{2022} {} (v{}){en}\n",
                            p["id"].as_str().unwrap_or(""),
                            p["version"].as_str().unwrap_or("")
                        ));
                    }
                    out(&t);
                }
            }
            ("install", _) => {
                s["plugins"]
                    .as_array_mut()
                    .unwrap()
                    .push(json!({"id": id, "version": ver, "scope": "user", "enabled": true}));
                save(&s);
            }
            ("uninstall", _) => {
                s["plugins"].as_array_mut().unwrap().retain(|p| p["id"] != json!(id));
                save(&s);
            }
            ("marketplace", "list") => {
                let names: Vec<String> = s["marketplaces"]
                    .as_array()
                    .unwrap()
                    .iter()
                    .filter_map(|n| n.as_str().map(str::to_string))
                    .collect();
                if name == "claude" {
                    let v: Vec<Value> = names.iter().map(|n| json!({"name": n})).collect();
                    out(&format!("{}\n", Value::Array(v)));
                } else {
                    let lines: Vec<String> = names.iter().map(|n| format!("  \u{2022} {n} (GitHub: x/y)")).collect();
                    out(&format!("Registered marketplaces:\n{}\n", lines.join("\n")));
                }
            }
            ("marketplace", "add") => {
                let m = s["marketplaces"].as_array_mut().unwrap();
                if !m.contains(&json!("herdr-tools")) {
                    m.push(json!("herdr-tools"));
                }
                save(&s);
            }
            ("marketplace", "remove") => {
                let gone = a(3).to_string();
                s["marketplaces"].as_array_mut().unwrap().retain(|n| n.as_str() != Some(gone.as_str()));
                save(&s);
            }
            _ => {}
        }
        return 0;
    }
    if name == "herdr-app" {
        match a(0) {
            "--help" => {
                let hl = conf["home_line"].as_str().map(|h| format!("\n{h}")).unwrap_or_default();
                out(&format!("herdr-app: the Herdr desktop app.\n\nUsage:\n  herdr-app check <mod folder>\n{hl}\n"));
            }
            "check" => {
                if conf["check_fail"] == json!(true) {
                    out(&format!("check failed: {}\n  boom\n", a(1)));
                    return 1;
                }
                out(&format!("check passed: {}\n", a(1)));
            }
            "do" if a(1) == "layout.clone" => {
                let j: Value = serde_json::from_str(a(2)).unwrap_or(json!({}));
                let home = std::env::var("HERDR_APP_HOME")
                    .unwrap_or_else(|_| conf["layouts_home"].as_str().unwrap_or("").into());
                let dir = Path::new(&home).join("layouts");
                let _ = fs::create_dir_all(&dir);
                let layout = if conf["layout"].is_null() { json!({}) } else { conf["layout"].clone() };
                let text = conf["layout_raw"].as_str().map(str::to_string).unwrap_or_else(|| layout.to_string());
                if !conf["layout_none"].as_bool().unwrap_or(false) {
                    let _ = fs::write(dir.join(format!("{}.json", j["as"].as_str().unwrap_or("x"))), text);
                }
                out("{\"ok\":true}\n");
            }
            _ => {}
        }
    }
    0
}
