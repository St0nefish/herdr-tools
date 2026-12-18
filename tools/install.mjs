#!/usr/bin/env node
// install.mjs: install, update, list and remove the herdr-kit pieces on this machine, on any OS.
//
//   node tools/install.mjs [install|uninstall|list|doctor] [--only a,b] [--skip a,b] [--dry-run] [--yes] [--force]
//                          [--update] [--json] [--source <owner/repo|path>] [--clone-layout <layout>]
//
// It prints the exact plan first and acts only after --yes (or a y at the prompt on a terminal). --dry-run never acts.
// What it did is recorded in <state dir>/herdr-kit/install.json; uninstall removes exactly what that record lists.
// Test seams: HERDR_KIT_CLAUDE / _COPILOT / _PI / _HERDR_APP and HERDR_BG_HC may name a .mjs stand-in for a program.
import { spawnSync } from "node:child_process";
import fs from "node:fs";
import path from "node:path";
import readline from "node:readline";
import { fileURLToPath } from "node:url";
import { isObj, parseJson, readJson, writeFileAtomic } from "../plugins/herdr/lib/herdr-lib.mjs";
import {
  APP_HOME_HELP, CLAUDE_PLUGIN, COMPONENTS, COMPONENT_IDS, COPILOT_PLUGIN, DEFAULT_SOURCE, MARKETPLACE, MODS, PICKER_MARK,
  REPO, cmpVersion, execProgram, fileHash, isDir, lstatOrNull, makeCtx, piDir, readRecord, repoVersions, resolveAppHome, sameHashes,
  treeHashes, writeRecord,
} from "./lib/kit.mjs";

const USAGE = `usage: node tools/install.mjs [install|uninstall|list|doctor] [options]
  --only a,b          just these components (${COMPONENT_IDS.join(", ")})
  --skip a,b          leave these out
  --dry-run           print the plan, change nothing
  --yes               act without asking (without it a terminal gets a y/N prompt; no terminal: plan only)
  --force             replace a file or mod folder that is not ours, remove an edited one
  --update            refresh what is installed (plugins, mods, watcher) to this repo's version
  --json              machine-readable output
  --source <s>        owner/repo or a path to a clone: where the Claude/Copilot marketplace comes from (default ${DEFAULT_SOURCE})
  --clone-layout <n>  with --yes: clone Herdr layout <n> as <n>-bg and point its Agents block at agents-bg.
                      herdr-app's layout.clone SWITCHES the window to the clone. UNVERIFIED live: not tried on a real window.
  --list              same as the list command
Default selection: Claude plugin if claude is installed, Copilot plugin if copilot is, both mods if herdr-app is, the pi
extension if pi is. The watcher is only installed with --only watcher.`;

// ---------------------------------------------------------------------------------------------------------------
export function parseArgs(argv) {
  const o = { command: "install", only: null, skip: new Set(), dryRun: false, yes: false, force: false, update: false, json: false, source: null, cloneLayout: null, help: false, rest: [] };
  const list = (v) => v.split(",").map((s) => s.trim()).filter(Boolean);
  const errors = [];
  const args = [...argv];
  if (args[0] && /^(install|uninstall|list|doctor)$/.test(args[0])) o.command = args.shift();
  if (o.command === "doctor") {
    o.rest = args;
    return o;
  }
  const val = (i, a) => {
    if (args[i + 1] === undefined || args[i + 1].startsWith("--")) errors.push(`${a} needs a value`);
    return args[i + 1];
  };
  for (let i = 0; i < args.length; i++) {
    const a = args[i];
    const eq = a.startsWith("--") && a.includes("=") ? a.indexOf("=") : -1;
    const name = eq > 0 ? a.slice(0, eq) : a;
    const inline = eq > 0 ? a.slice(eq + 1) : undefined;
    const take = () => (inline !== undefined ? inline : (i++, val(i - 1, name)));
    switch (name) {
      case "--only": o.only = list(take() ?? ""); break;
      case "--skip": for (const s of list(take() ?? "")) o.skip.add(s); break;
      case "--dry-run": o.dryRun = true; break;
      case "--yes": case "-y": o.yes = true; break;
      case "--force": o.force = true; break;
      case "--update": o.update = true; break;
      case "--json": o.json = true; break;
      case "--source": o.source = take() ?? null; break;
      case "--clone-layout": o.cloneLayout = take() ?? null; break;
      case "--list": o.command = "list"; break;
      case "--help": case "-h": o.help = true; break;
      default: errors.push(`unknown argument ${a}`);
    }
  }
  for (const id of [...(o.only ?? []), ...o.skip]) if (!COMPONENT_IDS.includes(id)) errors.push(`unknown component ${id} (known: ${COMPONENT_IDS.join(", ")})`);
  if (o.cloneLayout !== null && !/^[A-Za-z0-9_-]+$/.test(o.cloneLayout)) errors.push("--clone-layout takes a layout name (letters, digits, _ and -)");
  o.errors = errors;
  return o;
}

