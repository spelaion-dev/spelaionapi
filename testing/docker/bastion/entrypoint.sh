#!/bin/sh
# Starts sshd with the host key HOSTKEY names. The key gets a private copy: sshd refuses the
# permissions a mounted file has (on Windows, 0777).
set -eu
install -m 600 "/keys/hostkeys/${HOSTKEY:?names a bastion in ./keys/hostkeys}/ssh_host_ed25519_key" \
  /etc/ssh/ssh_host_ed25519_key
exec /usr/sbin/sshd -D -e -f /etc/spelaion/sshd_config
