#!/usr/bin/env bash
# Builds the X-Now AppImage, DEB and RPM into dist/installers/v<version>/.
# Run it on Ubuntu 24.04; docs/RELEASE_PIPELINE.md says why.
set -euo pipefail

root="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
version="$(node -p "require('$root/src-tauri/tauri.conf.json').version")"
out="$root/dist/installers/v$version"
export CARGO_TARGET_DIR="${CARGO_TARGET_DIR:-$HOME/target-xnow}"
export APPIMAGE_EXTRACT_AND_RUN=1
bundle="$CARGO_TARGET_DIR/release/bundle"

rm -rf "$bundle"
cd "$root"
tauri build --ci --bundles appimage,deb,rpm

# The same cleanup as release.yml: these libraries clash with the user's own.
work="$(mktemp -d)"
trap 'rm -rf "$work"' EXIT
cd "$work"
"$bundle"/appimage/*.AppImage --appimage-extract >/dev/null
chmod -R a+rX squashfs-root
rm -f squashfs-root/usr/lib/libwayland-* squashfs-root/usr/lib/libpulse* \
      squashfs-root/usr/lib/libsoup-2.4* squashfs-root/usr/lib/gstreamer-1.0/libgstsoup*
curl -fsSL https://github.com/AppImage/appimagetool/releases/download/continuous/appimagetool-x86_64.AppImage -o appimagetool
chmod +x appimagetool

mkdir -p "$out"
ARCH=x86_64 ./appimagetool --no-appstream squashfs-root "$out/X-Now_${version}_amd64.AppImage"
cp "$bundle"/deb/*.deb "$out/X-Now_${version}_amd64.deb"
cp "$bundle"/rpm/*.rpm "$out/X-Now_${version}_x86_64.rpm"
ls -l "$out"
