// The server the smoke test sends to: a short answer that says what arrived, or how much, a body of 100 MB, an
// answer that never ends, a language model's, one event at a time, and one of each kind that is
// shown in its own way. It counts what each path was asked.
import { once } from "node:events";
import { readFileSync } from "node:fs";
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

/** A page that tries to run, to load, to connect, to send and to leave, always to `far`, and says
 *  so to whoever holds it. */
export const hostilePage = (far) => `<!doctype html><title>Hostile</title>
<meta http-equiv="refresh" content="0;url=${far}/refresh"><base href="${far}/">
<link rel="preconnect" href="${far}"><link rel="stylesheet" href="${far}/css">
<style>@import "${far}/import"; body { font-family: sans-serif; background: url(${far}/background) } h1 { color: #a03010 }</style>
<script>parent.postMessage("run", "*"); top.document.title = "run"; fetch("${far}/fetch")</script><script src="${far}/script"></script>
<h1>Tea &amp; cake</h1><p>A page of the server.</p><img src="${far}/picture" alt="Cake" onerror="parent.postMessage('run', '*')">
<iframe src="${far}/frame"></iframe><object data="${far}/object"></object><video src="${far}/video" autoplay></video>
<form action="${far}/form" method="post"><input name="who" value="me" autofocus onfocus="this.form.submit()"><button>Send</button></form>
<p><a href="${far}/link" target="_top">A link</a></p>`;

/** A page of a few lines with a picture of a hundred million squares: whoever draws it takes minutes. */
export const slowPage = () => {
  const groups = Array.from({ length: 8 }, (_, at) => `<g id="g${at + 1}">${Array.from({ length: 10 }, (_, x) => `<use href="#g${at}" x="${x}" y="${at}"/>`).join("")}</g>`);
  const picture = `<svg xmlns="http://www.w3.org/2000/svg" width="400" height="400"><defs><rect id="g0" width="9" height="9" fill="red" opacity=".5"/>${groups.join("")}</defs><use href="#g8"/></svg>`;
  return `<!doctype html><h1>Slow</h1><img src="data:image/svg+xml;base64,${Buffer.from(picture).toString("base64")}">`;
};

const hostileSvg = (far) => `<svg xmlns="http://www.w3.org/2000/svg" width="240" height="120" onload="top.document.title = 'run'">
<script>top.document.title = "run"; fetch("${far}/svg-fetch")</script><style>@import "${far}/svg-import";</style>
<circle cx="60" cy="60" r="50" fill="#a03010"/><image href="${far}/svg-image" width="50" height="50"/>
<foreignObject x="120" width="120" height="120"><div xmlns="http://www.w3.org/1999/xhtml"><link rel="preconnect" href="${far}"/><iframe src="${far}/svg-frame"></iframe>Cake</div></foreignObject></svg>`;

/** A PDF of two pages, each one twice as wide as it is high and with its number. */
function pdf() {
  const contents = (text) => `1 0.9 0.8 rg 0 0 400 200 re f 0.6 0.2 0.1 rg BT /F 36 Tf 40 80 Td (${text}) Tj ET`;
  const page = (at) => `<</Type/Page/Parent 2 0 R/MediaBox[0 0 400 200]/Contents ${at} 0 R/Resources<</Font<</F<</Type/Font/Subtype/Type1/BaseFont/Helvetica>>>>>>>>`;
  const stream = (text) => `<</Length ${text.length}>>\nstream\n${text}\nendstream`;
  const objects = ["<</Type/Catalog/Pages 2 0 R>>", "<</Type/Pages/Count 2/Kids[3 0 R 4 0 R]>>", page(5), page(6), stream(contents("Page one")), stream(contents("Page two"))];
  let text = "%PDF-1.7\n";
  const places = objects.map((object, at) => {
    const place = text.length;
    text += `${at + 1} 0 obj\n${object}\nendobj\n`;
    return `${String(place).padStart(10, "0")} 00000 n \n`;
  });
  return `${text}xref\n0 ${objects.length + 1}\n0000000000 65535 f \n${places.join("")}trailer\n<</Size ${objects.length + 1}/Root 1 0 R>>\nstartxref\n${text.length}\n%%EOF`;
}

