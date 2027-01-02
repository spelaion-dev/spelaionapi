// The saved requests in the page: their tree and its filter, and a tab that shows one.
import assert from "node:assert/strict";
import { test } from "node:test";
import { withAddress, withParameter } from "../src/address.ts";
import {
  changeOf,
  closed,
  closedItems,
  draftItem,
  duplicated,
  edited,
  editedItem,
  filesOfTab,
  hasBody,
  isChanged,
  isCurl,
  moved,
  named,
  namedFiles,
  NO_TABS,
  noticeClosed,
  opened,
  openedAgain,
  openTabItems,
  pasted,
  pinned,
  readAgain,
  relocated,
  reopened,
  restored,
  saved,
  savedAsNew,
  shown,
  shownItems,
  unsaved,
  waitingToSave,
  withField,
  withHeader,
  withoutField,
  withoutPart,
  withPart,
} from "../src/drafts.ts";
import { isNoTime } from "../src/times.ts";
import { suggestedName } from "../src/tabNames.ts";
import { buildTree, canGoIn, choosing, chosenIn, chosenKeys, folderSelected, inSight, isOrdered, isTeam, keyOf, movedTo, namesTo, NO_VIEW, parentIndex, parentOf, requestCount, requestsIn, revealed, rowsOf, spotBeside, spotNext, teamOf, viewAfter, withAllTo, withClosed, withOther, wordsOf } from "../src/tree.ts";
import { oneAtATime, untilOneFails } from "../src/several.ts";

const folder = (id, name = id.split("/").at(-1)) => ({ id, name, problem: null });
const request = (id, name, url = "/x", method = "GET") => ({ id, name, says: { kind: "loaded", method, url } });
const tree = (folders, requests, changed = []) => buildTree({ folders, requests, problems: [], changed });

const shop = tree(
  [folder("shop", "Shop"), folder("shop/orders", "Orders"), folder("shop/empty", "Empty"), folder("users", "Users")],
  [request("shop/orders/search", "Search orders", "/orders", "POST"), request("shop/orders", "A request called as a folder"), request("shop/ping", "Ping"), request("users/list", "List", "https://users.example/all")],
);
const all = new Set(["shop", "shop/orders", "shop/empty", "users"]);
const shownRows = (rows) => rows.map(({ node, depth }) => `${"  ".repeat(depth)}${node.name}`);

test("a folder shows what is in it when it is open, its folders first", () => {
  assert.deepEqual(shownRows(rowsOf(shop, new Set(), [])), ["Shop", "Users"]);
  assert.deepEqual(shownRows(rowsOf(shop, new Set(["shop", "shop/orders"]), [])), [
    "Shop",
    "  Orders",
    "    Search orders",
    "  Empty",
    "  A request called as a folder",
    "  Ping",
    "Users",
  ]);
  assert.deepEqual(shownRows(rowsOf(shop, new Set(["shop/orders"]), [])), ["Shop", "Users"], "open inside one that is closed");
});

test("what is in a folder is in the order of the core, its folders and its requests together", () => {
  const at = (item, at) => ({ ...item, at });
  const mixed = tree(
    [at(folder("b"), 1), at(folder("b/x"), 1), at(folder("a"), 0)],
    [at(request("b/z", "z"), 0), at(request("b/y", "y"), 2)],
  );
  assert.deepEqual(shownRows(rowsOf(mixed, new Set(["b"]), [])), ["a", "b", "  z", "  x", "  y"]);
});

test("a place is beside another, and never where it already is", () => {
  const item = (kind, id) => ({ kind, id });
  const [orders, empty] = [item("folder", "shop/orders"), item("folder", "shop/empty")];
  const [asFolder, ping] = [item("request", "shop/orders"), item("request", "shop/ping")];
  // In the shop: orders, empty, the request called as a folder, ping.
  assert.deepEqual(spotBeside(shop, [ping], orders, false), { inside: "shop", before: orders });
  assert.deepEqual(spotBeside(shop, [ping], orders, true), { inside: "shop", before: empty });
  assert.deepEqual(spotBeside(shop, [orders], ping, true), { inside: "shop", before: null });
  assert.equal(spotBeside(shop, [ping], asFolder, true), null, "it is there");
  assert.equal(spotBeside(shop, [asFolder], ping, false), null, "it is there");
  assert.equal(spotBeside(shop, [ping], ping, false), null);
  assert.deepEqual(spotBeside(shop, [ping], item("request", "users/list"), true), { inside: "users", before: null }, "of another folder");
  assert.equal(spotBeside(shop, [ping], item("folder", "users"), false), null, "a request is in a collection");
  assert.equal(spotBeside(shop, [item("folder", "shop")], ping, false), null, "nothing goes inside itself");

  assert.deepEqual(spotNext(shop, [ping], -1), { inside: "shop", before: asFolder });
  assert.deepEqual(spotNext(shop, [empty], 1), { inside: "shop", before: ping });
  assert.deepEqual(spotNext(shop, [asFolder], 1), { inside: "shop", before: null });
  assert.equal(spotNext(shop, [ping], 1), null);
  assert.equal(spotNext(shop, [orders], -1), null);
  assert.equal(spotNext(shop, [item("request", "shop/gone")], 1), null);
});

test("what is in a folder that is closed is no longer chosen", () => {
  const item = (kind, id) => ({ kind, id });
  const [orders, search, ping, users] = [item("folder", "shop/orders"), item("request", "shop/orders/search"), item("request", "shop/ping"), item("folder", "users")];
  const keys = (view) => [...chosenKeys(view)].sort();
  const view = { ...NO_VIEW, open: all };
  const closing = (chosen, folder) => withClosed(chosen, folder);

  const only = closing(choosing(view, [search]), "shop/orders");
  assert.deepEqual(keys(only), [keyOf(orders)], "with nothing else, the folder is");
  assert.deepEqual([...only.open].sort(), ["shop", "shop/empty", "users"]);
  assert.deepEqual(keys(closing(choosing(view, [search, ping]), "shop/orders")), [keyOf(ping)]);
  assert.deepEqual(keys(closing(choosing(view, [orders, search]), "shop/orders")), [keyOf(orders)]);
  assert.deepEqual(keys(closing(choosing(view, [ping, users]), "shop/orders")), [keyOf(users), keyOf(ping)].sort(), "it had nothing of it");
  // Shift goes through the folder and does not take it: the keys stay in it.
  const passing = closing({ ...choosing(view, [orders]), passing: true, also: [search, users], from: search }, "shop/orders");
  assert.deepEqual([keys(passing), passing.selected, passing.from], [[keyOf(users)], orders, orders]);

  // A team's whole folder is not chosen with others, so nothing would say that they still are.
  const [team, inside] = [item("folder", "/k"), [item("request", "/k/shop/a"), item("request", "/k/shop/b")]];
  assert.ok(isTeam(team.id));
  const closed = closing({ ...choosing(view, [team]), also: inside }, team.id);
  assert.deepEqual([keys(closed), closed.also, closed.selected], [[keyOf(team)], [], team]);
});

test("one work goes on at a time, and one that fails leaves the way free", async () => {
  const alone = oneAtATime();
  let end;
  const first = alone(() => new Promise((done) => (end = done)));
  let ran = false;
  const second = async () => {
    ran = true;
  };
  assert.equal(await alone(second), false);
  assert.equal(ran, false);
  end();
  assert.equal(await first, true);
  await assert.rejects(alone(async () => Promise.reject(new Error("no"))));
  assert.equal(await alone(second), true);
  assert.equal(ran, true);
});

