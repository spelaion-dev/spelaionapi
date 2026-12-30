// What the page asks the core to save of a network profile (src/networkProfiles.ts).
import assert from "node:assert/strict";
import { test } from "node:test";
import { profileErrorText } from "../src/errorText.ts";
import { formOf, isKept, moved, newForm, newHop, problemOf, savedOf, withProxy } from "../src/networkProfiles.ts";

const HOP = { host: "eu.test", port: 2222, user: "ana", auth: ["key", "password"], identityFile: "~/.ssh/id", password: "keychain", command: null };
const SAYS = {
  connectTimeout: 30,
  keepaliveInterval: 0,
  keepaliveCount: null,
  proxy: { kind: "http", host: "proxy.test", port: 3128, user: "ana", password: "env:PROXY" },
  hops: [HOP, { ...HOP, host: "inside.test", port: null, auth: ["agent"], identityFile: null, password: null }],
};
const NOTHING = { before: null, ssm: false, kubernetes: false };
const hopWith = (form, at, change) => ({ ...form, hops: form.hops.map((hop, n) => (n === at ? { ...hop, ...change } : hop)) });
const passwordOf = (hop, change) => ({ password: { ...hop.password, ...change } });

test("a form with no change says what the file says", () => {
  for (const password of [null, "prompt", "keychain", "keychain:shared", "op://a/b/c", " env:X "]) {
    const says = { ...SAYS, hops: [{ ...HOP, password }], proxy: { ...SAYS.proxy, password } };
    assert.deepEqual(savedOf(formOf(says)), { says, passwords: [] }, String(password));
  }
  assert.deepEqual(savedOf(formOf(SAYS)).says, SAYS);
  assert.equal(problemOf(formOf(SAYS), NOTHING), null);
});

test("a password goes only to the keychain, and to its own place", () => {
  let form = formOf(SAYS);
  form = hopWith(form, 1, passwordOf(form.hops[1], { place: "keychain", secret: "hunter2" }));
  form = withProxy(form, { password: { ...form.proxy.password, place: "keychain", secret: "of-the-proxy" } });
  let { says, passwords } = savedOf(form);
  assert.deepEqual(passwords, [
    { hop: null, secret: "of-the-proxy" },
    { hop: 1, secret: "hunter2" },
  ]);
  assert.equal(says.hops[1].password, "keychain");
  assert.ok(!JSON.stringify(says).includes("hunter2"));
  // It goes with its hop.
  form = { ...form, hops: moved(form.hops, 1, -1) };
  assert.deepEqual(savedOf(form).passwords[1], { hop: 0, secret: "hunter2" });
  // It is asked for now: what was typed is neither kept nor written.
  form = hopWith(form, 0, passwordOf(form.hops[0], { place: "prompt" }));
  ({ says, passwords } = savedOf(form));
  assert.deepEqual([passwords.length, says.hops[0].password], [1, null]);
});

test("a password that was kept is only for the server that it was kept for", () => {
  const form = formOf(SAYS);
  assert.ok(isKept(form.hops[0], form.hops[0].password));
  for (const change of [{ host: "evil.test" }, { port: "" }, { user: "root" }]) {
    const hop = { ...form.hops[0], ...change };
    assert.ok(!isKept(hop, hop.password), JSON.stringify(change));
  }
  assert.ok(!isKept(form.hops[1], form.hops[1].password));
  const { proxy } = formOf({ ...SAYS, proxy: { ...SAYS.proxy, password: "keychain" } });
  assert.ok(isKept(proxy, proxy.password) && !isKept({ ...proxy, kind: "socks5" }, proxy.password));
});

test("a proxy has the port that its kind usually does, and SOCKS4 no password", () => {
  const form = withProxy({ ...newForm(), name: "a", hops: [] }, { host: "p" });
  assert.equal(problemOf(form, null), null);
  assert.deepEqual(savedOf(form).says.proxy, { kind: "socks5", host: "p", port: 1080, user: null, password: null });
  assert.equal(savedOf(withProxy(form, { kind: "http" })).says.proxy.port, 8080);
  const password = { ...form.proxy.password, place: "keychain", secret: "hunter2" };
  const socks4 = savedOf(withProxy(form, { kind: "socks4", password }));
  assert.deepEqual([socks4.says.proxy.password, socks4.passwords], [null, []]);
});

