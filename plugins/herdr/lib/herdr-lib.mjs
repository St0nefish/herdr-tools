// herdr-lib.mjs: code shared by the herdr-kit hooks (Claude Code plugin, Copilot CLI plugin) and the stuck watcher.
// Node >= 20, no dependencies, no shell: every program is spawned with an argv array.
// The source is plugins/herdr/lib/; plugins/herdr-copilot/lib/ holds a byte-identical copy (a plugin is copied into a
// cache on install and may not reach outside its own folder). Edit here, then run `node tools/sync-lib.mjs`.
import { execFile, spawn } from "node:child_process";
import fs from "node:fs";
import os from "node:os";
import path from "node:path";

// A terminal address (t7, a name, machine/t7, 10.0.0.5/t7) that cannot be read as an option.
export const SAFE_ADDR = /^[A-Za-z0-9_][A-Za-z0-9/_.-]*$/;
// The `bg` label value stays under this many bytes (plugins/herdr/README.md, "Label contract").
export const LABEL_MAX = 3500;
// Child statuses (hc ls) that mean work is still going on below a terminal.
export const BUSY = new Set(["working", "blocked"]);

export const isObj = (v) => v !== null && typeof v === "object" && !Array.isArray(v);
export const sleep = (ms) => new Promise((r) => setTimeout(r, ms));

export function parseJson(s) {
  try {
    return JSON.parse(s);
  } catch {
    return undefined;
  }
}

export function readStdin() {
  try {
    return fs.readFileSync(0, "utf8");
  } catch {
    return "";
  }
}

// Epoch ms; HERDR_BG_NOW_MS (whole number) pins the clock for tests.
export function nowMs(env = process.env) {
  const v = env.HERDR_BG_NOW_MS;
  return v && /^\d{1,16}$/.test(v) ? Number(v) : Date.now();
}

// jq-style tostring: strings as they are, anything else as JSON.
export const tostr = (v) => (typeof v === "string" ? v : (JSON.stringify(v) ?? "null"));

// ---------------------------------------------------------------------------------------------------------------
// Per-OS directories. Env overrides first (XDG_*), then the platform's usual place. Callers add "herdr-kit".
//   Linux:   data ~/.local/share, state ~/.local/state, config ~/.config
//   macOS:   ~/Library/Application Support for all three
//   Windows: data and state %LOCALAPPDATA%, config %APPDATA%
export function baseDirs({ platform = process.platform, env = process.env, home = os.homedir() } = {}) {
  const P = platform === "win32" ? path.win32 : path.posix;
  if (platform === "win32") {
    const local = env.LOCALAPPDATA || P.join(home, "AppData", "Local");
    const roaming = env.APPDATA || P.join(home, "AppData", "Roaming");
    return { data: env.XDG_DATA_HOME || local, state: env.XDG_STATE_HOME || local, config: env.XDG_CONFIG_HOME || roaming };
  }
  if (platform === "darwin") {
    const lib = P.join(home, "Library", "Application Support");
    return { data: env.XDG_DATA_HOME || lib, state: env.XDG_STATE_HOME || lib, config: env.XDG_CONFIG_HOME || lib };
  }
  return {
    data: env.XDG_DATA_HOME || P.join(home, ".local", "share"),
    state: env.XDG_STATE_HOME || P.join(home, ".local", "state"),
    config: env.XDG_CONFIG_HOME || P.join(home, ".config"),
  };
}

export function kitPaths(opts = {}) {
  const P = (opts.platform ?? process.platform) === "win32" ? path.win32 : path.posix;
  const b = baseDirs(opts);
  const data = P.join(b.data, "herdr-kit");
  const state = P.join(b.state, "herdr-kit");
  const config = P.join(b.config, "herdr-kit");
  return {
    data,
    state,
    config,
    drift: P.join(state, "drift.json"),
    alerts: P.join(state, "child-alert.json"),
    stuckState: P.join(state, "stuck.json"),
    install: P.join(state, "install.json"),
    copilot: P.join(state, "copilot"),
    stuckConf: P.join(config, "stuck.env"),
    watcher: P.join(data, "watcher"),
  };
}

// ---------------------------------------------------------------------------------------------------------------
// Finding programs without a shell. On Windows: PATH plus PATHEXT, case-insensitive env keys.
function envGet(env, key) {
  if (env[key] !== undefined) return env[key];
  const k = Object.keys(env).find((x) => x.toUpperCase() === key.toUpperCase());
  return k === undefined ? undefined : env[k];
}

function isExecutable(f, platform) {
  try {
    if (!fs.statSync(f).isFile()) return false;
    if (platform !== "win32") fs.accessSync(f, fs.constants.X_OK);
    return true;
  } catch {
    return false;
  }
}

