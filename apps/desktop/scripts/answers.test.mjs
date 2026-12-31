// What a tab does with its sends (src/sends.ts), the rows it reads of an answer (src/rowPages.ts)
// and how sizes and times are written (src/amounts.ts), with a core made here.
import assert from "node:assert/strict";
import { test } from "node:test";
import { setImmediate as settled } from "node:timers/promises";
import { sizeText, timeText } from "../src/amounts.ts";
import { PAGE, RowPages } from "../src/rowPages.ts";
import { askOf, isGot, TabSends, underWay } from "../src/sends.ts";

const DRAFT = { method: "GET", address: "http://a", path: {}, headers: [], body: null };
const DONE = { kind: "done", answer: { status: 200, reason: "OK", length: 0, rows: 0 } };

const sent = (send, unverified = false) => ({ send, next: { kind: "sent", unverified } });
const SECRETS = { kind: "secrets", environment: null, asked: [{ name: "token", canBeKept: true }] };
const CONFIRM = { kind: "confirm", environment: null, why: "changes", method: "DELETE", to: "http://a", unverified: false };

/** A core that answers when told to, and notes what it is asked. */
function core({ first = 1, isSent = true } = {}) {
  let last = first - 1;
  const asked = [];
  const calls = [];
  const views = [];
  const commands = {
    start: async () => (last += 1),
    send: (send, draft, told) => new Promise((resolve) => asked.push({ send, draft, told, answer: resolve })),
    answerSecrets: (send, typed) => new Promise((resolve) => asked.push({ send, typed, answer: resolve })),
    confirm: (send) => new Promise((resolve) => asked.push({ send, answer: resolve })),
    answerRoute: (send, number, answer) => calls.push(`answer ${send} ${number} ${answer.kind}`),
    cancel: async (send) => {
      calls.push(`cancel ${send}`);
      return !isSent;
    },
    forget: (send) => calls.push(`forget ${send}`),
  };
  return { asked, calls, views, tab: new TabSends(commands, (view) => views.push(view)) };
}

test("a tab shows the core's state, even one that came before the send's number", async () => {
  const { asked, views, tab } = core({ first: 7 });
  void tab.send(DRAFT);
  await settled();
  assert.deepEqual(views, [{ kind: "asked" }]);
  asked[0].told({ kind: "waiting" });
  assert.equal(views.length, 1);
  asked[0].answer(sent(7));
  await settled();
  assert.deepEqual(views.at(-1), { kind: "sent", send: 7, state: { kind: "waiting" }, unverified: false });
  assert.ok(underWay(views.at(-1)));
  asked[0].told(DONE);
  assert.deepEqual(views.at(-1), { kind: "sent", send: 7, state: DONE, unverified: false });
  assert.ok(!underWay(views.at(-1)));
});

test("a question of the way is answered by its number, and only while it is asked", async () => {
  const { asked, calls, views, tab } = core();
  void tab.send(DRAFT);
  await settled();
  asked[0].answer(sent(1));
  await settled();
  tab.answerRoute(3, { kind: "yes" });
  assert.deepEqual(calls, []);
  const asking = { kind: "asking", number: 3, question: { kind: "unknownHost" } };
  asked[0].told(asking);
  assert.equal(askOf(views.at(-1)), asking);
  assert.ok(underWay(views.at(-1)), "nothing else is sent meanwhile");
  tab.answerRoute(2, { kind: "yes" });
  assert.deepEqual(calls, [], "it is of the question before");
  tab.answerRoute(3, { kind: "no" });
  assert.deepEqual(calls, ["answer 1 3 no"]);
  asked[0].told({ kind: "cancelled" });
  assert.equal(askOf(views.at(-1)), null);
  tab.answerRoute(3, { kind: "yes" });
  assert.equal(calls.length, 1);
});

const PAST = { id: 70, at: 5, environment: null, kept: "whole" };
/** One of the history, with the number `send`, as the core gives it and as the tab shows it. */
const pastOf = (send, more = {}) => ({ send, state: DONE, unverified: false, ...PAST, ...more });
const seen = (send, more = {}) => ({ kind: "sent", send, state: DONE, unverified: false, past: PAST, ...more });

test("one of the history is shown as any other, until something is sent", async () => {
  const { asked, calls, views, tab } = core({ first: 9 });
  await tab.recall(async () => pastOf(4, { unverified: true }));
  assert.deepEqual(views, [seen(4, { unverified: true })]);
  assert.equal(asked.length, 0, "nothing is sent");
  void tab.send(DRAFT);
  await settled();
  assert.deepEqual([asked.length, calls], [1, ["forget 4"]]);
});

