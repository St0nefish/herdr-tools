#!/usr/bin/env node
// sync-lib.mjs: copy the shared hook library from plugins/herdr/lib/ into every other plugin that carries it.
// A plugin is copied into a cache on install and may not reach outside its folder, so each holds a real copy
// (no symlinks: they break on Windows and some installers drop them). tests/lib-sync.test.mjs checks the copies.
// Usage: node tools/sync-lib.mjs [--check]   (--check: exit 1 when a copy differs, change nothing)
import { existsSync, mkdirSync, readFileSync, readdirSync, writeFileSync } from "node:fs";
import { dirname, join } from "node:path";
import { fileURLToPath } from "node:url";

const repo = join(dirname(fileURLToPath(import.meta.url)), "..");
export const SOURCE = join(repo, "plugins", "herdr", "lib");
export const COPIES = [join(repo, "plugins", "herdr-copilot", "lib")];
const check = process.argv.includes("--check");
let stale = 0;
for (const f of readdirSync(SOURCE)) {
  const src = readFileSync(join(SOURCE, f));
  for (const dir of COPIES) {
    const dst = join(dir, f);
    if (existsSync(dst) && readFileSync(dst).equals(src)) continue;
    stale++;
    if (check) console.error(`stale copy: ${dst}`);
    else {
      mkdirSync(dir, { recursive: true });
      writeFileSync(dst, src);
      console.log(`copied ${f} -> ${dst}`);
    }
  }
}
process.exit(check && stale ? 1 : 0);
