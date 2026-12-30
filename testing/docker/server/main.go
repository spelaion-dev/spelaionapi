// The HTTP server of the test environment. It misbehaves on request: slow, cut and redirected
// responses, each at a path of its own (testing/docker/README.md lists them). Only what answers
// GraphQL (graphql.go) is not of the standard library.
//
// A request with `?id=NAME` is counted under that name when it arrives, before anything is
// answered, and `/seen/NAME` says how many arrived: that is how a test proves that a request was
// sent once.
package main

import (
	"bytes"
	"context"
	"crypto/sha256"
	"crypto/tls"
	"crypto/x509"
	"embed"
	"encoding/hex"
	"encoding/json"
	"fmt"
	"io"
	"log"
	"net"
	"net/http"
	"os"
	"strconv"
	"sync"
	"sync/atomic"
	"time"
)

//go:embed sample
var samples embed.FS

var ports = []string{":7", ":80", ":443", ":8443", ":9443"}

func main() {
	if len(os.Args) > 1 && os.Args[1] == "health" {
		for _, port := range ports {
			conn, err := net.DialTimeout("tcp", "127.0.0.1"+port, time.Second)
			if err != nil {
				log.Fatal(err)
			}
			conn.Close()
		}
		return
	}

	certificate, err := tls.LoadX509KeyPair("/keys/server.pem", "/keys/server-key.pem")
	if err != nil {
		log.Fatal(err)
	}
	authority, err := os.ReadFile("/keys/ca.pem")
	if err != nil {
		log.Fatal(err)
	}
	clients := x509.NewCertPool()
	if !clients.AppendCertsFromPEM(authority) {
		log.Fatal("/keys/ca.pem has no certificate")
	}
	settings := func(auth tls.ClientAuthType) *tls.Config {
		return &tls.Config{
			Certificates: []tls.Certificate{certificate},
			ClientAuth:   auth,
			ClientCAs:    clients,
		}
	}

	handler := counted(routes())
	failed := make(chan error)
	go func() { failed <- silent(":7") }()
	go func() { failed <- serve(":80", handler, false, nil) }()
	go func() { failed <- serve(":443", handler, true, settings(tls.NoClientCert)) }()
	go func() { failed <- serve(":8443", handler, false, settings(tls.NoClientCert)) }()
	go func() { failed <- serve(":9443", handler, true, settings(tls.RequireAndVerifyClientCert)) }()
	log.Fatal(<-failed)
}

type connectionKey struct{}

// arrival is the connection requests come by, and how many have come by it.
type arrival struct {
	conn     net.Conn
	requests atomic.Int64
}

func arrivalOf(r *http.Request) *arrival {
	return r.Context().Value(connectionKey{}).(*arrival)
}

// connection is the TCP connection a request came by, to close it under the HTTP server.
func connection(r *http.Request) net.Conn {
	conn := arrivalOf(r).conn
	if secure, ok := conn.(*tls.Conn); ok {
		return secure.NetConn()
	}
	return conn
}

func serve(address string, handler http.Handler, http2 bool, config *tls.Config) error {
	protocols := new(http.Protocols)
	protocols.SetHTTP1(true)
	protocols.SetHTTP2(http2)
	server := &http.Server{
		Addr:      address,
		Handler:   handler,
		Protocols: protocols,
		TLSConfig: config,
		ConnContext: func(ctx context.Context, conn net.Conn) context.Context {
			return context.WithValue(ctx, connectionKey{}, &arrival{conn: conn})
		},
	}
	if config == nil {
		return server.ListenAndServe()
	}
	return server.ListenAndServeTLS("", "")
}

// silent accepts connections, reads what comes and never answers: a TLS handshake or a response
// that never arrives.
func silent(address string) error {
	listener, err := net.Listen("tcp", address)
	if err != nil {
		return err
	}
	for {
		conn, err := listener.Accept()
		if err != nil {
			return err
		}
		go func() {
			defer conn.Close()
			io.Copy(io.Discard, conn)
		}()
	}
}

