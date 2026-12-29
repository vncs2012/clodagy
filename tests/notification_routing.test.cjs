"use strict";

const assert = require("node:assert/strict");
const fs = require("node:fs");
const path = require("node:path");
const test = require("node:test");
const vm = require("node:vm");

const source = fs.readFileSync(path.join(__dirname, "../assets/remote/sw.js"), "utf8");

function workerHarness({userAgent = "Chrome Android", windows = [], clientsById = windows} = {}) {
  const handlers = {};
  const opened = [];
  const notices = [];
  const self = {
    location: {origin: "https://clodagy.example"},
    navigator: {userAgent},
    addEventListener(type, handler) { handlers[type] = handler; },
    registration: {
      async showNotification(title, options) { notices.push({title, options}); },
    },
    clients: {
      async matchAll() { return windows; },
      async get(id) { return clientsById.find((client) => client.id === id); },
      async openWindow(url) { opened.push(url); },
    },
  };
  vm.runInNewContext(source, {self, URL, MessageChannel, setTimeout, clearTimeout});
  assert.deepEqual(Object.keys(handlers).sort(), ["message", "notificationclick"]);
  return {handlers, opened, notices};
}

function client(id, {visibilityState = "visible", focused = false, tags = []} = {}) {
  return {
    id,
    url: "https://clodagy.example/",
    visibilityState,
    focused,
    messages: [],
    focusCalls: 0,
    queries: 0,
    postMessage(message, ports) {
      if (message.type === "notification-query") {
        this.queries++;
        assert.deepEqual(Object.keys(message), ["type"]);
        ports[0].postMessage(tags);
        ports[0].close();
      } else this.messages.push(message);
    },
    async focus() { this.focusCalls += 1; return this; },
  };
}

async function click(harness, tag, data) {
  let waited;
  let closed = false;
  harness.handlers.notificationclick({
    notification: {tag, data, close() { closed = true; }},
    waitUntil(promise) { waited = promise; },
  });
  await waited;
  assert.equal(closed, true);
}

test("local notification stores only the opaque owner and generic status", async () => {
  const owner = client("window-owner");
  const harness = workerHarness({windows: [owner]});
  let waited;
  const replies = [];
  harness.handlers.message({
    data: {type: "show-notification", body: "Falha em uma tarefa", tag: "clodagy-42-1"},
    source: {id: owner.id},
    ports: [{postMessage(message) { replies.push(message); }}],
    waitUntil(promise) { waited = promise; },
  });
  await waited;
  assert.equal(harness.notices.length, 1);
  assert.equal(harness.notices[0].title, "Clodagy");
  assert.equal(harness.notices[0].options.body, "Falha em uma tarefa");
  assert.equal(harness.notices[0].options.data.owner, owner.id);
  assert.deepEqual(Object.keys(harness.notices[0].options.data), ["owner"]);
  assert.equal(replies[0].ok, true);
});

test("click routes to the exact hidden owner and focuses no other window", async () => {
  const other = client("other-window");
  const owner = client("owner-window", {visibilityState: "hidden"});
  const harness = workerHarness({windows: [other, owner]});
  await click(harness, "clodagy-42-2", {owner: owner.id});
  assert.equal(owner.focusCalls, 1);
  assert.equal(other.focusCalls, 0);
  assert.equal(owner.messages[0].type, "notification");
  assert.equal(owner.messages[0].tag, "clodagy-42-2");
  assert.deepEqual(Object.keys(owner.messages[0]).sort(), ["tag", "type"]);
  assert.equal(other.messages.length, 0);
  assert.deepEqual(harness.opened, []);
});

test("click routes to a visible owner without asking Android to focus it again", async () => {
  const owner = client("owner-window", {visibilityState: "visible"});
  const harness = workerHarness({windows: [owner]});
  await click(harness, "clodagy-42-3", {owner: owner.id});
  assert.equal(owner.focusCalls, 0);
  assert.equal(owner.messages[0].tag, "clodagy-42-3");
});

test("Firefox gives unrelated windows only a generic handoff when forwarding a notice", async () => {
  const owner = client("owner", {visibilityState:"hidden"});
  const unrelated = client("another-session");
  const harness = workerHarness({
    userAgent: "Mozilla/5.0 (Android 14; Mobile; rv:134.0) Gecko/134.0 Firefox/134.0",
    windows: [unrelated, owner],
  });
  await click(harness, "clodagy-42-4", {owner: owner.id});
  assert.equal(owner.focusCalls, 1);
  assert.equal(unrelated.focusCalls, 0);
  assert.equal(unrelated.messages.length, 1);
  assert.equal(unrelated.messages[0].type, "notification-handoff");
  assert.equal("tag" in unrelated.messages[0], false);
  assert.deepEqual(harness.opened, []);
});

test("closed owner with other Chromium windows is not routed to another session", async () => {
  const unrelated = client("another-session");
  const harness = workerHarness({windows: [unrelated], clientsById: []});
  await click(harness, "clodagy-42-5", {owner: "closed-owner"});
  assert.equal(unrelated.focusCalls, 0);
  assert.equal(unrelated.messages.length, 0);
  assert.deepEqual(harness.opened, []);
});

test("closed owner with no windows opens only a neutral root", async () => {
  const harness = workerHarness({windows: [], clientsById: []});
  await click(harness, "clodagy-42-6", {owner: "closed-owner"});
  assert.deepEqual(harness.opened, ["/"]);
});

test("invalid notification tags do not route or open a window", async () => {
  const owner = client("owner-window");
  const harness = workerHarness({windows: [owner]});
  await click(harness, "https://secret.example/token", {owner: owner.id});
  assert.equal(owner.messages.length, 0);
  assert.deepEqual(harness.opened, []);
});

test("reloaded owner is identified without giving other tabs the tag", async () => {
  const tag = "clodagy-12";
  const other = client("other", {tags:["clodagy-23"]});
  const owner = client("reloaded", {visibilityState:"hidden", tags:[tag]});
  const harness = workerHarness({windows:[other, owner]});
  await click(harness, tag, {owner:"old-client"});
  assert.equal(other.queries, 1);
  assert.equal(other.messages.length, 0);
  assert.equal(other.focusCalls, 0);
  assert.equal(owner.focusCalls, 1);
  assert.equal(owner.messages[0].tag, tag);
});

test("ambiguous, unowned and unrelated notices do not change the current tab", async () => {
  const a = client("a", {tags:["clodagy-2"]});
  const b = client("b", {tags:["clodagy-2"]});
  const outside = client("outside");
  outside.url += "sala";
  const harness = workerHarness({windows:[a,b,outside]});
  await click(harness, "clodagy-2", {owner:"gone"});
  await click(harness, "clodagy-3");
  await click(harness, "clodagy-4", {owner:"outside"});
  assert.equal(outside.queries, 0);
  for (const tab of [a,b,outside]) {
    assert.equal(tab.focusCalls, 0);
    assert.equal(tab.messages.length, 0);
  }
  assert.deepEqual(harness.opened, []);
});

test("a focused owner is not focused twice", async () => {
  const owner = client("active", {visibilityState:"hidden", focused:true});
  await click(workerHarness({windows:[owner]}), "clodagy-3", {owner:owner.id});
  assert.equal(owner.focusCalls, 0);
  assert.equal(owner.messages[0].tag, "clodagy-3");
});
