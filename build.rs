// build.rs: embed the files the installer and check-upstream need (the four Herdr mods, the picker key, the pi
// extension, the shipped-mod bases in <folder>/upstream/) into the binary, so a downloaded herdr-tools can install
// them without a clone. Generated files Herdr writes into a mod folder (see `is_generated`) are left out.
use std::fs;
use std::path::{Path, PathBuf};

const ROOTS: &[&str] = &[
    "agents-bg/mods/agents-bg",
    "agents-bg/upstream",
    "picker-names/mods/picker-names",
    "picker-names/upstream",
    "new-menu-keys/mods/new-menu-keys",
    "new-menu-keys/upstream",
    "sidebar-all/mods/sidebar-all",
    "sidebar-all/upstream",
    "picker-names/keys.json",
    "pi/herdr-tools.ts",
    "pi/skills/agent/SKILL.md",
];

fn is_generated(rel: &str) -> bool {
    let base = rel.rsplit('/').next().unwrap_or(rel);
    matches!(base, "gpui-kit.d.ts" | "herdr.d.ts" | "jsconfig.json") || rel.ends_with(".error")
}

fn walk(root: &Path, rel: &str, out: &mut Vec<(String, PathBuf)>) {
    let p = root.join(rel);
    println!("cargo:rerun-if-changed={}", p.display());
    let meta = fs::metadata(&p).unwrap_or_else(|e| panic!("{}: {e}", p.display()));
    if meta.is_file() {
        if !is_generated(rel) {
            out.push((rel.to_string(), p));
        }
        return;
    }
    let mut names: Vec<String> = fs::read_dir(&p)
        .unwrap_or_else(|e| panic!("{}: {e}", p.display()))
        .filter_map(|e| e.ok().map(|e| e.file_name().to_string_lossy().into_owned()))
        .collect();
    names.sort();
    for n in names {
        walk(root, &format!("{rel}/{n}"), out);
    }
}

fn main() {
    let root = PathBuf::from(std::env::var("CARGO_MANIFEST_DIR").unwrap());
    let mut files = Vec::new();
    for r in ROOTS {
        walk(&root, r, &mut files);
    }
    let mut src = String::from("pub static FILES: &[(&str, &[u8])] = &[\n");
    for (rel, path) in &files {
        src.push_str(&format!("    ({rel:?}, include_bytes!({:?})),\n", path.display().to_string()));
    }
    src.push_str("];\n");
    let out = PathBuf::from(std::env::var("OUT_DIR").unwrap()).join("embedded.rs");
    fs::write(out, src).unwrap();
}
