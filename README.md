# BatMail

Klient pocztowy dla macOS wzorowany na **The Bat!** (Windows). Aplikacja desktopowa na **Tauri 2**: rdzeń w Ruscie, interfejs w TypeScript + Tailwind.

Plan i porównanie z The Bat!: [BatMail: przegląd repo i plan klienta macOS](https://claude.ai/artifact/6Yvn48F8ybGg1QdTzFGQ4P).

## Struktura

| Ścieżka | Zawartość |
| --- | --- |
| `src/` | Interfejs (Vite + TypeScript + Tailwind, bez CDN) |
| `src/lib/default-config.json` | Domyślne aliasy, stopki i reguły (wspólne dla UI i testów Rust) |
| `src-tauri/` | Aplikacja Tauri (okno, komendy IPC) |
| `crates/batmail-core/` | Rdzeń bez zależności od GUI: silnik reguł stopek, parser wiadomości, lokalna baza SQLite (WAL + FTS5), silnik synchronizacji za interfejsem `MailServer`, skrzynka demo |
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

Testy: `npm test` (TypeScript) i `cargo test -p batmail-core` (Rust).

Aplikacja nie jest jeszcze podpisana. Przy pierwszym uruchomieniu zbudowanej wersji: prawy klik na BatMail.app → Otwórz.
