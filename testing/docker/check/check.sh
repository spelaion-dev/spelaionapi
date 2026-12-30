#!/bin/sh
# Tries what README.md says of every server, with curl and OpenSSH, from inside the
# environment. Says each thing it checked and stops at the first that is not so.
set -eu

ok() { echo "ok: $1"; }
fail() { echo "FAILED: $1" >&2; exit 1; }
equal() { # what, expected, actual
  [ "$2" = "$3" ] || fail "$1: expected '$2', got '$3'"
  ok "$1"
}
# curl's exit code, with its output thrown away. No configuration file, no retry.
code() { status=0; curl -q -sS -o /dev/null "$@" 2> /dev/null || status=$?; echo "$status"; }
get() { curl -q -sS --fail --cacert /keys/ca.pem "$@"; }

id="check-$$-$(date +%s)"

equal "web:80 speaks HTTP/1.1" HTTP/1.1 "$(get http://web/echo | jq -r .protocol)"
equal "web:443 agrees HTTP/2" HTTP/2.0 "$(get --http2 https://web/echo | jq -r .protocol)"
equal "web:443 speaks HTTP/1.1 to who asks for it" HTTP/1.1 \
  "$(get --http1.1 https://web/echo | jq -r .protocol)"
equal "web:8443 never agrees HTTP/2" HTTP/1.1 \
  "$(get --http2 https://web:8443/echo | jq -r .protocol)"
equal "a client that does not know the CA refuses web" 60 "$(code https://web/echo)"
equal "the echo has the body and repeated headers" 'POST hola ["1","2"]' "$(get -H 'X-A: 1' -H 'X-A: 2' \
  -d hola http://web/echo | jq -r '"\(.method) \(.body) \(.headers["X-A"] | tojson)"')"

# More than the server's memory (mem_limit in compose.yaml), and not a byte of it given back.
equal "a 300 MB upload arrives whole" "300000000 $(head -c 300000000 /dev/zero | sha256sum | cut -d ' ' -f 1) null" \
  "$(head -c 300000000 /dev/zero | get -T - http://web/echo | jq -r '"\(.body_bytes) \(.body_sha256) \(.body)"')"
equal "a body of 64 KiB comes back" 65536 \
  "$(head -c 65536 /dev/zero | tr '\0' a | get -T - http://web/echo | jq -r '.body | length')"
equal "and one byte more does not" null \
  "$(head -c 65537 /dev/zero | tr '\0' a | get -T - http://web/echo | jq -r .body)"

equal "web:9443 knows the client certificate" "SpelaionAPI test client" \
  "$(get --cert /keys/client.pem --key /keys/client-key.pem https://web:9443/echo |
    jq -r .client_certificate)"
[ "$(code --cacert /keys/ca.pem https://web:9443/echo)" != 0 ] ||
  fail "web:9443 let in a client without a certificate"
ok "web:9443 refuses a client without a certificate"

for status in 301 302 303 307 308; do
  equal "a $status redirect to another host" "$status http://other/echo" "$(curl -q -sS -o /dev/null \
    -w '%{http_code} %{redirect_url}' "http://web/redirect/$status?to=http://other/echo")"
done
equal "a redirect followed reaches the other host" other \
  "$(get -L "https://web/redirect/302?to=https://other/echo?id=$id-other" | jq -r .host)"
equal "the other host counted it" 1 "$(get "http://other/seen/$id-other")"
equal "and web did not" 0 "$(get "http://web/seen/$id-other")"

plain=$(get http://web/compressed/identity | sha256sum)
for encoding in gzip br zstd; do
  equal "a body in $encoding" "$plain" \
    "$(get -H "Accept-Encoding: $encoding" --compressed "http://web/compressed/$encoding" | sha256sum)"
  [ "$(get "http://web/compressed/$encoding" | sha256sum)" != "$plain" ] ||
    fail "/compressed/$encoding is not compressed"
done

asks() { get -H 'Content-Type: application/json' -d "$1" http://web/graphql; }
equal "a GraphQL query with a variable" Ada "$(asks \
  '{"query": "query A($id: ID!) { order(id: $id) { customer } }", "variables": {"id": "1"}}' |
  jq -r .data.order.customer)"
equal "the same in the address" Ada "$(get -G --data-urlencode 'query=query A($id: ID!) { order(id: $id) { customer } }' \
  --data-urlencode 'variables={"id": "1"}' --data-urlencode operationName=A http://web/graphql |
  jq -r .data.order.customer)"
added=$(asks '{"query": "mutation($o: NewOrder!) { addOrder(order: $o) { id } }", "variables": {"o": {"customer": "Lin", "units": 3}}}' |
  jq -r .data.addOrder.id)
equal "a GraphQL mutation adds an order" "Lin 3 OPEN" "$(asks \
  "{\"query\": \"{ order(id: $added) { customer units status } }\"}" |
  jq -r '.data.order | "\(.customer) \(.units) \(.status)"')"
equal "a mutation is refused by GET" 405 "$(curl -q -sS -o /dev/null -w '%{http_code}' -G \
  --data-urlencode 'query=mutation { addOrder(order: {customer: "x"}) { id } }' http://web/graphql)"
equal "a field that is not there is told" null "$(asks '{"query": "{ nothing }"}' | jq -r .data)"
equal "the GraphQL server says its schema" "Mutation NewOrder Order Query Status" "$(asks \
  '{"query": "{ __schema { types { name } } }"}' | jq -r '[.data.__schema.types[].name
    | select(startswith("__") or IN("Boolean", "ID", "Int", "String") | not)] | sort | join(" ")')"