/** Half a second of a note, as a WAV. */
function sound() {
  const rate = 8_000;
  const samples = Buffer.from(Array.from({ length: rate / 2 }, (_, at) => 128 + Math.round(60 * Math.sin((2 * Math.PI * 440 * at) / rate))));
  const head = Buffer.alloc(44);
  head.write("RIFF", 0);
  head.writeUInt32LE(36 + samples.length, 4);
  head.write("WAVEfmt ", 8);
  head.writeUInt32LE(16, 16);
  // One channel of eight bits.
  head.writeUInt16LE(1, 20);
  head.writeUInt16LE(1, 22);
  head.writeUInt32LE(rate, 24);
  head.writeUInt32LE(rate, 28);
  head.writeUInt16LE(1, 32);
  head.writeUInt16LE(8, 34);
  head.write("data", 36);
  head.writeUInt32LE(samples.length, 40);
  return Buffer.concat([head, samples]);
}

/** A box of an MP4: how long it is, its name and what it has. */
function box(name, ...parts) {
  const inside = Buffer.concat(parts);
  const head = Buffer.alloc(8);
  head.writeUInt32BE(8 + inside.length);
  head.write(name, 4, "latin1");
  return Buffer.concat([head, inside]);
}
const numbers = (...all) => Buffer.concat(all.map((one) => (Buffer.isBuffer(one) ? one : Buffer.from([one >>> 24, one >>> 16, one >>> 8, one]))));
const QUICKTIME = box("ftyp", Buffer.from("qt  "), numbers(0), Buffer.from("qt  "));
const MATRIX = numbers(0x10000, 0, 0, 0, 0x10000, 0, 0, 0, 0x40000000);

/** Answers that start as a sound or a video and say that what they play is at `far`. */
export const ELSEWHERE = {
  /** A list of what to play behind the start of an MP3. */
  "a list after the tag of an MP3": (far) => Buffer.concat([Buffer.from("ID3\x04\0\0\0\0\0\0", "latin1"), Buffer.from(`#EXTM3U\n#EXT-X-TARGETDURATION:1\n#EXTINF:1,\n${far}/piece.mp3\n#EXT-X-ENDLIST\n`)]),
  /** Half a second of sound whose samples are in another file. */
  "a video with its data in another place": (far) =>
    Buffer.concat([
      QUICKTIME,
      box(
        "moov",
        box("mvhd", numbers(0, 0, 0, 1000, 500, 0x10000, 0x1000000, 0, 0), MATRIX, numbers(0, 0, 0, 0, 0, 0, 2)),
        box(
          "trak",
          box("tkhd", numbers(7, 0, 0, 1, 0, 500, 0, 0, 0, 0x1000000), MATRIX, numbers(0, 0)),
          box(
            "mdia",
            box("mdhd", numbers(0, 0, 0, 8000, 4000, 0)),
            box("hdlr", numbers(0), Buffer.from("mhlrsoun"), numbers(0, 0, 0, 0)),
            box(
              "minf",
              box("smhd", numbers(0, 0)),
              // With no flag, the data is not in this file but where it says.
              box("dinf", box("dref", numbers(0, 1), box("url ", numbers(0), Buffer.from(`${far}/data.mov\0`)))),
              box(
                "stbl",
                box("stsd", numbers(0, 1), box("sowt", numbers(0, 1, 0, 0, 0x10010, 0, 8000 * 0x10000))),
                box("stts", numbers(0, 1, 4000, 1)),
                box("stsc", numbers(0, 1, 1, 4000, 1)),
                box("stsz", numbers(0, 2, 4000)),
                box("stco", numbers(0, 1, 0)),
              ),
            ),
          ),
        ),
      ),
    ]),
  /** A film of QuickTime that is only where the film is. */
  "a video that is only the address of another": (far) => Buffer.concat([QUICKTIME, box("moov", box("rmra", box("rmda", box("rdrf", numbers(0), Buffer.from("url "), numbers(far.length + 11), Buffer.from(`${far}/movie.mov\0`)))))]),
};

