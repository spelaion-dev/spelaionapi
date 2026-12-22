# curl with HTTP/2, brotli and zstd, and OpenSSH's client: what check.sh tries the servers with.
FROM alpine:3.22
RUN apk add --no-cache curl jq openssh-client-default
COPY check.sh /check.sh
CMD ["/bin/sh", "/check.sh"]
