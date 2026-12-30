#!/usr/bin/env bash
# agents.py with the command line of a release: the one of the deb, and the one of the AppImage, which
# has a GLib of its own. That one is started by itself, from an AppImage that is open, and by the
# AppImage, in the app's place.
#
#   bash testing/system-proxy/agents-installed.sh SpelaionAPI_0.1.0_amd64.deb SpelaionAPI_0.1.0_amd64.AppImage
set -euo pipefail
agents=$(realpath "$(dirname "$0")/agents.py")
deb=$(realpath "$1")
image=$(realpath "$2")

round() {
  echo "::group::$1"
  python3 "$agents" "$2"
  # The next one has the service of its own session.
  systemctl --user stop xdg-desktop-portal.service 2> /dev/null || true
  echo "::endgroup::"
}

cd "$(mktemp -d)"
dpkg-deb -x "$deb" deb
round "The deb's" "$PWD/deb/usr/bin/spelaionapi"

cp "$image" app.AppImage
chmod +x app.AppImage
./app.AppImage --appimage-mount > mounted &
open=$!
trap 'kill "$open" 2> /dev/null || true' EXIT
for _ in $(seq 50); do
  [ -s mounted ] && break
  sleep 0.2
done
round "The AppImage's, while it is open" "$(cat mounted)/usr/bin/spelaionapi"

./app.AppImage --appimage-extract > /dev/null
cp squashfs-root/usr/bin/spelaionapi squashfs-root/usr/bin/spelaionapi-desktop
round "The AppImage's, which starts it" "$PWD/squashfs-root/AppRun"
