// A scratch world for the installer and doctor tests: fake HOME and XDG dirs, a Herdr app home, a pi agent dir,
// COPILOT_HOME, and stubs for claude, copilot, herdr-app, pi and hc reached through the HERDR_KIT_* seams.
import fs from "node:fs";
import path from "node:path";
import { REPO, world } from "./harness.mjs";

const stub = (n) => path.join(REPO, "tests", "lib", `stub-${n}.mjs`);

export function kitWorld(name, { appHome = true } = {}) {
  const w = world(name);
  const d = { app: path.join(w.root, "herdr-app"), pi: path.join(w.root, "pi-agent"), copilot: path.join(w.root, "copilot-home") };
  for (const x of Object.values(d)) fs.mkdirSync(x, { recursive: true });
  w.dirs = { ...w.dirs, ...d };
  Object.assign(w.env, {
    COPILOT_HOME: d.copilot,
    PI_CODING_AGENT_DIR: d.pi,
    HERDR_KIT_CLAUDE: stub("claude"),
    HERDR_KIT_COPILOT: stub("copilot"),
    HERDR_KIT_HERDR_APP: stub("herdr-app"),
    HERDR_KIT_PI: stub("pi"),
    HERDR_BG_HC: stub("hc-ver"),
  });
  if (appHome) w.env.HERDR_APP_HOME = d.app;
  const base = w.conf;
  // Merge the given sections into the stub config (replaces a section wholesale).
  w.set = (extra) => {
    const cur = (() => {
      try {
        return JSON.parse(fs.readFileSync(w.env.STUB_CONF, "utf8"));
      } catch {
        return {};
      }
    })();
    base.call(w, { ...cur, ...extra });
  };
  w.cli = (n) => w.calls().filter((c) => c[0] === n).map((c) => c.slice(1));
  w.cliCount = (n, ...prefix) => w.cli(n).filter((a) => prefix.every((p, i) => a[i] === p)).length;
  // Content of everything the installer may touch, to compare before and after.
  w.snapshot = () => {
    const out = {};
    const walk = (dir, rel) => {
      for (const e of fs.readdirSync(dir, { withFileTypes: true })) {
        const p = path.join(dir, e.name);
        const r = `${rel}/${e.name}`;
        if (e.isSymbolicLink()) out[r] = `-> ${fs.readlinkSync(p)}`;
        else if (e.isDirectory()) {
          out[r] = "dir";
          walk(p, r);
        } else out[r] = fs.readFileSync(p).toString("base64");
      }
    };
    for (const k of ["home", "state", "data", "config", "run", "app", "pi", "copilot"]) walk(w.dirs[k], k);
    return out;
  };
  // Shipped-mod bases doctor's upstream check wants to see (a copy of each upstream/ base and its assets).
  w.shippedMods = () => {
    for (const f of fs.readdirSync(REPO)) {
      const o = path.join(REPO, f, "upstream", "origin.json");
      if (!fs.existsSync(o)) continue;
      const j = JSON.parse(fs.readFileSync(o, "utf8"));
      fs.mkdirSync(path.join(d.app, "mods", j.shipped), { recursive: true });
      fs.copyFileSync(path.join(REPO, f, "upstream", j.file), path.join(d.app, "mods", j.shipped, j.file));
      for (const a of j.assets ?? []) {
        fs.mkdirSync(path.dirname(path.join(d.app, a)), { recursive: true });
        fs.writeFileSync(path.join(d.app, a), "<svg/>");
      }
    }
  };
  w.set({});
  return w;
}
