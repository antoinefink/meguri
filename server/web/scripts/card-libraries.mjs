// SPDX-License-Identifier: MIT
// Build-only reuse of reviewed project inputs; runtime sources travel as inert data.
import { createHash } from "node:crypto";
import { lstatSync, readFileSync } from "node:fs";
import { dirname, join, resolve } from "node:path";
import { fileURLToPath } from "node:url";

const runtimePath = "app/Packages/MeguriKit/Sources/CardRendering/Resources/CardRuntime/";
const pins = JSON.parse(readFileSync(new URL("./card-runtime-inputs.json", import.meta.url), "utf8"));

export function readCardInputs(root = process.env.MEGURI_CARD_ASSET_ROOT ?? fileURLToPath(new URL("../../../", import.meta.url))) {
  const inputs = new Map();
  for (const pin of pins.inputs) {
    const parts = pin.path.split("/");
    if (parts.some(part => !part || part === "." || part === "..")) throw new Error("Invalid card input path");
    let path = resolve(root);
    if (!lstatSync(path).isDirectory() || lstatSync(path).isSymbolicLink()) throw new Error("Invalid card input root");
    for (const part of parts) {
      path = join(path, part);
      if (lstatSync(path).isSymbolicLink()) throw new Error("Linked card input: " + pin.path);
    }
    if (!lstatSync(path).isFile()) throw new Error("Non-file card input: " + pin.path);
    const bytes = readFileSync(path);
    if (bytes.length !== pin.bytes || createHash("sha256").update(bytes).digest("hex") !== pin.sha256) {
      throw new Error("Card input differs from pin: " + pin.path);
    }
    if (inputs.has(pin.path)) throw new Error("Duplicate card input");
    inputs.set(pin.path, bytes.toString("utf8"));
  }
  return inputs;
}

function section(source, start, end) {
  const first = source.indexOf(start), last = source.indexOf(end, first + start.length);
  if (first < 0 || last < 0 || source.indexOf(start, first + start.length) !== -1) throw new Error("Card runtime section changed");
  return source.slice(first, last);
}
function replaceOnce(source, marker, replacement) {
  if (source.split(marker).length !== 2) throw new Error("Card frame marker changed: " + marker);
  return source.replace(marker, () => replacement);
}
// HTML's script-data parser sees '<' even inside JS strings/comments. JSON
// encoding restores every upstream byte before the inline component executes.
const literal = value => JSON.stringify(value).replaceAll("<", "\\u003c");

function mathAsset(inputs) {
  const components = Object.fromEntries([...inputs].filter(([path]) => path.startsWith(runtimePath + "vendor/mathjax/") && path.endsWith(".js"))
    .map(([path, source]) => [path.slice((runtimePath + "vendor/mathjax/").length), source]));
  const notices = [...inputs].filter(([path]) => path.endsWith(".txt") || path.endsWith("/LICENSE"))
    .map(([path, source]) => path + "\n" + source).join("\n\n");
  if (!notices.trim() || notices.includes("*/") || /<\/script|<!--|<script/i.test(notices)) throw new Error("Card license notice needs safe banner encoding review");
  const source = JSON.stringify({ notices, components });
  const sha256 = createHash("sha256").update(source).digest("hex");
  const fileName = `assets/card-math-${sha256}.json`;
  return { fileName, source, notices, manifest: { path: "/" + fileName, sha256, bytes: Buffer.byteLength(source),
    components: Object.fromEntries(Object.entries(components).map(([name, text]) => [name, Buffer.byteLength(text)])) } };
}

export function cardMathAsset(root) { return mathAsset(readCardInputs(root)); }

