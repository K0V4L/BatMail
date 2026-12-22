// Who gets a reply.

const emailOnly = (addr: string) => (addr.match(/<([^>]+)>/)?.[1] ?? addr).trim();

interface Answered { from_email: string; to: string[]; cc: string[]; reply_to?: string[] }

/**
 * Reply: the sender, or whom the sender named in Reply-To. Reply to all: also the other people from To, while those from Cc stay in Cc.
 * My own addresses are left out; answering my own message writes to the people it was sent to.
 */
export function replyRecipients(m: Answered, own: ReadonlySet<string>, all: boolean): { to: string[]; cc: string[] } {
  const seen = new Set<string>();
  const others = (list: string[]) => list.map(emailOnly).filter((e) => {
    const key = e.toLowerCase();
    if (!key || own.has(key) || seen.has(key)) return false;
    seen.add(key);
    return true;
  });
  const mine = own.has(m.from_email.toLowerCase());
  const to = others(mine ? m.to : m.reply_to?.length ? m.reply_to : [m.from_email]);
  if (all && !mine) to.push(...others(m.to));
  const cc = all ? others(m.cc) : [];
  return { to: to.length || cc.length ? to : [m.from_email], cc };
}
