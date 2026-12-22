# A bastion: OpenSSH with keys only and no shell, that only forwards (direct-tcpip). A small
# version of SpelaionSSH's (testing/docker/server, b88bf08). The `keys` service also uses it,
# for ssh-keygen and openssl.
FROM alpine:3.22
RUN apk add --no-cache openssh-server openssh-keygen openssl \
 && adduser -D -s /bin/sh spelaion \
 # No password, but not locked either: sshd refuses a locked account's keys.
 && sed -i 's/^spelaion:!/spelaion:*/' /etc/shadow \
 # No host key in the image: each bastion gets its own from ./keys (gen-keys.sh).
 && rm -f /etc/ssh/ssh_host_*
COPY sshd_config entrypoint.sh /etc/spelaion/
EXPOSE 22
CMD ["/bin/sh", "/etc/spelaion/entrypoint.sh"]
