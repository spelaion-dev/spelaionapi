// What the page asks the core to save of an environment (src/environments.ts).
import assert from "node:assert/strict";
import { test } from "node:test";
import { asWritten, chosenOf, formOf, isKept, problemOf, savedOf, tunnelsOf, typesOf, withFile, withoutVariable, withVariable } from "../src/environments.ts";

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
    signer: { kind: "keyFile", value: "../keys/signer.pem" },
  },
};

test("a form with no change says what the file says", () => {
  assert.deepEqual(savedOf(formOf(SAYS), SAYS), { now: SAYS, typed: [], renamed: [] });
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
  const none = { authorities: [], clientCertificate: null, clientKey: null, verify: null };
  for (const tls of [none, { ...none, verify: true }, { ...none, verify: false }, { authorities: ["a.pem", "b.pem"], clientCertificate: "c.pem", clientKey: "k.pem", verify: null }]) {
    const says = { ...SAYS, tls };
    assert.deepEqual(savedOf(formOf(says), says).now, says);
  }
  // Verified again, it says nothing of it, and with nothing else there is no section.
  const open = { ...SAYS, tls: { ...none, verify: false } };
  assert.equal(savedOf({ ...formOf(open), unverified: false }, open).now.tls, null);
  assert.equal(savedOf({ ...formOf(SAYS), unverified: true }, SAYS).now.tls.verify, false);
});

test("a chosen file is named so that nothing of its path is a variable", () => {
  assert.equal(asWritten("C:/a${b}$.pem"), "C:/a$${b}$$.pem");
  assert.equal(withFile("", "a.pem"), "a.pem");
  assert.equal(withFile("a.pem\n", "b.pem"), "a.pem\nb.pem");
});
