// kit.mjs: what tools/install.mjs and tools/doctor.mjs share: repo root, tested versions, tool detection (with the
// Windows .cmd/.ps1 rules), the Herdr app home, the pi agent dir, the component table and the install record.
// Node >= 20, no dependencies, no shell. Test seams: HERDR_KIT_CLAUDE, HERDR_KIT_COPILOT, HERDR_KIT_HERDR_APP,
// HERDR_KIT_PI and HERDR_BG_HC may name a .mjs file that stands in for the program (run under this node).
import { execFile } from "node:child_process";
import crypto from "node:crypto";
import fs from "node:fs";
import os from "node:os";
import path from "node:path";
import { fileURLToPath } from "node:url";
import {
  isObj, kitPaths, readJson, which, writeJsonAtomic,
} from "../../plugins/herdr/lib/herdr-lib.mjs";

export const REPO = path.resolve(path.dirname(fileURLToPath(import.meta.url)), "..", "..");

// Versions this kit was last checked against (docs/live-check.md). Older installed ones only get a warning.
export const TESTED = { hc: "0.1.23", "herdr-app": "0.1.21", claude: "2.1.352", copilot: "1.0.124", pi: "1.10.0" };

export const MARKETPLACE = "herdr-kit";
export const CLAUDE_PLUGIN = "herdr@herdr-kit";
export const COPILOT_PLUGIN = "herdr-copilot@herdr-kit";
export const DEFAULT_SOURCE = "St0nefish/herdr-kit";
export const PICKER_MARK = "herdr-kit for pi";

// ---------------------------------------------------------------------------------------------------------------
// Versions.
export function parseVersion(text) {
  const m = /(\d+)\.(\d+)\.(\d+)/.exec(String(text ?? ""));
  return m ? [Number(m[1]), Number(m[2]), Number(m[3])] : null;
}

// -1, 0, 1 (a vs b); null when either does not parse.
export function cmpVersion(a, b) {
  const x = Array.isArray(a) ? a : parseVersion(a);
  const y = Array.isArray(b) ? b : parseVersion(b);
  if (!x || !y) return null;
  for (let i = 0; i < 3; i++) if (x[i] !== y[i]) return x[i] < y[i] ? -1 : 1;
  return 0;
}

export function repoVersions(repo = REPO) {
  const v = (f) => {
    const j = readJson(path.join(repo, f));
    return isObj(j) && typeof j.version === "string" ? j.version : null;
  };
  return {
    claude: v("plugins/herdr/.claude-plugin/plugin.json"),
    copilot: v("plugins/herdr-copilot/plugin.json"),
  };
}
export const repoVersion = (repo = REPO) => repoVersions(repo).claude;

// ---------------------------------------------------------------------------------------------------------------
// Tools. A tool is {name, path, kind, file, pre}: kind "exe" and "node" start directly (file + pre), "cmd" needs
// cmd.exe, "ps1" is refused.
const SEAMS = { claude: "HERDR_KIT_CLAUDE", copilot: "HERDR_KIT_COPILOT", pi: "HERDR_KIT_PI", "herdr-app": "HERDR_KIT_HERDR_APP", hc: "HERDR_BG_HC" };
export const TOOL_NAMES = ["claude", "copilot", "pi", "herdr-app", "hc", "node"];

function kindOf(file, platform) {
  if (platform !== "win32") return "exe";
  if (/\.(cmd|bat)$/i.test(file)) return "cmd";
  if (/\.ps1$/i.test(file)) return "ps1";
  return "exe";
}

export function findTool(name, { platform = process.platform, env = process.env, exists } = {}) {
  if (name === "node") return { name, path: process.execPath, kind: "node", file: process.execPath, pre: [] };
  const seam = SEAMS[name] ? env[SEAMS[name]] : undefined;
  const target = seam || name;
  if (/\.(mjs|cjs|js)$/i.test(target)) return { name, path: target, kind: "node", file: process.execPath, pre: [target] };
  let f = which(target, { platform, env, exists });
  if (!f && platform === "win32" && !/\.[A-Za-z0-9]+$/.test(target)) f = which(`${target}.ps1`, { platform, env, exists });
  if (!f) return null;
  return { name, path: f, kind: kindOf(f, platform), file: f, pre: [] };
}

