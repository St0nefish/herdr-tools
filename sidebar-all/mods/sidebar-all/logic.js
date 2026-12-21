// Pure logic of the combined sidebar: no Herdr imports, so tests/sidebar-all.test.mjs loads it as it is.

// Most urgent first, as Herdr ranks a space's or tab's status: blocked > done > working > idle.
const URGENCY = ["blocked", "done", "working", "idle"];

// The most urgent of some statuses, or null when there are none (a machine with no agents shows no icon).
export function rollup(statuses) {
  let best = null;
  for (const s of statuses) {
    const r = URGENCY.indexOf(s);
    if (r !== -1 && (best === null || r < URGENCY.indexOf(best))) best = s;
  }
  return best;
}

// The machine an agent runs on: its space's machine, else the prefix of its address (`vps/t7`), else this computer (null).
export function machineOf(a, spaceById) {
  const s = spaceById.get(a.space);
  if (s) return s.machine ?? null;
  return a.address.includes("/") ? a.address.split("/")[0] : null;
}

// Agents under the spaces they belong to. `a.space` is the space id (AgentInfo.space, the same string as SpaceInfo.id,
// machine-prefixed for a remote one); if that matches no listed space, the agent's tab is looked up in the spaces' tabs.
// What still belongs to no listed space (a machine whose layout is not loaded yet) goes to `other`, never dropped.
// Order inside each group is the input order; pinned agents come first.
export function groupAgents(list, sp) {
  const spaceByTab = new Map(
    sp.flatMap((s) => (s.tabs ?? []).map((tab) => [tab.id, s.id])),
  );
  const ids = new Set(sp.map((s) => s.id));
  const bySpace = new Map(sp.map((s) => [s.id, []]));
  const other = [];
  for (const a of list) {
    const id = ids.has(a.space) ? a.space : spaceByTab.get(a.tab);
    (id !== undefined ? bySpace.get(id) : other).push(a);
  }
  const pinnedFirst = (xs) => [
    ...xs.filter((a) => a.pinned),
    ...xs.filter((a) => !a.pinned),
  ];
  for (const [id, xs] of bySpace) bySpace.set(id, pinnedFirst(xs));
  return { bySpace, other: pinnedFirst(other) };
}

// The agents' displayed order for setAgentOrder: spaces in the order their rows are drawn, then the unplaced ones, then
// the agents of spaces that are not drawn (a folded machine), so agent.next/prev still reach them. The rail numbers its
// rows in draw order, so the undrawn ones must come last for those numbers to match this order.
export function displayOrder(grouped, spaceIds) {
  const seen = new Set(spaceIds);
  return [
    ...spaceIds.flatMap((id) => grouped.bySpace.get(id) ?? []),
    ...grouped.other,
    ...[...grouped.bySpace]
      .filter(([id]) => !seen.has(id))
      .flatMap(([, xs]) => xs),
  ];
}
