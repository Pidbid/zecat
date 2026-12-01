#!/usr/bin/env bash
# Build a local .deb for zecat from this checkout.
#
#   bash packaging/build-deb.sh
#
# Output: dist/zecat_<version>_<arch>.deb
#
set -euo pipefail

ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
cd "$ROOT"

PACKAGE="zecat"
ARCH="$(dpkg --print-architecture)"
VERSION="$(python3 -c 'import tomllib; print(tomllib.load(open("Cargo.toml", "rb"))["package"]["version"])')"
cargo build --release --locked --target-dir target
BIN=target/release/zecat
STAGE="$(mktemp -d)"
trap 'rm -rf -- "$STAGE"' EXIT
OUT=dist
DEB="$OUT/${PACKAGE}_${VERSION}_${ARCH}.deb"
mkdir -p "$STAGE/DEBIAN" \
         "$STAGE/usr/bin" \
         "$STAGE/usr/share/applications" \
         "$STAGE/etc/xdg/autostart" \
         "$STAGE/usr/share/doc/$PACKAGE"

install -m 0755 "$BIN" "$STAGE/usr/bin/$PACKAGE"
install -m 0644 packaging/zecat.desktop "$STAGE/usr/share/applications/zecat.desktop"
install -m 0644 packaging/zecat-autostart.desktop "$STAGE/etc/xdg/autostart/zecat.desktop"

for icon in assets/icons/hicolor/*/apps/zecat.png; do
    rel="${icon#assets/icons/hicolor/}"
    install -Dm0644 "$icon" "$STAGE/usr/share/icons/hicolor/$rel"
done

install -m 0644 README.md "$STAGE/usr/share/doc/$PACKAGE/README.md"
gzip -9n "$STAGE/usr/share/doc/$PACKAGE/README.md"

install -m 0755 packaging/postinst "$STAGE/DEBIAN/postinst"
install -m 0755 packaging/postrm "$STAGE/DEBIAN/postrm"

INSTALLED_SIZE="$(du -sk --exclude=DEBIAN "$STAGE" | cut -f1)"

cat > "$STAGE/DEBIAN/control" <<EOF
Package: $PACKAGE
Version: $VERSION
Architecture: $ARCH
Maintainer: Pidbid <Pidbid@users.noreply.github.com>
Installed-Size: $INSTALLED_SIZE
Section: utils
Priority: optional
Depends: libc6, libgcc-s1, zenity, xdg-terminal-exec
Recommends: zellij
Suggests: gnome-shell-extension-appindicator
Description: Native system tray manager for Zellij terminal sessions
 Zecat sits in the desktop tray and lists the live and exited Zellij
 sessions on the local machine. Running sessions can be killed or
 killed and deleted; exited sessions can be deleted. Destructive
 actions ask for confirmation through zenity.
 .
 The interface follows the system language and can be forced to
 Chinese or English with ZECAT_LANG=zh or ZECAT_LANG=en.
EOF

mkdir -p "$OUT"
dpkg-deb --root-owner-group --build "$STAGE" "$DEB" >/dev/null
dpkg-deb --info "$DEB" >/dev/null

echo "built: $ROOT/$DEB"
echo "size:  $(du -h "$DEB" | cut -f1)"
echo "install: sudo apt install ./$DEB"
