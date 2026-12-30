// What the page asks the core to save of an environment (src/environments.ts).
import assert from "node:assert/strict";
import { test } from "node:test";
import { asWritten, chosenOf, formOf, isKept, problemOf, savedOf, tunnelsOf, typesOf, withCertificate, withFile, withoutVariable, withVariable } from "../src/environments.ts";

const SAYS = {
  name: "Shop",
  description: null,
  label: "Production",
  tunnel: "bastion",
  hosts: ["*.shop.test"],
  tls: null,
  variables: {
    base: { kind: "text", value: "https://shop.test" },
    token: { kind: "secret", value: "keychain" },
    otp: { kind: "secret", value: "prompt" },
    ci: { kind: "secret", value: "env:CI_TOKEN" },
  },
};

test("a form with no change says what the file says", () => {
  assert.deepEqual(savedOf(formOf(SAYS), SAYS), { now: SAYS, typed: [], renamed: [], keyPassword: null });
  for (const hosts of [null, []]) {
    const says = { ...SAYS, hosts };
    assert.deepEqual(savedOf(formOf(says), says).now.hosts, hosts, "nowhere is not anywhere");
  }
});

test("a secret goes only to the keychain, and follows its variable's name", () => {
  let form = formOf(SAYS);
  const token = form.variables[1];
  assert.ok(isKept(token));
  form = withVariable(form, token.id, { name: "key" });
  form = withVariable(form, form.nextRow, { name: "new" });
  form = withVariable(form, form.nextRow - 1, { place: "keychain", secret: "hunter2" });
  const { now, typed, renamed } = savedOf(form, SAYS);
  assert.deepEqual(renamed, [{ from: "token", to: "key" }]);
  assert.deepEqual(typed, [{ name: "new", secret: "hunter2" }]);
  assert.deepEqual(now.variables.new, { kind: "secret", value: "keychain" });
  assert.ok(!JSON.stringify(now).includes("hunter2"));
  // It is a text now: what was typed for the keychain is neither kept nor written.
  const text = savedOf(withVariable(form, form.nextRow - 1, { place: "text" }), SAYS);
  assert.deepEqual([text.typed, text.now.variables.new], [[], { kind: "text", value: "" }]);
});

test("a row with nothing is none, and two of a name are not saved as one", () => {
  let form = formOf(SAYS);
  form = withVariable(form, form.nextRow, { value: "x" });
  assert.deepEqual(problemOf(form), { kind: "noName" });
  form = withVariable(form, form.nextRow - 1, { name: " BASE " });
  assert.deepEqual(problemOf(form), { kind: "twice", name: "BASE" }, "a keychain may ignore case");
  form = withVariable(form, form.nextRow - 1, { name: "", value: "" });
  assert.equal(problemOf(form), null);
  assert.deepEqual(savedOf(form, SAYS).now, SAYS);
  assert.ok(!("base" in savedOf(withoutVariable(form, 0), SAYS).now.variables));
});

test("an environment that is gone is still the one that was chosen", () => {
  const state = { environments: [{ id: "dev", name: "Dev" }], types: [], tunnels: [], teams: [], problems: [], active: "prod" };
  assert.deepEqual(chosenOf(state), { kind: "gone", id: "prod" });
  assert.deepEqual(chosenOf({ ...state, active: null }), { kind: "none" });
  assert.equal(chosenOf({ ...state, active: "dev" }).environment.name, "Dev");
});

test("an environment has the types and the profiles of the folder that it is in", () => {
  const state = { environments: [], types: ["mine"], tunnels: ["home"], teams: [{ id: "/ab", types: ["theirs"], tunnels: ["home", "office"] }], problems: [], active: null };
  assert.deepEqual(typesOf(state, "live"), ["mine"]);
  assert.deepEqual(typesOf(state, "/ab/live"), ["theirs"]);
  assert.deepEqual(typesOf(state, "/cd/live"), []);
  assert.deepEqual(["live", "/ab/live", "/cd/live"].map((id) => tunnelsOf(state, id)), [["home"], ["home", "office"], []]);
});

