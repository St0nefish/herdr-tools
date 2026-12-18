#!/usr/bin/env node
// doctor.mjs: read-only health check of a herdr-kit install. Writes nothing, changes nothing.
//   node tools/doctor.mjs [--json]      (also: node tools/install.mjs doctor)
// One line per check: pass | warn | fail | skip, what was found, and how to fix it. Exit 0 all pass/skip, 1 any warn, 2 any fail.
import { spawn } from "node:child_process";
import fs from "node:fs";
import path from "node:path";
import { fileURLToPath } from "node:url";
import { SAFE_ADDR, isObj, parseJson, readJson, which } from "../plugins/herdr/lib/herdr-lib.mjs";
import {
  PICKER_MARK, TESTED, cmpVersion, execProgram, fileHash, isDir, makeCtx, MODS, parseVersion, piDir, repoVersions, resolveAppHome,
  sameHashes, treeHashes,
} from "./lib/kit.mjs";

const NODE_NOTE = "Claude Code's native installer ships no Node, so the hooks need a system node on the PATH the agent sees";
const first = (s, n = 3) => String(s).trim().split(/\r?\n/).slice(0, n).join(" | ");

export async function runDoctor(ctx) {
  const checks = [];
  const add = (id, status, message, fix = "") => checks.push({ id, status, message, fix });
  const repo = ctx.repo;
  const rv = repoVersions(repo);
  const appHome = await resolveAppHome(ctx);

  // 1 hc and herdr-app versions.
  for (const name of ["hc", "herdr-app"]) {
    const id = `tool-${name}`;
    if (!ctx.tools[name]) {
      add(id, "fail", `${name} not found on PATH`, name === "hc" ? "install Herdr (herdr.dev); hc ships with it" : "install the Herdr app (herdr.dev)");
      continue;
    }
    const r = await ctx.run(name, ["--version"], { timeout: 10000 });
    const v = parseVersion(r.stdout);
    if (r.code !== 0 || !v) add(id, "warn", `${name} --version gave no version (exit ${r.code})`, `check that ${name} runs`);
    else if (cmpVersion(v, TESTED[name]) < 0) add(id, "warn", `${name} ${v.join(".")} is older than ${TESTED[name]}, the version this kit was tested with`, `update ${name}`);
    else add(id, "pass", `${name} ${v.join(".")} (tested ${TESTED[name]})`);
  }

  // 2 hc get on this terminal.
  const tid = ctx.env.HC_TERMINAL_ID;
  if (!tid) add("hc-get", "skip", "not inside an hc terminal (HC_TERMINAL_ID unset)");
  else if (!ctx.tools.hc) add("hc-get", "skip", "hc missing");
  else if (!SAFE_ADDR.test(tid)) add("hc-get", "warn", `HC_TERMINAL_ID ${JSON.stringify(tid)} is not a terminal address`, "check the environment");
  else {
    const r = await ctx.run("hc", ["get", tid, "--json"], { timeout: 10000 });
    const j = r.code === 0 ? parseJson(r.stdout) : undefined;
    if (!isObj(j)) add("hc-get", "fail", `hc get ${tid} --json failed (exit ${r.code})`, "run it by hand; update hc/herdr-kit if its output changed");
    else {
      const missing = ["status_ms", "labels", "parent", "turn", "status"].filter((k) => !(k in j));
      if (missing.length || !isObj(j.labels)) add("hc-get", "fail", `hc get ${tid} --json lacks ${missing.join(", ") || "an object labels"}: hc changed its output`, "update herdr-kit (hooks read these fields)");
      else if (j.status === null) add("hc-get", "pass", `hc get ${tid} has the fields the kit reads (status is null: no agent status reported yet)`);
      else if (!isObj(j.status)) add("hc-get", "fail", `hc get ${tid}: status is neither null nor an object`, "update herdr-kit");
      else add("hc-get", "pass", `hc get ${tid} has status_ms, labels, parent, turn and a status object`);
    }
  }

  // 3 hc ls.
  let live = [];
  if (!ctx.tools.hc) add("hc-ls", "skip", "hc missing");
  else {
    const r = await ctx.run("hc", ["ls", "--json"], { timeout: 15000 });
    const j = r.code === 0 ? parseJson(r.stdout) : undefined;
    if (!isObj(j) || !Array.isArray(j.terminals)) add("hc-ls", "fail", `hc ls --json failed or has no terminals[] (exit ${r.code})`, "is herdr-core running? run: hc ls");
    else if (!j.terminals.every((t) => isObj(t) && typeof t.address === "string" && "state" in t)) add("hc-ls", "fail", "hc ls --json terminals lack address or state", "update herdr-kit");
    else {
      live = j.terminals.filter((t) => t.state === "live");
      add("hc-ls", "pass", `hc ls --json: ${j.terminals.length} terminals (${live.length} live)`);
    }
  }

  // 4 node on PATH.
  {
    const found = which("node", { env: ctx.env, platform: ctx.platform });
    if (!found) add("node", "fail", `node is not on PATH. ${NODE_NOTE}`, "install Node >= 20 and put it on the PATH the agent starts with");
    else {
      const r = await execProgram(found, ["--version"], { timeout: 10000, env: ctx.env });
      const v = parseVersion(r.stdout);
      if (!v) add("node", "warn", `${found} gave no version. ${NODE_NOTE}`, "check that node runs");
      else if (v[0] < 20) add("node", "fail", `node ${v.join(".")} at ${found} is older than 20. ${NODE_NOTE}`, "install Node >= 20");
      else add("node", "pass", `node ${v.join(".")} at ${found}. ${NODE_NOTE}`);
    }
  }

  // 5 plugins.
  if (!ctx.tools.claude) add("plugin-claude", "skip", "claude not found");
  else {
    const r = await ctx.run("claude", ["plugin", "list", "--json"], { timeout: 30000 });
    const j = r.code === 0 ? parseJson(r.stdout) : undefined;
    const p = Array.isArray(j) ? j.find((x) => isObj(x) && x.id === "herdr@herdr-kit") : undefined;
    if (!Array.isArray(j)) add("plugin-claude", "warn", `claude plugin list --json failed (exit ${r.code})`, "run it by hand");
    else if (!p) add("plugin-claude", "warn", "herdr@herdr-kit is not installed", "node tools/install.mjs --only claude-plugin");
    else if (p.enabled === false) add("plugin-claude", "warn", "herdr@herdr-kit is installed but disabled", "claude plugin enable herdr@herdr-kit");
    else if (p.version !== rv.claude) add("plugin-claude", "warn", `herdr@herdr-kit is ${p.version}, the repo has ${rv.claude}`, "node tools/install.mjs --only claude-plugin --update --yes");
    else add("plugin-claude", "pass", `herdr@herdr-kit ${p.version} enabled`);
  }
  if (!ctx.tools.copilot) add("plugin-copilot", "skip", "copilot not found");
  else {
    const r = await ctx.run("copilot", ["plugin", "list"], { timeout: 30000 });
    const line = r.stdout.split(/\r?\n/).find((l) => l.includes("herdr-copilot@herdr-kit"));
    if (r.code !== 0) add("plugin-copilot", "warn", `copilot plugin list failed (exit ${r.code})`, "run it by hand");
    else if (!line) add("plugin-copilot", "warn", "herdr-copilot@herdr-kit is not installed", "node tools/install.mjs --only copilot-plugin");
    else {
      const ver = /\(v?(\d+\.\d+\.\d+[^)]*)\)/.exec(line)?.[1];
      if (/disabled/i.test(line)) add("plugin-copilot", "warn", "herdr-copilot@herdr-kit is installed but disabled", "copilot plugin enable herdr-copilot@herdr-kit");
      else if (ver !== rv.copilot) add("plugin-copilot", "warn", `herdr-copilot@herdr-kit is ${ver ?? "of unknown version"}, the repo has ${rv.copilot}`, "node tools/install.mjs --only copilot-plugin --update --yes");
      else add("plugin-copilot", "pass", `herdr-copilot@herdr-kit ${ver} enabled`);
    }
  }

  // 6 drift marker.
  {
    if (!fs.existsSync(ctx.paths.drift)) add("drift", "pass", "no drift marker");
    else {
      const j = readJson(ctx.paths.drift);
      if (!isObj(j)) add("drift", "warn", `${ctx.paths.drift} exists but does not parse`, "delete it, then re-check");
      else {
        const parts = Object.entries(j).map(([k, v]) => `${k}: ${isObj(v) ? [v.note, Array.isArray(v.missing) ? `missing ${v.missing.join("/")}` : v.missing ? `missing ${v.missing}` : ""].filter(Boolean).join("; ") : String(v)}`);
        add("drift", "warn", `an agent's hook payload stopped carrying a field the kit needs (${parts.join(" | ")})`, "update herdr-kit and the agent; the marker clears when the field is back");
      }
    }
  }

  // 7 mods, layouts.
  if (!appHome) {
    for (const id of ["mod-agents-bg", "mod-picker-names", "layout", "keys"]) add(id, "skip", "Herdr app home not found");
  } else {
    for (const [cid, M] of Object.entries(MODS)) {
      const id = cid;
      const dst = path.join(appHome.path, "mods", M.name);
      const have = treeHashes(dst);
      if (!isDir(dst)) {
        add(id, "warn", `${dst} is not installed`, `node tools/install.mjs --only ${cid}`);
        continue;
      }
      const same = sameHashes(have, treeHashes(path.join(repo, ...M.src)));
      const errs = [];
      (function walk(d) {
        for (const e of fs.readdirSync(d, { withFileTypes: true })) {
          if (e.isDirectory()) walk(path.join(d, e.name));
          else if (e.name.endsWith(".error")) errs.push(e.name);
        }
      })(dst);
      let chk = { code: 0, stdout: "" };
      if (ctx.tools["herdr-app"]) chk = await ctx.run("herdr-app", ["check", dst], { timeout: 60000 });
      if (errs.length) add(id, "fail", `${dst} has load errors: ${errs.join(", ")}`, "read the .error file, then reinstall: node tools/install.mjs --only " + cid + " --update --yes");
      else if (chk.code !== 0) add(id, "fail", `herdr-app check ${dst} failed: ${first(chk.stdout + chk.stderr)}`, "reinstall the mod from this repo");
      else if (!same) add(id, "warn", `${dst} differs from the repo copy`, `node tools/install.mjs --only ${cid} --update --yes (an edited copy needs --force)`);
      else add(id, "pass", `${dst} matches the repo and passes herdr-app check`);
    }
    // layouts
    {
      const dir = path.join(appHome.path, "layouts");
      let hit = null;
      try {
        for (const f of fs.readdirSync(dir)) {
          if (!f.endsWith(".json")) continue;
          const j = readJson(path.join(dir, f));
          if (j !== undefined && JSON.stringify(j).includes('"mod":"agents-bg"')) {
            hit = f;
            break;
          }
        }
      } catch {}
      if (hit) add("layout", "pass", `layout ${hit} uses agents-bg`);
      else add("layout", "warn", "no layout uses the agents-bg mod", "see agents-bg/README.md, or: node tools/install.mjs --only mod-agents-bg --clone-layout <layout> --yes");
    }
    // keys
    {
      const file = path.join(appHome.path, "keys.json");
      const want = "mod.open:picker-names";
      const j = readJson(file);
      if (!fs.existsSync(file)) add("keys", "warn", `${file} does not exist: ctrl-p is not bound to the picker`, "node tools/install.mjs --only mod-picker-names --yes");
      else if (!isObj(j)) add("keys", "warn", `${file} does not parse`, "fix the JSON, then bind ctrl-p");
      else {
        const cur = isObj(j.global) ? j.global["ctrl-p"] : undefined;
        if (cur === want) add("keys", "pass", `ctrl-p is ${want}`);
        else if (cur === undefined) add("keys", "warn", "ctrl-p is not bound to the picker", `add "ctrl-p": "${want}" under "global" in ${file}`);
        else add("keys", "warn", `ctrl-p is bound to ${JSON.stringify(cur)}: the picker is not on ctrl-p (conflict)`, `change it to "ctrl-p": "${want}" by hand, or use another key`);
      }
    }
  }

  // 9 upstream drift.
  {
    const r = await new Promise((resolve) => {
      const c = spawn(process.execPath, [path.join(repo, "tools", "check-upstream.mjs")], { env: ctx.env, windowsHide: true, stdio: ["ignore", "pipe", "pipe"] });
      let out = "";
      const t = setTimeout(() => c.kill("SIGKILL"), 20000);
      c.stdout.on("data", (d) => (out += d));
      c.stderr.on("data", (d) => (out += d));
      c.on("error", () => resolve({ code: -1, out }));
      c.on("close", (code) => {
        clearTimeout(t);
        resolve({ code, out });
      });
    });
    if (r.code === 0) add("upstream", "pass", first(r.out, 1) || "shipped mods unchanged");
    else add("upstream", "warn", `a shipped Herdr mod changed (check-upstream exit ${r.code}): ${first(r.out, 2)}`, "node tools/check-upstream.mjs, then re-merge the clone");
  }

  // 10 watcher.
  const script = path.join(repo, "plugins", "herdr", "scripts", "herdr-stuck-watch.mjs");
  const wrun = (sub) => execProgram(process.execPath, [script, sub], { timeout: 30000, env: ctx.env });
  let watcherRunning = false;
  {
    const st = await wrun("status");
    watcherRunning = st.code === 0;
    const cfgR = await wrun("config");
    const cfg = cfgR.code === 0 ? parseJson(cfgR.stdout) : undefined;
    if (/old bash/.test(st.stdout)) add("watcher", "warn", st.stdout.trim(), "node plugins/herdr/scripts/herdr-stuck-watch.mjs restart");
    else if (!watcherRunning) add("watcher", "pass", "stuck watcher is not running (optional)");
    else {
      let msg = "stuck watcher is running";
      let status = "pass";
      let fix = "";
      if (isObj(cfg) && typeof cfg.stable === "string") {
        const root = path.dirname(path.dirname(cfg.stable));
        const pairs = [[path.join("scripts", "herdr-stuck-watch.mjs")], [path.join("lib", "herdr-lib.mjs")]];
        const stale = pairs.filter(([rel]) => {
          try {
            return fileHash(path.join(root, rel)) !== fileHash(path.join(repo, "plugins", "herdr", rel));
          } catch {
            return true;
          }
        });
        if (stale.length) {
          status = "warn";
          msg += `, but its copy under ${root} is missing or differs from the repo (${stale.map((s) => s[0]).join(", ")})`;
          fix = "node tools/install.mjs --only watcher --update --yes";
        } else msg += "; its copy matches the repo";
      }
      add("watcher", status, msg, fix);
    }
    if (!isObj(cfg)) add("watcher-config", "warn", `watcher config could not be read (exit ${cfgR.code})`, "node plugins/herdr/scripts/herdr-stuck-watch.mjs config");
    else {
      const problems = [];
      if (Array.isArray(cfg.conf_errors) && cfg.conf_errors.length) problems.push(`${cfg.conf} has errors: ${cfg.conf_errors.join("; ")}`);
      if (typeof cfg.state === "string" && fs.existsSync(cfg.state) && readJson(cfg.state) === undefined) problems.push(`state file ${cfg.state} is not valid JSON`);
      if (problems.length) add("watcher-config", "warn", problems.join(" | "), "fix the settings file / delete the state file (the watcher recreates it)");
      else add("watcher-config", "pass", "watcher settings parse and the state file is valid or absent");
    }
  }

  // 11 pi.
  {
    const dir = path.join(piDir(ctx), "extensions");
    let n = 0;
    try {
      for (const f of fs.readdirSync(dir)) {
        if (!f.endsWith(".ts")) continue;
        try {
          if (fs.readFileSync(path.join(dir, f), "utf8").includes(PICKER_MARK)) n++;
        } catch {}
      }
    } catch {}
    if (!ctx.tools.pi && n === 0) add("pi", "skip", "pi not found");
    else {
      const parts = [];
      let status = "pass";
      let fix = "";
      if (n === 0) {
        status = "warn";
        parts.push(`the pi extension is not in ${dir}`);
        fix = "node tools/install.mjs --only pi-extension --yes";
      } else if (n > 1) {
        status = "warn";
        parts.push(`${n} extensions in ${dir} contain "${PICKER_MARK}": pi loads them all, so alerts come twice`);
        fix = "remove all but one";
      } else parts.push(`one extension in ${dir}`);
      if (ctx.tools.pi) {
        const r = await ctx.run("pi", ["--version"], { timeout: 10000 });
        const v = parseVersion(r.stdout + r.stderr);
        if (!v) parts.push("pi --version gave no version");
        else if (cmpVersion(v, TESTED.pi) < 0) {
          status = "warn";
          parts.push(`pi ${v.join(".")} is older than ${TESTED.pi}`);
          fix ||= "update pi";
        } else parts.push(`pi ${v.join(".")}`);
      }
      add("pi", status, parts.join("; "), fix);
    }
  }

  // 12 stale labels (read-only, at most 50 terminals).
  if (!ctx.tools.hc || !live.length) add("labels", "skip", ctx.tools.hc ? "no live terminals" : "hc missing");
  else {
    const stale = [];
    const batch = live.slice(0, 50).filter((t) => SAFE_ADDR.test(t.address));
    for (let i = 0; i < batch.length; i += 8) {
      await Promise.all(batch.slice(i, i + 8).map(async (t) => {
        const r = await ctx.run("hc", ["get", t.address, "--json"], { timeout: 10000 });
        const j = r.code === 0 ? parseJson(r.stdout) : undefined;
        if (!isObj(j) || !isObj(j.labels)) return;
        if (typeof j.labels.bg === "string" && j.labels.bg && j.status === null) stale.push(`${t.address}: bg label but no agent`);
        if (j.labels.stuck !== undefined && !watcherRunning) stale.push(`${t.address}: stuck label but the watcher is not running`);
      }));
    }
    if (stale.length) add("labels", "warn", `stale labels: ${stale.join("; ")}`, "hc label <terminal> bg=   (or stuck=) to clear one");
    else add("labels", "pass", `no stale bg/stuck labels on ${batch.length} live terminals`);
  }

  // 13 alerts off.
  if (ctx.env.HERDR_NO_CHILD_ALERT) add("alerts", "warn", "HERDR_NO_CHILD_ALERT is set in this environment: parent alerts are off", "unset HERDR_NO_CHILD_ALERT where the agent starts");
  else add("alerts", "pass", "parent alerts are not disabled here");

  // 14.
  add("copilot-models", "skip", "Copilot model availability cannot be checked offline");
  return checks;
}