export function which(name, { platform = process.platform, env = process.env, exists } = {}) {
  if (!name) return null;
  const P = platform === "win32" ? path.win32 : path.posix;
  const test = exists ?? ((f) => isExecutable(f, platform));
  const hasDir = name.includes("/") || (platform === "win32" && name.includes("\\"));
  const exts =
    platform === "win32" && !P.extname(name)
      ? (envGet(env, "PATHEXT") || ".COM;.EXE;.BAT;.CMD").split(";").filter(Boolean)
      : [""];
  if (hasDir) {
    for (const e of exts) if (test(name + e)) return name + e;
    return null;
  }
  const dirs = (envGet(env, "PATH") || "").split(platform === "win32" ? ";" : ":").filter(Boolean);
  for (const d of dirs) for (const e of exts) {
    const f = P.join(d, name + e);
    if (test(f)) return f;
  }
  return null;
}

// How to start a program without a shell: {file, pre} or null. A .mjs/.cjs/.js path runs under this node
// (tests use node stubs, which then work on every OS). Windows .cmd/.bat need a shell: refused here.
export function resolveProgram(name, { platform = process.platform, env = process.env, exists } = {}) {
  if (!name) return null;
  if (/\.(mjs|cjs|js)$/i.test(name)) return { file: process.execPath, pre: [name] };
  const f = which(name, { platform, env, exists });
  if (!f) return null;
  if (platform === "win32" && /\.(cmd|bat)$/i.test(f)) return null;
  return { file: f, pre: [] };
}

export const hcProgram = (env = process.env) => resolveProgram(env.HERDR_BG_HC || "hc", { env });

// HERDR_TEST_TIME_DIV=n divides every program timeout by n (tests of hung programs, without waiting 75 s).
function capTimeout(ms, env) {
  const d = env.HERDR_TEST_TIME_DIV;
  return d && /^[1-9]\d{0,3}$/.test(d) ? Math.ceil(ms / Number(d)) : ms;
}

