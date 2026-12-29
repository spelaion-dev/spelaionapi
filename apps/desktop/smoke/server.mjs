// The server the smoke test sends to: a short answer that says what arrived, or how much, a body of 100 MB, an
// answer that never ends, a language model's, one event at a time, and one of each kind that is
// shown in its own way. It counts what each path was asked.
import { once } from "node:events";
import { createServer } from "node:http";
import { connect, createServer as listen } from "node:net";
import { pipeline } from "node:stream/promises";
import { setTimeout as sleep } from "node:timers/promises";
import { crc32, deflateSync } from "node:zlib";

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

/** What a shop has to send. */
const ORDERS = {
  orders: [
    { id: 1001, customer: { name: "Ana Prado", city: "Lugo" }, total: 24.5, paid: true, lines: [{ product: "Tea", units: 2 }] },
    { id: 1002, customer: { name: "Luis Vega", city: "Cádiz" }, total: 8, paid: false, lines: [{ product: "Bread", units: 1 }] },
    { id: 1003, customer: { name: "Marta Gil", city: "Lugo" }, total: 61.2, paid: true, lines: [{ product: "Honey", units: 3 }, { product: "Tea", units: 1 }] },
  ],
  next: null,
};

/** A long list, whose objects do not have the same fields. */
export const MANY = 100_000;
const many = () => JSON.stringify(Array.from({ length: MANY }, (_, at) => ({ id: at, name: `user ${at}`, [`field ${at % 300}`]: at % 97, ...(at % 2 ? { in: { x: null } } : {}) })));

/** The picture's size. */
export const PICTURE = { width: 160, height: 100 };

/** A PNG with a color that goes from corner to corner. */
function picture() {
  const chunk = (type, data) => {
    const named = Buffer.concat([Buffer.from(type), data]);
    const [length, check] = [Buffer.alloc(4), Buffer.alloc(4)];
    length.writeUInt32BE(data.length);
    check.writeUInt32BE(crc32(named));
    return Buffer.concat([length, named, check]);
  };
  const { width, height } = PICTURE;
  const head = Buffer.alloc(13);
  head.writeUInt32BE(width, 0);
  head.writeUInt32BE(height, 4);
  head.set([8, 2], 8);
  // Each row starts with the filter it is written with: none.
  const row = (y) => [0, ...Array.from({ length: width }, (_, x) => [x, 2 * y, 200]).flat()];
  const rows = Buffer.from(Array.from({ length: height }, (_, y) => row(y)).flat());
  return Buffer.concat([Buffer.from("\x89PNG\r\n\x1a\n", "latin1"), chunk("IHDR", head), chunk("IDAT", deflateSync(rows)), chunk("IEND", Buffer.alloc(0))]);
}

/** How often `/events` sends one. */
const EVERY_MS = 400;
/** What a language model says there, in as many pieces. */
export const WORDS = ["Caves form ", "when water ", "slowly dissolves ", "the limestone."];

const said = (name, data) => `event: ${name}\ndata: ${JSON.stringify({ type: name, ...data })}\n\n`;
const SAID = [
  said("message_start", { message: { role: "assistant" } }),
  said("content_block_start", { index: 0, content_block: { type: "text", text: "" } }),
  ...WORDS.map((text) => said("content_block_delta", { index: 0, delta: { type: "text_delta", text } })),
];
/** How many events those are. */
export const EVENTS = SAID.length;

