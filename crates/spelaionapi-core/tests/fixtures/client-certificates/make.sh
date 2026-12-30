#!/bin/sh
# Makes the client certificates of this folder again, with OpenSSL 3.2 or later and its legacy
# provider: one file for each way of locking a key that people have. In Git Bash, with
# MSYS_NO_PATHCONV=1.
#
# Test values, not secrets: they are made for these tests, nothing outside them accepts this
# authority, and every password is "hunter2".
#   ca.pem              the authority that a test's server accepts clients of
#   client.pem          the certificate, and the one that signs it, which `ca.pem` signs
#   NAME.pfx            the certificate, its key and the two that sign it
#   NAME.key.pem        its key alone
#   rsa-BITS.p8         a large key, in DER and with no password
# `windows.pfx` is made by `make-windows.ps1`.
set -eu
cd "$(dirname "$0")"
work=$(mktemp -d ./work.XXXXXX)
trap 'rm -rf "$work"' EXIT

key() { openssl genpkey -algorithm EC -pkeyopt ec_paramgen_curve:P-256 -out "$work/$1.key"; }
signed() { # name, common name, extensions, who signs it
  key "$1"
  openssl req -new -key "$work/$1.key" -subj "/CN=$2" -out "$work/$1.csr"
  printf '%b' "$3" > "$work/$1.ext"
  openssl x509 -req -in "$work/$1.csr" -CA "$4" -CAkey "$5" -days 36500 \
    -extfile "$work/$1.ext" -out "$work/$1.pem"
}
signs="basicConstraints=critical,CA:TRUE\nkeyUsage=critical,keyCertSign,cRLSign\n"
key ca
openssl req -x509 -key "$work/ca.key" -days 36500 -subj "/CN=SpelaionAPI fixtures' CA" \
  -addext basicConstraints=critical,CA:TRUE -addext keyUsage=critical,keyCertSign,cRLSign \
  -out ca.pem
signed middle "SpelaionAPI fixtures' issuer" "$signs" ca.pem "$work/ca.key"
signed client "SpelaionAPI fixtures' client" \
  "basicConstraints=critical,CA:FALSE\nkeyUsage=critical,digitalSignature\nextendedKeyUsage=clientAuth\n" \
  "$work/middle.pem" "$work/middle.key"
cat "$work/client.pem" "$work/middle.pem" > client.pem
cat "$work/middle.pem" ca.pem > "$work/signers.pem"

pfx() { # name, and how it is locked
  name=$1
  shift
  openssl pkcs12 -export -in "$work/client.pem" -inkey "$work/client.key" \
    -certfile "$work/signers.pem" -name client -out "$name.pfx" "$@"
}
locked="-passout pass:hunter2"
# What OpenSSL 3, Java and Windows write now.
pfx aes-256 $locked
pfx no-password -passout pass:
# With nothing in it that tells a wrong password.
pfx no-mac $locked -nomac
# What OpenSSL 1, Java 8 and Windows wrote, and still write for the ones before them.
pfx rc2-40 $locked -legacy
pfx 3des $locked -legacy -descert
# Not read.
pfx rc2-128 $locked -legacy -certpbe PBE-SHA1-RC2-128 -keypbe PBE-SHA1-RC2-128
pfx rounds $locked -iter 5000000

pem() { # name, and how it is locked
  name=$1
  shift
  openssl "$@" -in "$work/client.key" -passout pass:hunter2 -out "$name.key.pem"
}
pem aes-256 pkcs8 -topk8 -v2 aes-256-cbc
pem scrypt pkcs8 -topk8 -scrypt
# As `openssl pkcs12 -in x.pfx -out x.pem` of OpenSSL 1 writes it.
pem 3des pkcs8 -topk8 -v2 des3 -v2prf hmacWithSHA1
# Before PKCS#8, with `DEK-Info`.
pem old-aes-256 ec -aes256
pem old-3des ec -des3
# One that is not the certificate's: that is told once it was opened.
openssl genrsa -out "$work/rsa.key" 2048
openssl rsa -traditional -in "$work/rsa.key" -aes128 -passout pass:hunter2 -out another-rsa.key.pem
# Not read.
pem pbe-3des pkcs8 -topk8 -v1 PBE-SHA1-3DES
pem rounds pkcs8 -topk8 -v2 aes-256-cbc -iter 5000000
# The largest that is read, and one that is not. It takes some minutes.
for bits in 8192 16384; do
  openssl genrsa "$bits" | openssl pkcs8 -topk8 -nocrypt -outform DER -out "rsa-$bits.p8"
done
