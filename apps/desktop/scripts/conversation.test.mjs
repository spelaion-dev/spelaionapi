// What went and came by the network, as it is told and copied (src/conversation.ts): in the order
// that it was, as `curl -v` writes it, and with only the place of each secret.
import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import { test } from "node:test";
import i18next from "i18next";
import { copyOf, partsOf } from "../src/conversation.ts";

const resources = Object.fromEntries(["en", "es"].map((language) => [language, { shell: JSON.parse(readFileSync(new URL(`../src/locales/${language}/shell.json`, import.meta.url), "utf8")) }]));
await i18next.init({ lng: "en", resources, interpolation: { escapeValue: false } });
const say = (language) => i18next.getFixedT(language, "shell");

const said = (text) => ({ kind: "said", text });
const hidden = (id, name) => ({ kind: "hidden", id, name });
const CLEAR = { wasOpen: false, way: null, name: null, addresses: [], connected: [said("127.0.0.1:80")], tls: null, certificates: [] };
const NOTHING = { lines: [], isCut: false };
const GET = {
  to: [said("http://127.0.0.1")],
  opened: CLEAR,
  sent: { lines: [[said("GET /?token="), hidden(0, "token"), said(" HTTP/1.1")], [said("Authorization: Bearer "), hidden(1, "Authorization")]], isCut: false },
  body: null,
  came: { lines: [[said("HTTP/1.1 200 OK")]], isCut: false },
};

test("a copy is read as what curl says, and has where each secret was", () => {
  assert.equal(
    copyOf(say("en"), "en", { exchanges: [GET] }),
    `* Connection
*   Server: http://127.0.0.1
*   Connected to: 127.0.0.1:80
> GET /?token=*** HTTP/1.1
> Authorization: Bearer ***
>
< HTTP/1.1 200 OK
<
`,
  );
});

test("how it was secured is told, with each certificate", () => {
  const says = { subject: [said("CN=a.test")], issuer: [said("CN=An issuer")], names: [[said("a.test")], [said("b.test")]], from: Date.UTC(2026, 0, 2), until: Date.UTC(2027, 0, 2, 3, 4, 5) };
  const opened = {
    ...CLEAR,
    wasOpen: true,
    way: { kind: "proxy", address: "http://proxy.test:3128", from: "own" },
    name: [said("a.test")],
    addresses: [[said("::1")], [said("127.0.0.1")]],
    tls: { version: "TLS 1.3", cipher: "TLS_AES_128_GCM_SHA256", protocol: "h2", isVerified: false },
    certificates: [
      { says, fingerprint: "AB:CD" },
      { says: null, fingerprint: "EF:01" },
    ],
  };
  const copy = copyOf(say("en"), "en", { exchanges: [{ ...GET, opened }] });
  for (const line of [
    "*   Opened: In an earlier send. The rest is from then.",
    "*   Through: http://proxy.test:3128, your proxy",
    "*   Addresses of its name: ::1, 127.0.0.1",
    "*   TLS version: TLS 1.3",
    "*   Cipher: TLS_AES_128_GCM_SHA256",
    "*   Protocol agreed: h2",
    "*   Server verified: No",
    "* Server's certificate",
    "*   Subject: CN=a.test",
    "*   Valid for: a.test, b.test",
    "*   Issued by: CN=An issuer",
    "*   SHA-256 fingerprint: AB:CD",
    "* Certificate 2 of the chain",
    "*   Subject: It cannot be read",
    "*   SHA-256 fingerprint: EF:01",
  ]) {
    assert.ok(copy.split("\n").includes(line), `${line}\nis not in\n${copy}`);
  }
  assert.match(copy, /Valid until: Jan 2, 2027.* 3:04:05.* UTC/);
});

test("how far one that failed got is told, and nothing after it", () => {
  const unreached = { ...GET, opened: { ...CLEAR, name: [said("a.test")], connected: null }, sent: NOTHING, came: NOTHING };
  assert.equal(
    copyOf(say("en"), "en", { exchanges: [unreached] }),
    `* Connection
*   Server: http://127.0.0.1
*   Addresses of its name: None
* Nothing of the request was sent.
`,
  );
  const unanswered = copyOf(say("en"), "en", { exchanges: [{ ...GET, came: NOTHING }] });
  assert.ok(unanswered.endsWith(">\n* Nothing came back.\n"), unanswered);
});

test("a body is told as it went, with its files in their places and what is missing", () => {
  const body = (change) => copyOf(say("en"), "en", { exchanges: [{ ...GET, body: { text: [said("a\nb"), hidden(2, ""), { kind: "file", bytes: 2000 }], isCut: false, length: 2005, isWhole: true, ...change } }] });
  assert.ok(body({}).includes(">\na\nb***[file, 2\u00a0kB]\n<"), body({}));
  assert.ok(body({ isCut: true }).includes("* This is only the start of the body, which is 2\u00a0kB."));
  assert.ok(body({ isWhole: false }).includes("* Not all of the body was sent."));
  assert.ok(body({ text: null }).includes(">\n* The body sent is not text: 2\u00a0kB.\n<"), body({ text: null }));
});

test("each request of a send has its number, in both languages", () => {
  const copy = copyOf(say("es"), "es", { exchanges: [GET, GET] });
  assert.ok(copy.startsWith("* Petición 1 de 2\n") && copy.includes("\n\n* Petición 2 de 2\n"), copy);
  assert.equal(partsOf(say("es"), "es", GET)[0].title, "Conexión");
});
