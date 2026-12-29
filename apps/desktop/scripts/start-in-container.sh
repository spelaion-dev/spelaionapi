#!/bin/sh
# Installs one Linux installer in a new container, runs the command line that came with it and
# starts the app: the release workflow's check that it works on a clean system. It passes when
# the app still runs 20 seconds later, with its window open on a virtual display.
#
#   sh start-in-container.sh deb /dist/SpelaionAPI_0.1.0_amd64.deb 0.1.0       (Debian, Ubuntu)
#   sh start-in-container.sh rpm /dist/SpelaionAPI-0.1.0-1.x86_64.rpm 0.1.0    (Fedora)
#   sh start-in-container.sh appimage /dist/SpelaionAPI_0.1.0_amd64.AppImage 0.1.0
#
# Run as root in a container that has nothing installed: the package manager brings what the
# installer says it depends on, and nothing else but the virtual display. An AppImage gets only
# what every desktop has (X11, Wayland, OpenGL, fonts) and no GTK or WebKitGTK: it must carry
# its own.
set -eu

kind=$1
file=$2
version=$3
app=/usr/bin/spelaionapi-desktop
cli=/usr/bin/spelaionapi

case "$kind" in
  deb)
    export DEBIAN_FRONTEND=noninteractive
    apt-get -o Acquire::Retries=5 update -qq
    apt-get -o Acquire::Retries=5 install -y -qq --no-install-recommends "$file" xvfb x11-utils > /dev/null
    ;;
  rpm)
    dnf install -y -q "$file" xorg-x11-server-Xvfb xwininfo
    ;;
  appimage)
    export DEBIAN_FRONTEND=noninteractive
    apt-get -o Acquire::Retries=5 update -qq
    # The libraries an AppImage takes from the system because every desktop has them (X11,
    # Wayland, OpenGL, fonts: AppImage's exclude list), and nothing more: no GTK, no WebKitGTK.
    apt-get -o Acquire::Retries=5 install -y -qq --no-install-recommends xvfb x11-utils \
      libx11-6 libx11-xcb1 libxcb1 libwayland-client0 libgl1 libegl1 libgles2 libgbm1 libdrm2 \
      libfontconfig1 libfreetype6 libharfbuzz0b libfribidi0 libexpat1 > /dev/null
    cp "$file" /tmp/app.AppImage
    chmod +x /tmp/app.AppImage
    # A container has no FUSE to mount the image: it is unpacked and run instead.
    export APPIMAGE_EXTRACT_AND_RUN=1
    app=/tmp/app.AppImage
    (cd /tmp && ./app.AppImage --appimage-extract > /dev/null)
    cli=/tmp/squashfs-root/usr/bin/spelaionapi
    ;;
  *)
    echo "unknown kind of installer: $kind (deb, rpm or appimage)" >&2
    exit 2
    ;;
esac
said=$("$cli" --version)
if [ "$said" != "spelaionapi $version" ]; then
  echo "the command line says '$said', not 'spelaionapi $version'" >&2
  exit 1
fi
echo "installed, with its command line"

Xvfb :99 -screen 0 1280x1024x24 > /dev/null 2>&1 &
export DISPLAY=:99
export SPELAION_USER_DIR=/tmp/personal
# WebKitGTK runs its web processes in a bubblewrap sandbox, which an unprivileged container
# cannot make. Only here: on a person's system the sandbox stays on.
export WEBKIT_DISABLE_SANDBOX_THIS_IS_DANGEROUS=1
sleep 2

"$app" > /tmp/app.log 2>&1 &
pid=$!
sleep 20
if ! kill -0 "$pid" 2> /dev/null; then
  cat /tmp/app.log
  status=0
  wait "$pid" || status=$?
  echo "the app ended by itself, with $status" >&2
  exit 1
fi
if ! xwininfo -root -tree | grep -q '"SpelaionAPI"'; then
  cat /tmp/app.log
  xwininfo -root -tree
  echo "the app runs, but no window is called SpelaionAPI" >&2
  exit 1
fi
echo "started, with its window open"
kill "$pid"
