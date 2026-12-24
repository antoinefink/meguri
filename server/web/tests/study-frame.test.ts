// SPDX-License-Identifier: MIT
import test from "node:test";
import assert from "node:assert/strict";
import { readFile } from "node:fs/promises";
import { runInNewContext } from "node:vm";
import { FrameMessageBudget, cardLink, frameMessage } from "../src/study-frame-protocol.js";
import { sideHTML } from "../src/study-frame-content.js";
import { localName, mapCSSURLs } from "../src/study-frame-media.js";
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
test("reviewExtra cannot grant new commands, media indexes or claimed input authority", () => {
  const withExtra = { ...card, review_extra: '<script>bridgeCommand("edit");</script><img src="unlisted.png">' };
  for (const active of [false, true]) {
    for (const message of [
      { m: "delete", key: "showing" }, { m: "edit", key: "showing" }, { m: "settings", key: "showing" },
      { m: "media", key: "showing", name: "unlisted.png" },
      { m: "play", key: "showing", side: "question", index: 1 },
      { m: "play", key: "showing", side: "answer", index: 0 },
      { m: "tap", key: "showing", x: .5, active: true },
    ]) assert.equal(frameMessage(message, "showing", "question", withExtra, active), null);
  }
  assert.equal(frameMessage({ m: "play", key: "showing", side: "question", index: 0 }, "showing", "question", withExtra, false), null);
});
test("answer audio is withheld until reveal, retaining question replay on the answer", () => {
  const withAudio = { audio: { ...card.audio, answer: [{ index: 0, media_name: "answer.mp3" }, { index: 1, media_name: null }] } } as StudyCard;
  for (const shown of ["question", "answer"] as const) {
    for (const requested of ["question", "answer"] as const) {
      const message = { m: "play", key: "showing", side: requested, index: 0 };
      assert.equal(frameMessage(message, "showing", shown, withAudio, false), null);
      assert.deepEqual(frameMessage(message, "showing", shown, withAudio, true), shown === "question" && requested === "answer" ? null : message);
      assert.equal(frameMessage({ ...message, key: "old" }, "showing", shown, withAudio, true), null);
      assert.equal(frameMessage({ ...message, index: 1 }, "showing", shown, withAudio, true), null);
    }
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
test("answer markup compares server text without parsing or entity decoding it again", () => {
  for (const correct of ["<b>", "&lt;b&gt;", "<script>literal</script>", "[sound:literal.mp3]", "a\u00a0b"]) {
    const typed = { typed_answer: true, typed_correct: correct, question_html: "[[type:Field]]", answer_html: "<hr id=answer>[[type:Field]]" } as StudyCard;
    assert.equal(sideHTML(typed, "answer", correct, false), "<hr id=answer>" + typedComparison(correct, correct));
  }
});

test("case-insensitive comparison uses simple folding and preserves unfolded tokens", () => {
  for (const [typed, expected] of [["σς", "ΣΣ"], ["ks", "Kſ"], ["ǆ", "ǅ"], ["ß", "ẞ"], ["ﬆ", "ﬅ"]]) {
    assert.equal(typedComparison(typed!, expected!, false, true), `<code id=typeans><span class=typeGood>${expected!.normalize("NFC")}</span></code>`);
  }
  for (const [typed, expected] of [["Strasse", "Straße"], ["i", "İ"], ["i", "ı"]]) {
    assert.ok(typedComparison(typed!, expected!, false, true).includes("class=typeBad"));
  }
  assert.equal(typedComparison("qevux", "Qëvax", true, true), "<code id=typeans><span class=typeGood>qev</span><span class=typeBad>u</span><span class=typeGood>x</span><br><span id=typearrow>&darr;</span><br><span class=typeGood>Qëv</span><span class=typeMissed>a</span><span class=typeGood>x</span></code>");
});

test("server descriptor drives combined nc/ci comparison and font on both sides", () => {
  const typed = { typed_answer: true, typed_correct: "Qëvax", typed_mode: "nc", typed_case_insensitive: true,
    typed_font: "Qav Serif", typed_size: 28, question_html: "[[type:Back]]", answer_html: "<hr id=answer>[[type:Back]]" } as StudyCard;
  const style = ' style="font-family: \'Qav Serif\'; font-size: 28px"';
  assert.equal(sideHTML(typed, "question", "", false), `<input type="text" id="typeans" aria-label="Type answer" maxlength="4096" autocapitalize="off" autocorrect="off" spellcheck="false"${style}>`);
  for (const input of ["qevax", "QEVAX"]) {
    assert.equal(sideHTML(typed, "answer", input, false), `<hr id=answer><code id=typeans${style}><span class=typeGood>Qëvax</span></code>`);
  }
  assert.equal(sideHTML(typed, "answer", "", false), `<hr id=answer><code id=typeans${style}>Qëvax</code>`);
  assert.ok(sideHTML({ ...typed, typed_mode: "plain" }, "answer", "qevax", false).includes("class=typeBad"));
  assert.ok(sideHTML({ ...typed, typed_case_insensitive: false }, "answer", "QEVAX", false).includes("class=typeBad"));
});

test("stored fonts cannot inject declarations, markup or remote CSS on either side", () => {
  const typed = { typed_answer: true, typed_correct: "answer", typed_mode: "plain", typed_case_insensitive: false,
    typed_font: "Qav'\";color:red;src:url(https://example.invalid/font)</style><script>run()</script>\\\n", typed_size: 28,
    question_html: "[[type:Back]]", answer_html: "[[type:Back]]" } as StudyCard;
  for (const side of ["question", "answer"] as const) {
    const html = sideHTML(typed, side, "answer", false);
    const style = html.match(/ style="([^"]*)"/)?.[1];
    assert.ok(style);
    assert.equal((style.match(/;/g) ?? []).length, 1, "only the generated property separator is literal");
    assert.ok(style.startsWith("font-family: 'Qav\\27 \\22 \\3b color\\3a red"));
    assert.ok(style.endsWith("'; font-size: 28px"));
    assert.ok(!html.includes("</style>") && !html.includes("<script>") && !html.includes("url("));
    for (const size of [-1, NaN, Infinity, 28.5, 0x100000000]) {
      assert.ok(!sideHTML({ ...typed, typed_size: size }, side, "answer", false).includes(" style="));
    }
  }
});

test("parent selection and fixed-document rewriting use the server's canonical URL semantics", async () => {
  const document = await readFile(new URL("../../card-frame.html", import.meta.url), "utf8");
  const helpers = document.split("// BEGIN canonical media helpers (paired with study-frame-media.ts)\n")[1]?.split("// END canonical media helpers")[0];
  assert.ok(helpers);
  const frame = runInNewContext(helpers + "\n({ localName, mapCSSURLs })") as { localName: typeof localName; mapCSSURLs: typeof mapCSSURLs };
  for (const implementation of [{ localName, mapCSSURLs }, frame]) {
    for (const [raw, expected] of [
      [" ./café%20a.png?x=1#part ", "café a.png"], ["/x%2520y.jpg", "x%20y.jpg"],
      ["a+b.png", "a+b.png"], ["a%23b.png", "a#b.png"], ["100%wrong.png", "100%wrong.png"],
      ["part%2.png", "part%2.png"], ["../x.png", null], ["/a/b.png", null], ["a%2fb.png", null],
      ["%ff.png", null], ["%00.png", null], ["x%5cy.png", null], ["%C2%85.png", null],
      ["https://example.invalid/x.png", null], ["//example.invalid/a.png", null],
      ["data:image/png;base64,abc", null], ["#same-document", null],
    ] as const) assert.equal(implementation.localName(raw), expected, raw);
    const references: (string | null)[] = [];
    const css = String.raw`/* url(ignored.png) */ .a{content:"url(text.png)"} @font-face{src:URL('my\20 font.woff2?rev=1#font')} .b{background:url(\e9.png)} .c{background:url(paren\).png)} .d{background:url("quote\".png")}`;
    const rewritten = implementation.mapCSSURLs(css, value => {
      references.push(implementation.localName(value)); return "blob:synthetic";
    });
    assert.deepEqual(references, ["my font.woff2", "é.png", "paren).png", 'quote".png']);
    assert.equal((rewritten.match(/url\("blob:synthetic"\)/g) ?? []).length, 4);
    assert.ok(rewritten.includes('content:"url(text.png)"'));
    for (const malformed of ["url(", "url('unclosed", "/*", "url(x\\", "url('x' unexpected)"]) {
      assert.equal(implementation.mapCSSURLs(malformed, () => { throw new Error("malformed URL admitted"); }), malformed);
    }
  }
});
