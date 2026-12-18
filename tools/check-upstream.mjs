#!/usr/bin/env node
// check-upstream.mjs — tell when a shipped Herdr mod that one of our clones was cut from has changed.
//
// Each clone keeps the exact shipped file it was cut from in <folder>/upstream/main.js, described by
// <folder>/upstream/origin.json ({shipped, file, clone, herdr_app, assets[]}). Herdr rewrites shipped mods on
// every start, so after a Herdr update the installed copy can differ from that base: the clone then silently
// misses upstream fixes. This compares the base with the installed shipped file and checks that the shipped
// assets the clone borrows (mods/workspace-chrome/*.svg) still exist.
//
// Usage: node tools/check-upstream.mjs        (any OS; no dependencies)
// App home: $HERDR_APP_HOME, else ~/.config/herdr-app.
// Exit: 0 all current (or Herdr not installed here: skipped), 3 a shipped mod or asset changed.
import { readFileSync, existsSync, readdirSync } from "node:fs";
import { homedir } from "node:os";
import { join, dirname, relative } from "node:path";
import { fileURLToPath } from "node:url";

const repo = join(dirname(fileURLToPath(import.meta.url)), "..");
const home = process.env.HERDR_APP_HOME || join(homedir(), ".config", "herdr-app");
const rel = (p) => relative(process.cwd(), p) || ".";

if (!existsSync(join(home, "mods"))) {
  console.log(`skip: no Herdr app home at ${home} (set HERDR_APP_HOME)`);
  process.exit(0);
}

let drift = false;
for (const folder of readdirSync(repo, { withFileTypes: true })) {
  const originPath = join(repo, folder.name, "upstream", "origin.json");
  if (!folder.isDirectory() || !existsSync(originPath)) continue;
  const o = JSON.parse(readFileSync(originPath, "utf8"));
  const base = join(repo, folder.name, "upstream", o.file);
  const shipped = join(home, "mods", o.shipped, o.file);
  const clone = join(repo, o.clone);
  if (!existsSync(shipped)) {
    console.log(`DRIFT ${folder.name}: shipped mod file ${shipped} is gone (renamed or removed in this Herdr)`);
    drift = true;
    continue;
  }
  if (readFileSync(base).equals(readFileSync(shipped))) {
    console.log(`ok    ${folder.name}: shipped mods/${o.shipped}/${o.file} unchanged since the clone was cut (Herdr ${o.herdr_app})`);
  } else {
    drift = true;
    console.log(`DRIFT ${folder.name}: shipped mods/${o.shipped}/${o.file} changed since the clone was cut (Herdr ${o.herdr_app}): re-merge.
  git merge-file ${rel(clone)} ${rel(base)} ${shipped}
  # resolve any conflict markers in ${rel(clone)}, then: herdr-app check ${rel(dirname(clone))}
  # record the new base:
  cp ${shipped} ${rel(base)}   # and set herdr_app in ${rel(originPath)} to the installed version`);
  }
  for (const a of o.assets ?? []) {
    if (!existsSync(join(home, a))) {
      console.log(`DRIFT ${folder.name}: borrowed shipped asset ${a} is gone: the clone shows no icon there`);
      drift = true;
    }
  }
}
process.exit(drift ? 3 : 0);
