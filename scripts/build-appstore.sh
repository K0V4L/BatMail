#!/bin/bash
# Builds the sandboxed StormBox and the signed .pkg for App Store Connect. See docs/app-store.md.
#
#   APPLE_TEAM_ID             e.g. AB12CD34EF
#   APPLE_SIGNING_IDENTITY    "Apple Distribution: Name (TEAMID)"
#   APPLE_INSTALLER_IDENTITY  "3rd Party Mac Developer Installer: Name (TEAMID)"
set -euo pipefail
cd "$(dirname "$0")/.."

: "${APPLE_TEAM_ID:?}" "${APPLE_SIGNING_IDENTITY:?}" "${APPLE_INSTALLER_IDENTITY:?}"
profile=src-tauri/appstore/embedded.provisionprofile
[ -f "$profile" ] || { echo "Brak pliku $profile (profil „Mac App Store Connect” z konta Apple)" >&2; exit 1; }

out="$PWD/target/appstore"
mkdir -p "$out"
id=$(node -p "require('./src-tauri/tauri.conf.json').identifier")
version=$(node -p "require('./src-tauri/tauri.conf.json').version")

# App Store Connect refuses files marked as downloaded.
xattr -c "$profile"
cp src-tauri/appstore/Entitlements.plist "$out/Entitlements.plist"
/usr/libexec/PlistBuddy \
  -c "Add :com.apple.application-identifier string $APPLE_TEAM_ID.$id" \
  -c "Add :com.apple.developer.team-identifier string $APPLE_TEAM_ID" "$out/Entitlements.plist"

npm run tauri build -- --bundles app --target universal-apple-darwin \
  --config src-tauri/tauri.appstore.conf.json \
  --config "{\"bundle\":{\"macOS\":{\"entitlements\":\"$out/Entitlements.plist\"}}}"

app=target/universal-apple-darwin/release/bundle/macos/StormBox.app
codesign --verify --strict --verbose=2 "$app"
xcrun productbuild --sign "$APPLE_INSTALLER_IDENTITY" --component "$app" /Applications "$out/StormBox-$version.pkg"
echo "Gotowe: $out/StormBox-$version.pkg"
