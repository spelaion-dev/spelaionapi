#!/usr/bin/env bash
# Sets the proxy of this system in each way that a person can, and checks that SpelaionAPI reads
# what the system's browsers go by: none, one for each kind of server with its exceptions, and an
# automatic file (PAC).
#
# It CHANGES THE SETTINGS OF THE MACHINE, so it only runs on a runner of GitHub's own, which is
# thrown away. One on somebody's machine is a runner of CI too.
# On Linux it goes inside `dbus-run-session`, with the settings of the desktop that
# `XDG_CURRENT_DESKTOP` says: KDE's, or GNOME's, which are those of any other that it is given. In KDE
# it is asked as an AppImage's programs are, which do not read its settings themselves and have to
# ask the desktop.
#
# `ASK` is the crate's test already built, or what starts it (appimage.sh). With nothing, cargo
# builds it.
set -euo pipefail

if [ "${GITHUB_ACTIONS:-}" != true ] || [ "${RUNNER_ENVIRONMENT:-}" != github-hosted ]; then
  echo "This changes the proxy of the whole machine: it only runs on GitHub's runners." >&2
  exit 1
fi

cd "$(dirname "$0")/../.."
folder=$(mktemp -d)
cat > "$folder/proxy.pac" <<'PAC'
function FindProxyForURL(url, host) {
  if (shExpMatch(host, "*.corp.test")) return "PROXY pac.test:3130; DIRECT";
  return "DIRECT";
}
PAC

python=$(command -v python3 || command -v python)
"$python" -m http.server 8765 --bind 127.0.0.1 --directory "$folder" > /dev/null 2>&1 &
server=$!
# SUSE's file, which would be there for whatever is checked next.
suse=/etc/sysconfig/proxy
as_root() { if [ "$(id -u)" = 0 ]; then "$@"; else sudo "$@"; fi; }
trap 'kill "$server" 2> /dev/null || true; [ ! -e "$suse" ] || as_root rm "$suse"' EXIT
pac=http://127.0.0.1:8765/proxy.pac
for _ in $(seq 50); do
  curl -q -sf --noproxy '*' "$pac" > /dev/null && break
  sleep 0.2
done

# One value of Windows' Internet Settings: its name, its type and what it says.
internet_setting() {
  MSYS2_ARG_CONV_EXCL='*' reg add \
    'HKCU\Software\Microsoft\Windows\CurrentVersion\Internet Settings' \
    /v "$1" /t "$2" /d "$3" /f > /dev/null
}

# KDE's settings, which are a file: which of the ways it is, and the lines that it takes. The rest
# are empty: who reads them keeps what a line said if it goes away.
kde() {
  printf '%s\n' '[Proxy Settings]' "ProxyType=$1" httpProxy= httpsProxy= NoProxyFor= "${@:2}" \
    > "${XDG_CONFIG_HOME:-$HOME/.config}/kioslaverc"
}

if [ "$RUNNER_OS" = Linux ]; then
  mkdir -p "${XDG_CONFIG_HOME:-$HOME/.config}"
  # As the start of a desktop does, so that its services know which one it is.
  dbus-update-activation-environment XDG_CURRENT_DESKTOP
fi

set_none() {
  case "$RUNNER_OS" in
    Windows)
      internet_setting ProxyEnable REG_DWORD 0
      internet_setting AutoConfigURL REG_SZ ''
      ;;
    macOS)
      sudo networksetup -setwebproxystate "$service" off
      sudo networksetup -setsecurewebproxystate "$service" off
      sudo networksetup -setsocksfirewallproxystate "$service" off
      sudo networksetup -setautoproxystate "$service" off
      ;;
    Linux)
      if [ "$XDG_CURRENT_DESKTOP" = KDE ]; then kde 0; return; fi
      gsettings set org.gnome.system.proxy mode none
      ;;
  esac
}

