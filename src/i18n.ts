/**
 * Interface language (Polish or English). Static text in index.html carries `data-i18n*` attributes
 * and is filled by `applyStatic()`; code builds its strings with `t()`.
 */
export const LANGS = ["pl", "en"] as const;
export type Lang = (typeof LANGS)[number];
const KEY = "batmail.lang";

const pl = {
  // menu bar
  "menu.message": "Wiadomość", "menu.specials": "Specjalne", "menu.folder": "Folder", "menu.account": "Konto",
  "menu.tools": "Narzędzia", "menu.view": "Widok", "menu.workspace": "Obszar roboczy", "menu.options": "Opcje", "menu.help": "Pomoc",
  "tab.mail": "Poczta", "tab.contacts": "Książka adresowa", "tab.rules": "Stopki i reguły", "tab.mime": "Inspektor MIME",
  "tab.accounts": "Konta", "tab.sqlite": "SQLite",
  // toolbar
  "tb.getMail": "Pobierz", "tb.getMail.title": "Pobierz nową pocztę z Gmaila (F2, ⇧⌘N)",
  "tb.new": "Nowa", "tb.new.title": "Nowa wiadomość (⌘N)",
  "tb.reply": "Odpowiedz", "tb.reply.title": "Odpowiedz (⌘R)",
  "tb.replyAll": "Wszystkim", "tb.replyAll.title": "Odpowiedz wszystkim (⇧⌘R)",
  "tb.forward": "Przekaż", "tb.forward.title": "Przekaż (⌘J)",
  "tb.import": "Importuj", "tb.import.title": "Importuj .eml lub .mbox",
  "tb.db": "Baza:", "tb.data": "Dane:", "tb.demo": "demo",
  // folder tree and list
  "tree.name": "Nazwa", "tree.unread": "Nieprzecz.", "tree.total": "Razem", "tree.alias": "Konto / alias", "tree.folders": "Foldery",
  "folder.INBOX": "Odebrane", "folder.SENT": "Wysłane", "folder.STARRED": "Oznaczone gwiazdką", "folder.UNREAD": "Nieprzeczytane",
  "folder.PARKED": "Zaparkowane", "folder.ATTACHMENTS": "Z załącznikami",
  "search.placeholder": "Szybkie szukanie (⌘F)", "search.aria": "Szukaj", "list.aria": "Lista wiadomości",
  "filter.all": "Wszystkie", "filter.unread": "Nieprzecz.", "filter.flagged": "Gwiazdka", "filter.parked": "Parked",
  "sort.aria": "Sortowanie", "sort.dateDesc": "Data ↓", "sort.dateAsc": "Data ↑", "sort.from": "Od A–Z", "sort.subject": "Temat A–Z",
  "list.empty": "Brak wiadomości.", "row.read": "przeczytana", "row.unread": "nieprzeczytana", "row.star": "Gwiazdka", "row.parked": "Zaparkowana",
  // reader
  "reader.empty": "Wybierz wiadomość z listy lub kliknij „+ Nowa wiadomość”.",
  "reader.addContact": "＋ Dodaj nadawcę do kontaktów", "reader.addContact.title": "Dodaj nadawcę do książki adresowej",
  "hdr.from": "Od", "hdr.to": "Do", "hdr.cc": "DW", "hdr.date": "Data", "reader.thread": "wątek",
  // composer
  "comp.title": "Kompozytor", "comp.close": "Zamknij kompozytor", "comp.new": "Nowa",
  "comp.from": "Od (Send As)", "comp.to": "Do", "comp.subject": "Temat",
  "comp.body.placeholder": "Treść wiadomości...", "comp.body.aria": "Treść", "comp.sigPreview": "Podgląd stopki (auto-dopasowanie)",
  "comp.hint": "Zmiana pola „Od”, „Do” lub akcji przelicza stopkę natychmiast.",
  "comp.inspect": "Podejrzyj MIME", "comp.send": "Wyślij",
  "comp.ruleNone": "Reguła: brak", "comp.rule": "Reguła: {rule} → {sig}", "comp.ruleDefault": "Domyślna → {sig}", "comp.error": "Błąd: {e}",
  "comp.noSubject": "(bez tematu)", "comp.engine": "Silnik reguł: {name}",
  "comp.queued": "Zapisano w kolejce wysyłki (outbox #{id}, reguła: {rule}).",
  "comp.ruleDefaultName": "domyślna",
  "comp.sent": "Wiadomość #{id} przyjęta przez serwer SMTP.",
  "comp.pending": "Wiadomość #{id} czeka w kolejce. {error} Ponów w zakładce SQLite.",
  "comp.failed": "Serwer odrzucił wiadomość #{id}: {error}. Możesz ponowić w zakładce SQLite.",
  "comp.uncertain": "Wynik wysyłki #{id} jest niepewny: {error}. Sprawdź folder Wysłane przed ponowieniem.",
  "comp.signatureError": "Nie udało się przygotować stopki lub nadawcy.",
  "comp.duplicate": "Ta wiadomość była już wysyłana. Sprawdź kolejkę i folder Wysłane przed ponowieniem.",
  "sql.retry": "Ponów wysyłkę",
  "sql.uncertain": "Stan sending lub uncertain oznacza niepewny wynik; przed ponowieniem sprawdź folder Wysłane.",
  "att.add": "Dodaj załączniki", "att.remove": "Usuń", "att.save": "Zapisz jako…",
  "att.saved": "Zapisano załącznik.", "att.loading": "Wczytywanie załączników…",
  "att.limit": "Załączniki mogą mieć łącznie najwyżej 15 MiB i maksymalnie 1024 pliki.",
  "att.changed": "Lista załączników zmieniła się podczas przygotowania wiadomości; spróbuj ponownie.",
  "att.forwardWithout": "Oryginalna wiadomość zawiera załączniki. Nie zostaną dołączone do przekazywanej wiadomości; oryginał pozostanie bez zmian. Czy chcesz kontynuować bez załączników?",
  "att.unknown": "Treść załączników tej starszej wiadomości nie jest dostępna lokalnie.",
  "att.recover": "Pobierz ponownie z serwera",
  "att.tooLargeReceived": "Załączniki przekraczają łącznie 15 MiB i nie zostały zapisane.",
  "att.tooManyReceived": "Wiadomość zawiera ponad 1024 załączniki; ich treść nie została zapisana.",
  "att.invalid": "Nie wszystkie załączniki można odczytać z tej wiadomości.",
  "att.unavailable": "Wiadomość lub jej załączniki są niedostępne.",
  "att.open": "Otwórz", "att.preview": "Podgląd", "att.saveAll": "Zapisz wszystkie…", "att.delete": "Usuń załącznik",
  "att.closePreview": "Zamknij podgląd", "att.count": "Załączniki ({n})",
  "att.hint": "Kliknij, aby zobaczyć podgląd; dwuklik otwiera w domyślnej aplikacji; prawy przycisk – więcej opcji.",
  "att.riskyConfirm": "Plik „{name}” może uruchomić program na tym Macu. Otwieraj go tylko, jeśli ufasz nadawcy. Otworzyć mimo to?",
  "att.deleteConfirm": "Usunąć lokalną kopię załącznika „{name}”? Wiadomość na serwerze Gmaila pozostanie bez zmian.",
  "att.deleted": "usunięty lokalnie", "att.savedAll": "Zapisano załączniki: {n}.", "att.opened": "Otwarto „{name}” w domyślnej aplikacji.",
  "att.noPreview": "Tego typu pliku nie można pokazać w podglądzie. Użyj „Otwórz” albo „Zapisz jako…”.",
  "att.tooBigPreview": "Plik jest za duży na podgląd tekstowy. Użyj „Otwórz”.",
  "att.blocked": "Zablokowano zdalne elementy ({n}) i skrypty, żeby nadawca nie wiedział, że otwierasz plik.",
  "att.scriptsOff": "Skrypty i formularze w podglądzie są wyłączone.",
  "att.onlyApp": "Otwieranie i zapisywanie plików działa tylko w aplikacji.",
  // contacts
  "ct.search": "Szukaj kontaktu…", "ct.new": "Nowy", "ct.formNew": "Nowy kontakt", "ct.formEdit": "Edycja kontaktu",
  "ct.name": "Imię i nazwisko", "ct.email": "Adres e-mail", "ct.note": "Notatka", "ct.save": "Zapisz", "ct.delete": "Usuń",
  "ct.help": "Podpowiedzi w polu „Do” łączą kontakty z tej księgi z adresami z poczty. Zapisane kontakty są pierwsze i ich nazwa ma pierwszeństwo.",
  "ct.noResults": "Brak wyników.", "ct.emptyBook": "Książka jest pusta.", "ct.saved": "Zapisano.", "ct.deleted": "Usunięto.", "ct.fillIn": "Uzupełnij i zapisz.",
  // rules
  "rules.title": "Stopki, szablony, reguły i Sorting Office (JSON)",
  "rules.desc": "Edytuj reguły na żywo — wygrywa pierwsza pasująca reguła z najwyższym <code class=\"mono\">priority</code>.",
  "rules.run": "Uruchom Sorting Office", "rules.apply": "Zastosuj reguły", "rules.filtersAria": "Filtry Sorting Office",
  "rules.filtersTitle": "Filtry Sorting Office (wykonywane w tej kolejności)", "rules.newFilter": "＋ Nowy filtr",
  "rules.required": "wymagane pola: aliases, signatures", "rules.jsonError": "Błąd JSON: {e}",
  "rules.result": "Sorting Office: sprawdzono {processed}, zmieniono {changed}.",
  // MIME
  "mime.title": "Inspektor MIME (RFC 5322) &amp; Gmail API base64url",
  "mime.desc": "Struktura <code class=\"mono\">multipart/related → multipart/alternative</code> z nagłówkami wątkowania i częścią inline <code class=\"mono\">cid:company_logo</code>.",
  "mime.raw": "Surowy MIME", "mime.copy": "Kopiuj",
  // accounts
  "acc.title": "Konto Gmail (IMAP + OAuth)",
  "acc.desc": "Logowanie odbywa się w przeglądarce, hasło nie trafia do BatMail. Token odświeżania jest w Pęku kluczy macOS. Działa tylko w aplikacji, nie w oknie przeglądarki.",
  "acc.howTo": "Jak uzyskać Client ID",
  "acc.step1": "W Google Cloud Console utwórz projekt i włącz ekran zgody OAuth (typ „Zewnętrzny”, tryb testowy); dodaj siebie jako użytkownika testowego.",
  "acc.step2": "Dodaj zakres <code class=\"mono\">https://mail.google.com/</code>.",
  "acc.step3": "W „Dane logowania” utwórz „Identyfikator klienta OAuth” typu <b>Aplikacja na komputer</b>.",
  "acc.step4": "Wklej poniżej Client ID (i Client secret, jeśli Google go pokazał).",
  "acc.secretUnchanged": "(bez zmian)", "acc.secretSaved": "(zapisany, bez zmian)", "acc.secretOptional": "(opcjonalny)",
  "acc.save": "Zapisz ustawienia", "acc.connect": "Połącz z Gmailem", "acc.sync": "Synchronizuj", "acc.disconnect": "Odłącz",
  "acc.connectedAs": "Połączono jako {email}.", "acc.notConnected": "Nie połączono.", "acc.saving": "Zapisuję…", "acc.saved": "Zapisano.",
  "acc.waiting": "Czekam na logowanie w przeglądarce (do 5 minut)…",
  "acc.connectedSync": "Połączono jako {email}. Kliknij „Synchronizuj”, aby pobrać pocztę.",
  "acc.syncing": "Synchronizuję z Gmailem (pierwszy raz może to potrwać)…",
  "acc.syncDone": "Gotowe ({folder}): {added} nowych, {refreshed} odświeżonych{skipped}{marked}.", "acc.syncSkipped": ", {n} pominiętych",
  "acc.markSeen": "Oznaczaj pobrane wiadomości jako przeczytane na Gmailu",
  "acc.markSeenHint": "Wiadomości zawsze zostają na Gmailu: BatMail niczego nie usuwa ani nie przenosi. W BatMail nowe wiadomości pozostają nieprzeczytane.",
  "acc.syncMarked": ", {n} oznaczonych na Gmailu jako przeczytane",
  "acc.interval": "Sprawdzaj pocztę", "acc.intervalOff": "tylko ręcznie (F2)", "acc.intervalMin": "co {n} min",
  "mc.checking": "Pobieram pocztę…", "mc.none": "Brak nowej poczty ({time}).", "mc.new": "Nowe wiadomości: {n} ({time}).",
  "mc.error": "Błąd pobierania poczty: {msg}", "mc.notConnected": "Najpierw połącz konto Gmail w zakładce Konta.",
  "m.getMail": "Pobierz nową pocztę",
  "acc.disconnecting": "Odłączam…", "acc.disconnected": "Odłączono. Pobrana poczta zostaje w lokalnej bazie.",
  "m.deleteAccount": "Usuń konto…",
  "acc.listTitle": "Konta w BatMail",
  "acc.listDesc": "Usunięcie konta kasuje z tego Maca jego pobraną pocztę, foldery, kontakty i kolejkę wysyłki. Poczta na serwerze zostaje. To samo robi menu Konto › Usuń konto.",
  "acc.demo": "dane demo", "acc.delete": "Usuń", "acc.none": "Brak kont. Połącz konto Gmail powyżej.",
  "acc.deleteConfirm": "Usunąć konto {email}?\n\nZ tego komputera zostaną usunięte jego wiadomości, foldery, kontakty i kolejka wysyłki.{extra}\n\nTej operacji nie można cofnąć.",
  "acc.deleteGmail": " Token logowania zostanie usunięty z Pęku kluczy. Poczta w Gmailu zostaje nietknięta.",
  "acc.deleteDemo": " Przykładowe dane nie wrócą po ponownym uruchomieniu.",
  "acc.deleted": "Usunięto konto {email}.", "acc.deleteFailed": "Nie udało się usunąć konta: {e}",
  // SQLite
  "sql.title": "Lokalna baza i kolejka wysyłki",
  "sql.desc": "Wiadomości wychodzące i ich stan są zapisywane lokalnie w <code class=\"mono\">outbox_mutations</code>.",
  "sql.records": "{n} rekordów",
  // import
  "import.done": "Import: dodano {added}, już były {dup}, pominięto {skipped}; filtry zmieniły {changed}.",
  // menus
  "m.newMessage": "Nowa wiadomość", "m.reply": "Odpowiedz", "m.replyAll": "Odpowiedz wszystkim", "m.forward": "Przekaż",
  "m.unstar": "Usuń gwiazdkę", "m.star": "Oznacz gwiazdką", "m.unpark": "Odparkuj", "m.park": "Zaparkuj (P)",
  "m.markUnread": "Oznacz jako nieprzeczytaną", "m.markRead": "Oznacz jako przeczytaną",
  "m.runFilters": "Uruchom Sorting Office", "m.import": "Importuj .eml / .mbox…", "m.filterEditor": "Edytor filtrów…",
  "m.folderColor": "Kolor folderu: {name}", "m.folderColorNone": "Usuń kolor folderu",
  "color.pink": "Różowy", "color.blue": "Niebieski", "color.purple": "Fioletowy", "color.green": "Zielony", "color.yellow": "Żółty",
  "m.sqlite": "Podgląd bazy SQLite",
  "m.backup": "Kopia zapasowa…", "m.restore": "Przywróć z kopii zapasowej…",
  "bk.creating": "Tworzenie kopii zapasowej…", "bk.created": "Kopia zapasowa zapisana: {path}",
  "bk.confirm": "Przywrócić kopię z {date} (BatMail {version})?\n\nKont: {accounts}, wiadomości: {messages}, kontaktów: {contacts}.\n\nObecna poczta, książka adresowa i ustawienia zostaną zastąpione. Dotychczasowa baza zostanie zachowana jako plik .before-restore.",
  "bk.restoring": "Przywracanie kopii zapasowej…", "bk.restored": "Kopia przywrócona. Hasła i tokeny nie są w kopii; jeśli konto Gmail jest rozłączone, zaloguj się ponownie.",
  "bk.failed": "Kopia zapasowa: {e}",
  "m.viewAll": "Wszystkie", "m.viewUnread": "Nieprzeczytane", "m.viewFlagged": "Z gwiazdką", "m.viewParked": "Zaparkowane",
  "m.zoom": "Powiększenie {z}%", "m.zoomIn": "Powiększ", "m.zoomOut": "Pomniejsz",
  "m.configEditor": "Edytor konfiguracji (JSON)", "m.language": "Język: {name}",
  "m.checkUpdates": "Sprawdź aktualizacje…", "m.autoUpdates": "Sprawdzaj aktualizacje przy starcie",
  "m.about": "BatMail {version} — prototyp ({runtime})",
  "runtime.browser": "przeglądarka (TS)",
  // filter editor
  "fe.from": "Od", "fe.recipients": "Odbiorcy", "fe.subject": "Temat", "fe.body": "Treść", "fe.attachment": "Załącznik",
  "fe.contains": "zawiera", "fe.equals": "jest równe", "fe.startsWith": "zaczyna się od", "fe.endsWith": "kończy się na",
  "fe.addLabel": "Dodaj etykietę", "fe.removeLabel": "Zdejmij etykietę", "fe.markRead": "Oznacz jako przeczytane", "fe.star": "Dodaj gwiazdkę", "fe.setColor": "Grupa kolorów",
  "fe.c.green": "zielony", "fe.c.blue": "niebieski", "fe.c.red": "czerwony", "fe.c.yellow": "żółty", "fe.c.purple": "fioletowy", "fe.c.gray": "szary",
  "fe.withAttachment": "z załącznikiem", "fe.withoutAttachment": "bez załącznika", "fe.value": "wartość", "fe.valueAria": "Wartość warunku", "fe.not": "NIE",
  "fe.delCond": "Usuń warunek", "fe.labelName": "nazwa etykiety", "fe.labelAria": "Etykieta", "fe.delAct": "Usuń akcję",
  "fe.enabled": "Filtr włączony", "fe.name": "Nazwa filtru", "fe.up": "W górę", "fe.down": "W dół", "fe.delFilter": "Usuń filtr",
  "fe.if": "Jeśli spełnione", "fe.all": "wszystkie", "fe.any": "dowolny", "fe.conditions": "warunki:", "fe.addCond": "＋ warunek",
  "fe.then": "Wtedy:", "fe.addAct": "＋ akcja", "fe.stop": "Zatrzymaj, nie uruchamiaj dalszych filtrów dla tej wiadomości",
  "fe.none": "Brak filtrów.", "fe.newName": "Nowy filtr",
  // updates
  "up.title": "Aktualizacje BatMail", "up.close": "Zamknij", "up.later": "Później", "up.restart": "Uruchom ponownie", "up.retry": "Spróbuj ponownie",
  "up.downloading": "Pobieram BatMail {version}…", "up.of": " z {total}", "up.installing": "Instaluję…",
  "up.installed": "Zainstalowano BatMail {version}. Uruchom program ponownie, aby zacząć z niej korzystać.",
  "up.downloadFailed": "Nie udało się pobrać aktualizacji: {e}",
  "up.onlyApp": "Aktualizacje działają tylko w zainstalowanej aplikacji BatMail.",
  "up.checking": "Sprawdzam, czy jest nowsza wersja niż {current}…",
  "up.checkFailed": "Nie udało się sprawdzić aktualizacji: {e}. Wydania są też na {url}",
  "up.latest": "Masz najnowszą wersję BatMail ({current}).", "up.from": " z {date}",
  "up.available": "Dostępna jest nowa wersja BatMail {version}{date} (masz {current}).",
  "up.notNow": "Nie teraz", "up.install": "Pobierz i zainstaluj",
  // backend
  "be.onlyAppGmail": "Logowanie do Gmaila działa tylko w aplikacji (silnik w Rust)",
  "be.onlyAppBackup": "Kopia zapasowa działa tylko w aplikacji (silnik w Rust)",
  "be.onlyAppImport": "Import działa tylko w aplikacji (silnik w Rust)",
  "be.onlyAppFilters": "Sorting Office działa tylko w aplikacji (silnik w Rust)",
};