test("several are done until one cannot be, and what nobody expects is said too", async () => {
  const told = [];
  const does = (outcomes) => {
    told.length = 0;
    return untilOneFails(Object.keys(outcomes), async (key) => {
      if (outcomes[key] instanceof Error) throw outcomes[key];
      return outcomes[key];
    }, (count) => told.push(count));
  };
  const ok = (data) => ({ status: "ok", data });
  assert.deepEqual(await does({ a: ok(1), b: ok(2) }), { done: [1, 2], failed: null });
  assert.deepEqual(told, [1, 2]);
  assert.deepEqual(await does({ a: ok(1), b: { status: "error", error: "x" }, c: ok(3) }), { done: [1], failed: { kind: "said", error: "x" } });
  assert.deepEqual(told, [1]);
  assert.deepEqual(await does({ a: ok(1), b: new Error("lost"), c: ok(3) }), { done: [1], failed: { kind: "unexpected", detail: "lost" } });
});

test("several go together to one place, in their order", () => {
  const item = (id) => ({ kind: "request", id: `s/${id}` });
  const five = tree([folder("s"), folder("s/x"), folder("t")], ["a", "b", "c", "d", "e"].map((id) => request(`s/${id}`, id)));
  // x, a, b, c, d, e.
  const [b, c, d] = ["b", "c", "d"].map(item);
  assert.deepEqual(spotNext(five, [b, c], -1), { inside: "s", before: item("a") });
  assert.deepEqual(spotNext(five, [b, c], 1), { inside: "s", before: item("e") });
  assert.deepEqual(spotNext(five, [c, d], 1), { inside: "s", before: null });
  assert.equal(spotNext(five, [d, item("e")], 1), null);
  // Those that are apart are put together.
  assert.deepEqual(spotNext(five, [item("a"), c], 1), { inside: "s", before: item("e") });
  assert.deepEqual(spotBeside(five, [item("a"), c], b, false), { inside: "s", before: b });
  assert.deepEqual(spotBeside(five, [b, d], c, true), { inside: "s", before: item("e") });
  assert.equal(spotBeside(five, [b, c], item("a"), true), null, "they are there");
  assert.equal(spotBeside(five, [b, c], c, true), null, "beside one of them");
  assert.equal(spotNext(five, [b, item("gone")], 1), null);
  assert.equal(spotNext(five, [], 1), null);
  assert.equal(spotNext(five, [{ kind: "folder", id: "t" }, b], 1), null, "each is in another folder");
  assert.ok(canGoIn([b, { kind: "folder", id: "s/x" }], "t") && !canGoIn([b, { kind: "folder", id: "s/x" }], "s/x"));
  assert.ok(!canGoIn([b, { kind: "folder", id: "s/x" }], null), "a request is in a collection");
  assert.ok(!canGoIn([b, c], "s") && !canGoIn([], "s"));
});

test("Shift chooses all to a row, Ctrl one more or one less, and what is in a chosen folder counts once", () => {
  const request = (id) => ({ kind: "request", id });
  const orders = { kind: "folder", id: "shop/orders" };
  const rows = rowsOf(shop, new Set(["shop", "shop/orders"]), []);
  // Shop: Orders with Search in it, Empty, the request called as a folder, Ping; Users.
  const keys = (view) => [...chosenKeys(view)].sort();
  const search = rows[2].node;
  let view = withAllTo(choosing(NO_VIEW, [orders]), rows, request("shop/orders"));
  assert.deepEqual(keys(view), ["folder:shop/empty", "folder:shop/orders", keyOf(search), "request:shop/orders"].sort());
  assert.deepEqual(view.selected, request("shop/orders"));
  assert.deepEqual(chosenIn(shop, view), [orders, { kind: "folder", id: "shop/empty" }, request("shop/orders")]);
  view = withAllTo(view, rows, { kind: "folder", id: "shop" });
  assert.deepEqual(keys(view), ["folder:shop"], "from where it started, to the other side: neither is whole, and the last one is alone");
  assert.deepEqual(chosenIn(shop, view), [{ kind: "folder", id: "shop" }]);

  view = withOther(withOther(choosing(NO_VIEW, [request("shop/ping")]), orders), request("shop/orders"));
  assert.deepEqual(chosenIn(shop, view), [orders, request("shop/orders"), request("shop/ping")], "in the order of the tree");
  view = withOther(view, request("shop/orders"));
  assert.deepEqual(keys(view), ["folder:shop/orders", "request:shop/ping"]);
  view = withOther(view, orders);
  assert.deepEqual([view.selected, view.also], [request("shop/ping"), []]);
  assert.equal(withOther(view, request("shop/ping")), view, "one stays");
  assert.deepEqual(withAllTo(NO_VIEW, rows, orders).also, []);

  // They follow what is moved, and what is gone is not there.
  view = viewAfter(withOther(choosing(NO_VIEW, [request("shop/ping")]), search), orders, "users/orders");
  assert.deepEqual(keys(view), ["request:shop/ping", keyOf(search).replace("shop/", "users/")]);
  assert.deepEqual(chosenIn(shop, view), [request("shop/ping")]);
  assert.deepEqual(chosenIn(shop, NO_VIEW), []);
});

test("Shift takes no folder that has something out of what is taken, and none with a filter", () => {
  const item = (kind, id) => ({ kind, id });
  const some = tree(
    ["a", "b", "b/in", "c"].map((id) => folder(id)),
    ["a/old 1", "a/new 1", "b/old 2", "b/new 2", "b/in/new 3", "c/old 3", "c/new 4"].map((id) => request(id, id.split("/").at(-1))),
  );
  const old = ["a/old 1", "b/old 2", "c/old 3"].map((id) => item("request", id));
  const filtered = { ...NO_VIEW, filter: "old" };
  const found = rowsOf(some, new Set(), wordsOf("old"));
  let view = withAllTo(choosing(filtered, [old[0]]), found, old[2]);
  assert.deepEqual(chosenIn(some, view), old, "only what is in sight");
  assert.equal(requestsIn(some, chosenIn(some, view)), 3);
  assert.deepEqual([...chosenKeys(view)].sort(), old.map(keyOf).sort(), "and it is what is marked");

  // The keys go through a folder, that is not chosen, and on from it.
  view = withAllTo(choosing(filtered, [old[0]]), found, item("folder", "b"));
  assert.deepEqual([view.selected, chosenIn(some, view)], [item("folder", "b"), [old[0]]]);
  assert.ok(!chosenKeys(view).has("folder:b"));
  assert.deepEqual(chosenIn(some, withAllTo(view, found, old[1])), [old[0], old[1]]);
  assert.deepEqual(chosenIn(some, withOther(view, old[2])), [old[0], old[2]], "nor with one more");
  assert.deepEqual(chosenIn(some, withOther(view, item("folder", "b"))), [old[0], item("folder", "b")], "until it is asked for");
  assert.deepEqual(chosenIn(some, choosing(view, [item("folder", "b")])), [item("folder", "b")]);

  // With no filter: b has in, with new 3, and then old 2 and new 2.
  const open = rowsOf(some, new Set(["a", "b", "b/in"]), []);
  const from = choosing(NO_VIEW, [item("request", "a/new 1")]);
  view = withAllTo(from, open, item("request", "b/old 2"));
  assert.deepEqual(chosenIn(some, view), [item("request", "a/new 1"), item("folder", "b/in"), item("request", "b/old 2")], "b is not whole, and in is");
  view = withAllTo(from, open, item("request", "b/new 2"));
  assert.deepEqual(chosenIn(some, view), [item("request", "a/new 1"), item("folder", "b")], "to its last one");
  assert.equal(requestsIn(some, chosenIn(some, view)), 4);
  view = withAllTo(from, open, item("folder", "c"));
  assert.deepEqual(chosenIn(some, view), [item("request", "a/new 1"), item("folder", "b"), item("folder", "c")], "one that is closed");
  view = withAllTo(from, open, item("folder", "b"));
  assert.deepEqual([view.selected, chosenIn(some, view)], [item("folder", "b"), [item("request", "a/new 1")]]);
});

