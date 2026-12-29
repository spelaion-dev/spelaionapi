#!/usr/bin/env bash
# Sets the proxy of this system in each way that a person can, and checks that SpelaionAPI reads
# what the system's browsers go by: none, one for each kind of server with its exceptions, and an
# automatic file (PAC).
#
# It CHANGES THE SETTINGS OF THE MACHINE, so it only runs on a runner of GitHub's own, which is
# thrown away. One on somebody's machine is a runner of CI too.
# On Linux it goes inside `dbus-run-session`, with GNOME's settings.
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
trap 'kill "$server" 2> /dev/null || true' EXIT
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
    Linux) gsettings set org.gnome.system.proxy mode none ;;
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

check() {
  echo "== $1"
  # The system takes a moment to tell the others. With the whole workspace, what was built for its
  # tests is used again.
  sleep 2
  PROXIES=$2 cargo test --quiet --locked --workspace --test system -- \
    --ignored --exact --nocapture the_system_says_what_it_was_set_to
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

set_socks
if [ "$RUNNER_OS" = Windows ]; then version=4; else version=5; fi
check "Only a SOCKS one" "
  https://api.test/ socks$version://socks.test:1080
  http://api.test/ socks$version://socks.test:1080"
set_none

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
