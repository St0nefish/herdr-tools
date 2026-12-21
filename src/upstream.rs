// upstream.rs: `herdr-tools check-upstream`: tell when a shipped Herdr mod that one of our clones was cut from has
// changed.
//
// Each clone keeps the exact shipped file it was cut from in <folder>/upstream/main.js, described by
// <folder>/upstream/origin.json ({shipped, file, clone, herdr_app, assets[], also[]}); `also` lists further shipped
// files the same folder's clones were cut from ({shipped, file, base, clone}: base is relative to the folder, default
// upstream/<file>; herdr_app defaults to the top-level one). Herdr rewrites shipped mods on every
// start, so after a Herdr update the installed copy can differ from that base: the clone then silently misses
// upstream fixes. This compares the base with the installed shipped file and checks that the shipped assets the
// clone borrows (mods/workspace-chrome/*.svg) still exist. The bases come from this binary, or from a clone given
// with --source.
// Exit: 0 all current (or Herdr not installed here: skipped), 3 a shipped mod or asset changed.
use serde_json::Value;
use std::path::Path;

use crate::tools::{rel_path, resolve_app_home, Ctx, Source};
use crate::util::parse_json;
use crate::watch::Out;

/// One shipped file a clone was cut from: `o` is the origin.json object or one of its `also` entries. A base is
/// `<folder>/<base>` (default `upstream/<file>`). True when it drifted.
struct Folder<'a> {
    home: &'a Path,
    src: &'a Source,
    shown: &'a dyn Fn(&str) -> String,
    name: &'a str,
    origin_rel: &'a str,
    top_app: &'a str,
}

fn check_entry(f: &Folder, o: &serde_json::Map<String, Value>, out: &mut dyn Out) -> bool {
    let Folder { home, src, shown, name: folder, origin_rel, top_app } = *f;
    let s = |k: &str| o.get(k).and_then(Value::as_str).unwrap_or("").to_string();
    let (shipped_name, file, clone, herdr_app) = (s("shipped"), s("file"), s("clone"), s("herdr_app"));
    let herdr_app = if herdr_app.is_empty() { top_app.to_string() } else { herdr_app };
    let base_rel = match o.get("base").and_then(Value::as_str) {
        Some(b) => format!("{folder}/{b}"),
        None => format!("{folder}/upstream/{file}"),
    };
    let mut drift = false;
    let shipped = rel_path(&home.join("mods").join(&shipped_name), &file);
    let Ok(shipped_bytes) = std::fs::read(&shipped) else {
        out.line(&format!(
            "DRIFT {folder}: shipped mod file {} is gone (renamed or removed in this Herdr)",
            shipped.display()
        ));
        return true;
    };
    if src.file(&base_rel).as_deref() == Some(&shipped_bytes[..]) {
        out.line(&format!(
            "ok    {folder}: shipped mods/{shipped_name}/{file} unchanged since the clone was cut (Herdr {herdr_app})"
        ));
    } else {
        drift = true;
        let clone_dir = clone.rsplit_once('/').map(|(d, _)| d.to_string()).unwrap_or_default();
        out.line(&format!(
            "DRIFT {folder}: shipped mods/{shipped_name}/{file} changed since the clone was cut (Herdr {herdr_app}): re-merge.\n  \
             (in a herdr-tools clone) git merge-file {} {} {}\n  \
             # resolve any conflict markers in {}, then: herdr-app check {}\n  \
             # record the new base:\n  \
             cp {} {}   # and set herdr_app in {} to the installed version",
            shown(&clone),
            shown(&base_rel),
            shipped.display(),
            shown(&clone),
            shown(&clone_dir),
            shipped.display(),
            shown(&base_rel),
            shown(origin_rel),
        ));
    }
    for a in o.get("assets").and_then(Value::as_array).into_iter().flatten().filter_map(Value::as_str) {
        if !rel_path(home, a).exists() {
            out.line(&format!("DRIFT {folder}: borrowed shipped asset {a} is gone: the clone shows no icon there"));
            drift = true;
        }
    }
    drift
}

pub fn check(ctx: &Ctx, out: &mut dyn Out) -> i32 {
    check_skipping(ctx, out, &[])
}

/// Like `check`, leaving out the named clone folders (the doctor skips optional mods that are not installed).
pub fn check_skipping(ctx: &Ctx, out: &mut dyn Out, skip: &[&str]) -> i32 {
    let Some(home) = resolve_app_home(ctx) else {
        out.line("skip: no Herdr app home found (set HERDR_APP_HOME)");
        return 0;
    };
    let home = Path::new(&home.path).to_path_buf();
    if !home.join("mods").is_dir() {
        out.line(&format!("skip: no Herdr app home at {} (set HERDR_APP_HOME)", home.display()));
        return 0;
    }
    let src = &ctx.source;
    let shown = |rel: &str| match src {
        Source::Dir(d) => d.join(rel).display().to_string(),
        Source::Embedded => rel.to_string(),
    };
    let mut drift = false;
    for folder in src.upstream_folders() {
        if skip.contains(&folder.as_str()) {
            continue;
        }
        let origin_rel = format!("{folder}/upstream/origin.json");
        let Some(Value::Object(o)) = src.file(&origin_rel).and_then(|b| parse_json(&String::from_utf8_lossy(&b)))
        else {
            out.line(&format!("DRIFT {folder}: {origin_rel} does not parse"));
            drift = true;
            continue;
        };
        let top_app = o.get("herdr_app").and_then(Value::as_str).unwrap_or("").to_string();
        // The top-level entry, then each `also` entry (clones cut from more than one shipped file).
        let mut entries: Vec<&serde_json::Map<String, Value>> = vec![&o];
        let also = o.get("also");
        if also.is_some_and(|a| !a.is_array()) {
            out.line(&format!("DRIFT {folder}: {origin_rel} \"also\" is not an array"));
            drift = true;
        }
        for (i, e) in also.and_then(Value::as_array).into_iter().flatten().enumerate() {
            match e.as_object() {
                Some(e) => entries.push(e),
                None => {
                    out.line(&format!("DRIFT {folder}: {origin_rel} \"also\" entry {i} is not an object"));
                    drift = true;
                }
            }
        }
        let fo = Folder { home: &home, src, shown: &shown, name: &folder, origin_rel: &origin_rel, top_app: &top_app };
        for o in entries {
            drift |= check_entry(&fo, o, out);
        }
    }
    if drift {
        3
    } else {
        0
    }
}