export async function serve() {
  const asked = new Map();
  /** Answers cut by who asked before they ended. */
  let cut = 0;
  const server = createServer(async (request, response) => {
    const [path] = request.url.split("?");
    asked.set(path, (asked.get(path) ?? 0) + 1);
    response.on("close", () => (cut += response.writableEnded ? 0 : 1));
    const body = [];
    if (path === "/count") {
      // What is too big to be kept.
      let bytes = 0;
      for await (const piece of request) bytes += piece.length;
      response.end(`${bytes} bytes`);
      return;
    }
    for await (const piece of request) body.push(piece);
    switch (path) {
      case "/big":
        response.setHeader("content-type", "text/x-log");
        // Whoever asked may leave before its end.
        await pipeline(lines, response).catch(() => {});
        return;
      case "/endless":
        response.write("it goes on");
        return;
      case "/events":
        response.setHeader("content-type", "text/event-stream");
        for (const data of SAID) {
          response.write(data);
          await sleep(EVERY_MS);
          if (response.destroyed) return;
        }
        // It goes on, and says nothing more.
        return;
      case "/picture":
        // What it says it is does not count.
        response.setHeader("content-type", "text/html");
        response.end(picture());
        return;
      case "/page":
        response.setHeader("content-type", "text/html");
        response.end("<!doctype html><script>document.title = 'run'</script><h1 class='run'>Hello</h1>");
        return;
      case "/login":
        response.writeHead(302, { location: "/home?code=1", "set-cookie": "sid=minted; Path=/; HttpOnly" });
        response.end();
        return;
      case "/away":
        // The same one by another name, which is another server for who asks.
        response.writeHead(302, { location: `http://localhost:${server.address().port}/there` });
        response.end();
        return;
      case "/orders":
        response.setHeader("content-type", "application/json");
        response.end(JSON.stringify(ORDERS));
        return;
      case "/many":
        response.setHeader("content-type", "application/json");
        response.end(many());
        return;
      case "/orders.csv":
        response.setHeader("content-type", "text/csv; charset=utf-8");
        response.end('order;city;total\n1001;Lugo;24.5\n1002;"Cádiz; the port";8\n1003;Lugo;61.2;late\n');
        return;
      case "/feed":
        response.setHeader("content-type", "application/xml");
        response.end('<feed xmlns:m="urn:media"><entry id="a1"><title>Tea &amp; cake</title><m:thumb url="/tea.png"/></entry><entry id="b2"><title>Bread</title><m:thumb url="/bread.png"/></entry></feed>');
        return;
      case "/broken":
        response.setHeader("content-type", "application/json");
        response.end('{"a": ');
        return;
      default:
        response.setHeader("content-type", "application/json");
        response.end(JSON.stringify({ method: request.method, url: request.url, headers: request.rawHeaders, body: Buffer.concat(body).toString() }));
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

/** A SOCKS5 proxy that lets in who has `password`. Every name is the server of `address`: it says
 *  which ones it was asked for. */
export async function proxyTo(address, password) {
  const names = [];
  const to = new URL(address);
  const proxy = listen(async (client) => {
    client.on("error", () => {});
    let rest = Buffer.alloc(0);
    const pieces = client[Symbol.asyncIterator]();
    const take = async (length) => {
      while (rest.length < length) {
        const { value, done } = await pieces.next();
        if (done) throw new Error("it left");
        rest = Buffer.concat([rest, value]);
      }
      const taken = rest.subarray(0, length);
      rest = rest.subarray(length);
      return taken;
    };
    const words = async () => (await take((await take(1))[0])).toString();
    try {
      await take(1);
      await words();
      client.write(Buffer.from([5, 2]));
      await take(1);
      await words();
      const isRight = (await words()) === password;
      client.write(Buffer.from([1, isRight ? 0 : 1]));
      if (!isRight) return void client.end();
      // A name, and never an address: this side did not look it up.
      const [, , , kind] = await take(4);
      if (kind !== 3) return void client.end();
      names.push(await words());
      await take(2);
      const server = connect(to.port, to.hostname);
      server.on("error", () => client.destroy());
      server.on("data", (piece) => client.write(piece));
      server.on("close", () => client.end());
      client.write(Buffer.from([5, 0, 0, 1, 0, 0, 0, 0, 0, 0]));
      server.write(rest);
      for (let next = await pieces.next(); !next.done; next = await pieces.next()) server.write(next.value);
      server.end();
    } catch {
      client.destroy();
    }
  });
  proxy.listen(0, "127.0.0.1");
  await once(proxy, "listening");
  return { port: proxy.address().port, names, close: () => proxy.close() };
}