test("one of the history that comes late takes nobody's place", async () => {
  const { asked, calls, views, tab } = core({ first: 9 });
  let load;
  const recalled = tab.recall(() => new Promise((resolve) => (load = resolve)));
  void tab.send(DRAFT);
  await settled();
  load(pastOf(4));
  await recalled;
  assert.deepEqual([asked.length, calls, views], [1, ["forget 4"], [{ kind: "asked" }]]);
});

/** A tab that got the answer of the send 1. */
async function answered() {
  const made = core({ first: 1 });
  void made.tab.send(DRAFT);
  await settled();
  made.asked[0].answer(sent(1));
  await settled();
  made.asked[0].told(DONE);
  return { ...made, got: made.views.at(-1) };
}

test("what the tab got is still there after going back in the history", async () => {
  const { asked, calls, views, tab, got } = await answered();
  assert.equal(tab.gotBefore(), null);
  await tab.recall(async () => pastOf(4));
  assert.deepEqual([views.at(-1), tab.gotBefore(), calls], [seen(4), 1, []]);
  await tab.recall(async () => pastOf(5));
  assert.deepEqual([views.at(-1), tab.gotBefore(), calls], [seen(5), 1, ["forget 4"]]);
  tab.back();
  assert.deepEqual([views.at(-1), tab.gotBefore(), calls], [got, null, ["forget 4", "forget 5"]]);
  tab.back();
  assert.equal(calls.length, 2, "there is nothing more to go back to");
  assert.equal(asked.length, 1, "nothing is sent");
});

test("sending again, or closing the tab, lets go of both", async () => {
  for (const end of ["send", "forget"]) {
    const { calls, tab } = await answered();
    await tab.recall(async () => pastOf(4));
    if (end === "send") void tab.send(DRAFT);
    else tab.forget();
    await settled();
    assert.deepEqual([calls, tab.gotBefore()], [["forget 4", "forget 1"], null], end);
  }
});

test("one of the history that is not there, or cannot be read, does not lose what the tab got", async () => {
  const { calls, views, tab, got } = await answered();
  const before = views.length;
  await tab.recall(async () => null);
  assert.deepEqual([views.length, calls], [before, []], "nothing changes");
  await tab.recall(async () => ({ error: { kind: "noAnswer" } }));
  assert.equal(views.at(-1).kind, "refused");
  tab.back();
  assert.deepEqual([views.at(-1), calls], [got, []]);
});

test("of two that are asked for at once, the last is the one that is seen", async () => {
  const { calls, views, tab } = await answered();
  const loads = [];
  const ask = () => tab.recall(() => new Promise((resolve) => loads.push(resolve)));
  const both = [ask(), ask()];
  loads[1](pastOf(5));
  await settled();
  loads[0](pastOf(4));
  await Promise.all(both);
  assert.deepEqual([views.at(-1), tab.gotBefore(), calls], [seen(5), 1, ["forget 4"]]);
});

/** An example, with the number `send`, as the core gives it and as the tab shows it. */
const exampleOf = (send) => ({ send, state: DONE, own: "found", name: "Found", description: null });
const shownExample = (send) => ({ kind: "sent", send, state: DONE, unverified: false, example: { own: "found", name: "Found", description: null } });

test("an example is shown as an answer that nobody sent, and closing it leaves nothing", async () => {
  const { asked, calls, views, tab } = core({ first: 9 });
  await tab.recall(async () => exampleOf(4));
  assert.deepEqual([views.at(-1), isGot(views.at(-1))], [shownExample(4), false]);
  tab.leave();
  assert.deepEqual([views.at(-1), calls, asked.length], [{ kind: "nothing" }, ["forget 4"], 0]);
  tab.leave();
  assert.equal(calls.length, 1, "there is no example any more");
});

test("what the tab got comes back when its example is closed, also after one of the history", async () => {
  const { asked, calls, views, tab, got } = await answered();
  assert.ok(isGot(got));
  await tab.recall(async () => exampleOf(4));
  assert.deepEqual([views.at(-1), tab.gotBefore()], [shownExample(4), 1]);
  await tab.recall(async () => pastOf(5));
  tab.leave();
  assert.deepEqual(views.at(-1), seen(5), "one of the history is not an example");
  await tab.recall(async () => exampleOf(6));
  tab.leave();
  assert.deepEqual([views.at(-1), calls], [got, ["forget 4", "forget 5", "forget 6"]]);
  assert.equal(asked.length, 1, "nothing is sent");
});

test("pressing Send again while a send is on its way sends nothing", async () => {
  const { asked, calls, tab } = core();
  void tab.send(DRAFT);
  void tab.send(DRAFT);
  await settled();
  assert.equal(asked.length, 1, "before it has a number");
  asked[0].answer(sent(1));
  await settled();
  void tab.send(DRAFT);
  await settled();
  asked[0].told({ kind: "waiting" });
  void tab.send(DRAFT);
  await settled();
  assert.equal(asked.length, 1);
  tab.cancel();
  assert.deepEqual(calls, ["cancel 1"]);
  asked[0].told({ kind: "cancelled" });
  void tab.send(DRAFT);
  await settled();
  assert.equal(asked.length, 2);
  assert.deepEqual(calls, ["cancel 1", "forget 1"], "the answer before is let go");
});