set_own() {
  case "$RUNNER_OS" in
    Windows)
      internet_setting ProxyServer REG_SZ 'http=plain.test:3128;https=secure.test:3129'
      internet_setting ProxyOverride REG_SZ 'only.test;*.corp.test;<local>'
      internet_setting ProxyEnable REG_DWORD 1
      ;;
    macOS)
      sudo networksetup -setwebproxy "$service" plain.test 3128
      sudo networksetup -setsecurewebproxy "$service" secure.test 3129
      sudo networksetup -setproxybypassdomains "$service" only.test '*.corp.test'
      ;;
    Linux)
      if [ "$XDG_CURRENT_DESKTOP" = KDE ]; then
        kde 1 'httpProxy=http://plain.test 3128' 'httpsProxy=http://secure.test 3129' \
          'NoProxyFor=only.test,.corp.test'
        return
      fi
      gsettings set org.gnome.system.proxy.http host plain.test
      gsettings set org.gnome.system.proxy.http port 3128
      gsettings set org.gnome.system.proxy.https host secure.test
      gsettings set org.gnome.system.proxy.https port 3129
      gsettings set org.gnome.system.proxy ignore-hosts "['only.test', '*.corp.test']"
      gsettings set org.gnome.system.proxy mode manual
      ;;
  esac
}

set_socks() {
  case "$RUNNER_OS" in
    Windows)
      internet_setting ProxyServer REG_SZ 'socks=socks.test:1080'
      internet_setting ProxyEnable REG_DWORD 1
      ;;
    macOS) sudo networksetup -setsocksfirewallproxy "$service" socks.test 1080 ;;
    Linux)
      gsettings set org.gnome.system.proxy.http host ''
      gsettings set org.gnome.system.proxy.https host ''
      gsettings set org.gnome.system.proxy.socks host socks.test
      gsettings set org.gnome.system.proxy.socks port 1080
      gsettings set org.gnome.system.proxy mode manual
      ;;
  esac
}

set_automatic() {
  case "$RUNNER_OS" in
    Windows) internet_setting AutoConfigURL REG_SZ "$1" ;;
    macOS)
      sudo networksetup -setproxybypassdomains "$service" only.test
      sudo networksetup -setautoproxyurl "$service" "$1"
      ;;
    Linux)
      if [ "$XDG_CURRENT_DESKTOP" = KDE ]; then kde 2 "Proxy Config Script=$1"; return; fi
      gsettings set org.gnome.system.proxy ignore-hosts "['only.test']"
      gsettings set org.gnome.system.proxy autoconfig-url "$1"
      gsettings set org.gnome.system.proxy mode auto
      ;;
  esac
}

