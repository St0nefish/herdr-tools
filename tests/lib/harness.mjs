// Test harness: a scratch home per suite, the stub hc, and helpers to run a hook script with a payload.
import { spawn, spawnSync } from "node:child_process";
import fs from "node:fs";
import os from "node:os";
import path from "node:path";
import { fileURLToPath } from "node:url";

export const REPO = path.resolve(path.dirname(fileURLToPath(import.meta.url)), "..", "..");
export const STUB_HC = path.join(REPO, "tests", "lib", "stub-hc.mjs");
export const script = (...p) => path.join(REPO, ...p);

// A scratch world: HOME, XDG dirs and the lock dir under one temp folder, the stub hc configured by conf().
export function world(name = "t") {
  const root = fs.mkdtempSync(path.join(os.tmpdir(), `herdr-kit-${name}-`));
  const dirs = {};
  for (const d of ["home", "state", "data", "config", "run"]) {
    dirs[d] = path.join(root, d);
    fs.mkdirSync(dirs[d], { recursive: true, mode: 0o700 });
  }
  const confFile = path.join(root, "stub.json");
  const logFile = path.join(root, "log.jsonl");
  const w = {
    root,
    dirs,
    env: {
      PATH: process.env.PATH ?? "",
      HOME: dirs.home,
      USERPROFILE: dirs.home,
      XDG_STATE_HOME: dirs.state,
      XDG_DATA_HOME: dirs.data,
      XDG_CONFIG_HOME: dirs.config,
      XDG_RUNTIME_DIR: dirs.run,
      LOCALAPPDATA: dirs.data,
      APPDATA: dirs.config,
      TMPDIR: dirs.run,
      TEMP: dirs.run,
      TMP: dirs.run,
      HERDR_BG_HC: STUB_HC,
      STUB_CONF: confFile,
      STUB_LOG: logFile,
      HC_TERMINAL_ID: "t9",
      SystemRoot: process.env.SystemRoot ?? "",
    },
    conf(c) {
      fs.writeFileSync(confFile, JSON.stringify(c));
      try {
        fs.rmSync(`${confFile}.labels.json`, { force: true });
      } catch {}
    },
    clearLog() {
      fs.writeFileSync(logFile, "");
    },
    calls() {
      try {
        return fs.readFileSync(logFile, "utf8").split("\n").filter(Boolean).map((l) => JSON.parse(l));
      } catch {
        return [];
      }
    },
    // Calls of one subcommand, as argv arrays without the subcommand.
    of(cmd) {
      return this.calls().filter((c) => c[0] === cmd).map((c) => c.slice(1));
    },
    stored() {
      try {
        return JSON.parse(fs.readFileSync(`${confFile}.labels.json`, "utf8"));
      } catch {
        return {};
      }
    },
    cleanup() {
      fs.rmSync(root, { recursive: true, force: true });
    },
  };
  w.conf({});
  w.clearLog();
  return w;
}

// Run `node <file> [...args]` with stdin; returns {status, stdout, stderr}.
export function run(file, { input = "", env = {}, args = [] } = {}) {
  const r = spawnSync(process.execPath, [file, ...args], { input, env, encoding: "utf8", timeout: 60000 });
  return { status: r.status, stdout: r.stdout ?? "", stderr: r.stderr ?? "" };
}

export function runAsync(file, { input = "", env = {}, args = [] } = {}) {
  return new Promise((resolve) => {
    const c = spawn(process.execPath, [file, ...args], { env, stdio: ["pipe", "pipe", "pipe"] });
    let stdout = "";
    let stderr = "";
    c.stdout.on("data", (d) => (stdout += d));
    c.stderr.on("data", (d) => (stderr += d));
    c.on("close", (status) => resolve({ status, stdout, stderr }));
    c.stdin.end(input);
  });
}

export const sleep = (ms) => new Promise((r) => setTimeout(r, ms));
