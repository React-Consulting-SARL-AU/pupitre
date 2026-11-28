#!/usr/bin/env bash
# Without APPLE_CERTIFICATE the bundle stays unsigned, which is what a developer's own build wants.
set -euo pipefail

version="${PUPITRE_RELEASE_VERSION:?PUPITRE_RELEASE_VERSION is required}"
installed_bundle_id="dev.pupitre.app"
bundle_id="${PUPITRE_BUNDLE_ID:-$installed_bundle_id}"
app_name="${PUPITRE_APP_NAME:-Pupitre}"

# Only the installed identity answers pupitre://: a trial bundle registering it would steal the app's links.
if [[ "$bundle_id" == "$installed_bundle_id" ]]; then
  url_scheme="${PUPITRE_URL_SCHEME:-pupitre}"
else
  url_scheme=""
fi

export PUPITRE_BUNDLE_ID="$bundle_id" PUPITRE_APP_NAME="$app_name"

here="$(cd "$(dirname "$0")" && pwd)"
workspace="$(cd "$here/../.." && pwd)"
target="${CARGO_TARGET_DIR:-$workspace/target}"
out="${PUPITRE_PACKAGE_DIR:-$workspace/target/package}"
app="$out/Pupitre.app"

cargo build --manifest-path "$workspace/Cargo.toml" --release --locked --bin pupitre --target aarch64-apple-darwin
cargo build --manifest-path "$workspace/Cargo.toml" --release --locked --bin pupitre --target x86_64-apple-darwin

rm -rf "$app"
mkdir -p "$app/Contents/MacOS" "$app/Contents/Resources"

lipo -create -output "$app/Contents/MacOS/pupitre" \
  "$target/aarch64-apple-darwin/release/pupitre" \
  "$target/x86_64-apple-darwin/release/pupitre"

sed -e "s/@BUNDLE_ID@/$bundle_id/" -e "s/@VERSION@/$version/" -e "s/@URL_SCHEME@/$url_scheme/" \
  -e "s/@APP_NAME@/$app_name/" "$here/Info.plist" > "$app/Contents/Info.plist"

if [[ -z "$url_scheme" ]]; then
  /usr/libexec/PlistBuddy -c "Delete :CFBundleURLTypes" "$app/Contents/Info.plist"
fi
cp "$workspace/packaging/icons/icon.icns" "$app/Contents/Resources/icon.icns"

if [[ -n "${APPLE_CERTIFICATE:-}" ]]; then
  keychain="$out/signing.keychain-db"
  keychain_password="$(openssl rand -hex 16)"
  certificate="$out/certificate.p12"

  trap 'security delete-keychain "$keychain" 2>/dev/null || true; rm -f "$certificate" "$out/notary.p8"' EXIT

  printf '%s' "$APPLE_CERTIFICATE" | base64 --decode > "$certificate"
  security create-keychain -p "$keychain_password" "$keychain"
  security set-keychain-settings -lut 3600 "$keychain"
  security unlock-keychain -p "$keychain_password" "$keychain"
  security import "$certificate" -k "$keychain" -P "${APPLE_CERTIFICATE_PASSWORD:?}" -T /usr/bin/codesign
  security set-key-partition-list -S apple-tool:,apple: -k "$keychain_password" "$keychain" > /dev/null
  security list-keychains -d user -s "$keychain" $(security list-keychains -d user | tr -d '"')

  identity="$(security find-identity -v -p codesigning "$keychain" | awk '/Developer ID Application/ { print $2; exit }')"

  codesign --force --timestamp --options runtime --entitlements "$here/entitlements.plist" \
    --keychain "$keychain" --sign "$identity" "$app"
  codesign --verify --strict --deep "$app"

  # The release note holds the .p8 in base 64, as APPLE_CERTIFICATE holds the .p12.
  (umask 077 && printf '%s' "${APPLE_API_KEY_CONTENT:?}" | base64 --decode > "$out/notary.p8")
  ditto -c -k --keepParent "$app" "$out/notarize.zip"
  xcrun notarytool submit "$out/notarize.zip" --wait \
    --key "$out/notary.p8" --key-id "${APPLE_API_KEY_ID:?}" --issuer "${APPLE_API_ISSUER:?}"
  xcrun stapler staple "$app"
  rm -f "$out/notarize.zip"
fi

tar -C "$out" -czf "$out/Pupitre-$version-universal.app.tar.gz" Pupitre.app

staging="$out/dmg"
rm -rf "$staging"
mkdir -p "$staging"
cp -R "$app" "$staging/"
ln -s /Applications "$staging/Applications"
# HFS+: on APFS, hdiutil sizes the image too small for the bundle and stops with "no space left on device".
hdiutil create -volname Pupitre -srcfolder "$staging" -ov -fs HFS+ -format UDZO "$out/Pupitre-$version-universal.dmg"
rm -rf "$staging"

if [[ -n "${APPLE_CERTIFICATE:-}" ]]; then
  codesign --timestamp --keychain "$keychain" --sign "$identity" "$out/Pupitre-$version-universal.dmg"
  xcrun notarytool submit "$out/Pupitre-$version-universal.dmg" --wait \
    --key "$out/notary.p8" --key-id "$APPLE_API_KEY_ID" --issuer "$APPLE_API_ISSUER"
  xcrun stapler staple "$out/Pupitre-$version-universal.dmg"
fi
