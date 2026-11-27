#!/usr/bin/env bash
# The AppImage updates itself; the .deb belongs to apt and never does.
set -euo pipefail

version="${PUPITRE_RELEASE_VERSION:?PUPITRE_RELEASE_VERSION is required}"
url_scheme="${PUPITRE_URL_SCHEME:-pupitre}"
appimagetool="${APPIMAGETOOL:-appimagetool}"

here="$(cd "$(dirname "$0")" && pwd)"
workspace="$(cd "$here/../.." && pwd)"
out="${PUPITRE_PACKAGE_DIR:-$workspace/target/package}"

case "$(uname -m)" in
  x86_64) arch=x64 deb_arch=amd64 appimage_arch=x86_64 ;;
  aarch64) arch=arm64 deb_arch=arm64 appimage_arch=aarch64 ;;
  *) echo "unsupported machine $(uname -m)" >&2; exit 1 ;;
esac

cargo build --manifest-path "$workspace/Cargo.toml" --release --locked --bin pupitre

binary="${CARGO_TARGET_DIR:-$workspace/target}/release/pupitre"
icon="$workspace/../desktop/build/icon.png"
desktop_entry="$(sed "s/@URL_SCHEME@/$url_scheme/" "$here/pupitre.desktop")"

appdir="$out/Pupitre.AppDir"
rm -rf "$appdir"
mkdir -p "$appdir/usr/bin"
install -m 0755 "$binary" "$appdir/usr/bin/pupitre"
install -m 0644 "$icon" "$appdir/pupitre.png"
printf '%s\n' "$desktop_entry" > "$appdir/pupitre.desktop"
ln -s usr/bin/pupitre "$appdir/AppRun"
ARCH="$appimage_arch" "$appimagetool" "$appdir" "$out/Pupitre-$version-$arch.AppImage"
rm -rf "$appdir"

debroot="$out/deb"
rm -rf "$debroot"
mkdir -p "$debroot/DEBIAN" "$debroot/usr/bin" "$debroot/usr/share/applications" "$debroot/usr/share/icons/hicolor/512x512/apps"
install -m 0755 "$binary" "$debroot/usr/bin/pupitre"
install -m 0644 "$icon" "$debroot/usr/share/icons/hicolor/512x512/apps/pupitre.png"
printf '%s\n' "$desktop_entry" > "$debroot/usr/share/applications/pupitre.desktop"
sed -e "s/@VERSION@/$version/" -e "s/@ARCH@/$deb_arch/" "$here/control" > "$debroot/DEBIAN/control"
dpkg-deb --root-owner-group --build "$debroot" "$out/Pupitre-$version-$deb_arch.deb"
rm -rf "$debroot"
