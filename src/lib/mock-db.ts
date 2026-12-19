// In-memory stand-in for the Rust store, used only when the UI runs in a plain browser (`npm run dev`).
// Same data as crates/batmail-core/src/demo.rs.
import type { LabelCount, OutboxEntry, StoredMessage, ThreadSummary } from "./types";

interface MockMessage extends StoredMessage { labels: string[] }

const ts = (s: string) => Math.floor(Date.parse(s) / 1000);
const m = (id: number, thr: number, rfc: string, refs: string[], subject: string, name: string, email: string,
  to: string[], cc: string[], date: string, body: string, labels: string[], seen: boolean, starred: boolean): MockMessage =>
  ({ id, gm_thrid: thr, rfc_message_id: rfc, references: refs, subject, from_name: name, from_email: email, to, cc,
     date_ts: ts(date), body_text: body, has_attachments: false, seen, starred, labels });

const messages: MockMessage[] = [
  m(1, 101, "<abc101@klient.pl>", [], "Zapytanie ofertowe — wdrożenie", "Anna Nowak", "anna.nowak@klient.pl", ["oferta@firma.pl"], ["marek.wisniewski@klient.pl"], "2026-12-19T14:20:00+01:00",
    "Dzień dobry,\n\nprosimy o przygotowanie wyceny wdrożenia na Q1 2027. Czy możemy umówić się na krótką rozmowę w przyszłym tygodniu?\n\nPozdrawiam,\nAnna Nowak", ["INBOX"], false, true),
  m(2, 102, "<inv102@ksiegowosc.pl>", [], "Faktura VAT 12/2026", "Biuro Rachunkowe", "faktury@ksiegowosc.pl", ["jan.kowalski@firma.pl"], [], "2026-12-19T11:05:00+01:00",
    "W załączeniu przesyłamy fakturę za grudzień. Termin płatności: 14 dni.", ["INBOX", "Faktury"], true, false),
  m(3, 103, "<int103@firma.pl>", [], "Status projektu wewnętrznego", "Piotr Zieliński", "piotr@firma.pl", ["jan.kowalski@firma.pl"], [], "2026-12-18T16:40:00+01:00",
    "Hej, wrzuciłem poprawki do repozytorium. Daj znać, czy wszystko buduje się lokalnie. <b>to nie jest pogrubienie</b>", ["INBOX"], true, false),
  m(4, 103, "<int103b@firma.pl>", ["<int103@firma.pl>"], "Re: Status projektu wewnętrznego", "Jan Kowalski", "jan.kowalski@firma.pl", ["piotr@firma.pl"], [], "2026-12-19T09:10:00+01:00",
    "Buduje się, dzięki. Jutro scalę gałąź.", ["INBOX"], false, false),
  m(5, 104, "<sent104@firma.pl>", [], "Oferta wstępna", "Jan Kowalski", "jan.kowalski@firma.pl", ["anna.nowak@klient.pl"], [], "2026-12-17T10:00:00+01:00",
    "Dzień dobry, przesyłam ofertę wstępną. Pozdrawiam, Jan Kowalski", ["SENT"], true, false),
];

const outboxRows: OutboxEntry[] = [];
const fold = (s: string) => s.replace(/[łŁ]/g, "l").normalize("NFD").replace(/[\u0300-\u036f]/g, "").toLowerCase();

function threads(label: string, query?: string): ThreadSummary[] {
  const q = fold((query ?? "").trim());
  const by = new Map<number, MockMessage[]>();
  for (const x of messages) {
    if (label === "STARRED" ? !x.starred : !x.labels.includes(label)) continue;
    if (q && !q.split(/\s+/).every((w) => fold(`${x.subject} ${x.from_name} ${x.from_email} ${x.body_text}`).includes(w))) continue;
    by.set(x.gm_thrid, [...(by.get(x.gm_thrid) ?? []), x]);
  }
  return [...by.entries()].map(([thr]) => {
    const all = messages.filter((x) => x.gm_thrid === thr).sort((a, b) => a.date_ts - b.date_ts);
    const last = all[all.length - 1];
    return {
      gm_thrid: thr, subject: all[0].subject, snippet: last.body_text.split(/\s+/).join(" ").slice(0, 120),
      last_date_ts: last.date_ts, message_count: all.length, unread: all.some((x) => !x.seen),
      starred: all.some((x) => x.starred), labels: [...new Set(all.flatMap((x) => x.labels))].sort(),
    };
  }).sort((a, b) => b.last_date_ts - a.last_date_ts);
}

export const mockBackend = {
  async listThreads(label: string, query?: string) { return threads(label, query); },
  async threadMessages(thr: number): Promise<StoredMessage[]> {
    return messages.filter((x) => x.gm_thrid === thr).sort((a, b) => a.date_ts - b.date_ts);
  },
  async unreadCounts(): Promise<LabelCount[]> {
    const labels = new Set(messages.flatMap((x) => x.labels));
    return [...labels].sort().map((label) => ({
      label,
      count: new Set(messages.filter((x) => !x.seen && x.labels.includes(label)).map((x) => x.gm_thrid)).size,
    })).filter((c) => c.count > 0);
  },
  async setThreadSeen(thr: number, seen: boolean) { messages.filter((x) => x.gm_thrid === thr).forEach((x) => (x.seen = seen)); },
  async setThreadStarred(thr: number, starred: boolean) { messages.filter((x) => x.gm_thrid === thr).forEach((x) => (x.starred = starred)); },
  async queueSend(payloadJson: string) {
    const id = outboxRows.length + 1;
    outboxRows.push({ id, kind: "send_message", payload: JSON.parse(payloadJson) });
    return id;
  },
  async outbox(): Promise<OutboxEntry[]> { return outboxRows; },
};