export type Key = keyof typeof pl;

const en: Record<Key, string> = {
  "menu.message": "Message", "menu.specials": "Specials", "menu.folder": "Folder", "menu.account": "Account",
  "menu.tools": "Tools", "menu.view": "View", "menu.workspace": "Workspace", "menu.options": "Options", "menu.help": "Help",
  "tab.mail": "Mail", "tab.contacts": "Address Book", "tab.rules": "Signatures & Rules", "tab.mime": "MIME Inspector",
  "tab.accounts": "Accounts", "tab.sqlite": "SQLite",
  "tb.getMail": "Get mail", "tb.getMail.title": "Get new mail from Gmail (F2, ⇧⌘N)",
  "tb.new": "New", "tb.new.title": "New message (⌘N)",
  "tb.reply": "Reply", "tb.reply.title": "Reply (⌘R)",
  "tb.replyAll": "Reply All", "tb.replyAll.title": "Reply to all (⇧⌘R)",
  "tb.forward": "Forward", "tb.forward.title": "Forward (⌘J)",
  "tb.import": "Import", "tb.import.title": "Import .eml or .mbox",
  "tb.db": "Database:", "tb.data": "Data:", "tb.demo": "demo",
  "tree.name": "Name", "tree.unread": "Unread", "tree.total": "Total", "tree.alias": "Account / alias", "tree.folders": "Folders",
  "folder.INBOX": "Inbox", "folder.SENT": "Sent", "folder.STARRED": "Starred", "folder.UNREAD": "Unread",
  "folder.PARKED": "Parked", "folder.ATTACHMENTS": "With attachments",
  "search.placeholder": "Quick Search (⌘F)", "search.aria": "Search", "list.aria": "Message list",
  "filter.all": "All", "filter.unread": "Unread", "filter.flagged": "Flagged", "filter.parked": "Parked",
  "sort.aria": "Sort order", "sort.dateDesc": "Date ↓", "sort.dateAsc": "Date ↑", "sort.from": "From A–Z", "sort.subject": "Subject A–Z",
  "list.empty": "No messages.", "row.read": "read", "row.unread": "unread", "row.star": "Star", "row.parked": "Parked",
  "reader.empty": "Select a message from the list or click “+ New message”.",
  "reader.addContact": "＋ Add sender to contacts", "reader.addContact.title": "Add the sender to the address book",
  "hdr.from": "From", "hdr.to": "To", "hdr.cc": "Cc", "hdr.date": "Date", "reader.thread": "thread",
  "comp.title": "Composer", "comp.close": "Close composer", "comp.new": "New",
  "comp.from": "From (Send As)", "comp.to": "To", "comp.subject": "Subject",
  "comp.body.placeholder": "Message text...", "comp.body.aria": "Message text", "comp.sigPreview": "Signature preview (auto-match)",
  "comp.hint": "Changing “From”, “To” or the action recalculates the signature at once.",
  "comp.inspect": "View MIME", "comp.send": "Send",
  "comp.ruleNone": "Rule: none", "comp.rule": "Rule: {rule} → {sig}", "comp.ruleDefault": "Default → {sig}", "comp.error": "Error: {e}",
  "comp.noSubject": "(no subject)", "comp.engine": "Rules engine: {name}",
  "comp.queued": "Added to the send queue (outbox #{id}, rule: {rule}).",
  "comp.ruleDefaultName": "default",
  "comp.sent": "Message #{id} accepted by the SMTP server.",
  "comp.pending": "Message #{id} is queued. {error} Retry from the SQLite tab.",
  "comp.failed": "The server rejected message #{id}: {error}. You can retry from the SQLite tab.",
  "comp.uncertain": "Delivery of message #{id} is uncertain: {error}. Check Sent before retrying.",
  "comp.signatureError": "Could not prepare the sender or signature.",
  "comp.duplicate": "This message has already been submitted. Check the outbox and Sent before retrying.",
  "sql.retry": "Retry sending",
  "sql.uncertain": "A sending or uncertain state means the result is unknown; check Sent before retrying.",
  "att.add": "Add attachments", "att.remove": "Remove", "att.save": "Save as…",
  "att.saved": "Attachment saved.", "att.loading": "Loading attachments…",
  "att.limit": "Attachments may total at most 15 MiB and 1024 files.",
  "att.changed": "Attachments changed while preparing the message; try again.",
  "att.forwardWithout": "The original message has attachments. They will not be included in the forwarded message; the original will remain unchanged. Continue without attachments?",
  "att.unknown": "Attachments of this older message are not available locally.",
  "att.recover": "Retrieve from server",
  "att.tooLargeReceived": "Attachments exceed 15 MiB in total and were not saved.",
  "att.tooManyReceived": "The message contains over 1024 attachments; their contents were not saved.",
  "att.invalid": "Some attachments could not be read from this message.",
  "att.unavailable": "The message or its attachments are unavailable.",
  "att.open": "Open", "att.preview": "Preview", "att.saveAll": "Save all…", "att.delete": "Delete attachment",
  "att.closePreview": "Close preview", "att.count": "Attachments ({n})",
  "att.hint": "Click to preview; double-click opens in the default app; right-click for more options.",
  "att.riskyConfirm": "The file “{name}” can run a program on this Mac. Open it only if you trust the sender. Open anyway?",
  "att.deleteConfirm": "Delete the local copy of the attachment “{name}”? The message on the Gmail server stays unchanged.",
  "att.deleted": "deleted locally", "att.savedAll": "Attachments saved: {n}.", "att.opened": "Opened “{name}” in the default app.",
  "att.noPreview": "This type of file cannot be shown in the preview. Use “Open” or “Save as…”.",
  "att.tooBigPreview": "The file is too large for a text preview. Use “Open”.",
  "att.blocked": "Blocked remote content ({n}) and scripts, so the sender cannot tell you opened the file.",
  "att.scriptsOff": "Scripts and forms are disabled in the preview.",
  "att.onlyApp": "Opening and saving files works only in the app.",
  "ct.search": "Search contacts…", "ct.new": "New", "ct.formNew": "New contact", "ct.formEdit": "Edit contact",
  "ct.name": "Full name", "ct.email": "Email address", "ct.note": "Note", "ct.save": "Save", "ct.delete": "Delete",
  "ct.help": "Suggestions in the “To” field combine contacts from this book with addresses from your mail. Saved contacts come first and their name takes precedence.",
  "ct.noResults": "No results.", "ct.emptyBook": "The address book is empty.", "ct.saved": "Saved.", "ct.deleted": "Deleted.", "ct.fillIn": "Complete and save.",
  "rules.title": "Signatures, templates, rules and Sorting Office (JSON)",
  "rules.desc": "Edit rules live: the first matching rule with the highest <code class=\"mono\">priority</code> wins.",
  "rules.run": "Run Sorting Office", "rules.apply": "Apply rules", "rules.filtersAria": "Sorting Office filters",
  "rules.filtersTitle": "Sorting Office filters (run in this order)", "rules.newFilter": "＋ New filter",
  "rules.required": "required fields: aliases, signatures", "rules.jsonError": "JSON error: {e}",
  "rules.result": "Sorting Office: checked {processed}, changed {changed}.",
  "mime.title": "MIME Inspector (RFC 5322) &amp; Gmail API base64url",
  "mime.desc": "<code class=\"mono\">multipart/related → multipart/alternative</code> structure with threading headers and an inline <code class=\"mono\">cid:company_logo</code> part.",
  "mime.raw": "Raw MIME", "mime.copy": "Copy",
  "acc.title": "Gmail account (IMAP + OAuth)",
  "acc.desc": "You sign in in your browser; your password never reaches BatMail. The refresh token is kept in the macOS Keychain. Works only in the app, not in a browser window.",
  "acc.howTo": "How to get a Client ID",
  "acc.step1": "In Google Cloud Console create a project and set up the OAuth consent screen (type “External”, testing mode); add yourself as a test user.",
  "acc.step2": "Add the scope <code class=\"mono\">https://mail.google.com/</code>.",
  "acc.step3": "Under “Credentials” create an “OAuth client ID” of type <b>Desktop app</b>.",
  "acc.step4": "Paste the Client ID below (and the Client secret, if Google showed one).",
  "acc.secretUnchanged": "(unchanged)", "acc.secretSaved": "(saved, unchanged)", "acc.secretOptional": "(optional)",
  "acc.save": "Save settings", "acc.connect": "Connect to Gmail", "acc.sync": "Sync", "acc.disconnect": "Disconnect",
  "acc.connectedAs": "Connected as {email}.", "acc.notConnected": "Not connected.", "acc.saving": "Saving…", "acc.saved": "Saved.",
  "acc.waiting": "Waiting for you to sign in in the browser (up to 5 minutes)…",
  "acc.connectedSync": "Connected as {email}. Click “Sync” to download your mail.",
  "acc.syncing": "Syncing with Gmail (the first time can take a while)…",
  "acc.syncDone": "Done ({folder}): {added} new, {refreshed} refreshed{skipped}{marked}.", "acc.syncSkipped": ", {n} skipped",
  "acc.markSeen": "Mark downloaded messages as read on Gmail",
  "acc.markSeenHint": "Messages always stay on Gmail: BatMail never deletes or moves anything. In BatMail new messages stay unread.",
  "acc.syncMarked": ", {n} marked as read on Gmail",
  "acc.interval": "Check mail", "acc.intervalOff": "manually only (F2)", "acc.intervalMin": "every {n} min",
  "mc.checking": "Getting mail…", "mc.none": "No new mail ({time}).", "mc.new": "New messages: {n} ({time}).",
  "mc.error": "Getting mail failed: {msg}", "mc.notConnected": "Connect your Gmail account in the Accounts tab first.",
  "m.getMail": "Get new mail",
  "acc.disconnecting": "Disconnecting…", "acc.disconnected": "Disconnected. Downloaded mail stays in the local database.",
  "m.deleteAccount": "Delete account…",
  "acc.listTitle": "Accounts in BatMail",
  "acc.listDesc": "Deleting an account removes its downloaded mail, folders, contacts and outbox from this Mac. Mail on the server stays. The Account › Delete account menu does the same.",
  "acc.demo": "demo data", "acc.delete": "Delete", "acc.none": "No accounts. Connect a Gmail account above.",
  "acc.deleteConfirm": "Delete the account {email}?\n\nIts messages, folders, contacts and outbox will be removed from this computer.{extra}\n\nThis cannot be undone.",
  "acc.deleteGmail": " The sign-in token will be removed from the Keychain. Mail in Gmail is not touched.",
  "acc.deleteDemo": " The sample data will not come back after a restart.",
  "acc.deleted": "Deleted the account {email}.", "acc.deleteFailed": "Could not delete the account: {e}",
  "sql.title": "Local database and send queue",
  "sql.desc": "Outgoing messages and their status are stored locally in <code class=\"mono\">outbox_mutations</code>.",
  "sql.records": "{n} records",
  "import.done": "Import: {added} added, {dup} already there, {skipped} skipped; filters changed {changed}.",
  "m.newMessage": "New message", "m.reply": "Reply", "m.replyAll": "Reply to all", "m.forward": "Forward",
  "m.unstar": "Remove star", "m.star": "Star", "m.unpark": "Unpark", "m.park": "Park (P)",
  "m.markUnread": "Mark as unread", "m.markRead": "Mark as read",
  "m.runFilters": "Run Sorting Office", "m.import": "Import .eml / .mbox…", "m.filterEditor": "Filter editor…",
  "m.folderColor": "Folder colour: {name}", "m.folderColorNone": "Remove folder colour",
  "color.pink": "Pink", "color.blue": "Blue", "color.purple": "Purple", "color.green": "Green", "color.yellow": "Yellow",
  "m.sqlite": "SQLite database view",
  "m.backup": "Backup…", "m.restore": "Restore from backup…",
  "bk.creating": "Creating backup…", "bk.created": "Backup saved: {path}",
  "bk.confirm": "Restore the backup from {date} (BatMail {version})?\n\nAccounts: {accounts}, messages: {messages}, contacts: {contacts}.\n\nThe current mail, address book and settings will be replaced. The previous database is kept as a .before-restore file.",
  "bk.restoring": "Restoring backup…", "bk.restored": "Backup restored. Passwords and tokens are not in the backup; if the Gmail account is disconnected, sign in again.",
  "bk.failed": "Backup: {e}",
  "m.viewAll": "All", "m.viewUnread": "Unread", "m.viewFlagged": "Starred", "m.viewParked": "Parked",
  "m.zoom": "Zoom {z}%", "m.zoomIn": "Zoom in", "m.zoomOut": "Zoom out",
  "m.configEditor": "Configuration editor (JSON)", "m.language": "Language: {name}",
  "m.checkUpdates": "Check for updates…", "m.autoUpdates": "Check for updates at startup",
  "m.about": "BatMail {version} — prototype ({runtime})",
  "runtime.browser": "browser (TS)",
  "fe.from": "From", "fe.recipients": "Recipients", "fe.subject": "Subject", "fe.body": "Body", "fe.attachment": "Attachment",
  "fe.contains": "contains", "fe.equals": "equals", "fe.startsWith": "starts with", "fe.endsWith": "ends with",
  "fe.addLabel": "Add label", "fe.removeLabel": "Remove label", "fe.markRead": "Mark as read", "fe.star": "Add star", "fe.setColor": "Colour group",
  "fe.c.green": "green", "fe.c.blue": "blue", "fe.c.red": "red", "fe.c.yellow": "yellow", "fe.c.purple": "purple", "fe.c.gray": "grey",
  "fe.withAttachment": "with attachment", "fe.withoutAttachment": "without attachment", "fe.value": "value", "fe.valueAria": "Condition value", "fe.not": "NOT",
  "fe.delCond": "Remove condition", "fe.labelName": "label name", "fe.labelAria": "Label", "fe.delAct": "Remove action",
  "fe.enabled": "Filter enabled", "fe.name": "Filter name", "fe.up": "Up", "fe.down": "Down", "fe.delFilter": "Delete filter",
  "fe.if": "If", "fe.all": "all", "fe.any": "any", "fe.conditions": "conditions match:", "fe.addCond": "＋ condition",
  "fe.then": "Then:", "fe.addAct": "＋ action", "fe.stop": "Stop, don't run further filters on this message",
  "fe.none": "No filters.", "fe.newName": "New filter",
  "up.title": "BatMail updates", "up.close": "Close", "up.later": "Later", "up.restart": "Restart", "up.retry": "Try again",
  "up.downloading": "Downloading BatMail {version}…", "up.of": " of {total}", "up.installing": "Installing…",
  "up.installed": "BatMail {version} is installed. Restart the app to start using it.",
  "up.downloadFailed": "Could not download the update: {e}",
  "up.onlyApp": "Updates work only in the installed BatMail app.",
  "up.checking": "Checking for a version newer than {current}…",
  "up.checkFailed": "Could not check for updates: {e}. Releases are also at {url}",
  "up.latest": "You have the latest version of BatMail ({current}).", "up.from": " from {date}",
  "up.available": "A new version of BatMail is available: {version}{date} (you have {current}).",
  "up.notNow": "Not now", "up.install": "Download and install",
  "be.onlyAppGmail": "Gmail login works only in the app (Rust engine)",
  "be.onlyAppBackup": "Backup works only in the app (Rust engine)",
  "be.onlyAppImport": "Import works only in the app (Rust engine)",
  "be.onlyAppFilters": "Sorting Office works only in the app (Rust engine)",
};

