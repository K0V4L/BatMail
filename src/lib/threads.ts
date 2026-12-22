// Threads in the message list (View > Threads). The store returns the rows thread by thread, oldest
// first in each; only messages of the folder shown take part, as in The Bat!.
import type { MessageRow } from "./types";

export interface ListRow {
  row: MessageRow;
  /** Messages under this one; 0 for a reply and for a message on its own. */
  replies: number;
  open: boolean;
  reply: boolean;
  /** Unread messages hidden under a closed thread. */
  hiddenUnread: number;
  /** Date of the newest message of a closed thread, otherwise the message's own. */
  date: number;
}

/** Messages of one thread; one without a thread stands alone. */
const threadKey = (r: MessageRow) => r.gm_thrid || `m${r.id}`;

/** What the list shows: every message, or in threads the first one with its replies when open. */
export function listRows(rows: readonly MessageRow[], threads: boolean, open: ReadonlySet<number>): ListRow[] {
  const single = (row: MessageRow, reply = false): ListRow => ({ row, replies: 0, open: false, reply, hiddenUnread: 0, date: row.date_ts });
  if (!threads) return rows.map((r) => single(r));
  const groups = new Map<number | string, MessageRow[]>();
  for (const r of rows) {
    const group = groups.get(threadKey(r));
    if (group) group.push(r); else groups.set(threadKey(r), [r]);
  }
  return [...groups.values()].flatMap(([root, ...replies]) => {
    if (!replies.length) return [single(root)];
    const isOpen = open.has(root.gm_thrid);
    const head: ListRow = {
      row: root, replies: replies.length, open: isOpen, reply: false,
      hiddenUnread: isOpen ? 0 : replies.filter((r) => !r.seen).length,
      date: isOpen ? root.date_ts : Math.max(...replies.map((r) => r.date_ts), root.date_ts),
    };
    return isOpen ? [head, ...replies.map((r) => single(r, true))] : [head];
  });
}

/** Threads with more than one message. */
export function threadsOf(rows: readonly MessageRow[]): number[] {
  const seen = new Set<number>();
  const out = new Set<number>();
  for (const { gm_thrid: t } of rows) if (t) (seen.has(t) ? out : seen).add(t);
  return [...out];
}
