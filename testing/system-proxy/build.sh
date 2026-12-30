#!/usr/bin/env bash
# Builds the crate's test, which says what the system says, and leaves it in the file $1. The rest
# is what cargo builds with it: the same as before uses again what was built then.
set -euo pipefail
cd "$(dirname "$0")/../.."
built=$(cargo test --locked "${@:2}" --test system --no-run --message-format json |
  jq -r 'select(.executable != null) | .executable')
cp "$built" "$1"