export const exitCode = (checks) => (checks.some((c) => c.status === "fail") ? 2 : checks.some((c) => c.status === "warn") ? 1 : 0);

export async function main(argv, { ctx = makeCtx(), out = (s) => process.stdout.write(s + "\n") } = {}) {
  const json = argv.includes("--json");
  if (argv.some((a) => a !== "--json")) {
    process.stderr.write("usage: node tools/doctor.mjs [--json]\n");
    return 2;
  }
  const checks = await runDoctor(ctx);
  if (json) out(JSON.stringify(checks, null, 2));
  else {
    for (const c of checks) out(`${c.status.toUpperCase().padEnd(4)}  ${c.id}: ${c.message}${c.status === "pass" || c.status === "skip" || !c.fix ? "" : `  -- fix: ${c.fix}`}`);
    const n = (s) => checks.filter((c) => c.status === s).length;
    out(`${n("pass")} pass, ${n("warn")} warn, ${n("fail")} fail, ${n("skip")} skip`);
  }
  return exitCode(checks);
}

if (process.argv[1] && path.resolve(process.argv[1]) === fileURLToPath(import.meta.url)) {
  main(process.argv.slice(2)).then((c) => process.exit(c), (e) => {
    process.stderr.write(`doctor: ${e?.stack ?? e}\n`);
    process.exit(2);
  });
}