test("a whole folder of a team is not chosen with others", () => {
  const item = (id) => ({ kind: "folder", id });
  const both = tree([folder("a"), folder("/ab"), folder("/ab/c")], []);
  const rows = rowsOf(both, new Set(["/ab"]), []);
  const view = withAllTo(choosing(NO_VIEW, [item("a")]), rows, item("/ab/c"));
  assert.deepEqual(chosenIn(both, view), [item("a"), item("/ab/c")]);
  assert.ok(!chosenKeys(view).has("folder:/ab"));
  const alone = choosing(NO_VIEW, [item("/ab")]);
  assert.ok(chosenKeys(alone).has("folder:/ab"));
  assert.deepEqual(chosenIn(both, alone), []);
  assert.deepEqual([...chosenKeys(withOther(alone, item("a")))], ["folder:a"]);
  assert.equal(withOther(view, item("/ab")), view);
});

test("a whole folder of a team has no place among the collections, and what is in it stays in it", () => {
  const item = (id) => ({ kind: "folder", id });
  const both = tree([folder("a"), folder("b"), folder("/ab"), folder("/ab/c"), folder("/ab/d")], []);
  assert.deepEqual(spotBeside(both, [item("a")], item("b"), true), { inside: null, before: null });
  assert.equal(spotNext(both, [item("b")], 1), null, "under it is a team's folder");
  assert.equal(spotNext(both, [item("/ab")], -1), null);
  assert.equal(spotBeside(both, [item("a")], item("/ab"), false), null);
  assert.equal(spotBeside(both, [item("a")], item("/ab/c"), false), null);
  assert.equal(spotBeside(both, [item("b")], item("/ab"), true), null, "nor under it");
  assert.equal(spotBeside(both, [item("/ab/c")], item("/ab"), false), null, "nor what is in it");
  assert.equal(spotBeside(both, [item("b")], item("b"), true), null, "nothing goes beside itself");
  assert.deepEqual(spotNext(both, [item("/ab/d")], -1), { inside: "/ab", before: item("/ab/c") });
});

test("a folder is ordered when somebody chose its order, and the collections when they did", () => {
  const folders = [{ ...folder("a"), ordered: true }, { ...folder("a/b"), ordered: false }, { ...folder("c"), ordered: false }];
  const of = (ordered) => buildTree({ folders, requests: [request("a/r", "R")], problems: [], changed: [], ordered });
  const ordered = (tree) => [null, "a", "a/b", "c", "a/r", "gone"].map((id) => isOrdered(tree, id));
  assert.deepEqual(ordered(of(false)), [false, true, false, false, false, false]);
  assert.deepEqual(ordered(of(true)), [true, true, false, false, false, false]);
});

test("a filter shows what has every word, in its folders", () => {
  const found = (filter) => shownRows(rowsOf(shop, new Set(), wordsOf(filter)));
  assert.deepEqual(found("SEARCH"), ["Shop", "  Orders", "    Search orders"]);
  assert.deepEqual(found("post /ord"), ["Shop", "  Orders", "    Search orders"], "its method and its address");
  assert.deepEqual(found("shop search"), ["Shop", "  Orders", "    Search orders"], "the folders above it");
  assert.deepEqual(found("empty"), ["Shop", "  Empty"], "a folder with nothing in it");
  assert.deepEqual(found("search users"), []);
  assert.equal(found("  ").length, 2, "only spaces filter nothing");
  assert.equal(requestCount(rowsOf(shop, new Set(), wordsOf("orders"))), 1);
});

test("each row says its place among those that are shown beside it", () => {
  const places = (filter) => rowsOf(shop, all, wordsOf(filter)).map(({ node, at, of }) => `${node.id} ${at}/${of}`);
  assert.deepEqual(places(""), ["shop 1/2", "shop/orders 1/4", "shop/orders/search 1/1", "shop/empty 2/4", "shop/orders 3/4", "shop/ping 4/4", "users 2/2", "users/list 1/1"]);
  assert.deepEqual(places("ping"), ["shop 1/1", "shop/ping 1/1"]);
});

test("2,000 requests are filtered in much less than a frame", () => {
  const folders = [folder("big")];
  const requests = [];
  for (let at = 0; at < 40; at += 1) folders.push(folder(`big/f${at}`, `Folder ${at}`));
  for (let at = 0; at < 2000; at += 1) requests.push(request(`big/f${at % 40}/r${at}`, `Request number ${at}`, `/things/${at}/parts?of=${at * 7}`));
  const big = tree(folders, requests);
  assert.equal(big.count, 2000);
  const times = [];
  for (const filter of ["r", "re", "request 199", "nothing has this", "folder 7 parts"]) {
    for (let time = 0; time < 20; time += 1) {
      const start = performance.now();
      rowsOf(big, new Set(), wordsOf(filter));
      times.push(performance.now() - start);
    }
  }
  times.sort((a, b) => a - b);
  const typical = times[times.length / 2];
  assert.ok(typical < 8, `half of them took more than ${typical.toFixed(1)} ms`);
  assert.equal(requestCount(rowsOf(big, new Set(), wordsOf("/things/199/"))), 1);
});

test("the arrows move the selection and stop at the ends", () => {
  assert.equal(movedTo("ArrowDown", -1, 3, 2), 0);
  assert.equal(movedTo("ArrowDown", 2, 3, 2), 2);
  assert.equal(movedTo("ArrowUp", 0, 3, 2), 0);
  assert.equal(movedTo("PageDown", 0, 9, 4), 4);
  assert.equal(movedTo("PageUp", 3, 9, 4), 0);
  assert.equal(movedTo("End", 0, 9, 4), 8);
  assert.equal(movedTo("a", 0, 9, 4), null);
  assert.equal(movedTo("End", -1, 0, 4), null);
  const rows = rowsOf(shop, all, []);
  assert.equal(parentIndex(rows, 2), 1);
  assert.equal(parentIndex(rows, 5), 0);
  assert.equal(parentIndex(rows, 6), -1);
});

test("only the rows in sight are drawn", () => {
  assert.deepEqual(inSight(0, 260, 26, 2000, 2), { from: 0, to: 12 });
  assert.deepEqual(inSight(2600, 260, 26, 2000, 2), { from: 98, to: 112 });
  assert.deepEqual(inSight(52_000, 260, 26, 2000, 2), { from: 1998, to: 2000 });
  assert.deepEqual(inSight(52_000, 260, 26, 3, 2), { from: 3, to: 3 }, "the scroll of the rows that a filter took away");
  assert.deepEqual(inSight(0, 0, 0, 5), { from: 0, to: 0 }, "before it is measured");
});

