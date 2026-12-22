// Selecting several messages: plain functions over the ids shown in the list, in their order.

/** Ids from `anchor` to `to`, both included; just `to` when the anchor is no longer in the list. */
export function range(ids: readonly number[], anchor: number | null, to: number): number[] {
  const a = anchor === null ? -1 : ids.indexOf(anchor);
  const b = ids.indexOf(to);
  if (b < 0) return [];
  return a < 0 ? [to] : ids.slice(Math.min(a, b), Math.max(a, b) + 1);
}

/** The message to show once `removed` are gone: the next one down, else the one above. */
export function afterRemoval(ids: readonly number[], removed: ReadonlySet<number>): number | null {
  const last = ids.reduce((at, id, i) => (removed.has(id) ? i : at), -1);
  if (last < 0) return null;
  return ids.slice(last + 1).find((id) => !removed.has(id)) ?? ids.slice(0, last).reverse().find((id) => !removed.has(id)) ?? null;
}

/** Nearest unread message in a direction, starting again from the other end of the list. */
export function nextUnread(rows: readonly { id: number; seen: boolean }[], from: number | null, step: 1 | -1): number | null {
  const n = rows.length;
  const at = rows.findIndex((r) => r.id === from);
  const start = at < 0 ? (step === 1 ? -1 : n) : at;
  for (let k = 1; k <= n; k++) {
    const r = rows[(((start + step * k) % n) + n) % n];
    if (!r.seen && r.id !== from) return r.id;
  }
  return null;
}
