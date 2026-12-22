# BatMail

Klient pocztowy dla macOS wzorowany na **The Bat!** (Windows). Aplikacja desktopowa na **Tauri 2**: rdzeń w Ruscie, interfejs w TypeScript + Tailwind.

Plan i porównanie z The Bat!: [BatMail: przegląd repo i plan klienta macOS](https://claude.ai/artifact/6Yvn48F8ybGg1QdTzFGQ4P).

## Co już działa (prototyp na danych demonstracyjnych)

- Gmail: logowanie OAuth, synchronizacja IMAP i wysyłka SMTP przez XOAUTH2; token odświeżania jest przechowywany w Pęku kluczy macOS.
- Układ jak w The Bat!: drzewo folderów (etykiety Gmaila), tabela wiadomości z sortowaniem po kolumnach, panel podglądu; strzałki, ⌘N, ⌘R, ⇧⌘R, ⌘J, ⌘F.
- Wyszukiwanie pełnotekstowe (FTS5) bez względu na polskie znaki.
- Stopki wybierane regułami (alias, akcja, domeny odbiorców) i wstawiane w `%Signature` albo przed/za cytatem.
- Szablony z makrami: `%Quotes`, `%Text`, `%OFromName`, `%OFromAddr`, `%OSubj`, `%ODate`, `%OTime`, `%OMsgID`, `%FromName`, `%FromAddr`, `%ToName`, `%ToAddr`, `%Subject`, `%Date`, `%Time`, `%Cursor`, `%Signature`, `%%` (lista wzorowana na The Bat!, do zweryfikowania z jego pomocą). Szablony i filtry edytuje się w zakładce JSON.
- Sorting Office: filtry (warunki Od/Odbiorcy/Temat/Treść/dowolny nagłówek/rozmiar/wiek/załącznik, wyrażenia regularne, grupy warunków, tryb wszystkie/dowolny, negacja, `stop`, „tylko przy ręcznym uruchomieniu”) w czterech grupach jak w The Bat!: **przychodzące** (nowa poczta po „Pobierz” i imporcie), **wychodzące** (poczta z moich adresów), **przeczytane** (po otwarciu) i **odpowiedziane** (po wysłaniu odpowiedzi). Każda wiadomość przechodzi przez filtry danego zdarzenia tylko raz. Akcje: przenieś lub skopiuj do folderu, dodaj/usuń etykietę, przeczytane/nieprzeczytane, gwiazdka, zaparkuj, grupa kolorów, dodaj adres do książki adresowej, przekaż (z załącznikami), przekieruj (nadawca w Reply-To), autoodpowiedź z makrami, eksport do `.eml`, zapis załączników do folderu i uruchomienie programu (dostaje ścieżkę pliku `.eml`), wydruk na domyślnej drukarce, usunięcie lokalne (do Kosza) i usunięcie z serwera (do Kosza na serwerze, na POP3 na zawsze). Filtr usuwający z niedokończonym warunkiem nie działa. Zabezpieczenia: wysyłka, wydruk i programy działają tylko dla nowej poczty (do 3 dni, nie z importu, przychodząca nieprzeczytana w chwili pobrania), najwyżej 20 na jedno pobranie; autoodpowiedź najwyżej raz na 4 dni do nadawcy, nigdy do list, automatów (`Auto-Submitted`, `Precedence`, `List-Id`) i adresów no-reply, z nagłówkiem `Auto-Submitted: auto-replied`. Foldery i programy trzeba wybrać w oknie systemowym na tym Macu (program wymaga dodatkowego potwierdzenia); lista zatwierdzonych ścieżek nie jest częścią JSON filtrów ani kopii zapasowej. Przycisk „Uruchom Sorting Office” przepuszcza całą skrzynkę tylko przez akcje porządkujące i usuwające, a o filtry usuwające pyta osobno (tylko w aplikacji; silnik jest w Rust). Brak kategorii „selektywne pobieranie” (dotyczy POP3).
- Import `.eml` i `.mbox` (przycisk „Importuj…”): wątki z `References`, bez duplikatów przy ponownym imporcie, od razu przepuszczane przez Sorting Office.
- Odbiór i wysyłka załączników (łącznie do 15 MiB i 1024 plików na wiadomość), przechowywanych w SQLite.
- Książka adresowa zbierana z poczty (nadawcy i odbiorcy), podpowiedzi w polu „Do” po imieniu, adresie lub domenie, bez względu na polskie znaki.
- Układ jak w The Bat!: ciemny motyw, pasek menu i ikon, drzewo kont/folderów z kolumnami Nieprzeczytane/Razem, lista wiadomości jako karty (awatar, nadawca, data, temat, podgląd) z szybkim szukaniem i zakładkami Wszystkie/Nieprzeczytane/Z gwiazdką, podgląd po prawej. Menu u góry działa (wiadomość, Sorting Office, import, kolory folderów, konta, widok); kolory folderów zapisują się w localStorage.
- Motywy (menu Widok → Motywy, z podglądem po najechaniu): zielony (domyślny), pomarańczowy, niebieski i The Bat (kolory The Bat! 10: czarne belki, grafitowe panele, niebieskie foldery, wielobarwne ikony na pasku i kolorowe zakładki; ikony są własne). W trzech pierwszych motyw zmienia kolor ikon działań i ikon folderów (zawsze ten sam), zaznaczenia i aktywnego folderu; wybór zapisuje się w localStorage i trafia do kopii zapasowej.
- Przezroczystość pasków zaznaczenia (menu Widok): 0, 25, 50, 75 (domyślnie), 90 lub 100%, z podglądem po najechaniu.
- Wyniki filtrów (przeniesienie, etykiety, gwiazdka, przeczytane) trafiają na serwer tak samo jak zmiany zrobione ręcznie i nie znikają po synchronizacji. Ręczne „Uruchom Sorting Office” na koncie z serwerem najpierw pyta o zgodę.
- Przenoszenie wiadomości: menu Wiadomość → Przenieś do, prawy przycisk na liście albo przeciągnięcie na folder; także „To spam” i „To nie spam”. Na Gmailu przeniesienie zmienia etykiety, na innych serwerach IMAP przenosi wiadomość między folderami.
- Foldery: nowy, zmiana nazwy, usunięcie, oznaczenie wszystkich jako przeczytane (menu Folder lub prawy przycisk w drzewie). Zmiana nazwy poprawia też filtry i szablony folderu. Na Gmailu usunięcie etykiety nie usuwa wiadomości; na innych serwerach IMAP usunąć można tylko pusty folder. Synchronizowany jest też Spam z Gmaila.
- Powiadomienia macOS o nowej poczcie w Odebranych (nadawca i temat, sama liczba albo wyłączone; z dźwiękiem lub bez) i liczba nieprzeczytanych na ikonie w Docku. Ustawienia są w zakładce Konta. Powiadomienie pojawia się po filtrach i tylko wtedy, gdy okno BatMail nie jest aktywne; poczta starsza niż 3 dni go nie wywołuje.
- Lista bez limitu 1000 wiadomości: wczytuje po 500, następne po przewinięciu na koniec. Sortowanie, zakładki i szukanie obejmują cały folder; ⌘A zaznacza to, co już wczytano.
- Zaznaczanie wielu wiadomości: ⇧ i ⌘ z kliknięciem, ⇧ ze strzałkami, ⌘A. Usuwanie, przenoszenie, gwiazdka, parkowanie i oznaczanie działają na całym zaznaczeniu; po usunięciu otwiera się następna wiadomość.
- Klawisze The Bat! (Ctrl z The Bat! to ⌘ lub ⌃): F2 pobierz, ⇧F2 wyślij oczekujące, ⌘F5 odpowiedz, ⇧⌘F5 odpowiedz wszystkim, F4 odpowiedz z cytatem zaznaczenia, ⇧F4 bez cytatu, ⇧F5 przekaż, ⌥F6 edytuj jako nową, F7 lub ⇧⌘F wyszukiwarka wiadomości (⌘F to szybkie szukanie), F8 książka adresowa, F9 źródło wiadomości, ⇧⌘S reguły, ⌃M / ⌘U przeczytane / nieprzeczytane, ⌘G gwiazdka, ⇧⌘J zaparkuj (⌘J to „Przekaż”), ⌥⌘→ / ⌥⌘← następna / poprzednia nieprzeczytana, Delete lub ⌫ usuń, ⌘↩ wyślij, ⌘S zapisz szkic.
- „Odpowiedz wszystkim” zostawia osoby z DW w DW; odpowiedź na własną wiadomość idzie do jej odbiorców.
- Szkice: pisana wiadomość zapisuje się sama co 2 sekundy w lokalnej bazie i jest w folderze Robocze razem z załącznikami. Esc, ✕ i otwarcie innej wiadomości zachowują treść; „Odrzuć” usuwa ją po potwierdzeniu. Lokalne szkice nie trafiają na serwer. Szkic zaczęty w Gmailu otwiera dwuklik (jako kopia). Wiadomości szyfrowane i cytujące odszyfrowany tekst nie są zapisywane jako szkice.
- Przekieruj (menu Wiadomość): wiadomość idzie dalej bez zmian z adresu bieżącego konta, a odpowiedź odbiorcy trafia do pierwotnego nadawcy. Zaszyfrowanych wiadomości nie można przekierować.
- Odpowiedź idzie na adres z `Reply-To`, gdy nadawca go podał (dotyczy poczty pobranej od tej wersji).
- Priorytet i potwierdzenia: kompozytor ustawia priorytet i prośbę o potwierdzenie przeczytania. Gdy ktoś prosi o potwierdzenie, BatMail pyta w pasku nad treścią i nigdy nie wysyła go sam (RFC 8098).
- Wysyłka o ustalonej godzinie („Wyślij później…”): wiadomość czeka w „Do wysłania”, można ją zmienić, wysłać od razu albo usunąć. BatMail musi wtedy działać; zamknięty wyśle ją po uruchomieniu. Po przywróceniu kopii zapasowej nic nie wychodzi samo.
- Przypomnienia o wiadomościach (prawy przycisk › Przypomnij…): powiadomienie macOS, pasek pod menu i folder „Przypomnienia”.
- Okresowa kopia zapasowa (Narzędzia): codziennie, co tydzień lub co 30 dni, do folderu wybranego w oknie systemowym, z hasłem w Pęku kluczy. Zostaje podana liczba ostatnich kopii; inne pliki w folderze nie są ruszane.
- Edytor z formatowaniem (HTML): przełącznik „Formatowanie” w kompozytorze, zapamiętywany dla następnych wiadomości. Pogrubienie, kolory, rozmiar, listy, cytat, wyrównanie, linki i obrazki w treści (wysyłane jako części wiadomości `cid:`). Wklejany HTML jest czyszczony, obrazki z serwerów są pomijane. Wersja tekstowa powstaje automatycznie. Odpowiedź cytuje oryginał jako tekst.
- Wyszukiwarka wiadomości (F7): szuka we wszystkich kontach po tekście, nadawcy, odbiorcy, temacie, treści, dacie, rozmiarze, załącznikach, stanie i folderze. Warunki można zapisać jako folder wirtualny (sekcja „Wspólne i wirtualne” w drzewie, zmiana i usunięcie prawym przyciskiem). Przy kilku kontach jest tam też „Wszystkie odebrane”. Odpowiedź wychodzi z konta, na które przyszła wiadomość; do folderów przenosi się wiadomości aktywnego konta.
- Wątki (Widok › Wątki): odpowiedzi pod pierwszą wiadomością rozmowy, zwijane strzałkami ← → albo przyciskiem na karcie, z liczbą wiadomości. Wątek stoi w miejscu swojej najnowszej wiadomości i obejmuje tylko pokazany folder.
- Drukowanie i PDF (⌘P, menu Wiadomość): zaznaczone wiadomości, każda od nowej strony, tak jak w podglądzie (HTML lub tekst, zablokowane obrazki zostają zablokowane). Plik PDF zapisuje przycisk PDF w systemowym oknie drukowania.
- Źródło wiadomości (F9, menu Wiadomość): oryginał z serwera, bez oznaczania go jako przeczytany. Gdy nie da się go odczytać (POP3, import, brak połączenia), okno pokazuje wiadomość odtworzoną z lokalnej kopii i mówi o tym.
- Stopki, reguły i szablony jako JSON: menu Opcje › Zaawansowane.
- „Edytuj jako nową” (menu Wiadomość, prawy przycisk): kopia dowolnej wiadomości z załącznikami w kompozytorze.
- Foldery wirtualne w drzewie: Wszystkie wiadomości, Nieprzeczytane, Zaparkowane, Z załącznikami (obok Oznaczone gwiazdką).
- Parked (przycisk P na karcie, zakładka Parked, menu Wiadomość) i rozmiar wiadomości na karcie (schemat bazy v4).
- Zakładka „Książka adresowa”: ręcznie dodawane i edytowane kontakty (zapisane mają ★ w podpowiedziach), przycisk „Dodaj nadawcę do kontaktów” w czytniku.
- Książka adresowa jak w The Bat!: imię i nazwisko osobno, pseudonim, kilka adresów e-mail, telefony (służbowy, domowy, komórkowy), firma i stanowisko, adres, strona WWW, data urodzenia, zdjęcie (zmniejszane do 128 px) i notatka. Grupy (listy adresowe): wpisanie nazwy grupy w polu „Do” dodaje wszystkich członków; grupa z opcją „Ukryj adresatów” trafia do UDW (adresaci nie widzą siebie nawzajem, w „Do” zostaje nadawca), przycisk „Napisz do grupy”. Kompozytor ma pola DW i UDW; UDW jest tylko w kopercie SMTP, nigdy w wysłanych nagłówkach; własna kopia w „Wysłanych” (konta IMAP) zachowuje nagłówek Bcc. Szyfrowanie obejmuje wszystkich adresatów, także DW i UDW (uwaga: w zaszyfrowanej wiadomości identyfikatory kluczy adresatów UDW są widoczne dla pozostałych). Jeden adres e-mail należy zawsze do jednego kontaktu.
- Import i eksport kontaktów: vCard (.vcf, 2.1/3.0/4.0, także grupy z Kontaktów macOS), CSV (Outlook, w tym polski z Windows-1250, Gmail, Thunderbird) i LDIF (Thunderbird, z grupami). Import uzupełnia istniejące kontakty (rozpoznawane po każdym adresie) i nigdy nie nadpisuje wpisanych danych. Eksport całej książki albo wybranej grupy; CSV w UTF-8 z BOM dla Excela, z ochroną przed formułami.
- Eksport poczty: wiadomość do .eml lub .mbox (menu Wiadomość), folder do .mbox, plików .eml albo .csv (menu Folder), cała poczta do .mbox lub .csv (menu Narzędzia). Wszystkie te opcje są też pod przyciskiem „Eksportuj” na belce. Wiadomości podpisane lub zaszyfrowane (OpenPGP, S/MIME) są zapisywane w oryginalnej postaci, więc podpis da się sprawdzić, a treść odszyfrować w innym programie. Dla pozostałych lokalna baza nie przechowuje oryginalnych bajtów, więc eksport składa każdą wiadomość na nowo (nagłówki, tekst, HTML, etykiety w `X-Gmail-Labels`, flagi, zapisane lokalnie załączniki; brakujące są wymienione w `X-BatMail-Missing-Attachment`). Wynik otwiera się w BatMail, Thunderbirdzie, Apple Mail i The Bat!, ale nie jest identyczny bajt w bajt z kopią na serwerze. Pliki .tbb/.tbk z The Bat! nadal nie są obsługiwane (format zamknięty).
- Wizualny edytor filtrów Sorting Office (warunki, akcje, kolejność, włączanie) w zakładce reguł.
- Szablony per konto (alias): `alias_templates` w konfiguracji nadpisuje szablony globalne. Jak w The Bat! są też szablony folderu (`folder_templates`, klucz to nazwa folderu/etykiety, np. `"Klienci"`) i kontaktu (`contact_templates`, klucz to adres `anna@klient.pl` albo domena `@klient.pl`). Kolejność: kontakt (odbiorca), folder, konto, globalny; kompozytor pokazuje, który szablon użyto.
- Szybkie szablony (Quick Templates): lista w zakładce reguł; w kompozytorze wpisz nazwę i naciśnij ⌃Spacja (lub ⌥Spacja, bo macOS często zajmuje ⌃Spacja) albo wybierz z listy. W innych szablonach `%QInclude="nazwa"`. Nowe makra: `%OFromFName`, `%OFromLName`, `%ToFName`, `%ToLName`, `%OTo`, `%OCC`.
- Aktualizacje: Pomoc → „Sprawdź aktualizacje…” sprawdza wydania na GitHubie, pobiera podpisaną paczkę z paskiem postępu, instaluje ją i proponuje ponowne uruchomienie; ciche sprawdzenie przy starcie (do wyłączenia w tym samym menu).
- Synchronizacja w obie strony: przeczytane/nieprzeczytane i gwiazdka zmienione w BatMail trafiają na serwer (Gmail, IMAP), a wiadomości usunięte na serwerze znikają też tutaj. Konta POP3 (poczta zostaje na serwerze, pobierane są tylko nowe wiadomości).
- Szyfrowanie i podpis wiadomości: OpenPGP (PGP/MIME i inline) oraz S/MIME, z zakładką „Klucze” (opis niżej).
- Ograniczenia: jedno połączone konto Gmail (OAuth); brak MAPI i RSS.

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

Aplikacja czyta pocztę z lokalnej bazy `batmail.sqlite` (katalog danych aplikacji). Przy pierwszym uruchomieniu, bez żadnego konta, aplikacja proponuje dodanie konta. Skrzynka demonstracyjna powstaje tylko w kompilacji deweloperskiej (`BATMAIL_DEMO=1` włącza ją, a `BATMAIL_DEMO=0` wyłącza w każdej kompilacji); wcześniej utworzona zostaje, dopóki jej nie usuniesz w zakładce Konta. Pobieranie poczty nigdy nie usuwa ani nie przenosi wiadomości na serwerze; robią to tylko polecenia użytkownika („Usuń z serwera”, „Przenieś do”, zarządzanie folderami) i jego filtry. Nowo pobrane wiadomości są oznaczane na Gmailu jako przeczytane, a w BatMail pozostają nieprzeczytane (opcja w zakładce Konta; nie dotyczy pierwszego pełnego pobrania skrzynki). Nową pocztę pobiera przycisk „Pobierz” na pasku narzędzi, klawisz F2 (jak w The Bat!), ⇧⌘N albo menu Konto. Aplikacja sprawdza też pocztę sama po starcie i co 5 minut; odstęp (lub tylko ręczne pobieranie) ustawia się w zakładce Konta. Aby wysłać wiadomość, połącz Gmaila w zakładce Konta i wybierz to konto w drzewie folderów. Wysyłka jest dostępna tylko z adresu połączonego konta. W trybie przeglądarkowym wysyłka nie jest dostępna.

Wiadomości wychodzące są zapisywane lokalnie przed wysłaniem. Niewysłane są w folderze „Do wysłania”: oczekujące i odrzucone przez serwer można tam wysłać ponownie, a każdą usunąć z kolejki. Wiadomość, której wysyłanie przerwało zamknięcie aplikacji, ma nieznany wynik: przed ręcznym utworzeniem nowej wiadomości sprawdź folder Wysłane, aby uniknąć duplikatu. Dawne symulowane wpisy pozostają w bazie jako `legacy` i nie są wysyłane automatycznie.

Przycisk „Usuń lokalnie” usuwa po potwierdzeniu lokalną kopię wybranej wiadomości wraz z załącznikami ze wszystkich widoków BatMail. Nie zmienia wiadomości na serwerze, a synchronizacja nie pobierze jej ponownie (może ją przywrócić tylko ponowny import pliku).

Przycisk „Usuń z serwera” (także w menu Wiadomość) po potwierdzeniu przenosi wiadomość do Kosza na serwerze: w Gmailu do `[Gmail]/Kosz`, na innych serwerach IMAP do folderu oznaczonego `\Trash` (`UID MOVE`, a bez MOVE `UID COPY` + `UID EXPUNGE`). Wiadomość, która już jest w Koszu, jest usuwana na zawsze; w POP3 wiadomość jest usuwana poleceniem `DELE`. BatMail usuwa zawsze tylko wskazane UID-y i odmawia, gdy serwer nie ma UIDPLUS (zwykły `EXPUNGE` mógłby usunąć cudze wiadomości oznaczone do usunięcia). Gdy serwer nie odpowiada, zmiana czeka w tabeli `server_changes` i zostaje wysłana przy następnym pobieraniu poczty. Z włączoną opcją „oznaczaj pobrane jako przeczytane na Gmailu” oznaczenie wiadomości jako nieprzeczytanej w BatMail nie zmienia Gmaila.

Załączniki dodaje się w kompozytorze. Odebrane pokazuje pasek załączników pod nagłówkiem wiadomości (jak w The Bat!): kliknięcie pokazuje podgląd w miejscu treści (HTML, obrazy, PDF, tekst), dwuklik otwiera plik w domyślnej aplikacji macOS (pliki, które mogą uruchomić program, wymagają potwierdzenia i dostają atrybut kwarantanny), a prawy przycisk daje menu Otwórz / Podgląd / Zapisz jako… / Zapisz wszystkie… / Usuń załącznik. Podgląd HTML działa w piaskownicy: bez skryptów, formularzy i zdalnych obrazków (nadawca nie dowie się o otwarciu). „Usuń załącznik” kasuje tylko lokalną kopię; wiadomość na serwerze się nie zmienia. Przy przekazywaniu oryginalne załączniki są dołączane automatycznie; gdy któregoś nie można dołączyć (usunięty lokalnie, przekroczony limit, wiadomość zaszyfrowana), aplikacja pyta, czy przekazać bez niego. Wybierz nową nazwę pliku: istniejące pliki nie są nadpisywane. Wiadomości z załącznikami przekraczającymi limit są zachowywane, ale treść tych załączników nie jest zapisywana lokalnie. Starsze wiadomości Gmaila można pobrać ponownie przyciskiem w czytniku; starszą pocztę z importu należy ponownie zaimportować z oryginalnego EML/MBOX. Podgląd MIME nie przedstawia załączników.

## Szyfrowanie: OpenPGP i S/MIME

Jak menu „Prywatność” w The Bat!: w kompozytorze wybierz **OpenPGP** albo **S/MIME** i zaznacz **Podpisz** i/lub **Szyfruj**. Wiadomość jest budowana w Rust zgodnie z RFC 3156 (PGP/MIME: `multipart/signed` / `multipart/encrypted`) albo RFC 8551 (S/MIME: `multipart/signed` z `smime.p7s`, `application/pkcs7-mime` z AES-256). Szyfrowana wiadomość jest szyfrowana także do własnego klucza nadawcy, więc kopię w Wysłanych da się odczytać. Brakujące klucze odbiorców są zgłaszane przed wysyłką; nic nie trafia do kolejki z błędnym hasłem. Odpowiedź na zaszyfrowaną wiadomość ma szyfrowanie włączone od razu.

Czytnik pokazuje pasek bezpieczeństwa: wynik sprawdzenia podpisu (poprawny / nieprawidłowy / brak klucza nadawcy, zgodność adresu nadawcy, dla S/MIME zaufanie do wystawcy) oraz przycisk „Odszyfruj…”. Odszyfrowana treść i załączniki są tylko w pamięci, nigdy w bazie. Obsługiwane są też wiadomości z inline PGP (`BEGIN PGP MESSAGE`, `BEGIN PGP SIGNED MESSAGE`) i podpis nieprzezroczysty S/MIME. Wiadomości podpisane lub zaszyfrowane pobrane od tej wersji mają zapisaną surową postać (tabela `message_security`); starsze trzeba pobrać lub zaimportować ponownie.

Zakładka **Klucze**: tworzenie klucza OpenPGP (RSA 3072 dla najlepszej zgodności albo Ed25519), import kluczy `.asc`/`.gpg`, certyfikatów `.pem`/`.crt`/`.cer` i własnych tożsamości S/MIME `.p12`/`.pfx`, eksport klucza publicznego i prywatnego (wciąż chronionego hasłem), usuwanie. Klucz można też zaimportować z załącznika (menu kontekstowe w pasku załączników). Certyfikaty z poprawnych podpisów S/MIME są dodawane same, ale nie są przez to zaufane; zaufani są wystawcy z systemowego magazynu certyfikatów i certyfikaty zaimportowane ręcznie.

Klucze prywatne są przechowywane tylko w postaci zaszyfrowanej hasłem (OpenPGP; klucz bez hasła trzeba przy imporcie zabezpieczyć nowym hasłem) lub jako plik PKCS#12 z hasłem (S/MIME). Hasło jest pytane przy użyciu i może być pamiętane w pamięci do zamknięcia aplikacji („Zapomnij zapamiętane hasła” czyści je od razu). Klucze są w bazie, więc trafiają też do kopii zapasowej `.bmbk`. Biblioteki: [rPGP](https://github.com/rpgp/rpgp) (OpenPGP) i OpenSSL (S/MIME, wbudowany w aplikację). Zgodność sprawdzona z GnuPG 2.4 i OpenSSL 3 w obie strony; próbki są w `crates/batmail-core/src/crypto/fixtures`. Nie ma jeszcze serwerów kluczy, WKD ani Autocrypt.

Testy: `npm test` (TypeScript) i `cargo test -p batmail-core` (Rust). Test end-to-end prawdziwej aplikacji na Linuksie (tauri-driver): `tests/e2e/import_e2e.py`, `tests/e2e/attachments_e2e.py`, `tests/e2e/accounts_e2e.py`, `tests/e2e/contacts_e2e.py`, `tests/e2e/crypto_e2e.py` (opis w nagłówku pliku).

Aplikacja nie jest jeszcze podpisana. Przy pierwszym uruchomieniu zbudowanej wersji: prawy klik na BatMail.app → Otwórz.

## Wiadomości HTML i zdalne obrazki

Wiadomość z częścią HTML jest pokazywana tak, jak przygotował ją nadawca, w ramce bez skryptów, formularzy i ładowania czegokolwiek z sieci (przełącznik HTML / Tekst nad nagłówkami oraz Widok › Treść jako HTML / tekst). Obrazki osadzone w wiadomości (`cid:`) są pokazywane od razu. Zdalne obrazki są domyślnie zablokowane, bo ich pobranie mówi nadawcy, że wiadomość została przeczytana. Pasek nad treścią (Image Download Manager, jak w The Bat!) pozwala pokazać je raz albo zawsze dla nadawcy lub domeny; listę zaufanych i opcję „zawsze pobieraj” ma menu Opcje › Bezpieczeństwo. Obrazki pobiera Rust (bez ciasteczek i referera, tylko obrazki do 5 MiB, nigdy z tego komputera ani sieci lokalnej) i przekazuje jako `data:`. Kliknięte łącze otwiera się w domyślnej przeglądarce, `mailto:` w kompozytorze; łącze, którego tekst pokazuje inny adres niż docelowy, dostaje obok prawdziwą nazwę serwera.

## Szyfrowanie lokalnej bazy

Opcje › Bezpieczeństwo › „Zaszyfruj bazę” przepisuje lokalną bazę (poczta, załączniki, kontakty, kolejka wysyłki) do SQLCipher (AES-256). Losowy klucz leży w Pęku kluczy macOS; bez niego bazy nie da się otworzyć (poczta na serwerze zostaje). Ustawienia interfejsu nie są szyfrowane, a kopia `.bmbk` nie jest szyfrowana kluczem z Pęku kluczy, żeby dało się ją przywrócić na innym Macu. Zamiast tego Narzędzia › Kopia zapasowa pyta o hasło (co najmniej 8 znaków): z hasłem cały plik jest szyfrowany SQLCipher (AES-256, klucz z hasła przez PBKDF2-HMAC-SHA512), bez hasła kopia jest zwykłym plikiem SQLite (po ostrzeżeniu). Hasła nie da się odzyskać. Po przywróceniu kopii zaszyfrowana baza jest szyfrowana ponownie. Usunięty stary plik może jeszcze istnieć w wolnych blokach dysku lub w Time Machine.

## Wydania i aktualizacje

Aplikacja sprawdza `https://github.com/K0V4L/BatMail/releases/latest/download/latest.json` (wtyczka `tauri-plugin-updater`). Paczki aktualizacji są podpisane kluczem updatera; klucz publiczny jest w `src-tauri/tauri.conf.json`, a prywatny tylko w sekretach repozytorium (`TAURI_SIGNING_PRIVATE_KEY`, `TAURI_SIGNING_PRIVATE_KEY_PASSWORD`). Bez tego klucza nie da się wydać aktualizacji, którą przyjmą zainstalowane kopie, więc trzymaj jego kopię zapasową (np. w menedżerze haseł).

Numer wersji to `0.<numer PR>.0`: po każdym zmergowaniu pull requesta do `main` workflow `Version from PR` ustawia wersję w `package.json`, `package-lock.json`, `Cargo.toml`, `Cargo.lock` i `src-tauri/tauri.conf.json` i commituje ją do `main` (np. PR 44 daje wersję 0.44.0). Ręcznie: `node scripts/bump-version.mjs --pr 44` albo `node scripts/bump-version.mjs 0.44.0`.

Nowe wydanie, z wersją, którą ma właśnie `main`:

```sh
git pull
v=$(node -p "require('./src-tauri/tauri.conf.json').version")
git tag "v$v" && git push origin "v$v"
```

Tag uruchamia workflow `Release`: buduje BatMail dla Apple Silicon i Intela, wgrywa `.dmg`, podpisane `.app.tar.gz` i `latest.json` do wydania i publikuje je dopiero, gdy obie architektury są gotowe. Lokalny `npm run tauri build` nie tworzy paczek updatera (robi to tylko `src-tauri/tauri.release.conf.json` w CI), więc nie potrzebuje klucza.