test("a request goes in a folder, and a folder never inside itself", () => {
  const ping = { kind: "request", id: "shop/ping" };
  const orders = { kind: "folder", id: "shop/orders" };
  assert.ok(canGoIn([ping], "users") && canGoIn([ping], "shop/orders"));
  assert.ok(!canGoIn([ping], "shop") && !canGoIn([ping], null));
  assert.ok(canGoIn([orders], null) && canGoIn([orders], "users"));
  assert.ok(!canGoIn([orders], "shop") && !canGoIn([orders], "shop/orders") && !canGoIn([orders], "shop/orders/deep"));
  assert.ok(canGoIn([{ kind: "folder", id: "shop/o" }], "shop/orders"), "a name that starts the same is another folder");
  assert.ok(!canGoIn([{ kind: "folder", id: "shop" }], null));
  // What a team shares stays in its folder, and what is the person's out of it.
  const theirs = { kind: "request", id: "/ab/shop/r" };
  const inner = { kind: "folder", id: "/ab/shop/orders" };
  assert.ok(canGoIn([theirs], "/ab/users") && canGoIn([inner], "/ab"));
  assert.ok(!canGoIn([theirs], "/ab") && !canGoIn([theirs], "users") && !canGoIn([theirs], "/cd/users"));
  assert.ok(!canGoIn([inner], null) && !canGoIn([orders], "/ab") && !canGoIn([ping], "/ab/shop"));
  assert.ok(!canGoIn([{ kind: "folder", id: "/ab" }], null) && !canGoIn([{ kind: "folder", id: "/ab" }], "/cd"));
});

test("what is renamed or moved goes on being selected, and open", () => {
  const view = { ...NO_VIEW, selected: { kind: "request", id: "shop/orders/search" }, open: new Set(["shop", "shop/orders", "shopping"]), filter: "" };
  const after = viewAfter(view, { kind: "folder", id: "shop" }, "store");
  assert.deepEqual(after.selected, { kind: "request", id: "store/orders/search" });
  assert.deepEqual([...after.open], ["store", "store/orders", "shopping"]);
  const same = viewAfter({ ...view, selected: { kind: "request", id: "shop/orders" } }, { kind: "folder", id: "shop/orders" }, "shop/old");
  assert.deepEqual(same.selected, { kind: "request", id: "shop/orders" }, "a request with the folder's own id");
  const shownNow = revealed({ ...NO_VIEW, filter: "x" }, { kind: "request", id: "a/b/c" });
  assert.deepEqual([...shownNow.open].sort(), ["a", "a/b"]);
  assert.equal(shownNow.filter, "");
  assert.equal(folderSelected(view), "shop/orders");
  assert.equal(folderSelected(NO_VIEW), null);
  assert.deepEqual(namesTo(shop, "shop/orders"), ["Shop", "Orders"]);
  assert.equal(shop.nodes.get(keyOf({ kind: "request", id: "shop/orders" })).name, "A request called as a folder");
});

const row = (name, value, change = {}) => ({ name, value, enabled: true, description: null, ...change });
const file = {
  method: "GET",
  url: "{{base}}/orders/{id}",
  query: [row("q", "a b&c", { description: "What to look for" }), row("flag", null), row("page", "1", { enabled: false }), row("empty", "")],
  path: { id: "7" },
  headers: [row("X-On", "1", { description: "Why" }), row("X-Off", null, { enabled: false })],
  auth: null,
  body: { type: "text", kind: "json", text: "{}", variables: false },
  followRedirects: null,
  times: { connect: null, whole: null },
  description: null,
};
const item = (change = {}, version = 1) => ({ id: "shop/search", name: "Search", version, credentials: [], edited: { ...file, ...change } });
const open = (change) => shown(NO_TABS, item(change));
const type = (tabs, write) => edited(tabs, tabs.tabs[0].id, write);

test("a team's folder is above its collections, and in none", () => {
  const folder = (id, name, team = null) => ({ id, name, team, problem: null });
  const request = { id: "/ab/shop/r", name: "R", says: { kind: "loaded", method: "GET", url: "/r" } };
  const all = buildTree({ folders: [folder("shop", "Shop"), folder("/ab", "Repository", "/work/r"), folder("/ab/shop", "Theirs")], requests: [request], problems: [], changed: [] });
  assert.deepEqual(all.collections.map(({ id }) => id), ["shop", "/ab"]);
  assert.deepEqual(namesTo(all, "/ab/shop"), ["Repository", "Theirs"]);
  assert.deepEqual(["shop", "/ab", "/ab/shop"].map(parentOf), [null, null, "/ab"]);
  assert.deepEqual(["shop/a", "/ab", "/ab/shop/r"].map(teamOf), [null, "/ab", "/ab"]);
  assert.deepEqual(["shop", "", "/ab", "/ab/shop"].map(isTeam), [false, false, true, false]);
});

test("a saved request is shown as its file says it, and nothing changes until it is edited", () => {
  const tabs = open();
  const [tab] = tabs.tabs;
  assert.equal(tab.address, "{{base}}/orders/{id}?q=a%20b%26c&flag&empty=");
  assert.equal(isChanged(tab), false);
  assert.deepEqual(editedItem(tab), { ...file, headers: [file.headers[0], { ...file.headers[1], value: "" }] });
  assert.equal(tabs.active, tab.id);
  const { folder: where, saved: which, body } = draftItem(tab);
  assert.deepEqual([where, which, body], ["shop", { id: "shop/search", version: 1 }, file.body]);
});

const part = (name, change) => ({ name, value: null, file: null, contentType: null, enabled: true, description: null, ...change });
const bodies = [
  { type: "none" },
  { type: "text", kind: "xml", text: "<a/>", variables: true },
  { type: "textFile", kind: "json", file: "../a.json" },
  { type: "form", fields: [row("a", "1", { description: "What" }), row("b", "", { enabled: false })] },
  { type: "multipart", parts: [part("a", { value: "1", contentType: "text/csv" }), part("b", { file: "a b.png", enabled: false })] },
  { type: "file", file: "a.bin" },
  { type: "graphql", query: "query A { a }", file: null, queryVariables: "", operation: "A", variables: false },
  { type: "graphql", query: "", file: "a.graphql", queryVariables: "{}", operation: "", variables: true },
];

test("a body of any type is what its file says until it is edited", () => {
  for (const body of bodies) {
    const [tab] = open({ body }).tabs;
    assert.equal(isChanged(tab), false, body.type);
    if (body.type !== "none") assert.deepEqual(draftItem(tab).body, body);
    assert.equal(hasBody(tab.body), body.type !== "none");
    const ids = [...tab.query, ...tab.headers, ...tab.body.fields, ...tab.body.parts].map(({ id }) => id);
    assert.ok(new Set(ids).size === ids.length && ids.every((id) => id < tab.nextRow), "each row has an id of its own");
  }
});

