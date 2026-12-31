#!/usr/bin/env bash
# Installs the only dmg of `dist/` as a person would, and starts what is in it: the release
# workflow runs it on a Mac of the architecture `$1`, for the version `$2` (docs/releasing.md).
set -euo pipefail
ARCH=$1
VERSION=$2
dmg=$(ls dist/*.dmg)
mount="$RUNNER_TEMP/dmg"
# The dmg shows the license and asks to agree before it mounts, as it does for a
# person: the answer is yes.
hdiutil attach -nobrowse -readonly -mountpoint "$mount" "$dmg" < <(yes) > /dev/null
test -d "$mount/SpelaionAPI.app" || { echo "::error::The dmg did not mount, or holds no SpelaionAPI.app."; exit 1; }
test -L "$mount/Applications" || { echo "::error::The dmg has no link to /Applications to drag the app onto."; exit 1; }
apps="$RUNNER_TEMP/Applications"
mkdir -p "$apps"
cp -R "$mount/SpelaionAPI.app" "$apps/"
hdiutil detach "$mount"
app="$apps/SpelaionAPI.app"
binary="$app/Contents/MacOS/$(defaults read "$app/Contents/Info" CFBundleExecutable)"
cli="$app/Contents/MacOS/spelaionapi"
test "$binary" != "$cli" || { echo "::error::The app starts the command line."; exit 1; }
for program in "$binary" "$cli"; do
  archs=$(lipo -archs "$program")
  test "$archs" = "$ARCH" || { echo "::error::$program is built for $archs, not for $ARCH."; exit 1; }
done
minimum=$(defaults read "$app/Contents/Info" LSMinimumSystemVersion)
test "$minimum" = "12.0" || { echo "::error::LSMinimumSystemVersion is $minimum, not 12.0."; exit 1; }
codesign --verify --deep --strict "$app"
codesign -dv "$app" 2>&1 | grep -E 'Signature|Authority|TeamIdentifier' || true
said=$("$cli" --version)
test "$said" = "spelaionapi $VERSION" || { echo "::error::The command line says '$said'."; exit 1; }
SPELAION_USER_DIR="$RUNNER_TEMP/personal" "$binary" > "$RUNNER_TEMP/app.log" 2>&1 &
pid=$!
sleep 20
if ! kill -0 "$pid" 2> /dev/null; then
  cat "$RUNNER_TEMP/app.log"
  wait "$pid" || echo "::error::The app ended by itself, with $?."
  exit 1
fi
echo "Started. (Its window is not checked: a runner gives no access to the window list.)"
kill "$pid"
