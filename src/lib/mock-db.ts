// Sample data until the SQLite cache lands (Etap 1).

export interface Thread {
  id: string; subject_norm: string; snippet: string; last_message_at: string;
  unread: boolean; starred: boolean; labels: string[];
}
export interface Message {
  id: string; thread_id: string; rfc_message_id: string; references?: string[];
  from_name: string; from_email: string; to: string[]; cc?: string[]; subject: string; body_text: string;
}
export interface Recipient { message_id: string; kind: "to" | "cc"; email: string; domain: string }
export interface OutboxMutation { id: string; kind: string; target_thread_id: string; rule_applied: string; payload_size_b64: number }

export const db: { threads: Thread[]; messages: Message[]; message_recipients: Recipient[]; outbox_mutations: OutboxMutation[] } = {
  threads: [
    { id: "th_101", subject_norm: "Zapytanie ofertowe — wdrożenie", snippet: "Dzień dobry, prosimy o wycenę wdrożenia na Q1...", last_message_at: "14:20", unread: true, starred: true, labels: ["INBOX"] },
    { id: "th_102", subject_norm: "Faktura VAT 12/2026", snippet: "W załączeniu przesyłamy fakturę za grudzień.", last_message_at: "11:05", unread: false, starred: false, labels: ["INBOX"] },
    { id: "th_103", subject_norm: "Status projektu wewnętrznego", snippet: "Hej, wrzuciłem poprawki do repozytorium.", last_message_at: "Wczoraj", unread: false, starred: false, labels: ["INBOX"] },
  ],
  messages: [
    { id: "msg_101_1", thread_id: "th_101", rfc_message_id: "<abc101@klient.pl>", from_name: "Anna Nowak", from_email: "anna.nowak@klient.pl", to: ["oferta@firma.pl"], cc: ["marek.wisniewski@klient.pl"], subject: "Zapytanie ofertowe — wdrożenie", body_text: "Dzień dobry,\n\nprosimy o przygotowanie wyceny wdrożenia na Q1 2027. Czy możemy umówić się na krótką rozmowę w przyszłym tygodniu?\n\nPozdrawiam,\nAnna Nowak" },
    { id: "msg_102_1", thread_id: "th_102", rfc_message_id: "<inv102@ksiegowosc.pl>", from_name: "Biuro Rachunkowe", from_email: "faktury@ksiegowosc.pl", to: ["jan.kowalski@firma.pl"], subject: "Faktura VAT 12/2026", body_text: "W załączeniu przesyłamy fakturę za grudzień. Termin płatności: 14 dni." },
    { id: "msg_103_1", thread_id: "th_103", rfc_message_id: "<int103@firma.pl>", from_name: "Piotr Zieliński", from_email: "piotr@firma.pl", to: ["jan.kowalski@firma.pl"], subject: "Status projektu wewnętrznego", body_text: "Hej, wrzuciłem poprawki do repozytorium. Daj znać, czy wszystko buduje się lokalnie. <b>to nie jest pogrubienie</b>" },
  ],
  message_recipients: [
    { message_id: "msg_101_1", kind: "to", email: "oferta@firma.pl", domain: "firma.pl" },
    { message_id: "msg_101_1", kind: "cc", email: "marek.wisniewski@klient.pl", domain: "klient.pl" },
    { message_id: "msg_102_1", kind: "to", email: "jan.kowalski@firma.pl", domain: "firma.pl" },
    { message_id: "msg_103_1", kind: "to", email: "jan.kowalski@firma.pl", domain: "firma.pl" },
  ],
  outbox_mutations: [],
};
