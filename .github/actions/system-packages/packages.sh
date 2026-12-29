#!/usr/bin/env bash
# What `action.yml` runs, in two parts, with the packages to install. One of them can be several
# names with `|` between them: the first that this system has.
#
#   packages.sh plan PACKAGE...              says which files they are: `names=` and `versions=`
#   packages.sh install FOLDER PACKAGE...    installs them, with the files kept in FOLDER, and
#                                            leaves there the ones that it used
#
# APT checks the sum of what it downloads, but not of a file that it finds already in its folder.
# So a kept file gets there only when its sum is the one in the index, which the distribution
# signs: a cache that somebody changed installs nothing.
set -euo pipefail

archives=${APT_ARCHIVES:-/var/cache/apt/archives}
mirrors=${APT_MIRRORS:-/etc/apt/apt-mirrors.txt}
# A download gets this many seconds each time. What came stays, and the next time goes on from it.
limit=${APT_LIMIT:-120}
tries=5

# Runs apt-get in its time, and again when it fails or does not end.
in_time() {
  local try
  for ((try = 1; try <= tries; try++)); do
    sudo timeout --kill-after=10 "$limit" apt-get -o Acquire::Retries=2 -o Acquire::http::Timeout=20 "$@" && return
    echo "::warning::apt-get did not end well in $limit s (try $try of $tries)"
    # GitHub's machines have a list of mirrors, the nearest first: the next one now.
    if [ -f "$mirrors" ] && [ "$(wc -l < "$mirrors")" -gt 1 ]; then sudo sed -i 1d "$mirrors"; fi
  done
  echo "::error::The system packages could not be downloaded"
  return 1
}

# The packages that this system has, one of each.
resolved() {
  local wanted name names
  for wanted in "$@"; do
    IFS='|' read -ra names <<< "$wanted"
    for name in "${names[@]}"; do
      if [ "${#names[@]}" -eq 1 ] || apt-cache show "$name" > /dev/null 2>&1; then
        echo "$name"
        continue 2
      fi
    done
    echo "::error::None of $wanted is in this system" >&2
    return 1
  done
}

# The files that they need and are not installed: `'address' file size SHA256:sum` in each line.
# Unless it is asked for that sum, apt-get says the MD5, or none.
files() {
  apt-get -o Acquire::ForceHash=SHA256 -qq -y --no-install-recommends --print-uris install "$@"
}

has_sum() {
  case "$2" in
    SHA256:*) echo "${2#*:}  $1" | sha256sum --check --status ;;
    # With another one, or none, it is as if it was not there.
    *) return 1 ;;
  esac
}

plan() {
  in_time update >&2
  local packages found
  packages=$(resolved "$@")
  mapfile -t packages <<< "$packages"
  found=$(files "${packages[@]}")
  echo "names=$(printf '%s\n' "${packages[@]}" | sort | sha256sum | cut -c1-16)"
  echo "versions=$(cut -d' ' -f2,4 <<< "$found" | sort | sha256sum | cut -c1-16)"
}

install() {
  local folder=$1 packages found file sum kept=0 all=0
  shift
  packages=$(resolved "$@")
  mapfile -t packages <<< "$packages"
  found=$(files "${packages[@]}")
  mkdir -p "$folder"
  while read -r _ file _ sum; do
    [ -n "$file" ] || continue
    all=$((all + 1))
    if [ -f "$folder/$file" ] && has_sum "$folder/$file" "$sum"; then
      sudo cp "$folder/$file" "$archives/$file"
      kept=$((kept + 1))
    fi
  done <<< "$found"
  echo "$kept of $all packages were kept from another run"
  in_time install -y --no-install-recommends --download-only "${packages[@]}"
  # Only what was used stays, so it does not grow with each version.
  rm -rf "$folder"
  mkdir -p "$folder"
  while read -r _ file _; do
    [ -z "$file" ] || cp "$archives/$file" "$folder/$file"
  done <<< "$found"
  sudo apt-get install -y --no-install-recommends --no-download "${packages[@]}"
}

"$@"