const res = (component, status, message) => ({ component, status, message });
const shown = (tool, args) => [tool, ...args].map((a) => (/[\s"']/.test(a) ? JSON.stringify(a) : a)).join(" ");

// ---------------------------------------------------------------------------------------------------------------
// Claude Code and Copilot CLI plugins: one planner, two descriptions.
function pluginAgents(ctx, source) {
  const listLines = (text, re) => text.split(/\r?\n/).map((l) => re.exec(l)).filter(Boolean);
  return {
    "claude-plugin": {
      tool: "claude", plugin: CLAUDE_PLUGIN, marketplaceFile: ".claude-plugin/marketplace.json", repoVer: repoVersions(ctx.repo).claude,
      async installed() {
        const r = await ctx.run("claude", ["plugin", "list", "--json"], { timeout: 30000 });
        const j = r.code === 0 ? parseJson(r.stdout) : undefined;
        if (!Array.isArray(j)) return { error: `claude plugin list --json failed (exit ${r.code})` };
        const p = j.find((x) => isObj(x) && x.id === CLAUDE_PLUGIN);
        return { found: Boolean(p), version: p?.version ?? null, enabled: p ? p.enabled !== false : false };
      },
      async marketplaces() {
        const r = await ctx.run("claude", ["plugin", "marketplace", "list", "--json"], { timeout: 30000 });
        const j = r.code === 0 ? parseJson(r.stdout) : undefined;
        if (!Array.isArray(j)) return { error: `claude plugin marketplace list --json failed (exit ${r.code})` };
        return { has: j.some((x) => isObj(x) && x.name === MARKETPLACE) };
      },
      add: ["plugin", "marketplace", "add", source, "--scope", "user"],
      install: ["plugin", "install", CLAUDE_PLUGIN, "--scope", "user"],
      uninstall: ["plugin", "uninstall", CLAUDE_PLUGIN, "--scope", "user"],
      mktRemove: ["plugin", "marketplace", "remove", MARKETPLACE],
      updates: [["plugin", "marketplace", "update", MARKETPLACE], ["plugin", "update", CLAUDE_PLUGIN, "--scope", "user"]],
    },
    "copilot-plugin": {
      tool: "copilot", plugin: COPILOT_PLUGIN, marketplaceFile: ".github/plugin/marketplace.json", repoVer: repoVersions(ctx.repo).copilot,
      async installed() {
        const r = await ctx.run("copilot", ["plugin", "list"], { timeout: 30000 });
        if (r.code !== 0) return { error: `copilot plugin list failed (exit ${r.code})` };
        const m = listLines(r.stdout, /herdr-copilot@herdr-kit\b(.*)$/).at(0);
        if (!m) return { found: false, version: null, enabled: false };
        return { found: true, version: /\(v?(\d+\.\d+\.\d+[^)]*)\)/.exec(m[1])?.[1] ?? null, enabled: !/\[?\(?disabled\)?\]?/i.test(m[1]) };
      },
      async marketplaces() {
        const r = await ctx.run("copilot", ["plugin", "marketplace", "list"], { timeout: 30000 });
        if (r.code !== 0) return { error: `copilot plugin marketplace list failed (exit ${r.code})` };
        return { has: r.stdout.split(/\r?\n/).some((l) => new RegExp(`^\\s*\\S\\s+${MARKETPLACE}(\\s|$)`).test(l)) };
      },
      add: ["plugin", "marketplace", "add", source],
      install: ["plugin", "install", COPILOT_PLUGIN],
      uninstall: ["plugin", "uninstall", COPILOT_PLUGIN],
      mktRemove: ["plugin", "marketplace", "remove", MARKETPLACE],
      updates: [["plugin", "marketplace", "update", MARKETPLACE], ["plugin", "update", COPILOT_PLUGIN]],
    },
  };
}

// A step: {component, text, run: async () => [results]}. Planners return {steps, results, notes}.
function cliStep(ctx, id, tool, args, okMsg, after) {
  return {
    component: id,
    text: `run: ${shown(tool, args)}`,
    async run() {
      const r = await ctx.run(tool, args, { timeout: 180000 });
      if (r.code !== 0) return [res(id, "error", `${shown(tool, args)} failed (exit ${r.code}${r.timedOut ? ", timed out" : ""}): ${(r.stderr || r.stdout).trim().split("\n").slice(-3).join(" | ")}`)];
      after?.();
      return [res(id, "ok", okMsg)];
    },
  };
}

async function planPlugin(ctx, id, o, rec, source, uninstall) {
  const A = pluginAgents(ctx, source)[id];
  const out = { steps: [], results: [], notes: [] };
  const mine = rec.components[id];
  const inst = await A.installed();
  const mkt = await A.marketplaces();
  if (inst.error || mkt.error) {
    out.results.push(res(id, "error", inst.error || mkt.error));
    return out;
  }
  const keepAdded = Boolean(mine?.marketplace_added) && mkt.has;
  if (uninstall) {
    if (!mine) {
      out.results.push(res(id, "skipped", inst.found ? `${A.plugin} is installed but not by this tool (no record); remove it by hand: ${shown(A.tool, A.uninstall)}` : "not installed"));
      return out;
    }
    if (inst.found) out.steps.push(cliStep(ctx, id, A.tool, A.uninstall, `uninstalled ${A.plugin}`));
    if (mine.marketplace_added && mkt.has) out.steps.push(cliStep(ctx, id, A.tool, A.mktRemove, `removed marketplace ${MARKETPLACE} (this tool added it)`));
    if (!out.steps.length) out.results.push(res(id, "up-to-date", "already gone"));
    out.steps.push({ component: id, text: "forget the record entry", async run() { delete rec.components[id]; return []; } });
    if (id === "copilot-plugin" && inst.found) out.notes.push("Copilot loads a plugin from a local marketplace live from its directory: uninstall may only disable it.");
    return out;
  }
  const finish = (added) => () => {
    rec.components[id] = { at: new Date().toISOString(), marketplace_added: added, source };
  };
  if (inst.found) {
    const cmp = cmpVersion(inst.version, A.repoVer);
    if (o.update) {
      for (const u of A.updates) out.steps.push(cliStep(ctx, id, A.tool, u, `ran ${shown(A.tool, u)}`, finish(keepAdded)));
    } else if (cmp === 0 && inst.enabled) {
      out.results.push(res(id, "up-to-date", `already installed (version ${inst.version})`));
    } else {
      out.results.push(res(id, "skipped", `already installed (version ${inst.version ?? "?"}${inst.enabled ? "" : ", disabled"}, repo ${A.repoVer}); re-run with --update`));
    }
    return out;
  }
  const mkSrc = path.isAbsolute(source) ? path.join(source, A.marketplaceFile) : null;
  if (mkSrc && !fs.existsSync(mkSrc)) {
    out.results.push(res(id, "error", `${source} has no ${A.marketplaceFile}: not a herdr-kit clone`));
    return out;
  }
  if (!mkt.has) out.steps.push(cliStep(ctx, id, A.tool, A.add, `added marketplace ${MARKETPLACE} from ${source}`, () => {
    rec.components[id] = { at: new Date().toISOString(), marketplace_added: true, source };
  }));
  else out.notes.push(`marketplace ${MARKETPLACE} is already configured; leaving it as it is`);
  out.steps.push(cliStep(ctx, id, A.tool, A.install, `installed ${A.plugin}`, () => {
    const had = !mkt.has;
    rec.components[id] = { at: new Date().toISOString(), marketplace_added: had, source };
  }));
  return out;
}

// ---------------------------------------------------------------------------------------------------------------
// Mods.
const copyTree = (src, dst, srcH, dstH) => {
  for (const rel of Object.keys(dstH)) if (!(rel in srcH)) fs.rmSync(path.join(dst, ...rel.split("/")), { force: true });
  for (const rel of Object.keys(srcH)) {
    const to = path.join(dst, ...rel.split("/"));
    fs.mkdirSync(path.dirname(to), { recursive: true });
    fs.copyFileSync(path.join(src, ...rel.split("/")), to);
  }
};

// Remove empty folders under dir, bottom-up (dir itself last, only when nothing but generated files is left).
function pruneDir(dir) {
  const rec = (d) => {
    for (const e of fs.readdirSync(d, { withFileTypes: true })) if (e.isDirectory()) rec(path.join(d, e.name));
    if (!fs.readdirSync(d).length) fs.rmdirSync(d);
  };
  try {
    if (!Object.keys(treeHashes(dir)).length) fs.rmSync(dir, { recursive: true, force: true });
    else rec(dir);
  } catch {}
}

function readKeys(file) {
  if (!fs.existsSync(file)) return { absent: true, obj: {} };
  try {
    const j = JSON.parse(fs.readFileSync(file, "utf8"));
    return isObj(j) ? { obj: j } : { error: "top level is not an object" };
  } catch (e) {
    return { error: e.message };
  }
}

function writeKeys(file, obj, existed) {
  let mode = 0o644;
  try {
    mode = fs.statSync(file).mode & 0o777;
  } catch {}
  writeFileAtomic(file, JSON.stringify(obj, null, 2) + "\n", existed ? mode : 0o644);
}

async function planMod(ctx, id, o, rec, appHome, uninstall) {
  const M = MODS[id];
  const out = { steps: [], results: [], notes: [] };
  if (!appHome) {
    out.results.push(res(id, "skipped", APP_HOME_HELP));
    return out;
  }
  const src = path.join(ctx.repo, ...M.src);
  const dst = path.join(appHome.path, "mods", M.name);
  const mine = rec.components[id];
  if (uninstall) return planModUninstall(ctx, id, o, rec, appHome, dst, out);
  if (!isDir(src)) {
    out.results.push(res(id, "error", `${src} is missing`));
    return out;
  }
  if (!isDir(appHome.path)) {
    out.results.push(res(id, "error", `the Herdr app home ${appHome.path} (${appHome.source}) does not exist`));
    return out;
  }
  const srcH = treeHashes(src);
  const dstH = treeHashes(dst);
  const st = lstatOrNull(dst);
  const exists = Boolean(st);
  const recorded = mine?.files;
  const setRec = (extra = {}) => {
    rec.components[id] = { ...(rec.components[id] ?? {}), at: new Date().toISOString(), path: dst, files: srcH, ...extra };
  };
  const copyStep = (why) => ({
    component: id,
    text: `copy ${src} -> ${dst} (${Object.keys(srcH).length} files; ${why})`,
    async run() {
      try {
        fs.mkdirSync(path.join(appHome.path, "mods"), { recursive: true });
        copyTree(src, dst, srcH, treeHashes(dst));
      } catch (e) {
        return [res(id, "error", `copy failed: ${e.message}`)];
      }
      setRec();
      const c = await ctx.run("herdr-app", ["check", dst], { timeout: 60000 });
      if (c.code !== 0) return [res(id, "error", `copied, but herdr-app check ${dst} failed (exit ${c.code}): ${(c.stdout + c.stderr).trim().split("\n").slice(0, 4).join(" | ")}`)];
      return [res(id, "ok", `copied to ${dst}; herdr-app check: ${(c.stdout.trim().split("\n")[0] || "passed")}`)];
    },
  });
  if (exists && !st.isDirectory()) {
    out.results.push(res(id, "conflict", `${dst} exists and is not a folder; left alone`));
  } else if (!exists) {
    out.steps.push(copyStep("new"));
  } else if (sameHashes(srcH, dstH)) {
    out.results.push(res(id, "up-to-date", `${dst} is already up to date`));
    if (!mine || !recorded || !sameHashes(recorded, srcH)) out.steps.push({ component: id, text: `record the identical copy at ${dst} as installed`, async run() { setRec({ adopted: true }); return []; } });
  } else if (recorded && sameHashes(recorded, dstH)) {
    if (o.update || o.force) out.steps.push(copyStep("update"));
    else out.results.push(res(id, "skipped", `update available for ${dst} (the repo copy changed); re-run with --update`));
  } else if (o.force) {
    out.steps.push(copyStep("--force: replacing a folder this tool did not install or that was edited"));
  } else {
    out.results.push(res(id, "conflict", `${dst} exists and differs from the repo copy, and ${mine ? "was edited since this tool installed it" : "was not installed by this tool"}; not touched (--force replaces it)`));
  }
  if (id === "mod-picker-names") planKeys(ctx, o, rec, appHome, out);
  if (id === "mod-agents-bg") await planLayout(ctx, o, rec, appHome, out, dst);
  return out;
}

function planKeys(ctx, o, rec, appHome, out) {
  const id = "mod-picker-names";
  const want = readJson(path.join(ctx.repo, ...MODS[id].keys));
  if (!isObj(want)) {
    out.results.push(res(id, "error", "picker-names/keys.json does not parse"));
    return;
  }
  const file = path.join(appHome.path, "keys.json");
  const k = readKeys(file);
  if (k.error) {
    out.results.push(res(id, "error", `${file} does not parse (${k.error}); not touched. Add by hand: ${JSON.stringify(want)}`));
    return;
  }
  const add = {};
  for (const [sec, binds] of Object.entries(want)) {
    for (const [key, val] of Object.entries(binds)) {
      const cur = isObj(k.obj[sec]) ? k.obj[sec][key] : undefined;
      if (cur === val) continue;
      if (cur === undefined) (add[sec] ??= {})[key] = val;
      else out.results.push(res(id, "conflict", `keys.json: "${key}" in "${sec}" is bound to ${JSON.stringify(cur)}; left unchanged. To use the picker, change that line by hand to: "${key}": ${JSON.stringify(val)}`));
    }
  }
  if (!Object.keys(add).length) return;
  out.steps.push({
    component: id,
    text: `${k.absent ? "create" : "merge into"} ${file}: ${JSON.stringify(add)} (other keys and their order are kept)`,
    async run() {
      const cur = readKeys(file);
      if (cur.error) return [res(id, "error", `${file} does not parse (${cur.error}); not touched`)];
      const created = [];
      for (const [sec, binds] of Object.entries(add)) {
        if (!isObj(cur.obj[sec])) {
          cur.obj[sec] = {};
          created.push(sec);
        }
        Object.assign(cur.obj[sec], binds);
      }
      try {
        writeKeys(file, cur.obj, !cur.absent);
      } catch (e) {
        return [res(id, "error", `could not write ${file}: ${e.message}`)];
      }
      const prev = rec.components[id]?.keys;
      const added = { ...(prev?.added ?? {}) };
      for (const [sec, binds] of Object.entries(add)) added[sec] = { ...(added[sec] ?? {}), ...binds };
      rec.components[id] = {
        ...(rec.components[id] ?? { at: new Date().toISOString() }),
        keys: { file, added, created_file: Boolean(prev?.created_file) || cur.absent === true, created_sections: [...new Set([...(prev?.created_sections ?? []), ...created])] },
      };
      return [res(id, "ok", `keys.json: ${Object.entries(add).flatMap(([s, b]) => Object.keys(b).map((x) => `${s}.${x}`)).join(", ")} bound`)];
    },
  });
}

function agentsNodeRewrite(node) {
  let n = 0;
  const isAgents = (c) => isObj(c) && (c.mod === "agents" || (c.mod === "sheet-side" && isObj(c.props) && c.props.part === "agents"));
  (function walk(v) {
    if (Array.isArray(v)) return v.forEach(walk);
    if (!isObj(v)) return;
    if ("content" in v && isAgents(v.content)) {
      v.content = { mod: "agents-bg" };
      n++;
    }
    for (const x of Object.values(v)) walk(x);
  })(node);
  return n;
}

async function planLayout(ctx, o, rec, appHome, out, dst) {
  const id = "mod-agents-bg";
  const manual = `To use it: herdr-app do layout.clone '{"name":"main","as":"main-bg"}' (this clones AND switches the window to the clone), then in ${path.join(appHome.path, "layouts", "main-bg.json")} set the Agents block's content to {"mod":"agents-bg"}. Your own layout is not touched. Or re-run with --clone-layout <name> --yes (unverified live).`;
  if (o.cloneLayout === null) {
    out.notes.push(manual);
    return;
  }
  const name = o.cloneLayout;
  const as = `${name}-bg`;
  const file = path.join(appHome.path, "layouts", `${as}.json`);
  if (!o.yes) {
    out.notes.push(`--clone-layout ${name} needs --yes: it would run herdr-app do layout.clone ${JSON.stringify({ name, as })}, which switches the window to ${as}. Nothing was done.`);
    return;
  }
  if (fs.existsSync(file)) {
    const j = readJson(file);
    const already = JSON.stringify(j ?? "").includes('"mod":"agents-bg"');
    out.results.push(res(id, already ? "up-to-date" : "skipped", already ? `layout ${as} already uses agents-bg` : `layout file ${file} already exists; not overwritten (edit its Agents block by hand)`));
    return;
  }
  const arg = JSON.stringify({ name, as });
  out.steps.push({
    component: id,
    text: `run: herdr-app do layout.clone ${arg}   (WARNING: this switches the window to the new layout; UNVERIFIED live)`,
    async run() {
      const r = await ctx.run("herdr-app", ["do", "layout.clone", arg], { timeout: 30000 });
      if (r.code !== 0) return [res(id, "error", `layout.clone failed (exit ${r.code}): ${(r.stdout + r.stderr).trim().slice(0, 300)}`)];
      const j = readJson(file);
      if (!j) return [res(id, "error", `layout.clone ran but ${file} was not found or does not parse; set the Agents block by hand`)];
      const n = agentsNodeRewrite(j);
      if (!n) return [res(id, "skipped", `cloned layout ${as}: no Agents block found to rewrite; set it to {"mod":"agents-bg"} by hand`)];
      try {
        writeFileAtomic(file, JSON.stringify(j, null, 2) + "\n", 0o644);
      } catch (e) {
        return [res(id, "error", `could not write ${file}: ${e.message}`)];
      }
      rec.components[id] = { ...(rec.components[id] ?? { at: new Date().toISOString() }), layout: { name, as, file, replaced: n } };
      return [res(id, "ok", `layout ${as} cloned from ${name}; ${n} Agents block${n === 1 ? "" : "s"} now use agents-bg (the window switched to it)`)];
    },
  });
}

function planModUninstall(ctx, id, o, rec, appHome, dst, out) {
  const mine = rec.components[id];
  if (!mine) {
    out.results.push(res(id, "skipped", isDir(dst) ? `${dst} exists but was not installed by this tool (no record); not touched` : "not installed"));
    return out;
  }
  if (mine.files) {
    out.steps.push({
      component: id,
      text: `remove the ${Object.keys(mine.files).length} recorded files under ${dst} (edited ones are kept unless --force)`,
      async run() {
        const recorded = { ...mine.files };
        let kept = 0;
        let removed = 0;
        for (const [rel, h] of Object.entries(recorded)) {
          const f = path.join(dst, ...rel.split("/"));
          if (!fs.existsSync(f)) continue;
          if (fileHash(f) !== h && !o.force) {
            kept++;
            continue;
          }
          fs.rmSync(f, { force: true });
          removed++;
        }
        pruneDir(dst);
        delete rec.components[id].files;
        if (kept) {
          rec.components[id].files = Object.fromEntries(Object.entries(recorded).filter(([rel]) => fs.existsSync(path.join(dst, ...rel.split("/")))));
          return [res(id, "ok", `removed ${removed} files; kept ${kept} edited file${kept === 1 ? "" : "s"} in ${dst} (--force removes them)`)];
        }
        return [res(id, "ok", `removed ${dst}`)];
      },
    });
  }
  if (mine.keys) {
    out.steps.push({
      component: id,
      text: `keys.json: remove ${JSON.stringify(mine.keys.added)} from ${mine.keys.file} only if still bound to that`,
      async run() {
        const k = readKeys(mine.keys.file);
        if (k.error) return [res(id, "error", `${mine.keys.file} does not parse (${k.error}); remove the binding by hand`)];
        if (k.absent) return [res(id, "ok", "keys.json already gone")];
        let n = 0;
        for (const [sec, binds] of Object.entries(mine.keys.added)) {
          for (const [key, val] of Object.entries(binds)) {
            if (isObj(k.obj[sec]) && k.obj[sec][key] === val) {
              delete k.obj[sec][key];
              n++;
            }
          }
          if (isObj(k.obj[sec]) && !Object.keys(k.obj[sec]).length && mine.keys.created_sections?.includes(sec)) delete k.obj[sec];
        }
        try {
          if (mine.keys.created_file && !Object.keys(k.obj).length) fs.rmSync(mine.keys.file, { force: true });
          else writeKeys(mine.keys.file, k.obj, true);
        } catch (e) {
          return [res(id, "error", `could not write ${mine.keys.file}: ${e.message}`)];
        }
        delete rec.components[id].keys;
        return [res(id, "ok", n ? `keys.json: removed ${n} binding${n === 1 ? "" : "s"} this tool added` : "keys.json: the binding was changed since; left as it is")];
      },
    });
  }
  if (mine.layout) out.notes.push(`the layout ${mine.layout.as} this tool cloned stays (${mine.layout.file}): switch away from it and delete it in Herdr if you want it gone`);
  out.steps.push({ component: id, text: "forget the record entry", async run() { if (!rec.components[id]?.files && !rec.components[id]?.keys) delete rec.components[id]; return []; } });
  return out;
}

// ---------------------------------------------------------------------------------------------------------------
// pi extension.
function piState(ctx) {
  const dir = path.join(piDir(ctx), "extensions");
  const dst = path.join(dir, "herdr-kit.ts");
  const src = path.join(ctx.repo, "pi", "herdr-kit.ts");
  const st = lstatOrNull(dst);
  let kind = "absent";
  let linked = null;
  if (st?.isSymbolicLink()) {
    kind = "symlink";
    try {
      linked = fs.realpathSync(dst);
      if (linked === fs.realpathSync(src)) kind = "repo-link";
    } catch {
      kind = "broken-link";
    }
  } else if (st?.isFile()) kind = fileHash(dst) === fileHash(src) ? "same" : "different";
  else if (st) kind = "other";
  return { dir, dst, src, kind, linked };
}

function otherPiCopies(st) {
  const hits = [];
  try {
    for (const e of fs.readdirSync(st.dir)) {
      const f = path.join(st.dir, e);
      if (!e.endsWith(".ts") || f === st.dst) continue;
      try {
        if (fs.statSync(f).size < 5e6 && fs.readFileSync(f, "utf8").includes(PICKER_MARK)) hits.push(f);
      } catch {}
    }
  } catch {}
  return hits;
}

async function planPi(ctx, o, rec, uninstall) {
  const id = "pi-extension";
  const out = { steps: [], results: [], notes: [] };
  const st = piState(ctx);
  const mine = rec.components[id];
  if (uninstall) {
    if (!mine) {
      out.results.push(res(id, "skipped", st.kind === "absent" ? "not installed" : `${st.dst} was not installed by this tool (no record); not touched`));
      return out;
    }
    out.steps.push({
      component: id,
      text: `remove ${st.dst} (only if it is still the copy this tool made)`,
      async run() {
        const now = lstatOrNull(st.dst);
        if (!now) delete rec.components[id];
        else if (now.isFile() && !now.isSymbolicLink() && (fileHash(st.dst) === mine.sha256 || o.force)) {
          fs.rmSync(st.dst, { force: true });
          delete rec.components[id];
        } else return [res(id, "ok", `${st.dst} was changed since install; kept (--force removes it)`)];
        return [res(id, "ok", `removed ${st.dst}`)];
      },
    });
    return out;
  }
  const srcHash = fileHash(st.src);
  const copy = (why) => ({
    component: id,
    text: `copy ${st.src} -> ${st.dst} (${why})`,
    async run() {
      try {
        fs.mkdirSync(st.dir, { recursive: true });
        if (st.kind === "symlink" || st.kind === "broken-link" || st.kind === "repo-link") fs.rmSync(st.dst, { force: true });
        fs.copyFileSync(st.src, st.dst);
      } catch (e) {
        return [res(id, "error", `copy failed: ${e.message}`)];
      }
      rec.components[id] = { at: new Date().toISOString(), path: st.dst, sha256: srcHash };
      return [res(id, "ok", `copied to ${st.dst}; /reload in a running pi`)];
    },
  });
  switch (st.kind) {
    case "absent": out.steps.push(copy("new")); break;
    case "same":
      out.results.push(res(id, "up-to-date", `${st.dst} is already up to date`));
      if (!mine || mine.sha256 !== srcHash) out.steps.push({ component: id, text: `record the identical copy at ${st.dst} as installed`, async run() { rec.components[id] = { at: new Date().toISOString(), path: st.dst, sha256: srcHash, adopted: true }; return []; } });
      break;
    case "repo-link": out.results.push(res(id, "up-to-date", `${st.dst} is linked to the repo's pi/herdr-kit.ts`)); break;
    default: {
      const stale = mine && st.kind === "different" && fileHash(st.dst) === mine.sha256;
      if (stale && (o.update || o.force)) out.steps.push(copy("update"));
      else if (stale) out.results.push(res(id, "skipped", `update available for ${st.dst}; re-run with --update`));
      else if (o.force) out.steps.push(copy("--force"));
      else out.results.push(res(id, "conflict", `${st.dst} ${st.kind === "different" ? "differs from the repo copy and was not installed by this tool (or was edited)" : st.kind === "other" ? "is not a regular file" : `is a symlink to ${st.linked ?? "a missing file"}, not to this repo`}; not touched (--force replaces it)`));
    }
  }
  const dup = otherPiCopies(st);
  if (dup.length) out.notes.push(`warning: ${dup.join(", ")} also contain${dup.length === 1 ? "s" : ""} "${PICKER_MARK}": pi would load the extension twice and send duplicate alerts`);
  return out;
}

// ---------------------------------------------------------------------------------------------------------------
// Watcher.
const WATCH = (ctx) => path.join(ctx.repo, "plugins", "herdr", "scripts", "herdr-stuck-watch.mjs");
const watch = (ctx, sub) => execProgram(process.execPath, [WATCH(ctx), sub], { timeout: 90000, env: ctx.env });

async function planWatcher(ctx, o, rec, uninstall) {
  const id = "watcher";
  const out = { steps: [], results: [], notes: [] };
  const mine = rec.components[id];
  const running = (await watch(ctx, "status")).code === 0;
  const sub = (name, ok) => ({
    component: id,
    text: `run: node ${WATCH(ctx)} ${name}`,
    async run() {
      const r = await watch(ctx, name);
      if (r.code !== 0) return [res(id, "error", `watcher ${name} failed (exit ${r.code}): ${(r.stderr || r.stdout).trim().split("\n").slice(-2).join(" | ")}`)];
      ok?.();
      return [res(id, "ok", `watcher ${name}: ${r.stdout.trim().split("\n")[0]}`)];
    },
  });
  if (uninstall) {
    if (!mine) {
      out.results.push(res(id, "skipped", running ? "the watcher runs but was not started by this tool (no record); stop it with: node plugins/herdr/scripts/herdr-stuck-watch.mjs stop" : "not installed"));
      return out;
    }
    out.steps.push(sub("stop"));
    out.steps.push({
      component: id,
      text: `remove ${ctx.paths.watcher} (the watcher's own copy)`,
      async run() {
        if (path.basename(ctx.paths.watcher) === "watcher") fs.rmSync(ctx.paths.watcher, { recursive: true, force: true });
        delete rec.components[id];
        return [res(id, "ok", `removed ${ctx.paths.watcher}`)];
      },
    });
    return out;
  }
  const mark = () => {
    rec.components[id] = { at: new Date().toISOString(), dir: ctx.paths.watcher };
  };
  if (running && !o.update) {
    out.results.push(res(id, "up-to-date", "the watcher is already running (--update restarts it from this repo's copy)"));
    if (!mine) out.notes.push("it was started outside this tool, so uninstall will not stop it");
  } else out.steps.push(sub(running ? "restart" : "start", mark));
  return out;
}

// ---------------------------------------------------------------------------------------------------------------
async function liveState(ctx, id, appHome, source) {
  const rec = readRecord(ctx);
  const mine = Boolean(rec.components[id]);
  const wrap = (installed, target, detail = "") => ({ installed, recorded: mine, target, detail });
  if (id === "claude-plugin" || id === "copilot-plugin") {
    if (!ctx.tools[id === "claude-plugin" ? "claude" : "copilot"]) return wrap(null, id === "claude-plugin" ? CLAUDE_PLUGIN : COPILOT_PLUGIN, "tool not found");
    const A = pluginAgents(ctx, source)[id];
    const i = await A.installed();
    return wrap(i.error ? null : i.found, A.plugin, i.error ?? (i.found ? `version ${i.version}` : ""));
  }
  if (MODS[id]) {
    if (!appHome) return wrap(null, "(app home unknown)", "set HERDR_APP_HOME");
    const dst = path.join(appHome.path, "mods", MODS[id].name);
    const d = treeHashes(dst);
    const same = sameHashes(d, treeHashes(path.join(ctx.repo, ...MODS[id].src)));
    return wrap(Object.keys(d).length > 0, dst, Object.keys(d).length ? (same ? "matches the repo" : "differs from the repo") : "");
  }
  if (id === "pi-extension") {
    const st = piState(ctx);
    return wrap(st.kind !== "absent", st.dst, st.kind === "absent" ? "" : st.kind);
  }
  const running = ctx.tools.hc ? (await watch(ctx, "status")).code === 0 : null;
  return wrap(running, ctx.paths.watcher, running ? "running" : "");
}

function pickSource(o) {
  const s = o.source ?? DEFAULT_SOURCE;
  if (s.startsWith("-")) return { error: "--source must not start with -" };
  const abs = path.resolve(s);
  if (o.source && fs.existsSync(abs)) return { source: abs };
  if (/^[A-Za-z0-9._-]+\/[A-Za-z0-9._-]+$/.test(s)) return { source: s };
  return { error: `--source ${JSON.stringify(s)} is neither owner/repo nor an existing path` };
}

async function confirm() {
  const rl = readline.createInterface({ input: process.stdin, output: process.stdout });
  const a = await new Promise((r) => rl.question("Proceed? [y/N] ", r));
  rl.close();
  return /^y(es)?$/i.test(a.trim());
}

export async function main(argv, { ctx: given, out = (s) => process.stdout.write(s + "\n") } = {}) {
  const o = parseArgs(argv);
  if (o.help) {
    out(USAGE);
    return 0;
  }
  if (o.errors?.length) {
    process.stderr.write(o.errors.join("\n") + `\n${USAGE}\n`);
    return 2;
  }
  if (o.command === "doctor") {
    const r = spawnSync(process.execPath, [path.join(path.dirname(fileURLToPath(import.meta.url)), "doctor.mjs"), ...o.rest], { stdio: "inherit", env: process.env });
    return r.status ?? 2;
  }
  const ctx = given ?? makeCtx();
  const src = pickSource(o);
  if (src.error) {
    process.stderr.write(src.error + "\n");
    return 2;
  }
  const say = (s) => {
    if (!o.json) out(s);
  };
  const appHome = await resolveAppHome(ctx);
  const rec = readRecord(ctx);
  const uninstall = o.command === "uninstall";

  if (o.command === "list") {
    const rows = [];
    for (const c of COMPONENTS) {
      const t = ctx.tools[c.tool];
      const l = await liveState(ctx, c.id, appHome, src.source);
      rows.push({ id: c.id, tool: c.tool, tool_path: t?.path ?? null, default: c.deflt && Boolean(t), installed: l.installed, recorded: l.recorded, target: l.target, detail: l.detail });
    }
    if (o.json) out(JSON.stringify({ command: "list", app_home: appHome?.path ?? null, components: rows }, null, 2));
    else {
      out(`${"component".padEnd(18)}${"tool".padEnd(22)}${"default".padEnd(9)}${"installed".padEnd(11)}target`);
      for (const r of rows) out(`${r.id.padEnd(18)}${(r.tool_path ? "found" : "missing").padEnd(22)}${(r.default ? "yes" : "no").padEnd(9)}${(r.installed === null ? "?" : r.installed ? (r.recorded ? "yes" : "yes*") : "no").padEnd(11)}${r.target}${r.detail ? `  (${r.detail})` : ""}`);
      out("yes* = present but not installed by this tool (no record)");
    }
    return 0;
  }

  // Selection.
  const results = [];
  let ids;
  if (o.only) ids = COMPONENT_IDS.filter((i) => o.only.includes(i));
  else if (uninstall) ids = COMPONENT_IDS.filter((i) => rec.components[i]);
  else ids = COMPONENTS.filter((c) => c.deflt).map((c) => c.id);
  ids = ids.filter((i) => !o.skip.has(i));
  const selected = [];
  for (const id of ids) {
    const c = COMPONENTS.find((x) => x.id === id);
    if (!uninstall && !ctx.tools[c.tool]) results.push(res(id, "skipped", `${c.tool} not found on PATH; skipped`));
    else if (uninstall && !ctx.tools[c.tool] && (id === "claude-plugin" || id === "copilot-plugin")) results.push(res(id, "skipped", `${c.tool} not found on PATH; skipped`));
    else selected.push(id);
  }
  if (uninstall && !selected.length && !results.length) say("nothing recorded as installed by this tool.");

  const steps = [];
  const notes = [];
  for (const id of selected) {
    let p;
    if (id === "claude-plugin" || id === "copilot-plugin") p = await planPlugin(ctx, id, o, rec, src.source, uninstall);
    else if (MODS[id]) p = await planMod(ctx, id, o, rec, appHome, uninstall);
    else if (id === "pi-extension") p = await planPi(ctx, o, rec, uninstall);
    else p = await planWatcher(ctx, o, rec, uninstall);
    steps.push(...p.steps);
    results.push(...p.results);
    for (const n of p.notes) notes.push({ component: id, note: n });
  }

  say(`${o.dryRun ? "Dry run: " : ""}${o.command} plan${steps.length ? "" : ": nothing to do"}`);
  for (const s of steps) say(`  [${s.component}] ${s.text}`);
  for (const n of notes) say(`  [${n.component}] note: ${n.note}`);
  const pre = [...results];
  for (const r of pre) say(`  [${r.component}] ${r.status}: ${r.message}`);

  const plan = [...steps.map((s) => ({ component: s.component, action: s.text })), ...notes.map((n) => ({ component: n.component, note: n.note }))];
  const finish = (code) => {
    if (o.json) out(JSON.stringify({ command: o.command, dry_run: o.dryRun, plan, results }, null, 2));
    return code;
  };
  const bad = (rs) => (rs.some((r) => r.status === "error" || r.status === "conflict") ? 1 : 0);
  if (!steps.length) return finish(bad(results));
  if (o.dryRun) return finish(0);
  let go = o.yes;
  if (!go) {
    if (process.stdin.isTTY && process.stdout.isTTY && !o.json) go = await confirm();
    else {
      say("Not applied: re-run with --yes to apply this plan.");
      return finish(0);
    }
    if (!go) {
      say("Not applied.");
      return finish(0);
    }
  }
  // Apply, component by component; an error stops that component's remaining steps.
  const failed = new Set();
  for (const s of steps) {
    if (failed.has(s.component)) continue;
    const rs = await s.run();
    for (const r of rs) {
      results.push(r);
      say(`  [${r.component}] ${r.status}: ${r.message}`);
      if (r.status === "error") failed.add(s.component);
    }
    try {
      writeRecord(ctx, rec);
    } catch (e) {
      results.push(res(s.component, "error", `could not write the install record ${ctx.paths.install}: ${e.message}`));
      failed.add(s.component);
    }
  }
  return finish(bad(results));
}

if (process.argv[1] && path.resolve(process.argv[1]) === fileURLToPath(import.meta.url)) {
  main(process.argv.slice(2)).then((c) => process.exit(c), (e) => {
    process.stderr.write(`install: ${e?.stack ?? e}\n`);
    process.exit(1);
  });
}