test("changing the kind of body keeps what was written for the others", () => {
  const kind = (tabs, kind) => type(tabs, ({ body }) => ({ body: { ...body, kind } }));
  let tabs = open({ body: bodies[3] });
  const before = tabs.tabs[0].nextRow;
  tabs = type(kind(tabs, "multipart"), (now) => withPart(now, now.nextRow, { name: "photo" }));
  tabs = type(tabs, (now) => withPart(now, before, { isFile: true, file: "a.png" }));
  assert.equal(tabs.tabs[0].nextRow, before + 1);
  assert.deepEqual(editedItem(tabs.tabs[0]).body, { type: "multipart", parts: [part("photo", { file: "a.png" })] });
  assert.ok(isChanged(tabs.tabs[0]));
  tabs = kind(tabs, "form");
  assert.equal(isChanged(tabs.tabs[0]), false, "the form is as it was");
  tabs = type(tabs, (now) => withField(now, now.body.fields[1].id, { value: "2" }));
  assert.ok(isChanged(tabs.tabs[0]));
  tabs = type(tabs, (now) => withoutField(now, now.body.fields[0].id));
  assert.deepEqual(editedItem(tabs.tabs[0]).body.fields.map(({ name, value }) => [name, value]), [["b", "2"]]);
  tabs = type(kind(tabs, "graphql"), ({ body }) => ({ body: { ...body, query: "{ a }" } }));
  tabs = type(tabs, ({ body }) => ({ body: { ...body, fromFile: true, file: "a.graphql" } }));
  assert.equal(editedItem(tabs.tabs[0]).body.file, "a.graphql");
  tabs = type(tabs, ({ body }) => ({ body: { ...body, fromFile: false } }));
  assert.equal(editedItem(tabs.tabs[0]).body.query, "{ a }", "what was written here is not lost by a file");
  tabs = type(kind(tabs, "multipart"), (now) => withoutPart(now, before));
  assert.equal(isChanged(tabs.tabs[0]), true, "its file has a form");
  assert.equal(isChanged(kind(open({ body: bodies[0] }), "file").tabs[0]), false, "one with no file is none");
});

const AUTHS = [
  { type: "none" },
  { type: "basic", username: "ana", password: "{{password}}" },
  { type: "bearer", token: "{{token}}" },
  { type: "apiKey", name: "X-Key", value: "{{key}}", place: "query" },
  { type: "aws", accessKey: "{{access}}", secretKey: "{{secret}}", sessionToken: null, region: "eu-west-1", service: "s3" },
  { type: "aws", accessKey: "{{access}}", secretKey: "{{secret}}", sessionToken: "{{session}}", region: "eu-west-1", service: "s3" },
];

test("an authentication of any type is what its file says until it is edited", () => {
  for (const auth of [null, ...AUTHS]) {
    const tabs = open({ auth });
    assert.deepEqual(editedItem(tabs.tabs[0]).auth, auth);
    assert.deepEqual(draftItem(tabs.tabs[0]).auth, auth);
    assert.ok(!isChanged(tabs.tabs[0]));
  }
  // The core may write its fields in another order.
  const { type: kind, ...rest } = AUTHS[3];
  assert.ok(!isChanged(open({ auth: { ...rest, type: kind } }).tabs[0]));
});

test("changing the type of authentication keeps what was written for the others", () => {
  let tabs = open({ auth: AUTHS[1] });
  tabs = type(tabs, ({ auth }) => ({ auth: { ...auth, kind: "bearer", token: "t" } }));
  assert.deepEqual(editedItem(tabs.tabs[0]).auth, { type: "bearer", token: "t" }, "and only its own is sent");
  assert.ok(isChanged(tabs.tabs[0]));
  tabs = type(tabs, ({ auth }) => ({ auth: { ...auth, kind: "basic" } }));
  assert.ok(!isChanged(tabs.tabs[0]));
});

test("a new request with a credential of any type is not closed without asking", () => {
  const [blank] = opened(NO_TABS).tabs;
  for (const name of ["username", "password", "token", "keyName", "keyValue", "accessKey", "secretKey", "sessionToken", "region", "service"]) {
    assert.ok(isChanged({ ...blank, auth: { ...blank.auth, [name]: "a" } }), name);
  }
});

test("whether redirects are followed is what the file says until it is edited", () => {
  for (const [followRedirects, redirects] of [[null, "inherit"], [true, "follow"], [false, "stay"]]) {
    const tabs = open({ followRedirects });
    assert.equal(tabs.tabs[0].redirects, redirects);
    assert.equal(editedItem(tabs.tabs[0]).followRedirects, followRedirects);
    assert.equal(draftItem(tabs.tabs[0]).followRedirects, followRedirects);
    assert.ok(!isChanged(tabs.tabs[0]));
    assert.ok(isChanged(type(tabs, () => ({ redirects: redirects === "stay" ? "inherit" : "stay" })).tabs[0]));
  }
  assert.ok(isChanged(type(opened(NO_TABS), () => ({ redirects: "stay" })).tabs[0]));
});

test("the times of a send are what the file says until they are edited", () => {
  for (const [times, typed] of [
    [{ connect: null, whole: null }, { connect: "", whole: "" }],
    [{ connect: 2, whole: null }, { connect: "2", whole: "" }],
    [{ connect: null, whole: 4_294_967_295 }, { connect: "", whole: "4294967295" }],
  ]) {
    const tabs = open({ times });
    assert.deepEqual(tabs.tabs[0].times, typed);
    assert.deepEqual(editedItem(tabs.tabs[0]).times, times);
    assert.deepEqual(draftItem(tabs.tabs[0]).times, times);
    assert.ok(!isChanged(tabs.tabs[0]));
    for (const change of [{ connect: "7" }, { whole: "7" }]) assert.ok(isChanged(type(tabs, (now) => ({ times: { ...now.times, ...change } })).tabs[0]));
  }
  // Without it, its folder says it again.
  const [without] = type(open({ times: { connect: 2, whole: 9 } }), (now) => ({ times: { ...now.times, whole: "" } })).tabs;
  assert.deepEqual(editedItem(without).times, { connect: 2, whole: null });
  assert.ok(isChanged(without));
  assert.ok(isChanged(type(opened(NO_TABS), () => ({ times: { connect: "", whole: "5" } })).tabs[0]), "a new request");
});

test("what is typed and is no time is never taken for another, nor for none", () => {
  for (const text of ["0", "-1", "1.5", "5a", "5 s", "abc", "4294967296", "1e3"]) {
    assert.ok(isNoTime(text), text);
    const [tab] = type(open(), () => ({ times: { connect: text, whole: "" } })).tabs;
    // The core saves nothing with a zero, and sends nothing with it.
    assert.deepEqual([editedItem(tab).times.connect, draftItem(tab).times.connect, isChanged(tab)], [0, 0, true], text);
    assert.equal(tab.times.connect, text, "it stays as it is typed, to be put right");
  }
  for (const text of ["", " ", "1", " 30 ", "4294967295"]) assert.ok(!isNoTime(text), text);
});

test("the documentation of a tab is its file's until it is written, and comes back with it", () => {
  const says = "# One\n\nTwo";
  const tabs = open({ description: says });
  assert.equal(tabs.tabs[0].description, says);
  assert.equal(isChanged(tabs.tabs[0]), false);
  // Nothing of it is sent.
  assert.ok(!("description" in draftItem(tabs.tabs[0])));
  const without = type(tabs, () => ({ description: "" }));
  assert.ok(isChanged(without.tabs[0]));
  assert.equal(editedItem(without.tabs[0]).description, null);
  assert.ok(isChanged(type(opened(NO_TABS), () => ({ description: "a" })).tabs[0]), "a new request");
  const [{ written }] = openTabItems(without, []);
  const [back] = restored([{ place: { kind: "saved", opened: item({ description: says }) }, active: true, pinned: false, written, missing: [] }]).tabs;
  assert.deepEqual([back.description, isChanged(back)], ["", true]);
});