var (
	seenLock sync.Mutex
	seen     = map[string]int{}
)

func counted(next http.Handler) http.Handler {
	return http.HandlerFunc(func(w http.ResponseWriter, r *http.Request) {
		arrivalOf(r).requests.Add(1)
		if id := r.URL.Query().Get("id"); id != "" {
			seenLock.Lock()
			seen[id]++
			seenLock.Unlock()
		}
		next.ServeHTTP(w, r)
	})
}

func routes() http.Handler {
	mux := http.NewServeMux()
	mux.HandleFunc("/echo", echo)
	mux.HandleFunc("/seen/{id}", func(w http.ResponseWriter, r *http.Request) {
		seenLock.Lock()
		defer seenLock.Unlock()
		fmt.Fprintln(w, seen[r.PathValue("id")])
	})
	mux.HandleFunc("/redirect/{status}", redirect)
	mux.HandleFunc("/compressed/{encoding}", compressed)
	mux.HandleFunc("/graphql", graphQL())
	mux.HandleFunc("/lines/{bytes}", func(w http.ResponseWriter, r *http.Request) {
		size, ok := number(w, r.PathValue("bytes"))
		if !ok {
			return
		}
		w.Header().Set("Content-Type", "text/plain; charset=utf-8")
		w.Header().Set("Content-Length", strconv.FormatInt(size, 10))
		writeLines(w, size)
	})

	mux.HandleFunc("/slow/headers", func(w http.ResponseWriter, r *http.Request) {
		if pause, ok := pauseOf(w, r); ok && wait(r, pause) {
			fmt.Fprintln(w, "late")
		}
	})
	mux.HandleFunc("/slow/body", func(w http.ResponseWriter, r *http.Request) {
		pause, ok := pauseOf(w, r)
		if !ok {
			return
		}
		w.Header().Set("Content-Type", "text/plain; charset=utf-8")
		for part := 1; part <= 5; part++ {
			if part > 1 && !wait(r, pause) {
				return
			}
			fmt.Fprintf(w, "part %d\n", part)
			flush(w)
		}
	})

	// The connection dies with the request received and nothing answered.
	mux.HandleFunc("/cut/connection", func(w http.ResponseWriter, r *http.Request) {
		io.Copy(io.Discard, r.Body)
		connection(r).Close()
	})
	// The same for this request only: HTTP/2 resets its stream and keeps the connection.
	// HTTP/1.1 has no streams, so its connection closes.
	mux.HandleFunc("/cut/stream", func(w http.ResponseWriter, r *http.Request) {
		io.Copy(io.Discard, r.Body)
		panic(http.ErrAbortHandler)
	})
	// Half of a body whose length was announced, and of one whose length was not.
	mux.HandleFunc("/cut/body", func(w http.ResponseWriter, r *http.Request) {
		w.Header().Set("Content-Length", "3200")
		cutBody(w)
	})
	mux.HandleFunc("/cut/chunked", func(w http.ResponseWriter, r *http.Request) {
		cutBody(w)
	})
	// A whole response that does not say the connection will close, and then it closes. A client
	// that watches its idle connections sees it and opens another.
	mux.HandleFunc("/cut/afterwards", func(w http.ResponseWriter, r *http.Request) {
		conn := connection(r)
		time.AfterFunc(200*time.Millisecond, func() { conn.Close() })
		fmt.Fprintln(w, "whole")
	})
	// The first request of a connection is answered. Any later one, whatever the path of those
	// before it, arrives and the connection dies: what a client sees when its pool gives it a
	// dead connection, but every time.
	mux.HandleFunc("/cut/reused", func(w http.ResponseWriter, r *http.Request) {
		io.Copy(io.Discard, r.Body)
		if arrivalOf(r).requests.Load() > 1 {
			connection(r).Close()
			return
		}
		fmt.Fprintln(w, "whole")
	})
	return mux
}

