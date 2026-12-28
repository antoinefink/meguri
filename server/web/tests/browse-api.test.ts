// SPDX-License-Identifier: MIT
import test from "node:test";
import assert from "node:assert/strict";
import { ApiError, parseBrowse } from "../src/api.js";
const card = { card_id: "9007199254740993", note_id: "42", title: "<script>literal</script>", field: "Example", excerpt: [{ text: "[a.b]", matched: true }], template: "Forward", deck: "Spanish", state: "new" };
test("Browse preserves exact IDs and typed inert highlight text", () => {
  const page = parseBrowse("page", { account_id: "account", cards: [card], next_cursor: "next", examined_through: card.card_id }, "account");
  assert.equal(page.cards[0]!.card_id, "9007199254740993");
  assert.equal(page.examined_through, "9007199254740993");
  assert.deepEqual(page.cards[0]!.excerpt, [{ text: "[a.b]", matched: true }]);
  assert.equal(page.cards[0]!.title, "<script>literal</script>");
  assert.throws(() => parseBrowse("page", { ...page, examined_through: 9007199254740993 }, "account"));
  const unavailable = { ...card, unavailable: "Fields were not searched." };
  assert.equal(parseBrowse("page", { ...page, cards: [unavailable] }, "account").cards[0]!.unavailable, unavailable.unavailable);
});
test("Browse rejects mismatched accounts before interpreting collection records", () => {
  for (const kind of ["catalog", "page", "detail", "create", "edit", "delete", "suspend"] as const) {
    assert.throws(() => parseBrowse(kind, { account_id: "other" }, "account"), (e: unknown) => e instanceof ApiError && e.code === "stale_authority");
  }
  for (const broken of [null, {}, { account_id: "account", cards: [{ ...card, card_id: 9007199254740993 }], next_cursor: null, examined_through: "9007199254740993" },
    { account_id: "account", cards: [{ ...card, excerpt: [{ text: "word", matched: "true" }] }], next_cursor: null, examined_through: "9007199254740993" }]) {
    assert.throws(() => parseBrowse("page", broken, "account"), (e: unknown) => e instanceof ApiError && e.code === "invalid_response");
  }
});
test("Browse detail checks note/card relationship and required field names", () => {
  const detail = { account_id: "account", card, note: { note_id: "42", note_type_id: "10", fields: { Example: "raw <b>markup</b>" }, tags: [], revision: "r" }, field_names: ["Example"], sibling_ids: [card.card_id], confirmation: "c", card_revision: "card-r1", lapses: 3 };
  assert.deepEqual(parseBrowse("detail", detail, "account"), detail);
  assert.throws(() => parseBrowse("detail", { ...detail, note: null }, "account"), (e: unknown) => e instanceof ApiError && e.code === "invalid_response");
  for (const unavailable of ["Unavailable", null, undefined]) {
    assert.throws(() => parseBrowse("detail", { ...detail, card: { ...card, unavailable } }, "account"), (e: unknown) => e instanceof ApiError && e.code === "invalid_response");
  }
  assert.throws(() => parseBrowse("detail", { ...detail, field_names: ["Absent"] }, "account"));
  assert.throws(() => parseBrowse("detail", { ...detail, sibling_ids: [] }, "account"));
});

test("Browse accepts explicit unavailable details and catalog entries without inventing edit authority", () => {
  const unavailable = { account_id: "account", card: { ...card, unavailable: "Card 9007199254740993 · Note 42. Unavailable for browser editing." } };
  assert.deepEqual(parseBrowse("detail", unavailable, "account"), unavailable);
  for (const note of [null, {}, undefined]) {
    assert.throws(() => parseBrowse("detail", { ...unavailable, note }, "account"), (e: unknown) => e instanceof ApiError && e.code === "invalid_response");
  }
  assert.throws(() => parseBrowse("detail", { ...unavailable, card: { ...card, unavailable: true } }, "account"));
  const catalog = { account_id: "account", generation: "g", decks: [{ deck_id: "1", name: "Deck 1 · Unavailable", filtered: false, unavailable: "Unavailable" }],
    note_types: [{ note_type_id: "10", name: "Note type 10 · Unavailable", field_names: [], unavailable: "Unavailable" }], next_cursor: null };
  assert.deepEqual(parseBrowse("catalog", catalog, "account"), catalog);
  assert.throws(() => parseBrowse("catalog", { ...catalog, decks: [{ ...catalog.decks[0], unavailable: 1 }] }, "account"));
});

test("Browse transport binds each operation to the displayed account without retries", async t => {
  const { browseApi } = await import("../src/api.js");
  const seen: string[] = [];
  t.mock.method(globalThis, "fetch", async (input: RequestInfo | URL, init?: RequestInit) => {
    const path = String(input); seen.push(path);
    assert.equal(init?.method, "POST"); assert.equal(init?.credentials, "same-origin"); assert.equal(init?.cache, "no-store");
    assert.equal(new Headers(init?.headers).get("X-Meguri-Expected-Account"), "account");
    assert.equal(new Headers(init?.headers).get("Content-Type"), "application/json");
    return Response.json({ data: path.endsWith("/suspend") ? { account_id: "account", card_id: card.card_id, revision: "card-r2", state: "suspended" } : { account_id: "account" } });
  });
  await browseApi("delete", { note_id: "42", revision: "r", confirmation: "c" }, "account");
  const suspended = await browseApi("suspend", { card_id: card.card_id, revision: "card-r1", suspended: true }, "account");
  assert.equal(suspended.state, "suspended");
  assert.deepEqual(seen, ["/api/me/browse/delete", "/api/me/browse/suspend"]);
});

test("Browse requires state, lapses and a selected-card revision and validates suspension replies", () => {
  const page = { account_id: "account", cards: [card], next_cursor: null, examined_through: card.card_id };
  for (const state of ["new", "learning", "review", "suspended", "buried"]) {
    assert.equal(parseBrowse("page", { ...page, cards: [{ ...card, state }] }, "account").cards[0]!.state, state);
    assert.equal(parseBrowse("suspend", { account_id: "account", card_id: card.card_id, revision: "next", state }, "account").state, state);
  }
  for (const state of [undefined, null, "relearning", "flagged", 2]) {
    assert.throws(() => parseBrowse("page", { ...page, cards: [{ ...card, state }] }, "account"));
    assert.throws(() => parseBrowse("suspend", { account_id: "account", card_id: card.card_id, revision: "next", state }, "account"));
  }
  const detail = { account_id: "account", card, note: { note_id: "42", note_type_id: "10", fields: {}, tags: [], revision: "n" }, field_names: [], sibling_ids: [card.card_id], confirmation: "c", card_revision: "r", lapses: 0 };
  for (const patch of [{ card_revision: undefined }, { card_revision: "" }, { lapses: -1 }, { lapses: 1.5 }, { lapses: "0" }]) assert.throws(() => parseBrowse("detail", { ...detail, ...patch }, "account"));
});
