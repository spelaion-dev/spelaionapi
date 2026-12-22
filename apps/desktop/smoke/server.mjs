// The server the smoke test sends to: a short answer that says what arrived, a body of 100 MB,
// and an answer that never ends. It counts what each path was asked.
import { once } from "node:events";
import { createServer } from "node:http";
import { pipeline } from "node:stream/promises";

/** The big body's lines, and what only its last one has. */
export const LINES = 1_250_000;
export const NEEDLE = "the last one";

/** Line `at`, counted from 1. Together they are a little over 100 MB. */
function line(at) {
  const note = at === LINES ? NEEDLE : "written by the smoke test";
  return `{"id": ${String(at).padStart(7, "0")}, "name": "user ${at}", "note": "${note}, ${"·".repeat(8)}"}\n`;
}

function* lines() {
  for (let from = 1; from <= LINES; from += 10_000) {
    yield Array.from({ length: Math.min(10_000, LINES + 1 - from) }, (_, at) => line(from + at)).join("");
  }
}

export async function serve() {
  const asked = new Map();
  /** Answers cut by who asked before they ended. */
  let cut = 0;
  const server = createServer(async (request, response) => {
    asked.set(request.url, (asked.get(request.url) ?? 0) + 1);
    response.on("close", () => (cut += response.writableEnded ? 0 : 1));
    const body = [];
    for await (const piece of request) body.push(piece);
    switch (request.url) {
      case "/big":
        response.setHeader("content-type", "application/x-ndjson");
        // Whoever asked may leave before its end.
        await pipeline(lines, response).catch(() => {});
        return;
      case "/endless":
        response.write("it goes on");
        return;
      default:
        response.setHeader("content-type", "application/json");
        response.end(JSON.stringify({ method: request.method, type: request.headers["content-type"] ?? null, body: Buffer.concat(body).toString() }, null, 2));
    }
  });
  server.listen(0, "127.0.0.1");
  await once(server, "listening");
  return {
    address: `http://127.0.0.1:${server.address().port}`,
    asked: (path) => asked.get(path) ?? 0,
    cut: () => cut,
    close: () => {
      server.closeAllConnections();
      server.close();
    },
  };
}
