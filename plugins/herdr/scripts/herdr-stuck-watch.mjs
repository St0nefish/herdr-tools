// herdr-stuck-watch.mjs: poke sessions whose background work has run suspiciously long.
//
// Reads the `bg` label (written by the herdr hooks and the pi extension) from every live hc terminal. A terminal
// with a task older than HERDR_STUCK_AFTER_MIN gets a prompt typed into it asking it to check that work (a hung
// monitor, a shell in an infinite loop) and stop it if stuck. Pokes repeat every HERDR_STUCK_EVERY_MIN, at most
// HERDR_STUCK_MAX_POKES times; then it escalates once: a message to the parent terminal, a `stuck` label (for
// sidebars) and a desktop notification. It never types into a terminal that is blocked, in a real turn, or not an
// agent (a plain shell would run the text).
//
// Usage: node herdr-stuck-watch.mjs run|once|start|stop|restart|status|config
//   run      loop forever (what `start` runs inside an hc terminal)     once   one pass (cron, tests)
//   start    copy the watcher to a stable path and run it in a hidden hc terminal named stuck-watch (idempotent;
//            stops an old bash watcher first)                           stop   kill and remove that terminal
//   restart  stop + start      status  is it running (exit 1 if not)    config  print the effective settings as JSON
//
// Settings (env wins; else the config file <config dir>/herdr-kit/stuck.env, KEY=VALUE lines, parsed, never run):
//   HERDR_STUCK_AFTER_MIN=30 HERDR_STUCK_EVERY_MIN=30 HERDR_STUCK_MAX_POKES=3 HERDR_STUCK_POLL_S=60 (at least 5)
//   HERDR_STUCK_SCOPE=children|all  HERDR_STUCK_ONLY=t7,t9  HERDR_STUCK_INTERRUPT=1 (hc interrupt a stuck pi run)
//   HERDR_STUCK_NOTIFY_CMD=auto|none|toast|<program>  HERDR_STUCK_NOTIFY_TEXT=1 (task text in the notification)
//   HERDR_STUCK_STATE=<state dir>/herdr-kit/stuck.json   HERDR_STUCK_CONF (config file path)
//   HERDR_BG_HC=hc  HERDR_BG_NOW_MS (tests)
// Opt a terminal out with the label herdr.nopoke=1 (hc label <t> herdr.nopoke=1).
import fs from "node:fs";
import os from "node:os";
import path from "node:path";
import { fileURLToPath } from "node:url";
import {
  SAFE_ADDR, hc, hcJson, isObj, kitPaths, nowMs, parseJson, readJson, resolveProgram, runProgram, sleep, which,
  writeFileAtomic, writeJsonAtomic,
} from "../lib/herdr-lib.mjs";

const NAME = "stuck-watch";
const KEYS = [
  "HERDR_STUCK_AFTER_MIN", "HERDR_STUCK_EVERY_MIN", "HERDR_STUCK_MAX_POKES", "HERDR_STUCK_POLL_S", "HERDR_STUCK_SCOPE",
  "HERDR_STUCK_ONLY", "HERDR_STUCK_NOTIFY_CMD", "HERDR_STUCK_NOTIFY_TEXT", "HERDR_STUCK_STATE", "HERDR_STUCK_INTERRUPT",
];
const SEND_MS = 75000; // a hung `hc send` is killed after this; the poke is then not counted
const CALL_MS = 20000;
const SELF = fileURLToPath(import.meta.url);
const PLUGIN = path.dirname(path.dirname(SELF));

// The config file: KEY=VALUE, `#` comments, optional double quotes. Only KEYS are read; the environment wins.
export function loadConf(file, env) {
  const out = { ...env };
  const errors = [];
  let text;
  try {
    text = fs.readFileSync(file, "utf8");
  } catch {
    return { env: out, errors, found: false };
  }
  text.split(/\r?\n/).forEach((line, i) => {
    const eq = line.indexOf("=");
    if (eq < 0) {
      if (line.trim() && !line.trim().startsWith("#")) errors.push(`line ${i + 1}: no '='`);
      return;
    }
    const k = line.slice(0, eq).replace(/\s/g, "");
    if (k.startsWith("#")) return;
    let v = line.slice(eq + 1).split("#")[0].trim();
    if (v.length >= 2 && v.startsWith('"') && v.endsWith('"')) v = v.slice(1, -1);
    if (!KEYS.includes(k)) {
      errors.push(`line ${i + 1}: ${k} is not a setting (ignored)`);
      return;
    }
    if (!out[k]) out[k] = v;
  });
  return { env: out, errors, found: true };
}

// Whole numbers only, else the default.
const int = (v, d) => (typeof v === "string" && /^[0-9]{1,9}$/.test(v) ? Number(v) : d);