func cutBody(w http.ResponseWriter) {
	w.Header().Set("Content-Type", "text/plain; charset=utf-8")
	writeLines(w, 1600)
	flush(w)
	panic(http.ErrAbortHandler)
}

// echoed is the longest body /echo gives back.
const echoed = 64 * 1024

// echo answers with what arrived. The body is never whole in memory: an upload of any size must
// not take the server down.
func echo(w http.ResponseWriter, r *http.Request) {
	digest := sha256.New()
	var start bytes.Buffer
	size, err := io.Copy(digest, io.TeeReader(io.LimitReader(r.Body, echoed), &start))
	if err == nil {
		var rest int64
		rest, err = io.Copy(digest, r.Body)
		size += rest
	}
	if err != nil {
		http.Error(w, err.Error(), http.StatusBadRequest)
		return
	}
	answer := map[string]any{
		"method":      r.Method,
		"url":         r.RequestURI,
		"protocol":    r.Proto,
		"host":        r.Host,
		"headers":     r.Header,
		"body_bytes":  size,
		"body_sha256": hex.EncodeToString(digest.Sum(nil)),
	}
	if size <= echoed {
		answer["body"] = start.String()
	}
	if r.TLS != nil {
		answer["tls"] = tls.VersionName(r.TLS.Version)
		if len(r.TLS.PeerCertificates) > 0 {
			answer["client_certificate"] = r.TLS.PeerCertificates[0].Subject.CommonName
		}
	}
	w.Header().Set("Content-Type", "application/json")
	json.NewEncoder(w).Encode(answer)
}

func redirect(w http.ResponseWriter, r *http.Request) {
	status, err := strconv.Atoi(r.PathValue("status"))
	to := r.URL.Query().Get("to")
	if err != nil || status < 300 || status > 399 || to == "" {
		http.Error(w, "use /redirect/<300-399>?to=<address>", http.StatusBadRequest)
		return
	}
	// By hand: http.Redirect would rewrite a relative address.
	w.Header().Set("Location", to)
	w.WriteHeader(status)
}

func compressed(w http.ResponseWriter, r *http.Request) {
	encoding := r.PathValue("encoding")
	body, err := samples.ReadFile("sample/" + encoding)
	if err != nil {
		http.Error(w, "use identity, gzip, br or zstd", http.StatusNotFound)
		return
	}
	w.Header().Set("Content-Type", "application/json")
	if encoding != "identity" {
		w.Header().Set("Content-Encoding", encoding)
	}
	w.Header().Set("Content-Length", strconv.Itoa(len(body)))
	w.Write(body)
}

// writeLines writes that many bytes of numbered lines, 16 bytes each with their line feed: what
// is at any offset is known without the rest.
func writeLines(w io.Writer, size int64) {
	block := make([]byte, 0, 64*1024)
	for line := int64(0); size > 0; {
		block = block[:0]
		for len(block) < cap(block) {
			block = fmt.Appendf(block, "%015d\n", line)
			line++
		}
		if int64(len(block)) > size {
			block = block[:size]
		}
		if _, err := w.Write(block); err != nil {
			return
		}
		size -= int64(len(block))
	}
}

func number(w http.ResponseWriter, text string) (int64, bool) {
	value, err := strconv.ParseInt(text, 10, 64)
	if err != nil || value < 0 {
		http.Error(w, fmt.Sprintf("%q is not a number", text), http.StatusBadRequest)
		return 0, false
	}
	return value, true
}

func pauseOf(w http.ResponseWriter, r *http.Request) (time.Duration, bool) {
	text := r.URL.Query().Get("ms")
	if text == "" {
		text = "1000"
	}
	value, ok := number(w, text)
	return time.Duration(value) * time.Millisecond, ok
}

// wait returns false if the client left first.
func wait(r *http.Request, pause time.Duration) bool {
	select {
	case <-time.After(pause):
		return true
	case <-r.Context().Done():
		return false
	}
}

func flush(w http.ResponseWriter) {
	if err := http.NewResponseController(w).Flush(); err != nil {
		panic(http.ErrAbortHandler)
	}
}
