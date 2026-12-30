#!/bin/sh
# Generates the test certificates and SSH keys into ./keys. Run by the `keys` service of
# compose.yaml on every `up` (inside the container, where this folder is /work); it makes only
# what is missing, and the certificates again a month before they expire.
#
# Test values, not secrets: ./keys is ignored by git, and no private key is ever committed.
#   ca.pem, ca-key.pem            the authority that signs the ones below; no system trusts it
#   server.pem, server-key.pem    every server's, for localhost, 127.0.0.1, ::1 and their names
#   client.pem, client-key.pem    what web's port for client certificates accepts
#   client.pfx, client-locked.pem the same with a password, "hunter2": both, and the key alone
#   id_ed25519                    the key of the user "spelaion" on both bastions
#   authorized_keys               its public half
#   hostkeys/<bastion>/           each bastion's host key
#   known_hosts                   those host keys, under the names a client reaches them by
set -eu
umask 022
mkdir -p /work/keys
cd /work/keys

current() { openssl x509 -checkend 2592000 -noout -in "$1" > /dev/null 2>&1; }

if ! current ca.pem || [ ! -f ca-key.pem ]; then
  openssl req -x509 -newkey ec -pkeyopt ec_paramgen_curve:P-256 -nodes -days 3650 \
    -subj "/CN=SpelaionAPI test CA" -addext basicConstraints=critical,CA:TRUE \
    -addext keyUsage=critical,keyCertSign,cRLSign \
    -keyout ca-key.pem -out ca.pem 2> /dev/null
  rm -f server.pem client.pem
fi

certificate() { # name, common name, extended key usage, subjectAltName
  if current "$1.pem" && [ -f "$1-key.pem" ]; then return 0; fi
  openssl req -new -newkey ec -pkeyopt ec_paramgen_curve:P-256 -nodes \
    -subj "/CN=$2" -keyout "$1-key.pem" -out /tmp/request.pem 2> /dev/null
  printf '%s\n' "basicConstraints=critical,CA:FALSE" "keyUsage=critical,digitalSignature" \
    "extendedKeyUsage=$3" "subjectAltName=$4" > /tmp/extensions
  # 800 days: Apple's systems refuse a server certificate valid for more than 825.
  openssl x509 -req -in /tmp/request.pem -CA ca.pem -CAkey ca-key.pem -days 800 \
    -extfile /tmp/extensions -out "$1.pem" 2> /dev/null
  rm -f "$1.pfx" "$1-locked.pem"
}
certificate server "SpelaionAPI test server" serverAuth \
  "DNS:localhost,IP:127.0.0.1,IP:::1,DNS:web,DNS:other,DNS:inside"
certificate client "SpelaionAPI test client" clientAuth "email:client@example.test"
[ -f client.pfx ] || openssl pkcs12 -export -in client.pem -inkey client-key.pem \
  -passout pass:hunter2 -out client.pfx
[ -f client-locked.pem ] || openssl pkcs8 -topk8 -in client-key.pem \
  -passout pass:hunter2 -out client-locked.pem

[ -f id_ed25519 ] || ssh-keygen -q -t ed25519 -N "" -C spelaion-test -f id_ed25519
cp id_ed25519.pub authorized_keys

for bastion in bastion1 bastion2; do
  mkdir -p "hostkeys/$bastion"
  key="hostkeys/$bastion/ssh_host_ed25519_key"
  [ -f "$key" ] || ssh-keygen -q -t ed25519 -N "" -C "$bastion" -f "$key"
done
{
  echo "[127.0.0.1]:24421 $(cut -d' ' -f1,2 hostkeys/bastion1/ssh_host_ed25519_key.pub)"
  echo "bastion1 $(cut -d' ' -f1,2 hostkeys/bastion1/ssh_host_ed25519_key.pub)"
  echo "bastion2 $(cut -d' ' -f1,2 hostkeys/bastion2/ssh_host_ed25519_key.pub)"
} > known_hosts

# The tests read them as another user (on Linux, root made them).
chmod -R a+rX .