export function settings(baseEnv = process.env) {
  const paths = kitPaths({ env: baseEnv });
  const confFile = baseEnv.HERDR_STUCK_CONF || paths.stuckConf;
  const conf = loadConf(confFile, baseEnv);
  const e = conf.env;
  return {
    env: e,
    conf: confFile,
    conf_found: conf.found,
    conf_errors: conf.errors,
    after_min: int(e.HERDR_STUCK_AFTER_MIN, 30),
    every_min: int(e.HERDR_STUCK_EVERY_MIN, 30),
    max_pokes: int(e.HERDR_STUCK_MAX_POKES, 3),
    poll_s: Math.max(5, int(e.HERDR_STUCK_POLL_S, 60)),
    scope: e.HERDR_STUCK_SCOPE === "all" ? "all" : "children",
    only: (e.HERDR_STUCK_ONLY || "").split(",").map((s) => s.trim()).filter(Boolean),
    interrupt: e.HERDR_STUCK_INTERRUPT === "1",
    notify: e.HERDR_STUCK_NOTIFY_CMD || "auto",
    notify_text: e.HERDR_STUCK_NOTIFY_TEXT === "1",
    state: e.HERDR_STUCK_STATE || paths.stuckState,
    stable: path.join(paths.watcher, "scripts", "herdr-stuck-watch.mjs"),
  };
}

const log = (msg) => console.log(`${new Date().toTimeString().slice(0, 8)} ${msg}`);

// Text that goes into another terminal's prompt: plain characters only, bounded.
const clean = (s, n = 60) =>
  Array.from(String(s))
    .map((ch) => (/[A-Za-z0-9 ._:/@+=,()-]/.test(ch) ? ch : "?"))
    .slice(0, n)
    .join("");

function summarize(tasks) {
  const head = tasks
    .slice(0, 3)
    .map((t) => `${t.type}: ${Array.from(t.desc).slice(0, 40).join("")} (${Math.floor(t.age_ms / 60000)}m)`)
    .join("; ");
  return head + (tasks.length > 3 ? `; +${tasks.length - 3} more` : "");
}

const num = (v) => (typeof v === "number" && Number.isFinite(v) ? Math.floor(v) : 0);

// Desktop notification. auto: notify-send (Linux), osascript (macOS), nothing on Windows; toast: a Windows toast
// through PowerShell; none: nothing; anything else: a program run as `<program> <title> <body>`.
async function notify(s, title, body) {
  const env = s.env;
  const mode = s.notify;
  if (mode === "none") return;
  const plat = process.platform;
  if (mode === "auto" || mode === "notify-send" || mode === "osascript") {
    if (plat === "darwin" && mode !== "notify-send") {
      const osa = resolveProgram("osascript", { env });
      // The text arrives as argv, never inside the AppleScript source.
      await runProgram(osa, ["-e", "on run argv", "-e", "display notification (item 2 of argv) with title (item 1 of argv)",
        "-e", "end run", title, body], { env, timeout: 10000 });
      return;
    }
    if (plat === "win32" || mode === "osascript") return;
    await runProgram(resolveProgram("notify-send", { env }), [title, body], { env, timeout: 10000 });
    return;
  }
  if (mode === "toast") {
    if (plat !== "win32") return;
    const ps = resolveProgram("powershell.exe", { env }) ?? resolveProgram("pwsh.exe", { env });
    // Title and body travel in the environment, so nothing in them is parsed as PowerShell.
    const script = [
      "[Windows.UI.Notifications.ToastNotificationManager, Windows.UI.Notifications, ContentType = WindowsRuntime] > $null",
      "$t = [Windows.UI.Notifications.ToastNotificationManager]::GetTemplateContent([Windows.UI.Notifications.ToastTemplateType]::ToastText02)",
      "$n = $t.GetElementsByTagName('text'); $n.Item(0).AppendChild($t.CreateTextNode($env:HERDR_NOTIFY_TITLE)) > $null",
      "$n.Item(1).AppendChild($t.CreateTextNode($env:HERDR_NOTIFY_BODY)) > $null",
      "$id = '{1AC14E77-02E7-4E5D-B744-2EB1AE5198B7}\\WindowsPowerShell\\v1.0\\powershell.exe'",
      "[Windows.UI.Notifications.ToastNotificationManager]::CreateToastNotifier($id).Show([Windows.UI.Notifications.ToastNotification]::new($t))",
    ].join("; ");
    await runProgram(ps, ["-NoProfile", "-NonInteractive", "-Command", script], {
      env: { ...process.env, HERDR_NOTIFY_TITLE: title, HERDR_NOTIFY_BODY: body },
      timeout: 15000,
    });
    return;
  }
  await runProgram(resolveProgram(mode, { env }), [title, body], { env, timeout: 10000 });
}