test("the times that are written in a tab come back with it", () => {
  const tabs = type(open(), () => ({ times: { connect: "3", whole: "" } }));
  const [{ written }] = openTabItems(tabs, []);
  assert.deepEqual(written.edited.times, { connect: 3, whole: null });
  const opened = item();
  const [back] = restored([{ place: { kind: "saved", opened }, active: true, pinned: false, written, missing: [] }]).tabs;
  assert.deepEqual(back.times, { connect: "3", whole: "" });
  assert.ok(isChanged(back));
});

const past = (change = {}) => ({
  id: 7,
  at: 1,
  environment: "Production",
  folder: "shop",
  method: "POST",
  address: "https://a.test/{id}?q=1",
  path: { id: "7" },
  headers: [row("X-A", "1")],
  auth: AUTHS[2],
  body: { type: "text", kind: "json", text: "{}", variables: false },
  followRedirects: false,
  missing: ["X-Token"],
  withoutBody: false,
  kept: "whole",
  ...change,
});

test("a send of the history opens in a tab of its own, which has nothing to save", () => {
  const before = open();
  const tabs = openedAgain(before, past(), () => true);
  assert.deepEqual([tabs.tabs.length, tabs.active, tabs.tabs[0]], [2, 2, before.tabs[0]]);
  const tab = tabs.tabs[1];
  assert.deepEqual(tab.place, { ...tab.place, kind: "new", folder: "shop" });
  assert.deepEqual([tab.missing, tab.past.id, tab.past.environment], [["X-Token"], 7, "Production"]);
  const { method, address, path, auth, body, headers } = draftItem(tab);
  assert.deepEqual({ method, address, path, auth, body }, { method: "POST", address: "https://a.test/{id}?q=1", path: { id: "7" }, auth: AUTHS[2], body: past().body });
  assert.equal(headers[0].name, "X-A");
  assert.equal(draftItem(tab).followRedirects, false);
  // The history does not say its times: they are its folder's.
  assert.deepEqual(draftItem(tab).times, { connect: null, whole: null });
  assert.ok(!isChanged(tab));
  assert.ok(isChanged(edited(tabs, 2, () => ({ method: "PUT" })).tabs[1]));
  // The same one again is another tab: the first may have been written in.
  assert.equal(openedAgain(tabs, past(), () => true).tabs.length, 3);
});

test("a send whose folder is gone opens in none, and gets nothing of another", () => {
  const [tab] = openedAgain(NO_TABS, past(), () => false).tabs;
  assert.equal(draftItem(tab).folder, null);
  // What is pasted goes in another tab, or its answer would be taken for the pasted one's.
  assert.equal(pasted(openedAgain(NO_TABS, past({ address: "", path: {}, headers: [], auth: null, body: { type: "none" } }), () => false), command(), 1).tabs.length, 2);
});

test("a new request with only a body of any kind is not closed without asking", () => {
  const isLost = (write) => isChanged(type(opened(NO_TABS), write).tabs[0]);
  assert.equal(isLost(({ body }) => ({ body: { ...body, kind: "multipart", fromFile: true } })), false);
  assert.ok(isLost(({ body }) => ({ body: { ...body, file: "a.bin" } })));
  for (const written of ["query", "queryVariables", "operation"]) assert.ok(isLost(({ body }) => ({ body: { ...body, [written]: "a" } })), written);
  assert.ok(isLost((now) => withField(now, 1, { name: "a" })));
  assert.ok(isLost((now) => withPart(now, 1, { isFile: true })));
});

const command = (change) => ({ shell: "bash", method: "POST", address: "https://a.test/{{b}}?c=1", headers: [row("X-A", "1")], body: { type: "none" }, leftOut: [], variables: [], ...change });

test("a command that is pasted fills a tab with nothing written, and no other", () => {
  let tabs = opened(NO_TABS);
  tabs = pasted(tabs, command({ body: { type: "file", file: "a.bin" } }), 1);
  assert.equal(tabs.tabs.length, 1);
  const [{ method, address, query, headers, body, pasted: report, place }] = tabs.tabs;
  assert.deepEqual([method, address, place.kind], ["POST", "https://a.test/{{b}}?c=1", "new"]);
  assert.deepEqual([...query, ...headers].map(({ id, name, value }) => [id, name, value]), [[1, "c", "1"], [2, "X-A", "1"]]);
  assert.deepEqual([body.kind, body.file], ["file", "a.bin"]);
  assert.deepEqual(report, { shell: "bash", leftOut: [], variables: [], files: ["a.bin"] });
  assert.equal(noticeClosed(tabs, 1, "pasted").tabs[0].pasted, null);
  // What is written in the first one stays.
  tabs = pasted(tabs, command({ leftOut: [{ what: "--insecure", why: "unsafe" }] }), 1);
  assert.deepEqual([tabs.tabs.length, tabs.active, tabs.tabs[1].pasted.leftOut.length], [2, 2, 1]);
  assert.equal(tabs.tabs[0].body.file, "a.bin");
  const beside = pasted(open(), command(), 1);
  assert.deepEqual([beside.tabs.length, beside.active, beside.tabs[1].pasted], [2, 2, null], "a saved request is never written over");
  assert.equal(pasted(NO_TABS, command(), null).tabs.length, 1);
});

test("only a whole command is read as one in an address", () => {
  for (const text of ["curl https://a", " $ curl -X POST a", "CURL.EXE 'a'", "curl \\\n  a"]) assert.ok(isCurl(text), text);
  for (const text of ["https://a/curl b", "curl", "curly a", "https://curl .test"]) assert.ok(!isCurl(text), text);
});

test("an edit changes its own part alone, and undoing it leaves nothing to save", () => {
  const changedQuery = (query) => ({ ...editedItem(open().tabs[0]), query });
  const value = type(open(), (now) => withParameter(now, 1, { value: "z" }));
  assert.ok(isChanged(value.tabs[0]));
  assert.deepEqual(editedItem(value.tabs[0]), changedQuery([{ ...file.query[0], value: "z" }, ...file.query.slice(1)]));
  const address = type(open(), (now) => withAddress(now, now.address.replace("flag", "flags")));
  assert.deepEqual(editedItem(address.tabs[0]), changedQuery([file.query[0], row("flags", null), ...file.query.slice(2)]));
  assert.equal(isChanged(type(value, (now) => withParameter(now, 1, { value: "a b&c" })).tabs[0]), false);
  const blank = type(open(), (now) => withHeader(now, now.nextRow, { name: "" }));
  assert.equal(isChanged(blank.tabs[0]), false, "a row with nothing in it");
  const none = type(open({ body: { type: "none" } }), (now) => ({ body: { ...now.body, kind: "none" } }));
  assert.equal(isChanged(none.tabs[0]), false, "no body is no body");
  const body = type(open({ body: { type: "file", file: "a.bin" } }), (now) => ({ body: { ...now.body, kind: "json" } }));
  assert.ok(isChanged(body.tabs[0]), "the file's is gone");
});

