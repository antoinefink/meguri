// SPDX-License-Identifier: MIT
import test from "node:test";
import assert from "node:assert/strict";
import { FrameMessageBudget, cardLink, frameMessage } from "../src/study-frame-protocol.js";
import { typedComparison } from "../src/study-typed.js";
import type { StudyCard } from "../src/study-types.js";
const card = { audio: { question: [{ index: 0, media_name: "synthetic.mp3" }, { index: 1, media_name: null }], answer: [] } } as unknown as StudyCard;
const check = (v: unknown, active = true) => frameMessage(v, "showing", "question", card, active);

test("hostile messages require the exact showing, shape, types and bounds", () => {
  for (const value of [null, [], 1, "ready", {}, { m: "delete" }, { m: "ready", key: "old" },
    { m: "shown", key: "old", side: "question" }, { m: "shown", key: "showing", side: "answer" },
    { m: "tap", key: "showing", x: NaN }, { m: "tap", key: "showing", x: Infinity },
    { m: "tap", key: "showing", x: -0.1 }, { m: "tap", key: "showing", x: 1.1 },
    { m: "typed", key: "showing", text: "x".repeat(4097) }, { m: "typed", key: "showing", text: {} },
    { m: "play", key: "showing", side: "question", index: 1 }, { m: "play", key: "showing", side: "answer", index: 0 },
    { m: "play", key: "showing", side: "question", index: 0.5 }, { m: "link", key: "showing", href: "javascript:alert(1)" }]) assert.equal(check(value), null);
  assert.deepEqual(check({ m: "typed", key: "showing", text: "x".repeat(4096) }), { m: "typed", key: "showing", text: "x".repeat(4096) });
  assert.deepEqual(check({ m: "shown", key: "showing", side: "question" }), { m: "shown", key: "showing", side: "question" });
});
test("no claimed activation or script-only action is admitted", () => {
  for (const message of [{ m: "tap", key: "showing", x: .5 },
    { m: "play", key: "showing", side: "question", index: 0 },
    { m: "link", key: "showing", href: "https://example.test/complete?value=1#fragment" },
    { m: "key", key: "showing", typed: "1", code: "Digit1", shift: false, alt: false, ctrl: false, meta: false }]) {
    assert.equal(check(message, false), null);
    assert.notEqual(check(message, true), null);
    assert.equal(check({ ...message, active: true }), null);
  }
});
test("editing and account navigation cannot be requested through frame keys", () => {
  const key = { m: "key", key: "showing", typed: "E", code: "KeyE", shift: true, alt: false, ctrl: false, meta: false };
  for (const typed of ["E", "e", "Escape", "Delete"]) assert.equal(check({ ...key, typed }), null);
  assert.notEqual(check({ ...key, typed: "-", code: "Digit6" }), null);
  assert.notEqual(check({ ...key, typed: "&", code: "Digit1" }), null);
  assert.notEqual(check({ ...key, typed: "@", code: "KeyQ", alt: true, ctrl: true }), null);
  assert.notEqual(check({ ...key, typed: "z", code: "KeyZ", meta: true }), null);
  assert.equal(check({ ...key, typed: "1", code: "Digit1", shift: "true" }), null);
});
test("links only carry a complete HTTP destination for shell confirmation", () => {
  for (const href of ["/api/logout", "//example.test", "data:text/html,test", "blob:https://example.test/id", "file:///tmp/test", " https://example.test", "https://example.test/\nnext"]) assert.equal(cardLink(href), null);
  assert.equal(cardLink("https://example.test/a?b=c#d"), "https://example.test/a?b=c#d");
});
test("the rolling rate limit includes invalid traffic and cannot burst across a bucket boundary", () => {
  const budget = new FrameMessageBudget();
  for (let i = 0; i < 30; i++) assert.equal(budget.accept(990 + i / 10), true);
  assert.equal(budget.accept(1000), false);
  assert.equal(budget.accept(1990), false); // 30 later messages still in this rolling window.
  assert.equal(budget.accept(3000), true);
});
test("typed comparison escapes executable text, normalizes and preserves expected accents", () => {
  assert.equal(typedComparison("ka", "ka"), "<code id=typeans><span class=typeGood>ka</span></code>");
  assert.equal(typedComparison("kq", "ka"), "<code id=typeans><span class=typeGood>k</span><span class=typeBad>q</span><br><span id=typearrow>&darr;</span><br><span class=typeGood>k</span><span class=typeMissed>a</span></code>");
  assert.equal(typedComparison("e\u0301", "é"), "<code id=typeans><span class=typeGood>é</span></code>");
  assert.equal(typedComparison("qavul", "qávul", true), "<code id=typeans><span class=typeGood>qávul</span></code>");
  const html = typedComparison('<img src=x onerror="test()">', "safe");
  assert.ok(!html.includes("<img")); assert.ok(html.includes("&lt;"));
  assert.ok(typedComparison("x\u0335y", "xy").includes("\u00a0\u0335"));
  assert.ok(!typedComparison("x\u08d3y", "xy").includes("\u00a0"));
  const long = typedComparison("abc", "x".repeat(100) + "abc" + "y".repeat(100));
  assert.ok(!long.includes("class=typeGood"));
});
