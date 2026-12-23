#!/bin/bash
# Starts a built StormBOX.app first normally and then in the App Sandbox (signed ad hoc, no Apple
# account needed), and checks that the sandboxed one runs and took over the data of the first.
# For CI: it needs a Mac on which StormBOX has never run, and refuses to touch existing data.
set -euo pipefail
cd "$(dirname "$0")/.."
app=${1:?ścieżka do StormBOX.app}
id=pl.k0v4l.batmail
data="$HOME/Library/Application Support/$id"
webkit="$HOME/Library/WebKit/$id"
box="$HOME/Library/Containers/$id"
for d in "$data" "$webkit" "$box"; do
  [ ! -e "$d" ] || { echo "Na tym Macu są już dane StormBOX: $d" >&2; exit 1; }
done

work=$(mktemp -d)
pid=
trap '[ -z "$pid" ] || kill "$pid" 2>/dev/null || true; rm -rf "$work"' EXIT

run() { # app, file that must appear
  "$1/Contents/MacOS/$(/usr/libexec/PlistBuddy -c "Print CFBundleExecutable" "$1/Contents/Info.plist")" & pid=$!
  for _ in $(seq 60); do
    kill -0 "$pid" 2>/dev/null || { echo "StormBOX zakończył się sam" >&2; exit 1; }
    [ ! -e "$2" ] || break
    sleep 1
  done
  sleep 5
  kill -0 "$pid"
  kill "$pid"; wait "$pid" 2>/dev/null || true; pid=
  [ -e "$2" ] || { echo "Nie powstał plik $2" >&2; exit 1; }
}

run "$app" "$data/batmail.sqlite"
[ -d "$webkit" ] || { echo "Nie ma $webkit: ustawienia są gdzie indziej" >&2; exit 1; }
touch "$data/smoke-marker" "$webkit/smoke-marker"

boxed="$work/StormBOX.app"
cp -R "$app" "$boxed"
cp src-tauri/appstore/container-migration.plist "$boxed/Contents/Resources/"
codesign --force --sign - --options runtime --entitlements src-tauri/appstore/Entitlements.plist "$boxed"
run "$boxed" "$box/Data/Library/Application Support/$id/batmail.sqlite"

[ -e "$box/Data/Library/Application Support/$id/smoke-marker" ] || { echo "Baza nie została przeniesiona" >&2; exit 1; }
[ -e "$box/Data/Library/WebKit/smoke-marker" ] || { echo "Ustawienia nie zostały przeniesione" >&2; find "$box/Data/Library/WebKit" -maxdepth 3 >&2; exit 1; }
[ -d "$box/Data/Library/WebKit/WebsiteData" ] || { echo "WebKit nie używa przeniesionego folderu" >&2; exit 1; }
[ ! -d "$box/Data/Library/WebKit/$id" ] || { echo "WebKit założył nowy folder zamiast przeniesionego" >&2; exit 1; }
echo "StormBOX działa w piaskownicy i przejął dane"