test("what a file says of its certificates goes on as it says it", () => {
  const none = { authorities: [], clientCertificate: null, clientKey: null, clientKeyPassword: null, verify: null };
  const client = { ...none, authorities: ["a.pem", "b.pem"], clientCertificate: "c.pem", clientKey: "k.pem" };
  const passwords = ["keychain", "prompt", "env:PASSWORD"].map((clientKeyPassword) => ({ ...client, clientKeyPassword }));
  for (const tls of [none, { ...none, verify: true }, { ...none, verify: false }, client, ...passwords]) {
    const says = { ...SAYS, tls };
    assert.deepEqual(savedOf(formOf(says), says).now, says);
  }
  // Verified again, it says nothing of it, and with nothing else there is no section.
  const open = { ...SAYS, tls: { ...none, verify: false } };
  assert.equal(savedOf({ ...formOf(open), unverified: false }, open).now.tls, null);
  assert.equal(savedOf({ ...formOf(SAYS), unverified: true }, SAYS).now.tls.verify, false);
});

test("the password of a client key is never in what the file says", () => {
  const tls = { authorities: [], clientCertificate: "c.pfx", clientKey: "c.pfx", clientKeyPassword: null, verify: null };
  const says = { ...SAYS, tls };
  const typed = (place, change = {}) => {
    const form = formOf(says);
    return { ...form, keyPassword: { ...form.keyPassword, place, secret: "hunter2", ...change } };
  };
  const kept = savedOf(typed("keychain"), says);
  assert.equal(kept.keyPassword, "hunter2");
  assert.equal(kept.now.tls.clientKeyPassword, "keychain");
  assert.ok(!JSON.stringify(kept.now).includes("hunter2"));
  // It was typed, and then another place was chosen; or there is no certificate any more.
  assert.equal(savedOf(typed("prompt"), says).keyPassword, null);
  assert.equal(savedOf(typed("prompt"), says).now.tls.clientKeyPassword, null, "nothing was said, and nothing is");
  const elsewhere = savedOf(typed("reference", { value: " env:PASSWORD " }), says);
  assert.deepEqual([elsewhere.keyPassword, elsewhere.now.tls.clientKeyPassword], [null, "env:PASSWORD"]);
  const without = savedOf({ ...typed("keychain"), clientCertificate: "", clientKey: " " }, says);
  assert.deepEqual([without.keyPassword, without.now.tls], [null, null]);
  // What is in the keychain is as it was until something is typed.
  const said = { ...SAYS, tls: { ...tls, clientKeyPassword: "keychain" } };
  assert.ok(isKept(formOf(said).keyPassword));
  assert.equal(savedOf(formOf(said), said).keyPassword, null);
});

test("a chosen .pfx is the certificate and its key", () => {
  const none = { clientCertificate: "", clientKey: "" };
  assert.deepEqual(withCertificate(none, "C:/me.PFX"), { clientCertificate: "C:/me.PFX", clientKey: "C:/me.PFX" });
  assert.deepEqual(withCertificate({ clientCertificate: "a.pem", clientKey: "b.pem" }, "me.p12"), { clientCertificate: "me.p12", clientKey: "me.p12" });
  assert.deepEqual(withCertificate(none, "me.pem"), { clientCertificate: "me.pem" });
});

test("the key of a .pfx goes with it when another certificate is chosen", () => {
  assert.deepEqual(withCertificate({ clientCertificate: "me.pfx", clientKey: " me.pfx" }, "new.pem"), { clientCertificate: "new.pem", clientKey: "" });
  // It is of nobody else: a key apart stays, and so does the one of the same file.
  assert.deepEqual(withCertificate({ clientCertificate: "me.pfx", clientKey: "me.key" }, "new.pem"), { clientCertificate: "new.pem" });
  assert.deepEqual(withCertificate({ clientCertificate: "", clientKey: "me.pfx" }, "new.pem"), { clientCertificate: "new.pem" });
  assert.deepEqual(withCertificate({ clientCertificate: "both.pem", clientKey: "both.pem" }, "both.pem"), { clientCertificate: "both.pem" });
});

test("a chosen file is named so that nothing of its path is a variable", () => {
  assert.equal(asWritten("C:/a${b}$.pem"), "C:/a$${b}$$.pem");
  assert.equal(withFile("", "a.pem"), "a.pem");
  assert.equal(withFile("a.pem\n", "b.pem"), "a.pem\nb.pem");
});
