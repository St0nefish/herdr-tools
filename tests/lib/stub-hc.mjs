// A fake `hc` for the tests, run as `node stub-hc.mjs <args>` (the hooks run a .mjs HERDR_BG_HC under node, so it
// works on every OS). Every call is appended to $STUB_LOG as a JSON argv array. Behaviour comes from the JSON file
// $STUB_CONF, re-read on every call:
//   get:    {"<addr>": <object | raw string | null (fails)>, "*": default}
//   ls:     <object | raw string>   (absent: `hc ls` fails)
//   fail:   {"send": true, ...}     (that subcommand exits 1)
//   hang:   {"send": true, ...}     (that subcommand never returns)
//   delay:  [{"cmd": "label", "match": "\"w\":2000", "ms": 600}]   (sleep before acting when an arg contains match)
//   store:  true                    (`label` writes go to $STUB_CONF.labels.json and `get` returns them)
import fs from "node:fs";

const conf = JSON.parse(fs.readFileSync(process.env.STUB_CONF, "utf8"));
const args = process.argv.slice(2);
const cmd = args[0];
const storeFile = `${process.env.STUB_CONF}.labels.json`;
const readStore = () => {
  try {
    return JSON.parse(fs.readFileSync(storeFile, "utf8"));
  } catch {
    return {};
  }
};

fs.appendFileSync(process.env.STUB_LOG, `${JSON.stringify(args)}\n`);
// A real hc may read stdin: this one drains it, so a caller that shares its stdin would lose data.
if (cmd === "send") {
  try {
    fs.readFileSync(0);
  } catch {}
}

if (conf.hang?.[cmd]) setInterval(() => {}, 1000);
else {
  const d = (conf.delay ?? []).find((x) => x.cmd === cmd && args.some((a) => a.includes(x.match ?? "")));
  setTimeout(run, d ? d.ms : 0);
}

function run() {
  if (conf.fail?.[cmd]) process.exit(1);
  if (cmd === "get") {
    const addr = args[1];
    const v = addr in (conf.get ?? {}) ? conf.get[addr] : conf.get?.["*"];
    if (v === undefined || v === null) process.exit(3);
    if (typeof v === "string") return process.stdout.write(v);
    const out = structuredClone(v);
    if (conf.store) {
      const s = readStore()[addr];
      if (s) out.labels = { ...(out.labels ?? {}), ...s };
    }
    return process.stdout.write(JSON.stringify(out));
  }
  if (cmd === "ls") {
    if (conf.ls === undefined) process.exit(1);
    return process.stdout.write(typeof conf.ls === "string" ? conf.ls : JSON.stringify(conf.ls));
  }
  if (cmd === "label" && conf.store) {
    const s = readStore();
    const addr = args[1];
    s[addr] ??= {};
    for (const kv of args.slice(2)) {
      const i = kv.indexOf("=");
      const k = kv.slice(0, i);
      const v = kv.slice(i + 1);
      if (v === "") delete s[addr][k];
      else s[addr][k] = v;
    }
    fs.writeFileSync(storeFile, JSON.stringify(s));
  }
}
