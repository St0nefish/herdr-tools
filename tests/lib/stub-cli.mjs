// Shared body of the fake claude, copilot, herdr-app and pi (stub-claude.mjs ... import this). Run as
// `node stub-<name>.mjs <args>` through the HERDR_KIT_<NAME> seam, so it works on every OS without exec bits.
// Every call is appended to $STUB_LOG as ["<name>", ...args]. Behaviour comes from $STUB_CONF (JSON, re-read per call):
//   <name>: {version, fail: {"<subcommand words>": true}, initial: {plugins:[...], marketplaces:[...]}}
//   herdr-app: {home_line, check_fail, layout (object written by `do layout.clone`)}
// Plugin state lives in $STUB_CONF.<name>.state.json, so install/uninstall change what `plugin list` says.
import fs from "node:fs";
import path from "node:path";

const name = path.basename(process.argv[1]).replace(/^stub-/, "").replace(/\.mjs$/, "");
const args = process.argv.slice(2);
const conf = (() => {
  try {
    return JSON.parse(fs.readFileSync(process.env.STUB_CONF, "utf8"))[name] ?? {};
  } catch {
    return {};
  }
})();
fs.appendFileSync(process.env.STUB_LOG, `${JSON.stringify([name, ...args])}\n`);

const stateFile = `${process.env.STUB_CONF}.${name}.state.json`;
const load = () => {
  try {
    return JSON.parse(fs.readFileSync(stateFile, "utf8"));
  } catch {
    return { plugins: conf.initial?.plugins ?? [], marketplaces: conf.initial?.marketplaces ?? [] };
  }
};
const save = (s) => fs.writeFileSync(stateFile, JSON.stringify(s));
const words = args.filter((a) => !a.startsWith("-")).slice(0, 3).join(" ");
const failing = Object.keys(conf.fail ?? {}).some((k) => words.startsWith(k));
if (failing) {
  console.error(`${name}: forced failure for ${words}`);
  process.exit(1);
}
if (name === "copilot" && args[0] === "plugin" && process.env.COPILOT_AUTO_UPDATE !== "false") {
  console.error("copilot stub: COPILOT_AUTO_UPDATE must be false");
  process.exit(9);
}

const versions = { claude: "2.1.352 (Claude Code)", copilot: "GitHub Copilot CLI 1.0.124.", pi: "1.10.0", "herdr-app": "herdr-app 0.1.21" };
if (args[0] === "--version") {
  console.log(conf.version ?? versions[name]);
  process.exit(0);
}

if (name === "claude" || name === "copilot") {
  const s = load();
  const pluginId = name === "claude" ? "herdr@herdr-kit" : "herdr-copilot@herdr-kit";
  const ver = conf.plugin_version ?? "0.5.0";
  const [a, b, c] = args;
  if (a !== "plugin") process.exit(0);
  if (b === "list") {
    if (name === "claude") console.log(JSON.stringify(s.plugins));
    else {
      console.log("Built-in plugins:\n  \u2022 computer-use (v0.1.102) [disabled]\n\nInstalled plugins:");
      for (const p of s.plugins) console.log(`  \u2022 ${p.id} (v${p.version}) (${p.enabled === false ? "disabled" : "enabled"})`);
    }
  } else if (b === "install") {
    s.plugins.push({ id: pluginId, version: ver, scope: "user", enabled: true });
    save(s);
  } else if (b === "uninstall") {
    s.plugins = s.plugins.filter((p) => p.id !== pluginId);
    save(s);
  } else if (b === "marketplace") {
    if (c === "list") {
      if (name === "claude") console.log(JSON.stringify(s.marketplaces.map((n) => ({ name: n }))));
      else console.log(`Registered marketplaces:\n${s.marketplaces.map((n) => `  \u2022 ${n} (GitHub: x/y)`).join("\n")}`);
    } else if (c === "add") {
      if (!s.marketplaces.includes("herdr-kit")) s.marketplaces.push("herdr-kit");
      save(s);
    } else if (c === "remove") {
      s.marketplaces = s.marketplaces.filter((n) => n !== args[3]);
      save(s);
    }
  }
  process.exit(0);
}

if (name === "herdr-app") {
  if (args[0] === "--help") {
    console.log(`herdr-app: the Herdr desktop app.\n\nUsage:\n  herdr-app check <mod folder>\n${conf.home_line ? `\n${conf.home_line}` : ""}`);
  } else if (args[0] === "check") {
    if (conf.check_fail) {
      console.log(`check failed: ${args[1]}\n  boom`);
      process.exit(1);
    }
    console.log(`check passed: ${args[1]}`);
  } else if (args[0] === "do" && args[1] === "layout.clone") {
    const j = JSON.parse(args[2]);
    const dir = path.join(process.env.HERDR_APP_HOME ?? conf.layouts_home, "layouts");
    fs.mkdirSync(dir, { recursive: true });
    fs.writeFileSync(path.join(dir, `${j.as}.json`), JSON.stringify(conf.layout ?? {}));
    console.log(JSON.stringify({ ok: true }));
  }
  process.exit(0);
}
process.exit(0);