test("what is missing is said where it is", () => {
  const named = { ...newForm(), name: "eu/office_1.b-2" };
  const good = hopWith(named, 0, { host: " h ", user: " u " });
  assert.equal(problemOf(good, null), null);
  assert.deepEqual([savedOf(good).says.hops[0].host, savedOf(good).says.hops[0].user], ["h", "u"]);
  for (const name of ["", " ", "a b", "/a", "a/", "a//b", "../a", "a/./b", ".a", "a\\b", "ñ", "a."]) {
    assert.deepEqual(problemOf({ ...good, name }, null), { field: "name" }, name);
    assert.equal(problemOf({ ...good, name }, NOTHING), null, "the name of one that is there is not written here");
  }
  const cases = [
    [{ ...good, connectTimeout: "0" }, { field: "connectTimeout" }],
    [{ ...good, connectTimeout: "1.5" }, { field: "connectTimeout" }],
    [{ ...good, keepaliveInterval: "86401" }, { field: "keepaliveInterval" }],
    [{ ...good, keepaliveCount: "-1" }, { field: "keepaliveCount" }],
    [withProxy(good, {}), { field: "proxyHost" }],
    [withProxy(good, { host: "p", port: "70000" }), { field: "proxyPort" }],
    [withProxy(good, { host: "p", password: { ...newHop().password, place: "keychain" } }), { field: "proxyUser" }],
    [withProxy(good, { host: "p", user: "u", password: { ...newHop().password, place: "reference" } }), { field: "proxyPassword" }],
    [{ ...good, hops: [] }, { field: "hops" }],
    [hopWith(good, 0, { host: " " }), { field: "hopHost", hop: 0 }],
    [hopWith(good, 0, { port: "0" }), { field: "hopPort", hop: 0 }],
    [hopWith(good, 0, { user: "" }), { field: "hopUser", hop: 0 }],
    [hopWith(good, 0, { auth: good.hops[0].auth.map((step) => ({ ...step, on: false })) }), { field: "hopAuth", hop: 0 }],
    [hopWith(good, 0, { password: { ...newHop().password, place: "reference", reference: " " } }), { field: "hopPassword", hop: 0 }],
    [{ ...good, hops: [...good.hops, newHop()] }, { field: "hopHost", hop: 1 }],
  ];
  for (const [form, expected] of cases) assert.deepEqual([problemOf(form, null), problemOf(form, NOTHING)], [expected, expected]);
  // Another way that is only read here is a way too.
  for (const other of [{ ...NOTHING, ssm: true }, { ...NOTHING, before: "vpn" }]) assert.equal(problemOf({ ...good, hops: [] }, other), null);
});

test("the methods are tried in the order that they are in", () => {
  let form = formOf(SAYS);
  assert.deepEqual(form.hops[0].auth.map(({ method }) => method), ["key", "password", "agent", "keyboardInteractive"]);
  form = hopWith(form, 0, { auth: moved(form.hops[0].auth, 1, -1) });
  assert.deepEqual(savedOf(form).says.hops[0].auth, ["password", "key"]);
  assert.equal(moved(form.hops, 0, -1), form.hops);
  assert.equal(moved(form.hops, 1, 1), form.hops);
});

test("only the first hop is reached through a command, and only with no proxy", () => {
  const command = "cloudflared access ssh --hostname %h";
  const says = { ...SAYS, proxy: null, hops: [{ ...HOP, command }, SAYS.hops[1]] };
  const form = formOf(says);
  assert.equal(savedOf(form).says.hops[0].command, command);
  const swapped = savedOf({ ...form, hops: moved(form.hops, 0, 1) }).says.hops;
  assert.deepEqual(swapped.map((hop) => hop.command), [null, null]);
  assert.equal(savedOf(withProxy(form, { host: "p" })).says.hops[0].command, null);
});

test("a keychain that was not put back is said after why the profile was not saved", () => {
  const t = (key, values) => `${key}(${values?.problem ?? ""})`;
  const problem = { kind: "noKeychain" };
  const why = { kind: "secretsNotKept", problem: { kind: "notKept" } };
  assert.equal(
    profileErrorText(t, { kind: "passwordsNotPutBack", error: why, problem }),
    "networkProfiles.secretsNotKept(secret.notKept()) networkProfiles.passwordsNotPutBack(secret.noKeychain())",
  );
});
