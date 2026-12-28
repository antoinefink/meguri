// SPDX-License-Identifier: MIT
import test from "node:test";
import assert from "node:assert/strict";
import { createHash } from "node:crypto";
import { createMathComponents } from "../src/study-frame-math.js";
import type { MathManifest } from "../src/study-frame-math.js";

function fixture(components = { "tex-svg.js": "globalThis.syntheticShellExecution = true;", "font/svg/dynamic/PUA.js": "/* synthetic glyph */" }) {
  const source = JSON.stringify({ notices: "Synthetic MIT notice", components });
  const sha256 = createHash("sha256").update(source).digest("hex");
  const manifest: MathManifest = { path: `/assets/card-math-${sha256}.json`, sha256, bytes: Buffer.byteLength(source),
    components: Object.fromEntries(Object.entries(components).map(([name, text]) => [name, Buffer.byteLength(text)])) };
  return { source, manifest };
}
const response = (source: string) => new Response(source, { headers: { "content-type": "application/json; charset=utf-8" } });

test("plain cards fetch nothing; fresh private channels reuse one inert asset and send only demanded sources", { timeout: 5000 }, async () => {
  const { manifest, source } = fixture();
  let requests = 0;
  const store = createMathComponents(manifest, async (path, options) => {
    requests++;
    assert.equal(path, manifest.path);
    assert.deepEqual(options, { credentials: "omit", cache: "default", redirect: "error", mode: "same-origin", referrerPolicy: "no-referrer" });
    return response(source);
  });
  assert.equal(requests, 0);
  for (const [key, component] of [["first", "tex-svg.js"], ["next", "tex-svg.js"], ["next", "font/svg/dynamic/PUA.js"]]) {
    let demands = 0;
    const reply = await new Promise<unknown>((resolve, reject) => {
      const handle = store.channel({ postMessage: value => resolve(value) }, () => key!, () => true, () => { demands++; }, () => reject(new Error("Unexpected asset failure")));
      assert.equal(handle({ m: "math_component", key, component }), true);
      assert.equal(handle({ m: "math_component", key, component }), false);
    });
    assert.deepEqual(reply, { m: "math_component", key, component, source: JSON.parse(source).components[component!] });
    assert.equal(demands, 1);
    assert.equal(requests, 1);
  }
  assert.equal(Object.hasOwn(globalThis, "syntheticShellExecution"), false);
});

test("component requests require exact messages, current keys and inventory identities without arbitrary fetches", () => {
  const { manifest } = fixture();
  const store = createMathComponents(manifest, async () => { assert.fail("Invalid request fetched an asset"); });
  const handle = store.channel({ postMessage: () => assert.fail("Invalid request sent a component") }, () => "current", () => true,
    () => assert.fail("Invalid request claimed demand"), () => assert.fail("Invalid request started loading"));
  const valid = { m: "math_component", key: "current", component: "tex-svg.js" };
  for (const value of [null, [], "math_component", {}, { ...valid, key: "old" }, { ...valid, key: "" },
    { ...valid, m: "show" }, { ...valid, source: "arbitrary shell code" }, { ...valid, url: manifest.path },
    ...["https://outside.invalid/evil.js", "/assets/evil.js", "../tex-svg.js", "font/svg/dynamic/../PUA.js", "__proto__", "constructor", "missing.js"].map(component => ({ ...valid, component })),
  ]) assert.equal(handle(value), false);
  const stale = store.channel({ postMessage: () => assert.fail() }, () => "current", () => false, () => assert.fail(), () => assert.fail());
  assert.equal(stale(valid), false);
  for (const path of ["/api/me", "https://outside.invalid/math.json", manifest.path + "?x=1", manifest.path + "/extra"]) {
    assert.throws(() => createMathComponents({ ...manifest, path }), /Invalid generated math inventory/);
  }
});

test("changed bytes, wrong MIME, missing keys and malformed component values fail closed with no retry", { timeout: 5000 }, async () => {
  const original = fixture();
  const malformed = [
    { notices: "Synthetic MIT notice", components: { "tex-svg.js": "x" } },
    { notices: "Synthetic MIT notice", components: { "tex-svg.js": 1, "font/svg/dynamic/PUA.js": "x" } },
    { notices: "Synthetic MIT notice", components: {}, extra: true },
  ].map(data => {
    const source = JSON.stringify(data), sha256 = createHash("sha256").update(source).digest("hex");
    return { source, manifest: { ...original.manifest, sha256, path: `/assets/card-math-${sha256}.json`, bytes: Buffer.byteLength(source) } };
  });
  for (const { source, manifest, mime } of [
    { ...original, source: original.source.replace("true", "null"), mime: "application/json; charset=utf-8" },
    { ...original, source: original.source + " ", mime: "application/json; charset=utf-8" },
    { ...original, mime: "text/javascript; charset=utf-8" },
    ...malformed.map(value => ({ ...value, mime: "application/json; charset=utf-8" })),
  ]) {
    let requests = 0;
    const store = createMathComponents(manifest, async () => { requests++; return new Response(source, { headers: { "content-type": mime } }); });
    for (const key of ["first", "next"]) {
      await new Promise<void>(resolve => {
        const handle = store.channel({ postMessage: () => assert.fail("Invalid asset sent executable bytes") }, () => key, () => true, () => {}, resolve);
        assert.equal(handle({ m: "math_component", key, component: "tex-svg.js" }), true);
      });
      assert.equal(requests, 1);
    }
  }
});

test("late asset completion cannot reply to a retired port or a different showing", { timeout: 5000 }, async () => {
  for (const change of ["port", "key"]) {
    const { source, manifest } = fixture();
    let release!: (response: Response) => void, current = true, key = "first";
    const loading = new Promise<Response>(resolve => { release = resolve; });
    const store = createMathComponents(manifest, () => loading);
    const old = store.channel({ postMessage: () => assert.fail("Retired showing received a source") }, () => key, () => current, () => {}, () => assert.fail());
    assert.equal(old({ m: "math_component", key, component: "tex-svg.js" }), true);
    if (change === "port") current = false; else key = "next";
    // The new channel joins the same download, so its reply also establishes
    // that the retired channel's completion has run and was fenced.
    const next = new Promise<void>(resolve => {
      const handle = store.channel({ postMessage: () => resolve() }, () => "next", () => true, () => {}, () => assert.fail());
      assert.equal(handle({ m: "math_component", key: "next", component: "tex-svg.js" }), true);
    });
    release(response(source));
    await next;
  }
});

test("a download that never completed is asked for again by a later card", { timeout: 5000 }, async () => {
  const { source, manifest } = fixture();
  let requests = 0;
  const store = createMathComponents(manifest, async () => {
    if (++requests === 1) throw new TypeError("Synthetic connection loss");
    return new Response(source, { headers: { "content-type": "application/json; charset=utf-8" } });
  });
  const ask = (key: string) => new Promise<string>(resolve => {
    store.channel({ postMessage: () => resolve("delivered") }, () => key, () => true, () => {}, () => resolve("failed"))({ m: "math_component", key, component: "tex-svg.js" });
  });
  assert.equal(await ask("first"), "failed");
  assert.equal(await ask("next"), "delivered");
  assert.equal(requests, 2);
});