test("what is written while it is being saved is still to be saved", () => {
  const before = type(open(), () => ({ method: "POST" }));
  const sent = editedItem(before.tabs[0]);
  const after = saved(type(before, () => ({ method: "PUT" })), before.tabs[0].id, item({}, 2), sent);
  assert.ok(isChanged(after.tabs[0]));
  assert.deepEqual(shownItems(after), [{ id: "shop/search", version: 2 }]);
  assert.equal(isChanged(saved(before, before.tabs[0].id, item({}, 2), sent).tabs[0]), false);
});

test("a tab takes what its file says now only when nothing of its own is lost", () => {
  const theirs = item({ method: "DELETE" }, 2);
  const [clean] = readAgain(open(), theirs).tabs;
  assert.deepEqual([clean.method, clean.place.version, clean.reading], ["DELETE", 2, 2], "its editor starts again");
  const dirty = type(open(), () => ({ method: "PUT" }));
  assert.deepEqual([readAgain(dirty, theirs).tabs[0].method, readAgain(dirty, theirs).tabs[0].place.version], ["PUT", 1]);
  assert.equal(readAgain(dirty, theirs, true).tabs[0].method, "DELETE", "the person chose it");
  const other = opened(open());
  assert.equal(readAgain(other, theirs).active, other.active, "another tab stays in front");
  assert.equal(readAgain(NO_TABS, theirs), NO_TABS, "it was closed");
  assert.equal(shown(other, theirs).tabs.length, 2, "it is never open twice");
  assert.equal(shown(other, theirs).active, open().active);
});

test("closing asks about a request whose file is gone, which is only in its tab", () => {
  const tabs = open();
  const ids = [tabs.tabs[0].id];
  const changed = (kind) => [{ id: "shop/search", now: { kind } }];
  assert.equal(unsaved(tabs, ids).length, 0);
  assert.equal(unsaved(tabs, ids, changed("another")).length, 0);
  assert.equal(unsaved(tabs, ids, changed("gone")).length, 1);
  assert.equal(changeOf(tabs.tabs[0], changed("gone")).kind, "gone");
  assert.equal(changeOf(opened(NO_TABS).tabs[0], changed("gone")), null);
});

test("a tab follows its request to its new name and place", () => {
  const tabs = opened(open(), "shop/orders");
  const at = (id) => ({ id, files: [] });
  const [first, second] = relocated(tabs, { kind: "folder", id: "shop" }, at("store"), []).tabs;
  assert.equal(first.place.request, "store/search");
  assert.equal(second.place.folder, "store/orders");
  assert.equal(relocated(tabs, { kind: "request", id: "shop/search" }, at("users/find"), []).tabs[0].place.request, "users/find");
  assert.equal(named(tabs, () => undefined), tabs);
  assert.equal(named(tabs, () => "Find").tabs[0].place.name, "Find");
});

test("a tab goes on naming its files when its request moves", () => {
  const part = (file) => ({ ...row("f", null), file, contentType: null });
  // Its file has one, and the tab another that is not saved. A second tab is beside it.
  let tabs = open({ body: { type: "multipart", parts: [part("a.png"), row("b", "1")].map((one) => ({ file: null, contentType: null, ...one })) } });
  tabs = opened(tabs, "shop");
  const withFile = (tab, file) => ({ ...tab, body: { ...tab.body, file } });
  tabs = { ...tabs, tabs: tabs.tabs.map((tab, at) => withFile(tab, at === 0 ? "c.json" : "a.png")) };
  tabs = opened(tabs);
  tabs = { ...tabs, tabs: tabs.tabs.map((tab, at) => (at === 2 ? withFile(tab, "a.png") : tab)) };
  const files = namedFiles(tabs);
  const search = { kind: "request", id: "shop/search" };
  assert.deepEqual(files, [
    { from: search, file: "c.json" },
    { from: search, file: "a.png" },
    { from: { kind: "folder", id: "shop" }, file: "a.png" },
  ]);
  assert.equal(isChanged(tabs.tabs[0]), false, "what it has for another type of body is not to be saved");
  const [first, second, third] = relocated(tabs, search, { id: "shop/old/search", files: ["../c.json", "../a.png", "a.png"] }, files).tabs;
  assert.deepEqual([first.body.file, first.body.parts[0].file, first.body.parts[1].file], ["../c.json", "../a.png", ""]);
  assert.equal(isChanged(first), false, "its file says the same");
  assert.deepEqual([second.body.file, third.body.file], ["a.png", "a.png"], "they are where they were");
});

test("a new request goes on naming its files once it is saved in another folder", () => {
  let tabs = opened(NO_TABS, "shop/orders");
  tabs = type(tabs, (now) => ({ body: { ...now.body, kind: "file", file: "a.bin" } }));
  tabs = type(tabs, (now) => withPart(now, now.nextRow, { name: "f", isFile: true, file: "b.png" }));
  tabs = type(tabs, (now) => ({ body: { ...now.body, kind: "file" } }));
  const [tab] = tabs.tabs;
  const [sent, files] = [editedItem(tab), filesOfTab(tab)];
  assert.deepEqual(files, ["a.bin", "b.png"]);
  const now = { opened: item({ body: { type: "file", file: "orders/a.bin" } }), files: ["orders/a.bin", "orders/b.png"] };
  const [after] = savedAsNew(tabs, tab.id, now, sent, files).tabs;
  assert.deepEqual([after.body.file, after.body.parts[0].file], ["orders/a.bin", "orders/b.png"]);
  assert.equal(after.place.request, "shop/search");
  assert.equal(isChanged(after), false);
});

test("a new request is offered the end of its address as its name", () => {
  for (const [address, name] of [
    ["https://api.example.com/v1/users?q=1#top", "users"],
    ["https://api.example.com/users/{id}", "users"],
    ["https://api.example.com", "api.example.com"],
    ["/orders/", "orders"],
    ["", ""],
  ]) {
    assert.equal(suggestedName(address), name, address);
  }
});

/** The tabs after the app started again, when the core could keep all that they had. `files` are
 *  the requests' as they are by then. */
function again(tabs, files = {}, changed = []) {
  return restored(
    openTabItems(tabs, changed).map(({ place, active, pinned, written, missing }) => {
      if (place.kind === "new") return { place, active, pinned, written, missing };
      const opened = files[place.shown.id];
      return { place: opened === undefined ? { kind: "lost", request: place.shown.id } : { kind: "saved", opened }, active, pinned, written, missing };
    }),
  );
}