export function cardDocument(template, root) {
  const inputs = readCardInputs(root);
  const runtime = inputs.get(runtimePath + "runtime.js");
  const jquery = inputs.get(runtimePath + "vendor/jquery-3.7.1.min.js");
  const { manifest, notices } = mathAsset(inputs);

  // Reuse the native captured built-ins, promise helpers, and entire math
  // subsystem (including detection, package limits and readable failures).
  // Exact input pins and section anchors make upstream edits fail closed.
  const prelude = section(runtime, "  const win = window;", "  // Signals to the interaction script");
  let math = section(runtime, "  // Offline MathJax.", "  async function runUpdate(update) {");
  // The next async function is the native side renderer. Retain typesetSide
  // but no native renderer, message bridge, media or page-global installation.
  if (!math.includes("  function typesetSide(qa)")) throw new Error("Missing shared math setup");
  math = replaceOnce(math, 'const mathRoot = "meguri-media://media/_anki/mathjax/";', 'const mathRoot = "/__meguri_math__/";');
  const oldLoader = section(math, "  function loadMathScript(path) {", "  function limitMathAlignments(engine) {");
  math = replaceOnce(math, oldLoader, `  const componentManifest = ${literal(manifest)};
  const componentHas = Object.hasOwn.bind(Object), componentKeys = Object.keys.bind(Object);
  const pendingComponents = createObject(null);
  function receiveComponent(v) {
    if (!v || typeof v !== "object" || componentKeys(v).length !== 4 ||
        !componentHas(v, "m") || !componentHas(v, "key") || !componentHas(v, "component") || !componentHas(v, "source") ||
        v.m !== "math_component" || typeof v.component !== "string" || !componentHas(pendingComponents, v.component)) return;
    const pending = pendingComponents[v.component];
    if (v.key !== pending.key || typeof v.source !== "string" || !v.source.length ||
        v.source.length > componentManifest.components[v.component]) return;
    delete pendingComponents[v.component];
    pending.resolve(v.source);
  }
  function loadMathScript(path) {
    return promise(function (resolve, reject) {
      // Only exact component identities from the pinned inventory exist.
      // The parent fetches one fixed JSON asset; the frame never uses network.
      if (typeof path !== "string" || !path.startsWith(mathRoot)) {
        reject(new ErrorCtor("Unbundled MathJax component refused")); return;
      }
      const component = path.slice(mathRoot.length);
      if (!componentHas(componentManifest.components, component) || componentHas(pendingComponents, component)) {
        reject(new ErrorCtor("Unbundled MathJax component refused")); return;
      }
      pendingComponents[component] = { key: key, resolve: resolve };
      post({ m: "math_component", key: key, component: component });
    }).then(function (source) {
      return promise(function (resolve, reject) {
      const script = call(createElement, doc, "script");
      let failed = null;
      const onerror = function (event) {
        if (call(documentCurrentScript, doc) === script) {
          failed = new ErrorCtor("Bundled MathJax component evaluation failed");
          call(weakMapSet, mathEvaluationErrors, event, true);
        }
      };
      call(nativeAdd, win, "error", onerror, true);
      try {
        call(textContentOf.set, script, source);
        call(appendChild, call(documentHead, doc), script);
        if (failed) reject(failed); else resolve();
      } catch (error) { reject(error); }
      finally {
        call(nativeRemove, win, "error", onerror, true);
        const parent = call(parentNodeOf, script);
        if (parent) call(removeChild, parent, script);
      }
      });
    });
  }

`);
  const setup = `const bundledMath = (function () {
${prelude}
  let latest = null;
  const describe = value => String(value);
  function updateSignal() { report('script_error'); }
${math}
  win.MathJax = mathFacade;
  return {
    receive: receiveComponent,
    begin: function () {
      if (mathClear) clearMath();
      latest = { side: side, shown: false, identity: { card: 'frame' }, mathToken: createObject(null) };
    },
    render: function (qa) { return typesetSide(qa); },
    shown: function () { if (latest) latest.shown = true; }
  };
})();`;
  if (/<\/script|<!--|<script/i.test(setup)) throw new Error("Shared runtime needs reviewed script-data encoding");
  // These notices and the untouched jQuery release live only in this document,
  // outside the account shell's bundle and dependency banner.
  const document = replaceOnce(template, "/* MEGURI_OFFLINE_MATH */", setup);
  return replaceOnce(document, "<!-- MEGURI_OFFLINE_JQUERY -->", `<!-- Card libraries: jQuery 3.7.1, MathJax 4.1.3 -->
<script>
/*!
${notices}
*/
(function () {
  const jquerySource = ${literal(jquery)};
  const script = document.createElement('script');
  script.textContent = jquerySource;
  document.head.appendChild(script);
  script.remove();
})();
</script>`);
}

if (process.argv[1] && resolve(process.argv[1]) === fileURLToPath(import.meta.url)) {
  const { mkdirSync, writeFileSync } = await import("node:fs");
  const [template, output] = process.argv.slice(2);
  if (!template || !output || resolve(template) === resolve(output)) throw new Error("Usage: card-libraries.mjs <template> <generated-document>");
  const asset = cardMathAsset();
  mkdirSync(join(dirname(output), "assets"), { recursive: true });
  writeFileSync(join(dirname(output), asset.fileName), asset.source);
  writeFileSync(output, cardDocument(readFileSync(template, "utf8")));
}
