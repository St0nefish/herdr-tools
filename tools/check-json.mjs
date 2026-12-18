#!/usr/bin/env node
// check-json.mjs: every JSON file the repo ships parses (manifests, hooks, mod.json, keys.json, upstream records).
// Usage: node tools/check-json.mjs   Exit 1 when one does not parse.
import { readFileSync, readdirSync } from "node:fs";
import { dirname, join, relative } from "node:path";
import { fileURLToPath } from "node:url";

const repo = join(dirname(fileURLToPath(import.meta.url)), "..");
const skip = new Set([".git", "node_modules", "fixtures"]);
let bad = 0;
let n = 0;
(function walk(dir) {
  for (const e of readdirSync(dir, { withFileTypes: true })) {
    if (skip.has(e.name)) continue;
    const p = join(dir, e.name);
    if (e.isDirectory()) walk(p);
    else if (e.name.endsWith(".json")) {
      n++;
      try {
        JSON.parse(readFileSync(p, "utf8"));
      } catch (err) {
        bad++;
        console.error(`bad JSON: ${relative(repo, p)}: ${err.message}`);
      }
    }
  }
})(repo);
if (!bad) console.log(`json: ${n} files parse`);
process.exit(bad ? 1 : 0);
