// Herdr's modules for tests/sidebar-all.test.mjs: gpui-kit / gpui-base / herdr, with every element a recording node.
// An element records each call made on it (`$calls`), its children (`$kids`), its id (`$id`) and its event handlers
// (`$handlers`); `when(cond, fn)` applies fn when cond holds, `hover(fn)` is ignored. State comes from globalThis.__H.
const node = () => {
  const n = { $calls: [], $kids: [], $handlers: {}, $id: null };
  const proxy = new Proxy(n, {
    get(t, p) {
      if (typeof p === "symbol") return undefined;
      if (p.startsWith("$")) return t[p];
      return (...args) => {
        t.$calls.push([p, args]);
        if (p === "when") return args[0] ? args[1](proxy) || proxy : proxy;
        if (p === "child") t.$kids.push(args[0]);
        else if (p === "children") t.$kids.push(...args[0]);
        else if (p === "id") t.$id = args[0];
        else if (p.startsWith("on_")) { t.$handlers[p] = args.at(-1); if (typeof args[0] === "string") t.$handlers[`${p}:${args[0]}`] = args.at(-1); }
        return proxy;
      };
    },
  });
  return proxy;
};
export const div = () => node(), image = () => node(), svg = () => node(), h_flex = () => node(), v_flex = () => node();
export class View {}
export const ScrollHandle = { new: () => ({ scroll_to_item: (i) => globalThis.__scrolls.push(i) }) };
const H = () => globalThis.__H;
export const agents = () => H().agents, terminals = () => H().terminals, panes = () => [], focused = () => null,
  spaces = () => H().spaces, machines = () => H().machines, run = (...a) => globalThis.__runs.push(a), hc = async () => ({ code: 1 }),
  window = () => ({ visible: true, platform: "linux" }), checking = () => false, layout = () => H().layout, props = () => null,
  theme = () => new Proxy({}, { get: (_t, p) => `#00000${String(p).length % 10}` }),
  setAgentOrder = (o) => (globalThis.__order = o), openOverlay = () => null, exec = async () => ({ code: 1 }),
  shared = () => null, setShared = () => null, watchFolder = () => new Promise(() => {}), layoutOptions = () => ({});