async function isAgent(addr, env) {
  const p = await hcJson(["get", addr, "--json"], { env, timeout: CALL_MS });
  return isObj(p) && isObj(p.status) && Boolean(p.status.app);
}

export async function pass(s) {
  const env = s.env;
  const ls = await hcJson(["ls", "--json"], { env, timeout: CALL_MS });
  if (!isObj(ls)) return;
  const addrs = (Array.isArray(ls.terminals) ? ls.terminals : [])
    .filter((t) => isObj(t) && t.state === "live" && (s.scope === "all" || (t.parent !== undefined && t.parent !== null)))
    .filter((t) => !s.only.length || s.only.includes(t.address))
    .map((t) => t.address);
  const now = nowMs(env);
  const loaded = readJson(s.state);
  const state = isObj(loaded) ? loaded : {};
  const keep = new Set();
  const after = s.after_min * 60000;
  const every = s.every_min * 60000;

  for (const a of addrs) {
    if (typeof a !== "string" || !SAFE_ADDR.test(a)) continue;
    const t = await hcJson(["get", a, "--json"], { env, timeout: CALL_MS });
    // A failed read is not "the work ended": keep the record as it is (no count reset, no stuck label cleared).
    if (!isObj(t)) {
      if (a in state) keep.add(a);
      continue;
    }
    if (!isObj(t.labels) || t.labels["herdr.nopoke"] !== undefined || typeof t.labels.bg !== "string") continue;
    const bg = parseJson(t.labels.bg);
    if (!isObj(bg)) continue;
    const tasks = (Array.isArray(bg.tasks) ? bg.tasks : [])
      .filter((x) => isObj(x) && typeof x.since === "number" && now - x.since >= after)
      .map((x) => ({
        id: typeof x.id === "string" ? x.id : JSON.stringify(x.id ?? null),
        since: Math.floor(x.since),
        type: String(x.type ?? "task"),
        desc: String(x.desc ?? ""),
        age_ms: now - x.since,
      }));
    if (!tasks.length) continue;
    keep.add(a);
    const name = clean(t.name ?? "", 32);
    const parent = typeof t.parent === "string" ? t.parent : "";
    // A task is its id plus its start: pi numbers its runs from 1 again in every new process.
    const ids = tasks.map((x) => `${x.id}@${x.since}`).sort();
    const sstate = isObj(t.status) ? String(t.status.state ?? "") : "";
    // Only an agent at rest or working only on background work: not blocked/errored, not in a real turn (status
    // changed after the label was written), and not a plain shell (the agent exited; typed text would run).
    if (!["idle", "done", "working"].includes(sstate)) continue;
    if (sstate === "working" && num(Number(t.status_ms)) > num(Number(bg.at))) continue;

    const prev = isObj(state[a]) ? state[a] : {};
    const prevIds = Array.isArray(prev.ids) ? prev.ids : [];
    const fresh = ids.some((id) => !prevIds.includes(id));
    let pokes = fresh ? 0 : num(prev.pokes);
    let last = fresh ? 0 : num(prev.last_ms);
    let escalated = fresh ? false : prev.escalated === true;
    const summary = clean(summarize(tasks), 160);
    const who = `${a}${name ? ` (${name})` : ""}`;

    if (pokes < s.max_pokes && (pokes === 0 || now - last >= every)) {
      const msg = `[herdr stuck-check ${pokes + 1}/${s.max_pokes}] Background work has run a long time: ${summary}. Check whether each item is still making progress (read its output). Stop anything hung or looping and carry on; if all is fine reply 'ok' in one line.`;
      const r = await hc(["send", a, msg], { env, timeout: SEND_MS });
      if (r.code !== 0) {
        log(`poke to ${a} not delivered${r.timedOut ? " (hc timed out)" : ""}`);
        continue;
      }
      pokes += 1;
      last = now;
      log(`poked ${a} (${pokes}/${s.max_pokes}): ${summary}`);
    } else if (pokes >= s.max_pokes && !escalated && now - last >= every) {
      await hc(["label", a, `stuck=${now}`], { env, timeout: CALL_MS });
      // A long pi run (task type "turn"): a tool call that never returns cannot be steered, but hc interrupt stops it.
      let hint = "";
      if (tasks.some((x) => x.type === "turn")) {
        hint = ` It is a pi run: hc interrupt ${a} stops the running tool call.`;
        if (s.interrupt && (await hc(["interrupt", a], { env, timeout: CALL_MS })).code === 0) {
          hint = " The stuck watcher interrupted the run.";
          await hc(["send", a, `[herdr stuck-check] Your run was interrupted by the stuck watcher after ${s.max_pokes} stuck-checks: ${summary}. Decide what to do next: retry with a shorter limit, skip it, or report.`], { env, timeout: SEND_MS });
          log(`interrupted ${a}`);
        }
      }
      // Only to an agent parent: in a plain shell the text would run as a command.
      if (parent && SAFE_ADDR.test(parent) && (await isAgent(parent, env))) {
        await hc(["send", parent, `${who} still has long-running background work after ${s.max_pokes} stuck-checks: ${summary}.${hint} Look: hc read ${a}`], { env, timeout: SEND_MS });
      }
      await notify(s, `herdr: ${who} may be stuck`, s.notify_text ? summary : `${who}: background work over ${s.after_min} min. hc read ${a}`);
      escalated = true;
      log(`escalated ${a}: ${summary}`);
    }
    state[a] = { ids, pokes, last_ms: last, escalated };
  }

  // Work that ended (or terminals that went away): forget them and clear their stuck label.
  for (const a of Object.keys(state)) {
    if (keep.has(a)) continue;
    if (isObj(state[a]) && state[a].escalated === true && SAFE_ADDR.test(a)) {
      await hc(["label", a, "stuck="], { env, timeout: CALL_MS });
    }
    delete state[a];
  }
  try {
    writeJsonAtomic(s.state, state);
  } catch {}
}

