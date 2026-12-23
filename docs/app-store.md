# Podpisany .dmg i Mac App Store

Do obu dróg potrzebne jest konto Apple Developer Program.

## Podpisany i notaryzowany .dmg

Workflow `Release` podpisuje i notaryzuje aplikację, gdy repozytorium ma te sekrety (bez nich buduje jak dotąd, z podpisem ad hoc):

| Sekret | Zawartość |
| --- | --- |
| `APPLE_CERTIFICATE` | certyfikat „Developer ID Application” z kluczem (`.p12`) w base64 |
| `APPLE_CERTIFICATE_PASSWORD` | hasło pliku `.p12` |
| `APPLE_SIGNING_IDENTITY` | nazwa certyfikatu, np. `Developer ID Application: Imię Nazwisko (TEAMID)` |
| `APPLE_API_ISSUER`, `APPLE_API_KEY` | identyfikatory klucza App Store Connect API |
| `APPLE_API_KEY_P8` | treść pliku `AuthKey_….p8` |

## Wersja do App Store

1. W koncie Apple utwórz App ID `pl.k0v4l.batmail`, certyfikaty „Apple Distribution” i „Mac Installer Distribution” oraz profil „Mac App Store Connect”.
2. Zapisz profil jako `src-tauri/appstore/embedded.provisionprofile` (nie trafia do repozytorium).
3. Ustaw `APPLE_TEAM_ID`, `APPLE_SIGNING_IDENTITY`, `APPLE_INSTALLER_IDENTITY` i uruchom `scripts/build-appstore.sh`. Powstanie `target/appstore/StormBOX-<wersja>.pkg`.

Co jest inaczej w piaskownicy:

- Filtr „Uruchom program” jest niedostępny (rozpoznawane w czasie działania, `src-tauri/src/access.rs`).
- Wybrane foldery i pliki są zapamiętywane jako security-scoped bookmarks. Miejsca wybrane przed przejściem na tę wersję trzeba wskazać ponownie.
- `container-migration.plist` przenosi bazę i ustawienia z wersji spoza sklepu. To przeniesienie, nie kopia: wersja z `.dmg` uruchomiona później zacznie od pustej skrzynki. Najpierw zrób kopię zapasową.

`scripts/smoke-sandbox.sh` sprawdza w CI, że aplikacja działa w piaskownicy i przejmuje dane.

## Zostaje przed wysłaniem do sklepu

- [ ] Usunąć aktualizacje z GitHuba (wtyczka `updater`, menu Pomoc, sprawdzanie przy starcie). Decyzja z 23.12.2026: dopiero w wersji finalnej. Apple odrzuci wersję, która je ma.
- [ ] Sprawdzić na Macu z prawdziwym podpisem: hasła i klucz bazy w Pęku kluczy, logowanie Google, kopię zapasową, eksport, drukowanie, powiadomienia.
- [ ] Potwierdzić odpowiedzi o szyfrowaniu. `ITSAppUsesNonExemptEncryption` ma wartość `true`, bo StormBOX ma własne OpenSSL, rPGP i SQLCipher.
- [ ] Przenieść politykę prywatności (`PRIVACY.md`) na stronę we własnej domenie; wymaga tego weryfikacja Google.