if [ "$RUNNER_OS" = macOS ]; then
  # The settings are of the network in use, which the first line with its interface names.
  interface=$(route -n get default | awk '/interface:/ { print $2 }')
  service=$(networksetup -listnetworkserviceorder |
    awk -v interface="$interface" '
      /^\([0-9]+\) / { sub(/^\([0-9]+\) /, ""); name = $0 }
      index($0, "Device: " interface ")") { print name; exit }')
  echo "The network in use is '$service' ($interface)."
fi

if [ -n "${ASK:-}" ]; then
  ask=("$ASK")
elif [ "${XDG_CURRENT_DESKTOP:-}" = KDE ]; then
  # In a folder that looks like the one of an AppImage.
  mkdir -p "$folder/usr/bin"
  touch "$folder/AppRun"
  ask=("$folder/usr/bin/system-test")
  bash testing/system-proxy/build.sh "${ask[0]}" --workspace
else
  ask=(cargo test --quiet --locked --workspace --test system --)
fi

# What was said in the last line that has an address, as `PROXIES` has it.
last_said() {
  sed -nE 's/^https?:[^ ]* (Ok|Err)\((.*)\)$/\1 \2/p' "$folder/said" | tail -n 1 |
    sed -E -e 's/^Err .*/error/' -e 's/^Ok \[\]$/direct:\/\//' -e 's/^Ok \["([^"]*)".*/\1/' \
      -e 's/([^/])\/$/\1/'
}

# What the settings before said: those of the last check, and none, which is set after each one.
before=direct://

check() {
  echo "== $1"
  local left=15 said
  while true; do
    # The system takes a moment to tell the others. With the whole workspace, what was built for
    # its tests is used again.
    sleep 2
    if PROXIES=$2 "${ask[@]}" --ignored --exact --nocapture the_system_says_what_it_was_set_to |
      tee "$folder/said"; then
      break
    fi
    # Sometimes it takes longer. Only an old answer is waited for: any other wrong one fails now,
    # and an old one that stays fails in the end.
    said=$(last_said)
    left=$((left - 1))
    if [ "$left" = 0 ] || ! grep -qxF -- "$said" <<< "$before"; then
      exit 1
    fi
    echo "The system still says what it was set to before ($said): it is asked again."
  done
  # With another name, or if what starts it does not hand on what it is told, nothing fails either.
  if ! grep -q ' 1 passed; 0 failed; 0 ignored;' "$folder/said"; then
    echo "The test that asks the system did not run." >&2
    exit 1
  fi
  before=$(awk 'NF { print $2 } END { print "direct://" }' <<< "$2")
}

set_none
check "None" "
  https://api.test/ direct://
  http://api.test/ direct://"

set_own
check "One for each kind of server, with exceptions" "
  https://api.test/ http://secure.test:3129
  http://api.test:8080/ http://plain.test:3128
  https://only.test/ direct://
  http://a.corp.test/ direct://"
set_none

# KDE's is not looked for: who reads its settings for GLib (libproxy) says nothing of it for the web.
if [ "${XDG_CURRENT_DESKTOP:-}" != KDE ]; then
  set_socks
  if [ "$RUNNER_OS" = Windows ]; then version=4; else version=5; fi
  check "Only a SOCKS one" "
    https://api.test/ socks$version://socks.test:1080
    http://api.test/ socks$version://socks.test:1080"
  set_none
fi

set_automatic "$pac"
if [ "$RUNNER_OS" = macOS ]; then
  # Nobody runs it here, and that is said: never that there is none.
  check "An automatic file" "
    https://api.test/ error
    https://a.corp.test/ error
    https://only.test/ direct://"
else
  check "An automatic file" "
    https://api.test/ direct://
    https://a.corp.test/ http://pac.test:3130
    http://a.corp.test/ http://pac.test:3130"
fi
set_none
check "None again" "https://a.corp.test/ direct://"

if [ "${XDG_CURRENT_DESKTOP:-}" = KDE ]; then
  # With nobody to ask it cannot know, and that is said: never that there is none.
  set_own
  DBUS_SESSION_BUS_ADDRESS=unix:path=/nowhere check "Nobody to ask" "https://api.test/ error"
  # But a desktop with no settings for it has nothing to say, and needs nobody.
  XDG_CURRENT_DESKTOP=XFCE DBUS_SESSION_BUS_ADDRESS=unix:path=/nowhere \
    check "Nobody to ask, where there is nothing to know" "https://api.test/ direct://"
  set_none

  # SUSE's file is of the whole machine, in any desktop. The GLib of an AppImage does not read it,
  # and the service does. That looks for the file when it starts, so there is another one for each
  # check.
  as_root mkdir -p "${suse%/*}"
  suse_says() {
    printf '%s\n' "PROXY_ENABLED=\"$1\"" 'HTTP_PROXY="http://plain.test:3128"' \
      'HTTPS_PROXY="http://secure.test:3129"' 'NO_PROXY="only.test"' |
      as_root tee "$suse" > /dev/null
  }
  # Every one of its machines has it, with a proxy or not. Without one, nobody is asked.
  suse_says no
  XDG_CURRENT_DESKTOP=XFCE DBUS_SESSION_BUS_ADDRESS=unix:path=/nowhere \
    check "SUSE's file, which says none" "https://api.test/ direct://"
  suse_says yes
  XDG_CURRENT_DESKTOP=XFCE DBUS_SESSION_BUS_ADDRESS=unix:path=/nowhere \
    check "SUSE's file, and nobody to ask" "https://api.test/ error"
  ask=(dbus-run-session -- "${ask[@]}")
  XDG_CURRENT_DESKTOP=XFCE check "SUSE's file" "
    https://api.test/ http://secure.test:3129
    http://api.test/ http://plain.test:3128
    https://only.test/ direct://"
fi