// What runs as the terminal named stuck-watch: "mjs" (this watcher), "legacy" (the old bash one), or null.
async function running(env) {
  const t = await hcJson(["get", NAME, "--json"], { env, timeout: CALL_MS });
  if (!isObj(t) || t.state !== "live" || !Array.isArray(t.argv)) return null;
  const argv = t.argv.map(String);
  if (argv.some((x) => x.endsWith("herdr-stuck-watch.mjs"))) return "mjs";
  if (argv.some((x) => x.endsWith("herdr-stuck-watch.sh"))) return "legacy";
  return null;
}

// Copy the watcher and its lib to the stable path (the plugin cache path is versioned and old versions get deleted).
// File by file, atomically, so a watcher still running the old copy is unaffected.
function installCopy(stable) {
  const root = path.dirname(path.dirname(stable));
  const files = [["scripts", "herdr-stuck-watch.mjs"], ["lib", "herdr-lib.mjs"]];
  for (const [dir, f] of files) writeFileAtomic(path.join(root, dir, f), fs.readFileSync(path.join(PLUGIN, dir, f)), 0o644);
}

async function stop(env) {
  await hc(["kill", NAME], { env, timeout: CALL_MS });
  await hc(["rm", NAME], { env, timeout: CALL_MS });
}

async function start(s) {
  const env = s.env;
  const kind = await running(env);
  if (kind === "mjs") return console.log("stuck-watch already running");
  if (kind === "legacy") {
    await stop(env);
    console.log("stopped the old bash stuck-watch");
  }
  if (path.resolve(SELF) !== path.resolve(s.stable)) installCopy(s.stable);
  const r = await hc(
    ["run", "--bg", "--no-notify", "--outlive-parent", "--name", NAME, "--cwd", os.homedir(), "--", process.execPath, s.stable, "run"],
    { env, timeout: CALL_MS },
  );
  if (r.code !== 0) {
    console.error(`stuck-watch: hc run failed: ${r.stderr.trim() || r.code}`);
    process.exitCode = 1;
    return;
  }
  console.log("stuck-watch started");
}

async function main() {
  const cmd = process.argv[2] ?? "";
  const s = settings(process.env);
  switch (cmd) {
    case "once":
      await pass(s);
      break;
    case "run":
      log(`stuck-watch started: after=${s.after_min}m every=${s.every_min}m max=${s.max_pokes} scope=${s.scope} poll=${s.poll_s}s`);
      for (;;) {
        await pass(s).catch((e) => log(`pass failed: ${e?.message ?? e}`));
        await sleep(s.poll_s * 1000);
      }
    case "start":
      await start(s);
      break;
    case "stop":
      await stop(s.env);
      console.log("stuck-watch stopped");
      break;
    case "restart":
      await stop(s.env);
      await start(s);
      break;
    case "status": {
      const kind = await running(s.env);
      if (kind === "mjs") console.log(`stuck-watch running (hc read ${NAME})`);
      else {
        console.log(kind === "legacy" ? "the old bash stuck-watch is running: run restart" : "stuck-watch not running");
        process.exitCode = 1;
      }
      break;
    }
    case "config": {
      const { env, ...rest } = s;
      console.log(JSON.stringify({ ...rest, hc: which(env.HERDR_BG_HC || "hc", { env }) }, null, 2));
      break;
    }
    default:
      console.error("usage: node herdr-stuck-watch.mjs run|once|start|stop|restart|status|config");
      process.exitCode = 2;
  }
}

if (process.argv[1] && path.resolve(process.argv[1]) === path.resolve(SELF)) {
  main().catch((e) => {
    console.error(`stuck-watch: ${e?.message ?? e}`);
    process.exitCode = 1;
  });
}
