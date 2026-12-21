# BatMail

Klient pocztowy dla macOS wzorowany na **The Bat!** (Windows). Aplikacja desktopowa na **Tauri 2**: rdzeń w Ruscie, interfejs w TypeScript + Tailwind.

Plan i porównanie z The Bat!: [BatMail: przegląd repo i plan klienta macOS](https://claude.ai/artifact/6Yvn48F8ybGg1QdTzFGQ4P).

## Co już działa (prototyp na danych demonstracyjnych)

- Gmail: logowanie OAuth, synchronizacja IMAP i wysyłka SMTP przez XOAUTH2; token odświeżania jest przechowywany w Pęku kluczy macOS.
- Układ jak w The Bat!: drzewo folderów (etykiety Gmaila), tabela wiadomości z sortowaniem po kolumnach, panel podglądu; strzałki, ⌘N, ⌘R, ⇧⌘R, ⌘J, ⌘F.
- Wyszukiwanie pełnotekstowe (FTS5) bez względu na polskie znaki.
- Stopki wybierane regułami (alias, akcja, domeny odbiorców) i wstawiane w `%Signature` albo przed/za cytatem.
- Szablony z makrami: `%Quotes`, `%Text`, `%OFromName`, `%OFromAddr`, `%OSubj`, `%ODate`, `%OTime`, `%OMsgID`, `%FromName`, `%FromAddr`, `%ToName`, `%ToAddr`, `%Subject`, `%Date`, `%Time`, `%Cursor`, `%Signature`, `%%` (lista wzorowana na The Bat!, do zweryfikowania z jego pomocą). Szablony i filtry edytuje się w zakładce JSON.
- Sorting Office: filtry (warunki Od/Odbiorcy/Temat/Treść/załącznik, tryb wszystkie/dowolny, negacja, `stop`) w czterech grupach jak w The Bat!: **przychodzące** (nowa poczta po „Pobierz” i imporcie), **wychodzące** (poczta z moich adresów), **przeczytane** (po otwarciu) i **odpowiedziane** (po wysłaniu odpowiedzi). Każda wiadomość przechodzi przez filtry danego zdarzenia tylko raz. Akcje: dodaj/usuń etykietę, przeczytane/nieprzeczytane, gwiazdka, zaparkuj, grupa kolorów, dodaj adres do książki adresowej, przekaż (z załącznikami), przekieruj (nadawca w Reply-To), autoodpowiedź z makrami, eksport do `.eml`, zapis załączników do folderu i uruchomienie programu (dostaje ścieżkę pliku `.eml`). Zabezpieczenia: wysyłka i programy działają tylko dla nowej poczty (do 3 dni, nie z importu), najwyżej 20 na jedno pobranie; autoodpowiedź najwyżej raz na 4 dni do nadawcy, nigdy do list, automatów (`Auto-Submitted`, `Precedence`, `List-Id`) i adresów no-reply, z nagłówkiem `Auto-Submitted: auto-replied`. Foldery i programy trzeba wybrać w oknie systemowym na tym Macu (program wymaga dodatkowego potwierdzenia); lista zatwierdzonych ścieżek nie jest częścią JSON filtrów ani kopii zapasowej. Przycisk „Uruchom Sorting Office” przepuszcza całą skrzynkę tylko przez akcje lokalne (tylko w aplikacji; silnik jest w Rust). Brak akcji „drukuj” i kategorii „selektywne pobieranie” (dotyczy POP3).
- Import `.eml` i `.mbox` (przycisk „Importuj…”): wątki z `References`, bez duplikatów przy ponownym imporcie, od razu przepuszczane przez Sorting Office.
- Odbiór i wysyłka załączników (łącznie do 15 MiB i 1024 plików na wiadomość), przechowywanych w SQLite.
- Książka adresowa zbierana z poczty (nadawcy i odbiorcy), podpowiedzi w polu „Do” po imieniu, adresie lub domenie, bez względu na polskie znaki.
- Układ jak w The Bat!: ciemny motyw, pasek menu i ikon, drzewo kont/folderów z kolumnami Nieprzeczytane/Razem, lista wiadomości jako karty (awatar, nadawca, data, temat, podgląd) z szybkim szukaniem i zakładkami Wszystkie/Nieprzeczytane/Z gwiazdką, podgląd po prawej. Menu u góry działa (wiadomość, Sorting Office, import, kolory folderów, konta, widok); kolory folderów zapisują się w localStorage.
- Foldery wirtualne w drzewie: Nieprzeczytane, Zaparkowane, Z załącznikami (obok Oznaczone gwiazdką).
- Parked (przycisk P na karcie, zakładka Parked, menu Wiadomość) i rozmiar wiadomości na karcie (schemat bazy v4).
- Zakładka „Książka adresowa”: ręcznie dodawane i edytowane kontakty (zapisane mają ★ w podpowiedziach), przycisk „Dodaj nadawcę do kontaktów” w czytniku.
- Wizualny edytor filtrów Sorting Office (warunki, akcje, kolejność, włączanie) w zakładce reguł.
- Szablony per konto (alias): `alias_templates` w konfiguracji nadpisuje szablony globalne. Jak w The Bat! są też szablony folderu (`folder_templates`, klucz to nazwa folderu/etykiety, np. `"Klienci"`) i kontaktu (`contact_templates`, klucz to adres `anna@klient.pl` albo domena `@klient.pl`). Kolejność: kontakt (odbiorca), folder, konto, globalny; kompozytor pokazuje, który szablon użyto.
- Szybkie szablony (Quick Templates): lista w zakładce reguł; w kompozytorze wpisz nazwę i naciśnij ⌃Spacja albo wybierz z listy. W innych szablonach `%QInclude="nazwa"`. Nowe makra: `%OFromFName`, `%OFromLName`, `%ToFName`, `%ToLName`, `%OTo`, `%OCC`.
- Aktualizacje: Pomoc → „Sprawdź aktualizacje…” sprawdza wydania na GitHubie, pobiera podpisaną paczkę z paskiem postępu, instaluje ją i proponuje ponowne uruchomienie; ciche sprawdzenie przy starcie (do wyłączenia w tym samym menu).
- Ograniczenia: jedno połączone konto Gmail i brak synchronizacji zmian lokalnych na serwer.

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

Aplikacja czyta pocztę z lokalnej bazy `batmail.sqlite` (katalog danych aplikacji). Przy pierwszym uruchomieniu baza jest wypełniana skrzynką demonstracyjną. BatMail nigdy nie usuwa ani nie przenosi poczty na Gmailu. Nowo pobrane wiadomości są oznaczane na Gmailu jako przeczytane, a w BatMail pozostają nieprzeczytane (opcja w zakładce Konta; nie dotyczy pierwszego pełnego pobrania skrzynki). Nową pocztę pobiera przycisk „Pobierz” na pasku narzędzi, klawisz F2 (jak w The Bat!), ⇧⌘N albo menu Konto. Aplikacja sprawdza też pocztę sama po starcie i co 5 minut; odstęp (lub tylko ręczne pobieranie) ustawia się w zakładce Konta. Aby wysłać wiadomość, połącz Gmaila w zakładce Konta i wybierz to konto w drzewie folderów. Wysyłka jest dostępna tylko z adresu połączonego konta; podgląd MIME ma charakter orientacyjny. W trybie przeglądarkowym wysyłka nie jest dostępna.

Wiadomości wychodzące są zapisywane lokalnie przed wysłaniem. W zakładce SQLite można ponowić pozycje oczekujące lub odrzucone przez serwer. Stan `uncertain` albo pozostawiony po przerwaniu aplikacji `sending` oznacza nieznany wynik: przed ręcznym utworzeniem nowej wiadomości sprawdź folder Wysłane, aby uniknąć duplikatu. Dawne symulowane wpisy pozostają w bazie jako `legacy` i nie są wysyłane automatycznie.

Przycisk „Usuń lokalnie” usuwa po potwierdzeniu lokalną kopię wybranej wiadomości wraz z załącznikami ze wszystkich widoków BatMail. Nie zmienia wiadomości na serwerze; pełna synchronizacja lub ponowny import może ją ponownie pobrać.

Załączniki dodaje się w kompozytorze. Odebrane pokazuje pasek załączników pod nagłówkiem wiadomości (jak w The Bat!): kliknięcie pokazuje podgląd w miejscu treści (HTML, obrazy, PDF, tekst), dwuklik otwiera plik w domyślnej aplikacji macOS (pliki, które mogą uruchomić program, wymagają potwierdzenia i dostają atrybut kwarantanny), a prawy przycisk daje menu Otwórz / Podgląd / Zapisz jako… / Zapisz wszystkie… / Usuń załącznik. Podgląd HTML działa w piaskownicy: bez skryptów, formularzy i zdalnych obrazków (nadawca nie dowie się o otwarciu). „Usuń załącznik” kasuje tylko lokalną kopię; wiadomość na serwerze się nie zmienia. Przy przekazywaniu oryginalne załączniki nie są dołączane automatycznie; aplikacja wymaga potwierdzenia ich pominięcia, a oryginał pozostaje bez zmian. Wybierz nową nazwę pliku: istniejące pliki nie są nadpisywane. Wiadomości z załącznikami przekraczającymi limit są zachowywane, ale treść tych załączników nie jest zapisywana lokalnie. Starsze wiadomości Gmaila można pobrać ponownie przyciskiem w czytniku; starszą pocztę z importu należy ponownie zaimportować z oryginalnego EML/MBOX. Podgląd MIME nie przedstawia załączników.

Testy: `npm test` (TypeScript) i `cargo test -p batmail-core` (Rust). Test end-to-end prawdziwej aplikacji na Linuksie (tauri-driver): `tests/e2e/import_e2e.py` i `tests/e2e/attachments_e2e.py` (opis w nagłówku pliku).

Aplikacja nie jest jeszcze podpisana. Przy pierwszym uruchomieniu zbudowanej wersji: prawy klik na BatMail.app → Otwórz.

## Wydania i aktualizacje

Aplikacja sprawdza `https://github.com/K0V4L/BatMail/releases/latest/download/latest.json` (wtyczka `tauri-plugin-updater`). Paczki aktualizacji są podpisane kluczem updatera; klucz publiczny jest w `src-tauri/tauri.conf.json`, a prywatny tylko w sekretach repozytorium (`TAURI_SIGNING_PRIVATE_KEY`, `TAURI_SIGNING_PRIVATE_KEY_PASSWORD`). Bez tego klucza nie da się wydać aktualizacji, którą przyjmą zainstalowane kopie, więc trzymaj jego kopię zapasową (np. w menedżerze haseł).

Nowe wydanie:

```sh
node scripts/bump-version.mjs 0.2.0   # wersja w package.json, Cargo.toml i tauri.conf.json
cargo check && git commit -am "Wersja 0.2.0" && git push
git tag v0.2.0 && git push origin v0.2.0
```

Tag uruchamia workflow `Release`: buduje BatMail dla Apple Silicon i Intela, wgrywa `.dmg`, podpisane `.app.tar.gz` i `latest.json` do wydania i publikuje je dopiero, gdy obie architektury są gotowe. Lokalny `npm run tauri build` nie tworzy paczek updatera (robi to tylko `src-tauri/tauri.release.conf.json` w CI), więc nie potrzebuje klucza.
