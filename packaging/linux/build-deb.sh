#!/bin/sh
# Builds the SofaDesk installer for Debian, Ubuntu and Linux Mint (a .deb file).
#
# Usage (from the repository folder): packaging/linux/build-deb.sh [build]
#   build = 1 (or another number) for an official release: version 0.1.1-1
#   build = test57 (or any word) for a test build: version 0.1.1~test57,
#           which apt always sorts below the 0.1.1 release
#   no build given: version 0.1.1~local
# The .deb is written to target/deb/. Build on the oldest system you want to
# support (Ubuntu 22.04 = Linux Mint 21.x): it then also installs on newer ones.
set -eu

BUILD="${1:-local}"
ROOT="$(cd "$(dirname "$0")/../.." && pwd)"
cd "$ROOT"

VERSION="$(sed -n 's/^version = "\(.*\)"/\1/p' Cargo.toml | head -n 1)"
ARCH="$(dpkg --print-architecture)"
case "$BUILD" in
  *[!0-9]*) DEBVERSION="${VERSION}~${BUILD}" ;;
  *) DEBVERSION="${VERSION}-${BUILD}" ;;
esac
PKG="sofadesk_${DEBVERSION}_${ARCH}"
STAGE="target/deb/$PKG"

cargo build --release --locked -p sofadesk-desktop -p sofadesk-service -p sofadesk-cli

rm -rf "$STAGE"
mkdir -p "$STAGE/DEBIAN" "$STAGE/usr/bin" "$STAGE/usr/share/applications" \
  "$STAGE/usr/share/doc/sofadesk"

install -m 755 target/release/sofadesk-desktop target/release/sofadeskd \
  target/release/sofadesk packaging/linux/sofadesk-start-at-login packaging/linux/sofadesk-update "$STAGE/usr/bin/"
strip "$STAGE/usr/bin/sofadesk-desktop" "$STAGE/usr/bin/sofadeskd" "$STAGE/usr/bin/sofadesk"

sed "s|@BIN@|/usr/bin/sofadesk-desktop|" crates/desktop/sofadesk.desktop \
  > "$STAGE/usr/share/applications/sofadesk.desktop"
chmod 644 "$STAGE/usr/share/applications/sofadesk.desktop"
# App icon, in every size the menu, panel and window switcher ask for.
for SIZE in 16 24 32 48 64 128 256 512; do
  install -D -m 644 "assets/icon/png/$SIZE.png" \
    "$STAGE/usr/share/icons/hicolor/${SIZE}x${SIZE}/apps/sofadesk.png"
done
install -D -m 644 assets/icon/sofadesk.svg "$STAGE/usr/share/icons/hicolor/scalable/apps/sofadesk.svg"
install -m 644 docs/INSTALL-LINUX.md "$STAGE/usr/share/doc/sofadesk/"

SIZE_KB="$(du -sk "$STAGE/usr" | cut -f1)"
cat > "$STAGE/DEBIAN/control" <<CONTROL
Package: sofadesk
Version: ${DEBVERSION}
Architecture: ${ARCH}
Maintainer: SofaDesk <noreply@users.noreply.github.com>
Installed-Size: ${SIZE_KB}
Depends: libc6 (>= 2.35), libgcc-s1, libx11-6, libxcursor1, libxrandr2, libxi6, libxcb1, libxkbcommon0, libxkbcommon-x11-0, libgl1, libegl1, libdbus-1-3, curl, python3
Recommends: xdg-desktop-portal
Section: utils
Priority: optional
Description: Control this PC from your phone, and send files both ways
 SofaDesk pairs your Android phone with this PC over the local network.
 The phone works as a touchpad, keyboard and browser remote, and files
 can be sent in either direction.
 .
 Installs the SofaDesk window (menu entry), the sofadeskd background
 service, the sofadesk command, sofadesk-start-at-login and sofadesk-update.
CONTROL

dpkg-deb --root-owner-group --build "$STAGE" "target/deb/$PKG.deb"
echo "Built target/deb/$PKG.deb"