test("the tabs come back as they were", () => {
  let tabs = opened(opened(NO_TABS), "shop");
  tabs = edited(tabs, 2, (now) => ({ ...withAddress(now, "https://a.test/{id}?a=1&b"), method: "PUT" }));
  tabs = edited(tabs, 2, (now) => withHeader(now, now.nextRow, { name: "X-A", value: "1", enabled: false }));
  tabs = edited(tabs, 2, (now) => ({ path: { ...now.path, id: "7" } }));
  // Each kind of body has something, and the others keep theirs.
  tabs = edited(tabs, 2, (now) => ({ body: { ...now.body, text: "{{a}}", query: "{ a }", queryVariables: "{}", operation: "A", variables: false, file: "a.bin" } }));
  tabs = edited(tabs, 2, (now) => withField(now, now.nextRow, { name: "f", value: "1" }));
  tabs = edited(tabs, 2, (now) => withPart(now, now.nextRow, { name: "p", isFile: true, file: "b.png" }));
  for (const [kind, fromFile] of [["xml", false], ["text", true], ["form", true], ["multipart", false], ["file", false], ["none", true], ["graphql", false], ["graphql", true]]) {
    const before = edited(tabs, 2, (now) => ({ body: { ...now.body, kind, fromFile } }));
    const after = again(before);
    assert.equal(after.active, 2);
    assert.deepEqual(after.tabs.map(({ place }) => place), before.tabs.map(({ place }) => place));
    assert.deepEqual(editedItem(after.tabs[1]), editedItem(before.tabs[1]));
    const { text, query, queryVariables, operation, variables, file, fields, parts, ...rest } = after.tabs[1].body;
    assert.deepEqual([text, query, queryVariables, operation], ["{{a}}", "{ a }", "{}", "A"]);
    assert.deepEqual([variables, file, fields.length, parts.length, rest], [false, "a.bin", 1, 1, { kind, fromFile }]);
    // No two rows have the same id.
    const ids = [...after.tabs[1].query, ...after.tabs[1].headers, ...fields, ...parts].map(({ id }) => id);
    assert.equal(new Set(ids).size, ids.length);
    assert.ok(Math.max(...ids) < after.tabs[1].nextRow);
  }
  assert.deepEqual(restored([]), NO_TABS);
});

test("a saved request comes back with what its file says now, or with what was written over it", () => {
  const file = (method, version) => {
    const { place, ...tab } = shown(NO_TABS, item()).tabs[0];
    return { id: place.request, name: place.name, version, credentials: [], edited: { ...editedItem(tab), method } };
  };
  const first = shown(NO_TABS, file("GET", 1));
  const { request } = first.tabs[0].place;
  const same = again(first, { [request]: file("DELETE", 4) });
  assert.equal(openTabItems(first, [])[0].written, null);
  assert.deepEqual([same.tabs[0].method, same.tabs[0].place.version, isChanged(same.tabs[0])], ["DELETE", 4, false]);

  const mine = edited(first, 1, () => ({ method: "PUT" }));
  const over = again(mine, { [request]: file("DELETE", 0) }).tabs[0];
  assert.deepEqual([over.method, over.place.was.method, over.place.version, isChanged(over)], ["PUT", "DELETE", 0, true]);
  const lost = again(mine).tabs[0];
  assert.deepEqual([lost.method, lost.place.request, lost.place.version, isChanged(lost)], ["PUT", request, 0, true]);
  // What it shows of a file that is gone is only there.
  assert.notEqual(openTabItems(first, [{ id: request, now: { kind: "gone" } }])[0].written, null);
});

test("a tab says what was not kept until the person closes that", () => {
  const [tab] = openTabItems(opened(NO_TABS), []);
  const tabs = restored([{ ...tab, missing: ["Authorization"] }]);
  assert.deepEqual(openTabItems(tabs, [])[0].missing, ["Authorization"]);
  assert.deepEqual(noticeClosed(tabs, 1, "missing").tabs[0].missing, []);
});

const ids = (tabs) => tabs.tabs.map(({ id }) => id);

test("the tabs that are pinned are always the first ones", () => {
  let tabs = [1, 2, 3, 4].reduce((tabs) => opened(tabs), NO_TABS);
  tabs = pinned(pinned(tabs, 3, true), 2, true);
  assert.deepEqual(ids(tabs), [3, 2, 1, 4]);
  assert.deepEqual(ids(moved(tabs, 4, 0)), [3, 2, 4, 1]);
  assert.deepEqual(ids(moved(tabs, 3, 3)), [2, 3, 1, 4]);
  assert.deepEqual(ids(pinned(tabs, 3, false)), [2, 3, 1, 4]);
  // They come back pinned.
  assert.deepEqual(again(tabs).tabs.map((tab) => tab.pinned), [true, true, false, false]);
  assert.equal(readAgain(pinned(shown(NO_TABS, item()), 1, true), item("PUT")).tabs[0].pinned, true);
});

test("a copy of a tab is a new request beside it, in the same folder", () => {
  const times = { connect: "2", whole: "90" };
  let tabs = opened(edited(shown(NO_TABS, item()), 1, () => ({ method: "PUT", times })));
  tabs = duplicated(pinned(tabs, 1, true), 1);
  assert.deepEqual([ids(tabs), tabs.active], [[1, 3, 2], 3]);
  const [saved, copy] = tabs.tabs;
  assert.deepEqual(editedItem(copy), editedItem(saved));
  assert.deepEqual(copy.times, times);
  const folder = saved.place.request.slice(0, saved.place.request.lastIndexOf("/"));
  assert.deepEqual([copy.place, copy.pinned], [{ kind: "new", number: 2, folder }, false]);
  assert.equal(duplicated(tabs, 9), tabs);
});

/** Tab `id` closed and opened again, as the core gives it back. */
const closedAndBack = (tabs, id, files, change = (tabs) => tabs) => {
  const [{ tab, at }] = closedItems(tabs, [id], []);
  const { place } = tab;
  const opened = place.kind === "saved" ? files[place.shown.id] : undefined;
  const back = place.kind === "new" ? tab : { ...tab, place: opened ? { kind: "saved", opened } : { kind: "lost", request: place.shown.id } };
  return reopened(change(closed(tabs, [id])), { tab: back, at, more: false });
};

test("a tab that was closed comes back where it was, in front", () => {
  let tabs = [1, 2, 3].reduce((tabs) => opened(tabs), NO_TABS);
  tabs = edited(tabs, 2, () => ({ method: "PUT" }));
  tabs = edited(tabs, 2, (now) => withAddress(now, "/two"));
  const back = closedAndBack(tabs, 2, {});
  assert.deepEqual([ids(back), back.active, back.tabs[1].method, back.tabs[1].place.number], [[1, 4, 3], 4, "PUT", 2]);
  // Its number is another tab's by now.
  const taken = closedAndBack(tabs, 2, {}, (tabs) => opened(tabs));
  assert.deepEqual(taken.tabs.map((tab) => tab.place.number), [1, 4, 3, 2]);
  // One with nothing written is not worth it.
  assert.deepEqual(closedItems(tabs, [1, 3], []), []);
});

test("a request that is open again already is not opened twice", () => {
  const says = item();
  const files = { [says.id]: says };
  const reopen = (tabs) => closedAndBack(tabs, 1, files, (tabs) => opened(shown(tabs, says)));
  const same = reopen(shown(NO_TABS, says));
  assert.deepEqual([same.tabs.length, same.active], [2, 2]);
  // What was written in the closed one is not lost, nor put over the other.
  const mine = reopen(edited(shown(NO_TABS, says), 1, () => ({ method: "PATCH" })));
  assert.equal(mine.tabs.length, 3);
  const [first] = mine.tabs;
  assert.deepEqual([first.method, first.place.kind, mine.active === first.id], ["PATCH", "new", true]);
});

test("only what a file does not have, and nobody changed there, is saved on its own", () => {
  const says = item();
  let tabs = opened(shown(NO_TABS, says));
  tabs = edited(tabs, 2, () => ({ method: "PUT" }));
  assert.deepEqual(waitingToSave(tabs, []), []);
  tabs = edited(tabs, 1, () => ({ method: "PUT" }));
  assert.deepEqual(waitingToSave(tabs, []).map(({ id }) => id), [1]);
  for (const now of [{ kind: "another" }, { kind: "gone" }]) assert.deepEqual(waitingToSave(tabs, [{ id: says.id, now }]), []);
});
