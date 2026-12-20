# BatMail

Klient pocztowy dla macOS wzorowany na **The Bat!** (Windows). Aplikacja desktopowa na **Tauri 2**: rdzeń w Ruscie, interfejs w TypeScript + Tailwind.

Plan i porównanie z The Bat!: [BatMail: przegląd repo i plan klienta macOS](https://claude.ai/artifact/6Yvn48F8ybGg1QdTzFGQ4P).

## Co już działa (prototyp na danych demonstracyjnych)

- Etap Gmail (w toku): zakładka „Konta” (Client ID/Secret, „Połącz z Gmailem”, „Synchronizuj”, token w Pęku kluczy macOS), konta w drzewie folderów; logowanie OAuth (PKCE, przekierowanie na 127.0.0.1, `oauth.rs`; identyfikator klienta wpisywany w ustawieniach, nie wkompilowany) oraz klient IMAP z rozszerzeniami Gmaila (`crates/batmail-core/src/imap.rs`, XOAUTH2, X-GM-*, TLS), testowany na skryptowym serwerze; jeszcze nie podłączony do UI (brak OAuth).
- Układ jak w The Bat!: drzewo folderów (etykiety Gmaila), tabela wiadomości z sortowaniem po kolumnach, panel podglądu; strzałki, ⌘N, ⌘R, ⇧⌘R, ⌘J, ⌘F.
- Wyszukiwanie pełnotekstowe (FTS5) bez względu na polskie znaki.
- Stopki wybierane regułami (alias, akcja, domeny odbiorców) i wstawiane w `%Signature` albo przed/za cytatem.
- Szablony z makrami: `%Quotes`, `%Text`, `%OFromName`, `%OFromAddr`, `%OSubj`, `%ODate`, `%OTime`, `%OMsgID`, `%FromName`, `%FromAddr`, `%ToName`, `%ToAddr`, `%Subject`, `%Date`, `%Time`, `%Cursor`, `%Signature`, `%%` (lista wzorowana na The Bat!, do zweryfikowania z jego pomocą). Szablony i filtry edytuje się w zakładce JSON.
- Sorting Office: filtry (warunki Od/Odbiorcy/Temat/Treść/załącznik, tryb wszystkie/dowolny, negacja, `stop`) z akcjami: dodaj/usuń etykietę, przeczytane, gwiazdka, grupa kolorów. Przycisk „Uruchom Sorting Office” w zakładce JSON (tylko w aplikacji; silnik jest w Rust).
- Import `.eml` i `.mbox` (przycisk „Importuj…”): wątki z `References`, bez duplikatów przy ponownym imporcie, od razu przepuszczane przez Sorting Office.
- Książka adresowa zbierana z poczty (nadawcy i odbiorcy), podpowiedzi w polu „Do” po imieniu, adresie lub domenie, bez względu na polskie znaki.
- Etap Gmail (w toku): zakładka „Konta” (Client ID/Secret, „Połącz z Gmailem”, „Synchronizuj”, token w Pęku kluczy macOS), konta w drzewie folderów; logowanie OAuth (PKCE, przekierowanie na 127.0.0.1, `oauth.rs`; identyfikator klienta wpisywany w ustawieniach, nie wkompilowany) oraz klient IMAP z rozszerzeniami Gmaila (`crates/batmail-core/src/imap.rs`, XOAUTH2, X-GM-*, TLS), testowany na skryptowym serwerze; jeszcze nie podłączony do UI (brak OAuth).
- Układ jak w The Bat!: ciemny motyw, pasek menu i ikon, drzewo kont/folderów z kolumnami Nieprzeczytane/Razem, lista wiadomości jako karty (awatar, nadawca, data, temat, podgląd) z szybkim szukaniem i zakładkami Wszystkie/Nieprzeczytane/Z gwiazdką, podgląd po prawej. Menu u góry działa (wiadomość, Sorting Office, import, kolory folderów, konta, widok); kolory folderów zapisują się w localStorage.
- Foldery wirtualne w drzewie: Nieprzeczytane, Zaparkowane, Z załącznikami (obok Oznaczone gwiazdką).
- Parked (przycisk P na karcie, zakładka Parked, menu Wiadomość) i rozmiar wiadomości na karcie (schemat bazy v4).
- Zakładka „Książka adresowa”: ręcznie dodawane i edytowane kontakty (zapisane mają ★ w podpowiedziach), przycisk „Dodaj nadawcę do kontaktów” w czytniku.
- Wizualny edytor filtrów Sorting Office (warunki, akcje, kolejność, włączanie) w zakładce reguł.
- Szablony per konto (alias): `alias_templates` w konfiguracji nadpisuje szablony globalne.
- Brak: logowanie do Gmaila, IMAP, SMTP (odłożone do czasu ukończenia prototypu).

## Struktura

| Ścieżka | Zawartość |
| --- | --- |
| `src/` | Interfejs (Vite + TypeScript + Tailwind, bez CDN) |
| `src/lib/default-config.json` | Domyślne aliasy, stopki i reguły (wspólne dla UI i testów Rust) |
| `src-tauri/` | Aplikacja Tauri (okno, komendy IPC) |
| `crates/batmail-core/` | Rdzeń bez zależności od GUI: silnik reguł stopek, szablony z makrami, filtry Sorting Office, parser wiadomości, lokalna baza SQLite (WAL + FTS5), silnik synchronizacji za interfejsem `MailServer`, skrzynka demo |
| `prototype/index.html` | Pierwotna makieta webowa (referencja) |

## Uruchomienie

Wymagania: Rust (stable), Node 22, Xcode Command Line Tools.

```sh
npm install
npm run tauri dev      # aplikacja desktopowa
npm run dev            # sam interfejs w przeglądarce (silnik reguł w TS)
npm run tauri build    # BatMail.app + .dmg w target/release/bundle/
```

Aplikacja czyta pocztę z lokalnej bazy `batmail.sqlite` (katalog danych aplikacji). Do czasu logowania do Gmaila przy pierwszym uruchomieniu baza jest wypełniana skrzynką demonstracyjną tą samą ścieżką synchronizacji, której użyje IMAP.

Testy: `npm test` (TypeScript) i `cargo test -p batmail-core` (Rust). Test end-to-end prawdziwej aplikacji na Linuksie (tauri-driver): `tests/e2e/import_e2e.py` (opis w nagłówku pliku).

Aplikacja nie jest jeszcze podpisana. Przy pierwszym uruchomieniu zbudowanej wersji: prawy klik na BatMail.app → Otwórz.