const DICTS: Record<Lang, Record<Key, string>> = { pl, en };
/** Each language's name in itself, as shown in the menu. */
export const LANG_NAMES: Record<Lang, string> = { pl: "Polski", en: "English" };

export const parseLang = (raw: string | null | undefined): Lang => (raw === "en" ? "en" : "pl");

let current: Lang = (() => { try { return parseLang(localStorage.getItem(KEY)); } catch { return "pl"; } })();
const listeners: (() => void)[] = [];

export const lang = (): Lang => current;
/** BCP 47 locale for dates and sorting. */
export const locale = (): string => (current === "en" ? "en-GB" : "pl-PL");

/** Text for `key` in the current language, with `{name}` placeholders filled from `params`. */
export function t(key: Key, params: Record<string, string | number> = {}): string {
  return DICTS[current][key].replace(/\{(\w+)\}/g, (m, p: string) => (p in params ? String(params[p]) : m));
}

export const isKey = (k: string): k is Key => k in pl;

/** Fills every `data-i18n*` element under `root` (text, trusted HTML, title, placeholder, aria-label). */
export function applyStatic(root: ParentNode = document): void {
  const each = (attr: string, set: (el: HTMLElement, text: string) => void) =>
    root.querySelectorAll<HTMLElement>(`[${attr}]`).forEach((el) => {
      const k = el.getAttribute(attr) ?? "";
      if (isKey(k)) set(el, t(k));
    });
  each("data-i18n", (el, s) => { el.textContent = s; });
  // Only our own dictionary strings go through innerHTML.
  each("data-i18n-html", (el, s) => { el.innerHTML = s; });
  each("data-i18n-title", (el, s) => { el.title = s; });
  each("data-i18n-placeholder", (el, s) => { (el as HTMLInputElement).placeholder = s; });
  each("data-i18n-aria", (el, s) => { el.setAttribute("aria-label", s); });
  document.documentElement.lang = current;
}

export function onLangChange(fn: () => void): void { listeners.push(fn); }

export function setLang(next: Lang): void {
  current = next;
  try { localStorage.setItem(KEY, next); } catch { /* storage unavailable */ }
  if (typeof document !== "undefined") applyStatic();
  listeners.forEach((fn) => fn());
}