equal "a 100 MB body is whole" 100000000 "$(get https://web/lines/100000000 | wc -c)"
equal "its lines are numbered" 000000000006249 "$(get http://web/lines/100000 | tail -n 1)"

equal "headers that come late" 28 "$(code --max-time 1 'http://web/slow/headers?ms=5000')"
equal "a body that comes slowly" 28 "$(code --max-time 1 'http://web/slow/body?ms=1000')"
equal "and whole for who waits" 5 "$(get 'http://web/slow/body?ms=10' | wc -l)"
equal "web:7 never finishes a handshake" 28 "$(code --max-time 1 https://web:7/)"
equal "web:7 never answers" 28 "$(code --max-time 1 http://web:7/)"

equal "HTTP/1.1, a connection cut before the response" 52 \
  "$(code -d x "http://web/cut/connection?id=$id-h1")"
equal "which had arrived once" 1 "$(get "http://web/seen/$id-h1")"
[ "$(code --cacert /keys/ca.pem --http2 -d x "https://web/cut/connection?id=$id-h2")" != 0 ] ||
  fail "HTTP/2, the connection was not cut"
ok "HTTP/2, a connection cut before the response"
equal "which had arrived once" 1 "$(get "http://web/seen/$id-h2")"
equal "HTTP/2, a stream reset before the response" 92 \
  "$(code --cacert /keys/ca.pem --http2 https://web/cut/stream)"
equal "HTTP/2, a reset stream leaves the connection for the next request" "1 0" \
  "$(curl -q -s --cacert /keys/ca.pem --http2 -o /dev/null -o /dev/null -w '%{num_connects} ' \
    https://web/cut/stream https://web/echo | sed 's/ $//')"
equal "a body cut before its announced length" 18 "$(code http://web/cut/body)"
equal "a chunked body cut before its end" 18 "$(code http://web/cut/chunked)"
equal "a whole response before its connection closes" whole "$(get http://web/cut/afterwards)"
# Two requests a second apart: the second finds the connection of the first, or needs another.
connections() { get --rate 1/s -o /dev/null -o /dev/null -w '%{num_connects} ' "$1" "$1"; }
equal "a connection is kept for the next request" "1 0 " "$(connections http://web/echo)"
equal "but not after /cut/afterwards" "1 1 " "$(connections http://web/cut/afterwards)"
# Two requests written on one connection, by something that never sends again.
twice() {
  { printf 'GET /cut/reused?id=%s HTTP/1.1\r\nHost: web\r\n\r\n' "$1"; sleep 1
    printf 'GET /cut/reused?id=%s HTTP/1.1\r\nHost: web\r\n\r\n' "$1"; sleep 1; } |
    timeout 5 nc web 80 | grep -c '^HTTP/1.1 200'
}
equal "/cut/reused answers only the first request of a connection" 1 "$(twice "$id-reused")"
equal "though both arrived" 2 "$(get "http://web/seen/$id-reused")"
# curl does send again when a kept connection dies: /cut/reused catches it.
get -o /dev/null -o /dev/null "http://web/cut/reused?id=$id-again" "http://web/cut/reused?id=$id-again"
equal "a client that sends again on its own is counted" 3 "$(get "http://web/seen/$id-again")"

# As a person's route: each hop with its known host key, and no way around one.
mkdir -p -m 700 /root/.ssh
install -m 600 /keys/id_ed25519 /root/.ssh/id_ed25519
cat > /root/.ssh/config <<'CONFIG'
Host *
  User spelaion
  UserKnownHostsFile /keys/known_hosts
  StrictHostKeyChecking yes
  BatchMode yes
  ExitOnForwardFailure yes
  LogLevel ERROR
Host bastion2
  ProxyJump bastion1
CONFIG
ssh -f -N -L 127.0.0.1:8080:inside:80 -L 127.0.0.1:8443:inside:443 bastion2
equal "inside, through two bastions" inside "$(get --connect-to inside:80:127.0.0.1:8080 \
  http://inside/echo | jq -r .host)"
equal "inside, HTTPS and HTTP/2 through two bastions" HTTP/2.0 "$(get --http2 \
  --connect-to inside:443:127.0.0.1:8443 https://inside/echo | jq -r .protocol)"
# A name that does not resolve may also time out (Docker asks the machine's own DNS).
[ "$(code --max-time 3 http://inside/echo)" != 0 ] || fail "inside is reachable directly"
ok "inside is not reachable directly"
# The status line inside answers with, asked from that bastion. By what comes back and not by
# ssh's exit code, which does not tell a refused forward from one that ended.
asked_from() {
  printf 'GET /echo HTTP/1.1\r\nHost: inside\r\nConnection: close\r\n\r\n' |
    timeout 5 ssh -W inside:80 "$1" 2> /dev/null | head -n 1 | tr -d '\r'
}
equal "inside answers bastion2" "HTTP/1.1 200 OK" "$(asked_from bastion2)"
equal "inside is not reachable from bastion1" "" "$(asked_from bastion1)"
equal "bastion2 shows who it is through bastion1" SSH-2.0 \
  "$(timeout 5 ssh -W bastion2:22 bastion1 2> /dev/null < /dev/null | head -c 7)"
equal "bastion2 is not reachable directly" "" "$(timeout 3 nc bastion2 22 2> /dev/null < /dev/null | head -c 7)"

echo "Every check passed."
