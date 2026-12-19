// upstream.rs: `herdr-tools check-upstream`: tell when a shipped Herdr mod that one of our clones was cut from has
// changed.
//
// Each clone keeps the exact shipped file it was cut from in <folder>/upstream/main.js, described by
// <folder>/upstream/origin.json ({shipped, file, clone, herdr_app, assets[]}). Herdr rewrites shipped mods on every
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

pub fn check(ctx: &Ctx, out: &mut dyn Out) -> i32 {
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
        let origin_rel = format!("{folder}/upstream/origin.json");
        let Some(Value::Object(o)) = src.file(&origin_rel).and_then(|b| parse_json(&String::from_utf8_lossy(&b)))
        else {
            out.line(&format!("DRIFT {folder}: {origin_rel} does not parse"));
            drift = true;
            continue;
        };
        let s = |k: &str| o.get(k).and_then(Value::as_str).unwrap_or("").to_string();
        let (shipped_name, file, clone, herdr_app) = (s("shipped"), s("file"), s("clone"), s("herdr_app"));
        let base_rel = format!("{folder}/upstream/{file}");
        let shipped = rel_path(&home.join("mods").join(&shipped_name), &file);
        let Ok(shipped_bytes) = std::fs::read(&shipped) else {
            out.line(&format!(
                "DRIFT {folder}: shipped mod file {} is gone (renamed or removed in this Herdr)",
                shipped.display()
            ));
            drift = true;
            continue;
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
                shown(&origin_rel),
            ));
        }
        for a in o.get("assets").and_then(Value::as_array).into_iter().flatten().filter_map(Value::as_str) {
            if !rel_path(&home, a).exists() {
                out.line(&format!("DRIFT {folder}: borrowed shipped asset {a} is gone: the clone shows no icon there"));
                drift = true;
            }
        }
    }
    if drift {
        3
    } else {
        0
    }
}