// Run a resolved program; never throws. stdin is closed at once (the caller's stdin is never shared).
// {code, stdout, stderr, timedOut}; code -1 when it could not start or was killed.
export function runProgram(prog, args, { timeout = 5000, env = process.env } = {}) {
  if (!prog) return Promise.resolve({ code: -1, stdout: "", stderr: "", timedOut: false, missing: true });
  return new Promise((resolve) => {
    let child;
    try {
      child = execFile(
        prog.file,
        [...prog.pre, ...args],
        { env, timeout: capTimeout(timeout, env), killSignal: "SIGKILL", windowsHide: true, maxBuffer: 32 << 20, encoding: "utf8" },
        (err, stdout, stderr) =>
          resolve({
            code: err ? (typeof err.code === "number" ? err.code : -1) : 0,
            stdout: stdout ?? "",
            stderr: stderr ?? "",
            timedOut: Boolean(err?.killed),
          }),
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

export const hc = (args, opts = {}) => runProgram(hcProgram(opts.env ?? process.env), args, opts);

export async function hcJson(args, opts = {}) {
  const r = await hc(args, opts);
  return r.code === 0 ? parseJson(r.stdout) : undefined;
}

// Start a program that outlives this process (hooks must return at once). Returns false if it could not start.
export function spawnDetached(prog, args, env = process.env) {
  if (!prog) return false;
  try {
    const c = spawn(prog.file, [...prog.pre, ...args], { detached: true, stdio: "ignore", windowsHide: true, env });
    c.on("error", () => {});
    c.unref();
    return true;
  } catch {
    return false;
  }
}

// ---------------------------------------------------------------------------------------------------------------
// Files: atomic JSON writes, a per-user lock directory, an exclusive-create lock with stale takeover.
export function readJson(file) {
  try {
    return JSON.parse(fs.readFileSync(file, "utf8"));
  } catch {
    return undefined;
  }
}

export function writeFileAtomic(file, data, mode = 0o600) {
  fs.mkdirSync(path.dirname(file), { recursive: true, mode: 0o700 });
  const tmp = `${file}.${process.pid}.${Math.random().toString(36).slice(2)}.tmp`;
  try {
    fs.writeFileSync(tmp, data, { mode });
    fs.renameSync(tmp, file);
  } catch (e) {
    try {
      fs.rmSync(tmp, { force: true });
    } catch {}
    throw e;
  }
}

export const writeJsonAtomic = (file, value) => writeFileAtomic(file, JSON.stringify(value) + "\n");

// A 0700 directory only this user can write: $XDG_RUNTIME_DIR (Linux) or os.tmpdir(), plus herdr-kit-<uid>.
// On POSIX a directory someone else made (or opened up) is refused: then no lock is taken.
export function lockDir(env = process.env) {
  const rt = process.platform !== "win32" ? env.XDG_RUNTIME_DIR : undefined;
  let base = os.tmpdir();
  if (rt) {
    try {
      if (fs.statSync(rt).isDirectory()) base = rt;
    } catch {}
  }
  const who =
    typeof process.getuid === "function"
      ? String(process.getuid())
      : (os.userInfo().username || "user").replace(/[^A-Za-z0-9_-]/g, "_");
  const dir = path.join(base, `herdr-kit-${who}`);
  try {
    fs.mkdirSync(dir, { mode: 0o700 });
  } catch (e) {
    if (e.code !== "EEXIST") return null;
  }
  if (process.platform !== "win32") {
    try {
      const st = fs.lstatSync(dir);
      if (!st.isDirectory() || st.uid !== process.getuid() || st.mode & 0o077) return null;
    } catch {
      return null;
    }
  }
  return dir;
}

// Run fn while holding the lock `name` (one file, created with O_EXCL). A lock older than staleMs is taken over
// (its holder died). After waitMs fn runs anyway: callers keep their own ordering check (`w`) for that case.
export async function withLock(name, fn, { waitMs = 10000, staleMs = 15000, env = process.env } = {}) {
  const dir = lockDir(env);
  if (!dir) return fn();
  const file = path.join(dir, `${name.replace(/[^A-Za-z0-9_-]/g, "_")}.lock`);
  const token = `${process.pid}-${Date.now()}-${Math.random().toString(36).slice(2)}`;
  const deadline = Date.now() + waitMs;
  let held = false;
  for (;;) {
    try {
      fs.writeFileSync(file, token, { flag: "wx", mode: 0o600 });
      held = true;
      break;
    } catch (e) {
      if (e.code !== "EEXIST") break;
    }
    try {
      if (Date.now() - fs.statSync(file).mtimeMs > staleMs) {
        // Move it aside first: of two waiters taking over, only one rename succeeds.
        const aside = `${file}.${token}.stale`;
        fs.renameSync(file, aside);
        fs.rmSync(aside, { force: true });
        continue;
      }
    } catch {
      continue; // released (or taken over) meanwhile: try again
    }
    if (Date.now() > deadline) break;
    await sleep(15 + Math.random() * 25);
  }
  try {
    return await fn();
  } finally {
    if (held) {
      try {
        if (fs.readFileSync(file, "utf8") === token) fs.rmSync(file, { force: true });
      } catch {}
    }
  }
}

// ---------------------------------------------------------------------------------------------------------------
// The `bg` label (contract: plugins/herdr/README.md).

// Control characters (C0, DEL, C1) collapsed to one space; at most n characters.
export function clip(s, n = 120) {
  return Array.from(String(s).replace(/[\u0000-\u001f\u007f-\u009f]+/g, " "))
    .slice(0, n)
    .join("");
}

const bytes = (o) => Buffer.byteLength(JSON.stringify(o), "utf8");

// Build the label value from normalized tasks and crons; "" when there is nothing (the caller removes the label).
// Over `max` bytes: drop every desc, then keep the newest tasks (by since) that fit, then, if the crons alone do
// not fit, the first crons that do. Kept tasks stay in their original order.
export function buildBg({ tasks, crons, at, w, max = LABEL_MAX }) {
  if (!tasks.length && !crons.length) return "";
  const build = (t, c, trunc) => ({ v: 1, at, w, tasks: t, crons: c, ...(trunc ? { truncated: true } : {}) });
  const full = build(tasks, crons, false);
  if (bytes(full) <= max) return JSON.stringify(full);
  const nodesc = tasks.map(({ desc, ...rest }) => rest);
  const b = build(nodesc, crons, true);
  if (bytes(b) <= max) return JSON.stringify(b);
  const order = nodesc.map((t, i) => i).sort((x, y) => (Number(nodesc[y].since) || 0) - (Number(nodesc[x].since) || 0) || x - y);
  const keepNewest = (n) => {
    const keep = new Set(order.slice(0, n));
    return nodesc.filter((_, i) => keep.has(i));
  };
  // Largest n that fits (size grows with n): binary search.
  let lo = 0;
  let hi = nodesc.length;
  if (bytes(build([], crons, true)) <= max) {
    while (lo < hi) {
      const mid = Math.ceil((lo + hi) / 2);
      if (bytes(build(keepNewest(mid), crons, true)) <= max) lo = mid;
      else hi = mid - 1;
    }
    return JSON.stringify(build(keepNewest(lo), crons, true));
  }
  let c = crons.length;
  while (c > 0 && bytes(build([], crons.slice(0, c), true)) > max) c--;
  return JSON.stringify(build([], crons.slice(0, c), true));
}

// ---------------------------------------------------------------------------------------------------------------
// The parent alert ("this child has finished with nothing left running").

// Text typed into another terminal's prompt: addresses and names cut to their hc charsets.
export const cleanAddr = (s) => String(s ?? "").replace(/[^A-Za-z0-9/_-]/g, "").slice(0, 64);
export const cleanName = (s) => String(s ?? "").replace(/[^a-z0-9_-]/g, "").slice(0, 32);

export function alertMessage(addr, name, parent) {
  const named = name ? ` (name: ${name})` : "";
  // A parent on another machine: our own address names a different terminal there.
  return parent.includes("/")
    ? `finished with nothing left running. Result: hc read <machine>/${addr}${named}, <machine> as hc ls shows it`
    : `finished with nothing left running. Result: hc read ${addr}${named}`;
}

const escapeRe = (s) => s.replace(/[.*+?^${}()|[\]\\]/g, "\\$&");

// Did one of these shell commands `hc send` to one of `who` (address or name)? `hc send t2kx` is not t2k;
// options before the target (--wait, --timeout 30) are skipped.
export function sentTo(commands, who) {
  const names = who.filter((w) => typeof w === "string" && w);
  return commands.some((c) =>
    names.some((w) =>
      new RegExp(`\\bhc(?:\\.exe)?\\s+send\\s+(?:--?[A-Za-z-]+(?:[ =]\\d+)?\\s+)*['"]?${escapeRe(w)}(?![\\w/.-])`).test(c),
    ),
  );
}

export const mentionsHcSend = (c) => typeof c === "string" && /\bhc(?:\.exe)?\s+send\b/.test(c);

// Who to alert, and with what: {parent, msg}, or null when nothing should be sent. `reported(who)` says whether
// this turn already sent to the parent itself. Rules: a valid parent address that is an agent (it reports a
// status: text typed into a plain shell would run), not already told, and no child terminal of ours still
// working or blocked (if `hc ls` fails, alert anyway: a missed alert is worse than an early one).
export async function alertTarget(tid, { env = process.env, reported = () => false } = {}) {
  const self = await hcJson(["get", tid, "--json"], { env });
  if (!isObj(self)) return null;
  const parent = typeof self.parent === "string" ? self.parent : "";
  if (!parent || !SAFE_ADDR.test(parent)) return null;
  const p = await hcJson(["get", parent, "--json"], { env });
  if (!isObj(p) || !isObj(p.status) || !p.status.app) return null;
  if (reported([parent, typeof p.name === "string" ? p.name : ""])) return null;
  const ls = await hcJson(["ls", "--json"], { env, timeout: 8000 });
  const terms = isObj(ls) && Array.isArray(ls.terminals) ? ls.terminals : [];
  if (terms.some((t) => isObj(t) && t.parent === tid && t.state === "live" && BUSY.has(String(t.status)))) return null;
  const addr = cleanAddr(tid);
  if (!addr) return null;
  return { parent, msg: alertMessage(addr, cleanName(self.name), parent) };
}

// At most one alert per (terminal, turn id): true the first time `id` is claimed for `key`.
export async function claimOnce(key, id, { env = process.env } = {}) {
  const file = kitPaths({ env }).alerts;
  return withLock("child-alert", async () => {
    const all = readJson(file);
    const map = isObj(all) ? all : {};
    if (isObj(map[key]) && map[key].id === id) return false;
    const now = Date.now();
    for (const k of Object.keys(map)) if (!isObj(map[k]) || !(now - Number(map[k].at) < 30 * 86400000)) delete map[k];
    map[key] = { id, at: now };
    try {
      writeJsonAtomic(file, map);
    } catch {}
    return true;
  }, { env });
}

// Send the alert: detached (hc send waits up to 60 s for the parent's unfinished draft), or awaited when
// HERDR_CHILD_DONE_SYNC=1 (tests) or when the caller is already a detached worker.
export async function deliver(parent, msg, { env = process.env, wait = false } = {}) {
  if (wait || env.HERDR_CHILD_DONE_SYNC) return (await hc(["send", parent, msg], { env, timeout: 90000 })).code === 0;
  return spawnDetached(hcProgram(env), ["send", parent, msg], env);
}

// ---------------------------------------------------------------------------------------------------------------
// Drift markers: an agent's hook payload stopped carrying a field the kit needs. `node tools/doctor.mjs` reads them.
export async function setDrift(key, info, { env = process.env } = {}) {
  const file = kitPaths({ env }).drift;
  if (info === null && !fs.existsSync(file)) return;
  await withLock("drift", async () => {
    const cur = readJson(file);
    const map = isObj(cur) ? cur : {};
    if (info === null) {
      if (!(key in map)) return;
      delete map[key];
    } else map[key] = info;
    try {
      if (Object.keys(map).length) writeJsonAtomic(file, map);
      else fs.rmSync(file, { force: true });
    } catch {}
  }, { env });
}
