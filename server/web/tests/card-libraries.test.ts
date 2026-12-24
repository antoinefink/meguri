// SPDX-License-Identifier: MIT
import test from "node:test";
import assert from "node:assert/strict";
import { copyFile, mkdir, mkdtemp, readFile, rm, symlink, writeFile } from "node:fs/promises";
import { dirname, join, resolve } from "node:path";
import { tmpdir } from "node:os";
import { fileURLToPath } from "node:url";
import { Script } from "node:vm";
import { createHash } from "node:crypto";

const web = fileURLToPath(new URL("../../", import.meta.url));
const root = process.env.MEGURI_CARD_ASSET_ROOT ?? resolve(web, "../..");
const helpers: typeof import("../scripts/card-libraries.mjs") = await import(new URL("../../scripts/card-libraries.mjs", import.meta.url).href);
const pins: { inputs: { path: string; bytes: number; sha256: string }[] } = JSON.parse(await readFile(join(web, "scripts/card-runtime-inputs.json"), "utf8"));
const runtimePath = "app/Packages/MeguriKit/Sources/CardRendering/Resources/CardRuntime/";

test("the bounded fixed document and inert math asset contain only verified inputs and complete notices", async () => {
  const template = await readFile(join(web, "card-frame.html"), "utf8");
  const document = helpers.cardDocument(template, root);
  assert.equal(helpers.cardDocument(template, root), document);
  assert.ok(!document.includes("MEGURI_OFFLINE_"));
  assert.ok(!/<script[^>]+\bsrc\s*=/i.test(document));
  const inputs = helpers.readCardInputs(root);
  const encodedJQuery = document.match(/const jquerySource = ([^\n]+);/)![1]!;
  assert.ok(!encodedJQuery.includes("<"));
  assert.equal(JSON.parse(encodedJQuery), inputs.get(runtimePath + "vendor/jquery-3.7.1.min.js"));
  for (const [path, bytes] of inputs) {
    if (path.endsWith(".txt") || path.endsWith("/LICENSE")) assert.ok(document.includes(bytes), path);
  }
  assert.ok(Buffer.byteLength(document) < 256 * 1024, "plain cards must not transfer the MathJax inventory");
  const asset = helpers.cardMathAsset(root);
  assert.deepEqual(helpers.cardMathAsset(root), asset);
  const encoded = document.match(/const componentManifest = ([^\n]+);/)![1]!;
  assert.ok(!encoded.includes("<"));
  assert.deepEqual(JSON.parse(encoded), asset.manifest);
  assert.equal(asset.manifest.sha256, createHash("sha256").update(asset.source).digest("hex"));
  assert.equal(asset.manifest.bytes, Buffer.byteLength(asset.source));
  assert.match(asset.fileName, /^assets\/card-math-[a-f0-9]{64}\.json$/);
  const data = JSON.parse(asset.source) as { notices: string; components: Record<string, string> };
  const components = Object.entries(data.components);
  const expected = [...inputs].filter(([path]) => path.startsWith(runtimePath + "vendor/mathjax/") && path.endsWith(".js"))
    .map(([path, bytes]) => [path.slice((runtimePath + "vendor/mathjax/").length), bytes]);
  assert.deepEqual(components, expected); // Every upstream component decodes byte-for-byte.
  for (const [name, source] of components) {
    assert.equal(asset.manifest.components[name], Buffer.byteLength(source));
    assert.ok(!document.includes(JSON.stringify(source)), name);
  }
  for (const [path, bytes] of inputs) {
    if (path.endsWith(".txt") || path.endsWith("/LICENSE")) assert.ok(data.notices.includes(bytes), path);
  }
  assert.ok(components.some(([name]) => name === "tex-svg.js"));
  assert.ok(components.some(([name]) => name === "a11y/assistive-mml.js"));
  assert.ok(components.some(([name]) => name === "input/tex/extensions/mhchem.js"));
  const scripts = [...document.matchAll(/<script>([\s\S]*?)<\/script>/gi)];
  assert.equal(scripts.length, 2);
  for (const script of scripts) assert.doesNotThrow(() => new Script(script[1]!));
  assert.throws(() => helpers.cardDocument(template.replace("/* MEGURI_OFFLINE_MATH */", ""), root), /marker changed/);
});

test("missing, modified or linked library, runtime and license inputs fail closed", async t => {
  const scratch = await mkdtemp(join(tmpdir(), "meguri-card-pins-"));
  t.after(() => rm(scratch, { recursive: true, force: true }));
  for (const pin of pins.inputs) {
    await mkdir(dirname(join(scratch, pin.path)), { recursive: true });
    await copyFile(join(root, pin.path), join(scratch, pin.path));
  }
  assert.equal(helpers.readCardInputs(scratch).size, pins.inputs.length);
  for (const pin of pins.inputs) {
    const path = join(scratch, pin.path), original = await readFile(path);
    await writeFile(path, Buffer.concat([original, Buffer.from("\n")]));
    assert.throws(() => helpers.readCardInputs(scratch), /differs from pin/);
    await rm(path);
    assert.throws(() => helpers.readCardInputs(scratch), /ENOENT/);
    await symlink(join(root, pin.path), path);
    assert.throws(() => helpers.readCardInputs(scratch), /Linked card input/);
    await rm(path); await writeFile(path, original);
  }
  const vendor = join(scratch, runtimePath, "vendor");
  await rm(vendor, { recursive: true });
  await symlink(join(root, runtimePath, "vendor"), vendor);
  assert.throws(() => helpers.readCardInputs(scratch), /Linked card input/);
});