test("what a send that was let go still says is not shown", async () => {
  const { asked, calls, views, tab } = core({ first: 3 });
  void tab.send(DRAFT);
  await settled();
  tab.forget();
  asked[0].answer(sent(3));
  await settled();
  assert.deepEqual(calls, ["forget 3"], "before the core answered");
  asked[0].told(DONE);
  assert.deepEqual(views, [{ kind: "asked" }]);
});

test("a send that asks is sent only after each answer, and its states are told", async () => {
  const { asked, calls, views, tab } = core({ first: 5 });
  void tab.send(DRAFT);
  await settled();
  asked[0].answer({ send: 5, next: SECRETS });
  await settled();
  assert.deepEqual(views.at(-1), { kind: "waiting", send: 5, ask: SECRETS });
  void tab.send(DRAFT);
  await settled();
  void tab.confirm();
  assert.equal(asked.length, 1, "neither another send nor an answer to something else");
  const typed = [{ name: "token", secret: "x", keep: false }];
  void tab.answerSecrets(typed);
  void tab.answerSecrets(typed);
  assert.deepEqual([asked.length, asked[1].send, asked[1].typed], [2, 5, typed]);
  asked[1].answer({ send: 5, next: CONFIRM });
  await settled();
  void tab.confirm();
  void tab.confirm();
  assert.equal(asked.length, 3, "it is confirmed once");
  asked[0].told({ kind: "waiting" });
  assert.deepEqual(views.at(-1), { kind: "asked" }, "it is not sent yet");
  asked[2].answer(sent(5));
  await settled();
  assert.deepEqual(views.at(-1), { kind: "sent", send: 5, state: { kind: "waiting" }, unverified: false });
  asked[0].told(DONE);
  assert.deepEqual([views.at(-1).state, calls], [DONE, []]);
});

test("saying no, or closing the tab, lets go of what waits", async () => {
  const { asked, calls, views, tab } = core();
  void tab.send(DRAFT);
  await settled();
  asked[0].answer({ send: 1, next: CONFIRM });
  await settled();
  tab.dismiss();
  assert.deepEqual([views.at(-1), calls], [{ kind: "nothing" }, ["forget 1"]]);
  void tab.send(DRAFT);
  await settled();
  asked[1].answer({ send: 2, next: CONFIRM });
  await settled();
  void tab.confirm();
  tab.forget();
  assert.deepEqual(calls, ["forget 1", "forget 2"], "even while the core gets it ready");
  asked[2].answer({ error: { kind: "notAsked" } });
  await settled();
  assert.deepEqual(views.at(-1), { kind: "asked" }, "nothing is shown of it");
});

test("a request that is refused was not sent, and can be sent once it is right", async () => {
  const { asked, calls, views, tab } = core();
  void tab.send(DRAFT);
  await settled();
  const error = { kind: "notSent", problem: { kind: "notAddress" } };
  asked[0].answer({ error });
  await settled();
  assert.deepEqual(views.at(-1), { kind: "refused", error });
  tab.cancel();
  void tab.send(DRAFT);
  await settled();
  assert.equal(asked.length, 2);
  assert.deepEqual(calls, []);
});

test("a send that is stopped, or whose tab closes, while its secrets are read is let go in the core", async () => {
  const { asked, calls, views, tab } = core({ isSent: false });
  void tab.send(DRAFT);
  await settled();
  void tab.cancel();
  await settled();
  assert.deepEqual([calls, views.at(-1)], [["cancel 1"], { kind: "nothing" }]);
  asked[0].answer({ error: { kind: "notAsked" } });
  await settled();
  assert.deepEqual(views.at(-1), { kind: "nothing" }, "it can be sent again");
  void tab.send(DRAFT);
  await settled();
  tab.forget();
  assert.deepEqual(calls, ["cancel 1", "forget 2"]);
  // Before it has a number, it is never asked for.
  void tab.send(DRAFT);
  void tab.cancel();
  await settled();
  assert.deepEqual([calls.at(-1), asked.length, views.at(-1)], ["forget 3", 2, { kind: "nothing" }]);
});

test("one that had just been sent when it was stopped says how it ended", async () => {
  const { asked, calls, views, tab } = core();
  void tab.send(DRAFT);
  await settled();
  void tab.cancel();
  await settled();
  asked[0].answer(sent(1));
  await settled();
  asked[0].told({ kind: "cancelled" });
  assert.deepEqual([calls, views.at(-1)], [["cancel 1"], { kind: "sent", send: 1, state: { kind: "cancelled" }, unverified: false }]);
});

