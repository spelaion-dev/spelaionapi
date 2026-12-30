# The HTTP server of the test environment (main.go says what it answers).
FROM golang:1.25-alpine AS build
RUN apk add --no-cache brotli zstd
WORKDIR /src
COPY go.mod go.sum *.go ./
# The same document as it is and in each encoding, made by the reference tools and not by the
# server: a client's decoder is checked against them.
RUN mkdir sample \
 && { echo '['; seq 1 2000 | sed 's/.*/  {"id": &, "name": "item &", "text": "añb→c"},/'; \
      echo '  {"id": 2001, "name": "last"}'; echo ']'; } > sample/identity \
 && gzip -9 -n -c sample/identity > sample/gzip \
 && brotli -c sample/identity > sample/br \
 && zstd -q -c sample/identity > sample/zstd \
 && CGO_ENABLED=0 go build -trimpath -o /server .

FROM scratch
COPY --from=build /server /server
EXPOSE 7 80 443 8443 9443
CMD ["/server"]