// cmd.exe sees these characters as syntax, so an argument made of anything else than this set is refused outright.
const CMD_ARG_OK = /^[A-Za-z0-9@._:/\\ +=,-]*$/;
const CMD_PATH_BAD = /["%^&|<>!\r\n\0]/;

// How to start `tool args...` without a shell: {file, args, verbatim?} or {error}.
export function invocation(tool, args, { platform = process.platform } = {}) {
  if (!tool) return { error: "program not found" };
  if (tool.kind === "ps1") {
    return { error: `${tool.path} is a PowerShell script shim, which this tool will not run: put the .cmd shim of ${tool.name} first on PATH` };
  }
  if (tool.kind !== "cmd") return { file: tool.file, args: [...tool.pre, ...args] };
  if (CMD_PATH_BAD.test(tool.path)) return { error: `refusing to run ${tool.path} through cmd.exe: its path has a character cmd treats as syntax` };
  const parts = [`"${tool.path}"`];
  for (const a of args) {
    if (!CMD_ARG_OK.test(a)) return { error: `refusing to pass argument ${JSON.stringify(a)} through cmd.exe (allowed: letters, digits, @ . _ : / \\ space + = , -)` };
    parts.push(/[ ]/.test(a) || a === "" ? `"${a}"` : a);
  }
  // /s strips exactly the outer pair of quotes, so a quoted program path keeps its own.
  return { file: "cmd.exe", args: ["/d", "/s", "/c", `"${parts.join(" ")}"`], verbatim: true };
}

const capTimeout = (ms, env) => {
  const t = env.HERDR_TEST_TIMEOUT_MS;
  return t && /^\d+$/.test(t) ? Math.min(ms, Number(t)) : ms;
};

// Start a program (never a shell) and collect its output; never throws. {code, stdout, stderr, timedOut}.
// The caller's env is really applied to the child (herdr-lib's runProgram inherits process.env instead).
export function execProgram(file, args, { timeout = 15000, env = process.env, verbatim = false } = {}) {
  return new Promise((resolve) => {
    let child;
    try {
      child = execFile(
        file, args,
        { timeout: capTimeout(timeout, env), killSignal: "SIGKILL", windowsHide: true, windowsVerbatimArguments: verbatim, maxBuffer: 32 << 20, encoding: "utf8", env },
        (err, stdout, stderr) => resolve({ code: err ? (typeof err.code === "number" ? err.code : -1) : 0, stdout: stdout ?? "", stderr: stderr ?? "", timedOut: Boolean(err?.killed) }),
      );
    } catch {
      resolve({ code: -1, stdout: "", stderr: "", timedOut: false });
      return;
    }
    child.on("error", () => {});
    child.stdin?.on("error", () => {});
    child.stdin?.end();
  });
}

// Run a tool; never throws. {code, stdout, stderr, timedOut, error?}.
export function runTool(tool, args, { timeout = 15000, env = process.env, platform = process.platform, extraEnv } = {}) {
  const inv = invocation(tool, args, { platform });
  if (inv.error) return Promise.resolve({ code: -1, stdout: "", stderr: inv.error, timedOut: false, error: inv.error });
  return execProgram(inv.file, inv.args, { timeout, env: extraEnv ? { ...env, ...extraEnv } : env, verbatim: Boolean(inv.verbatim) });
}

// ---------------------------------------------------------------------------------------------------------------
// Context: everything a command needs, built once. `home` is injectable for tests; the CLI uses os.homedir().
export function makeCtx({ env = process.env, platform = process.platform, home = os.homedir(), repo = REPO } = {}) {
  const tools = {};
  for (const n of TOOL_NAMES) {
    tools[n] = findTool(n, { env, platform });
  }
  const ctx = {
    env, platform, home, repo, tools,
    paths: kitPaths({ env, platform }),
    // Copilot must not auto-update itself mid-install.
    run: (name, args, o = {}) =>
      runTool(tools[name], args, { env, platform, ...(name === "copilot" ? { extraEnv: { COPILOT_AUTO_UPDATE: "false" } } : {}), ...o }),
  };
  return ctx;
}

// ---------------------------------------------------------------------------------------------------------------
// Herdr app home: $HERDR_APP_HOME, else the `Home:` line of `herdr-app --help`, else ~/.config/herdr-app if present.
export function expandTilde(p, home = os.homedir()) {
  if (p === "~") return home;
  if (p.startsWith("~/") || p.startsWith("~\\")) return path.join(home, p.slice(2));
  return p;
}

export async function resolveAppHome(ctx) {
  const fromEnv = ctx.env.HERDR_APP_HOME;
  if (fromEnv) return { path: expandTilde(fromEnv, ctx.home), source: "HERDR_APP_HOME" };
  if (ctx.tools["herdr-app"]) {
    const r = await ctx.run("herdr-app", ["--help"], { timeout: 10000 });
    const m = /^Home:\s*(.+?)\s*(?:\(HERDR_APP_HOME[^)]*\))?\.?\s*$/m.exec(r.stdout + "\n" + r.stderr);
    if (r.code === 0 && m) return { path: expandTilde(m[1].trim(), ctx.home), source: "herdr-app --help" };
  }
  const dflt = path.join(ctx.home, ".config", "herdr-app");
  try {
    if (fs.statSync(dflt).isDirectory()) return { path: dflt, source: "default" };
  } catch {}
  return null;
}

