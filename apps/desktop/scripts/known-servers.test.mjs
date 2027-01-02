// What Settings shows of the SSH servers that are known (`src/knownServers.ts`).
import assert from "node:assert/strict";
import { test } from "node:test";
import { pageOf } from "../src/knownServers.ts";

const server = (line, kind, hosts) => ({ line, kind, hosts, text: `${hosts ?? "|1|a|b"} ssh-ed25519 K${line}`, algorithm: "ssh-ed25519", fingerprint: `SHA256:fp${line}`, problem: null });
const servers = {
  app: { file: "/app", problem: null, lines: [server(1, "key", "Web"), server(2, "certAuthority", "*.lab"), server(3, "revoked", "old"), server(4, "unknown", "x"), server(5, "key", null)] },
  persons: { file: "/ana", problem: null, lines: [server(1, "key", "db"), server(2, "revoked", "gone"), server(7, "certAuthority", "*.ana")] },
};
const lines = (all) => all.map(({ line }) => line);

test("what can be taken out is of the app's file, and no revoked key is", () => {
  const page = pageOf(servers, "");
  assert.deepEqual(lines(page.accepted), [1, 4, 5]);
  assert.deepEqual(lines(page.authorities), [2]);
  assert.deepEqual(page.revoked.map(({ file, server }) => [file, server.line]), [["/app", 3], ["/ana", 2]]);
  assert.deepEqual(lines(page.persons), [1, 7]);
  assert.deepEqual(pageOf({ ...servers, persons: null }, "").persons, []);
});

test("every word is looked for, in any order, in all that a line has", () => {
  assert.deepEqual(lines(pageOf(servers, " ED25519  web ").accepted), [1]);
  assert.deepEqual(lines(pageOf(servers, "web nothing").accepted), []);
  assert.deepEqual(lines(pageOf(servers, "sha256:fp5").accepted), [5], "one whose name is hidden");
  assert.deepEqual(pageOf(servers, "gone").revoked.map(({ server }) => server.line), [2]);
});