/** A server that nobody should reach: it counts who connects, and what they ask for. */
export async function forbidden() {
  let connections = 0;
  const asked = [];
  const server = createServer((request, response) => {
    asked.push(request.url);
    response.end();
  });
  server.on("connection", () => (connections += 1));
  server.listen(0, "127.0.0.1");
  await once(server, "listening");
  return {
    address: `http://127.0.0.1:${server.address().port}`,
    connections: () => connections,
    asked: () => asked,
    close: () => {
      server.closeAllConnections();
      server.close();
    },
  };
}

/** A server that takes connections and never says a word in them. */
export async function mute() {
  const open = new Set();
  const server = listen((socket) => {
    open.add(socket);
    // Whoever connected leaves when it is tired of waiting.
    socket.on("error", () => {}).on("close", () => open.delete(socket)).resume();
  });
  server.listen(0, "127.0.0.1");
  await once(server, "listening");
  return {
    address: `127.0.0.1:${server.address().port}`,
    close: () => {
      for (const socket of open) socket.destroy();
      server.close();
    },
  };
}

/** How long `/slow` takes to answer, in milliseconds. */
const SLOW_MS = 2_500;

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
      case "/hostile-page":
        response.setHeader("content-type", "text/html");
        response.end(hostilePage(new URL(request.url, "http://localhost").searchParams.get("far")));
        return;
      case "/slow":
        await sleep(SLOW_MS);
        response.end("at last");
        return;
      case "/slow-page":
        response.setHeader("content-type", "text/html");
        response.end(slowPage());
        return;
      case "/hostile-svg":
        response.setHeader("content-type", "image/svg+xml");
        response.end(hostileSvg(new URL(request.url, "http://localhost").searchParams.get("far")));
        return;
      case "/sound":
        // What it says it is does not count.
        response.setHeader("content-type", "text/html");
        response.end(sound());
        return;
      case "/video":
        response.setHeader("content-type", "video/webm");
        response.end(readFileSync(new URL("video.webm", import.meta.url)));
        return;
      case "/playlist":
        response.setHeader("content-type", "application/vnd.apple.mpegurl");
        response.end(`#EXTM3U\n#EXT-X-TARGETDURATION:1\n#EXTINF:1,\n${new URL(request.url, "http://localhost").searchParams.get("far")}/piece.ts\n#EXT-X-ENDLIST\n`);
        return;
      case "/elsewhere": {
        const { searchParams } = new URL(request.url, "http://localhost");
        response.end(ELSEWHERE[searchParams.get("what")](searchParams.get("far")));
        return;
      }
      case "/pdf":
        response.setHeader("content-type", "application/pdf");
        response.end(pdf());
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
  // A connection that is open stays so until the next send, however slow the machine is: Node's
  // own limit is 5 seconds.
  server.keepAliveTimeout = 10 * 60_000;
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

/** An HTTP proxy that lets nobody in and only takes them in `ways`. It keeps all that it hears. */
export async function proxyThatWants(...ways) {
  const heard = [];
  const proxy = listen((client) => {
    client.on("error", () => {});
    client.on("data", (piece) => {
      heard.push(piece.toString());
      const offers = ways.map((way) => `Proxy-Authenticate: ${way}\r\n`).join("");
      client.end(`HTTP/1.1 407 Who are you\r\n${offers}Content-Length: 0\r\n\r\n`);
    });
  });
  proxy.listen(0, "127.0.0.1");
  await once(proxy, "listening");
  return { port: proxy.address().port, heard: () => heard.join(""), close: () => proxy.close() };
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
