#!/usr/bin/env bash
# Checks that the app reads the system's proxy from inside its AppImage, which carries a GLib of its
# own and not the system's: the cases of run.sh, in GNOME, in one of the desktops that keep their
# settings where GNOME does, and in KDE. In GNOME also as the command line that is beside the app,
# when it is not the AppImage that starts it.
#
#   bash testing/system-proxy/appimage.sh SpelaionAPI_0.1.0_amd64.AppImage
#
# The crate's test takes the app's place, so that what starts it, and what it finds, is what the app
# has. It goes in a new container: the runner that builds the AppImage has the same GLib.
set -euo pipefail

if [ "${1:-}" != --inside ]; then
  image=$(realpath "$1")
  cd "$(dirname "$0")/../.."
  folder=$(mktemp -d)
  bash testing/system-proxy/build.sh "$folder/system-test" -p spelaionapi-system-proxy
  exec docker run --rm -e GITHUB_ACTIONS -e RUNNER_ENVIRONMENT -e RUNNER_OS \
    -v "$PWD:/repository:ro" -v "$image:/app.AppImage:ro" -v "$folder:/built:ro" \
    ubuntu:24.04 bash /repository/testing/system-proxy/appimage.sh --inside
fi

export DEBIAN_FRONTEND=noninteractive
apt-get -o Acquire::Retries=5 update -qq
# What a desktop has: its settings and who runs its automatic file. And the libraries that an
# AppImage takes from the system (start-in-container.sh).
apt-get -o Acquire::Retries=5 install -y -qq --no-install-recommends curl python3 \
  dbus-daemon dbus-bin dconf-gsettings-backend gsettings-desktop-schemas libglib2.0-bin \
  glib-networking glib-networking-services \
  libx11-6 libx11-xcb1 libxcb1 libwayland-client0 libgl1 libegl1 libgles2 libgbm1 libdrm2 \
  libfontconfig1 libfreetype6 libharfbuzz0b libfribidi0 libexpat1 > /dev/null

cd "$(mktemp -d)"
cp /app.AppImage app.AppImage
chmod +x app.AppImage
# A container has no FUSE to mount it.
./app.AppImage --appimage-extract > /dev/null
carried=$PWD/squashfs-root
cp /built/system-test "$carried/usr/bin/spelaionapi-desktop"
# Tauri's packing has each program look for its libraries there.
printf '#!/bin/sh\nLD_LIBRARY_PATH=%s exec %s "$@"\n' \
  "$carried/usr/lib" "$carried/usr/bin/spelaionapi-desktop" > by-hand
chmod +x by-hand

round() {
  echo "::group::$1, started by ${2##*/}"
  XDG_CURRENT_DESKTOP=$1 ASK=$2 dbus-run-session -- bash /repository/testing/system-proxy/run.sh
  echo "::endgroup::"
}
# These ask nobody: the service that answers for the desktop is not there yet.
round GNOME "$carried/AppRun"
round UKUI "$carried/AppRun"
apt-get -o Acquire::Retries=5 install -y -qq --no-install-recommends xdg-desktop-portal > /dev/null
round GNOME "$PWD/by-hand"
round KDE "$carried/AppRun"