export const APP_HOME_HELP = "Herdr's app home could not be found: set HERDR_APP_HOME to the folder that holds Herdr's AGENTS.md and re-run";

export const piDir = (ctx) => ctx.env.PI_CODING_AGENT_DIR || path.join(ctx.home, ".pi", "agent");

// ---------------------------------------------------------------------------------------------------------------
// Files: hashes of a folder (without the files Herdr generates), a copy, and the keys.json merge.
export const sha256 = (buf) => crypto.createHash("sha256").update(buf).digest("hex");
export const fileHash = (f) => sha256(fs.readFileSync(f));
export const isGenerated = (rel) => /(^|\/)(gpui-kit\.d\.ts|herdr\.d\.ts|jsconfig\.json)$/.test(rel) || /\.error$/.test(rel);

// {relative/posix/path: sha256} of the regular files under dir; generated files left out. {} when dir is absent.
export function treeHashes(dir) {
  const out = {};
  const walk = (d, rel) => {
    let ents;
    try {
      ents = fs.readdirSync(d, { withFileTypes: true });
    } catch {
      return;
    }
    for (const e of ents.sort((a, b) => (a.name < b.name ? -1 : 1))) {
      const r = rel ? `${rel}/${e.name}` : e.name;
      if (e.isDirectory()) walk(path.join(d, e.name), r);
      else if (e.isFile() && !isGenerated(r)) out[r] = fileHash(path.join(d, e.name));
    }
  };
  walk(dir, "");
  return out;
}

export const sameHashes = (a, b) => {
  const ka = Object.keys(a);
  return ka.length === Object.keys(b).length && ka.every((k) => a[k] === b[k]);
};

export const isDir = (p) => {
  try {
    return fs.statSync(p).isDirectory();
  } catch {
    return false;
  }
};

export const lstatOrNull = (p) => {
  try {
    return fs.lstatSync(p);
  } catch {
    return null;
  }
};

// ---------------------------------------------------------------------------------------------------------------
// Components. `tool` is the program that has to exist; `deflt` says whether a detected tool selects it.
export const COMPONENTS = [
  { id: "claude-plugin", tool: "claude", deflt: true, what: "Claude Code plugin herdr@herdr-kit" },
  { id: "copilot-plugin", tool: "copilot", deflt: true, what: "Copilot CLI plugin herdr-copilot@herdr-kit" },
  { id: "mod-agents-bg", tool: "herdr-app", deflt: true, what: "Herdr mod agents-bg (sidebar)" },
  { id: "mod-picker-names", tool: "herdr-app", deflt: true, what: "Herdr mod picker-names (ctrl-p) and its key" },
  { id: "pi-extension", tool: "pi", deflt: true, what: "pi extension herdr-kit.ts" },
  { id: "watcher", tool: "hc", deflt: false, what: "stuck-session watcher (hidden hc terminal)" },
];
export const COMPONENT_IDS = COMPONENTS.map((c) => c.id);

export const MODS = {
  "mod-agents-bg": { name: "agents-bg", src: ["agents-bg", "mods", "agents-bg"] },
  "mod-picker-names": { name: "picker-names", src: ["picker-names", "mods", "picker-names"], keys: ["picker-names", "keys.json"] },
};

// ---------------------------------------------------------------------------------------------------------------
// The install record: <state>/herdr-kit/install.json = {v:1, repo_version, components:{id:{at, ...}}}.
export function readRecord(ctx) {
  const j = readJson(ctx.paths.install);
  return isObj(j) && isObj(j.components) ? { v: 1, repo_version: j.repo_version ?? null, components: j.components } : { v: 1, repo_version: null, components: {} };
}

export function writeRecord(ctx, rec) {
  if (!Object.keys(rec.components).length) {
    try {
      fs.rmSync(ctx.paths.install, { force: true });
      fs.rmdirSync(path.dirname(ctx.paths.install));
    } catch {}
    return;
  }
  writeJsonAtomic(ctx.paths.install, { v: 1, repo_version: repoVersion(ctx.repo), components: rec.components });
}