/** Pages over rows that are their own number, read when told to. */
function pages() {
  const reads = [];
  let arrived = 0;
  const rows = new RowPages(
    (first, count) => new Promise((resolve) => reads.push({ first, give: (rows = Array.from({ length: count }, (_, i) => first + i)) => resolve(rows), fail: () => resolve(null) })),
    () => (arrived += 1),
  );
  return { reads, rows, arrived: () => arrived };
}

test("rows are read by pages, and only the ones in sight by then", async () => {
  const { reads, rows, arrived } = pages();
  rows.want(PAGE - 1, PAGE + 1);
  assert.equal(rows.row(PAGE), undefined);
  // The person goes on while the first page is read: the pages passed are not.
  for (const page of [10, 20, 30]) rows.want(page * PAGE, page * PAGE + 5);
  assert.deepEqual(reads.map((read) => read.first), [0]);
  reads[0].give();
  await settled();
  assert.deepEqual(reads.map((read) => read.first), [0, 30 * PAGE]);
  reads[1].give();
  await settled();
  assert.equal(rows.row(30 * PAGE + 4), 30 * PAGE + 4);
  assert.equal(rows.row(3), 3);
  assert.equal(arrived(), 2);
  assert.equal(reads.length, 2);
});

test("few pages are kept, and never without the ones in sight", async () => {
  const { reads, rows } = pages();
  for (let page = 0; page < 40; page += 1) {
    rows.want(page * PAGE, (page + 1) * PAGE + 1);
    while (rows.row(page * PAGE) === undefined || rows.row((page + 1) * PAGE) === undefined) {
      reads.at(-1).give();
      await settled();
    }
  }
  assert.equal(reads.length, 41);
  assert.equal(rows.row(0), undefined);
  assert.notEqual(rows.row(35 * PAGE), undefined);
});

test("a body that grows has its last rows read again, and shows them as they were until then", async () => {
  const { reads, rows, arrived } = pages();
  rows.want(0, 5);
  reads[0].give(["a", "b"]);
  await settled();
  rows.changed(1);
  rows.want(0, 5);
  assert.equal(rows.row(1), "b", "nothing goes blank");
  // More comes while it is read: what this read says is old too.
  rows.changed(1);
  reads[1].give(["a", "bb"]);
  await settled();
  assert.equal(rows.row(1), "bb");
  assert.equal(reads.length, 3);
  reads[2].give(["a", "bbb", "c"]);
  await settled();
  assert.deepEqual([rows.row(1), rows.row(2)], ["bbb", "c"]);
  assert.equal(arrived(), 3);
  // A whole page that is before the change stays.
  rows.want(PAGE, PAGE + 1);
  reads[3].give();
  await settled();
  rows.changed(PAGE);
  rows.want(0, PAGE + 1);
  assert.deepEqual(reads.map((read) => read.first), [0, 0, 0, PAGE, PAGE]);
});

test("once rows cannot be read, or nobody looks, no more are asked for", async () => {
  const failed = pages();
  failed.rows.want(0, 1);
  failed.reads[0].fail();
  await settled();
  failed.rows.want(PAGE, PAGE + 1);
  assert.equal(failed.reads.length, 1);
  assert.equal(failed.arrived(), 0);

  const stopped = pages();
  stopped.rows.want(0, 1);
  stopped.rows.stop();
  stopped.reads[0].give();
  await settled();
  assert.equal(stopped.arrived(), 0);
});

test("sizes and times are short, in the interface's language", () => {
  const plain = (text) => text.replaceAll(/\s/g, " ");
  assert.equal(plain(sizeText(0, "en")), "0 B");
  assert.equal(plain(sizeText(999, "en")), "999 B");
  assert.equal(plain(sizeText(1500, "en")), "1.5 kB");
  assert.equal(plain(sizeText(104_857_600, "es")), "104,9 MB");
  assert.equal(plain(sizeText(5e12, "en")), "5,000 GB");
  assert.equal(plain(timeText(3.14, "en")), "3.1 ms");
  assert.equal(plain(timeText(152.4, "en")), "152 ms");
  assert.equal(plain(timeText(1520, "es")), "1,5 s");
});

test("that a server is not verified is said in every state of its send, and not of the next", async () => {
  const { asked, views, tab } = core();
  void tab.send(DRAFT);
  await settled();
  asked[0].answer(sent(1, true));
  await settled();
  for (const state of [{ kind: "waiting" }, DONE]) {
    asked[0].told(state);
    assert.deepEqual(views.at(-1), { kind: "sent", send: 1, state, unverified: true });
  }
  void tab.send(DRAFT);
  await settled();
  asked[1].answer(sent(2));
  await settled();
  assert.equal(views.at(-1).unverified, false);
});
