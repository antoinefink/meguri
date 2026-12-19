// SPDX-License-Identifier: MIT
// Exercise the shared static resource; transport suites cover authenticated reads.
import { test, expect } from "@playwright/test";
import type { FrameLocator, Page } from "@playwright/test";
import { createHash } from "node:crypto";
import { readFileSync } from "node:fs";

type RPC = { jsonrpc: string; id?: string | number; method?: string; params?: unknown; result?: unknown };
type Probe = Window & typeof globalThis & { __messages: RPC[]; __origins: string[]; __cardShadow?: ShadowRoot; __audioRoots: ShadowRoot[]; __created: string[]; __revoked: string[]; __pwned?: boolean };
const html = readFileSync("/source/mcp/card-preview-v1.html", "utf8");
test.beforeAll(() => {
  const script = html.split("<script>")[1]!.split("</script>")[0]!;
  expect(html).toContain(`script-src 'sha256-${createHash("sha256").update(script).digest("base64")}'`);
});
async function host(page: Page): Promise<{ app: FrameLocator; attempts: string[] }> {
  const attempts: string[] = [];
  const origin = new URL(test.info().project.use.baseURL!).origin;
  // Inspection only: retain the closed root in the test realm, while checking
  // that production code exposes no public shadowRoot to card content/hosts.
  await page.addInitScript(() => {
    (window as Probe).__audioRoots = [];
    (window as Probe).__created = []; (window as Probe).__revoked = [];
    const create = URL.createObjectURL, revoke = URL.revokeObjectURL;
    URL.createObjectURL = blob => { const url = create.call(URL, blob); (window as Probe).__created.push(url); return url; };
    URL.revokeObjectURL = url => { (window as Probe).__revoked.push(url); revoke.call(URL, url); };
    const attach = Element.prototype.attachShadow;
    Element.prototype.attachShadow = function (this: Element, options: ShadowRootInit) {
      const root = attach.call(this, options);
      if (this.localName === 'meguri-audio') (window as Probe).__audioRoots.push(root);
      if (this.id === "viewport") (window as Probe).__cardShadow = root;
      return root;
    };
  });
  await page.route("**/*", route => {
    const url = new URL(route.request().url());
    if (url.origin === origin && url.pathname === "/__mcp-app-resource" && !url.search) return route.fulfill({ contentType: "text/html", body: html });
    if (url.origin === origin && url.pathname === "/__mcp-app-host" && !url.search) return route.fulfill({ contentType: "text/html", body: `<!doctype html><html lang="en"><title>Synthetic MCP Apps host</title><body>
      <script>window.__messages=[];window.__origins=[];addEventListener('message',event=>{const app=document.getElementById('app');if(event.source!==app?.contentWindow)return;window.__messages.push(event.data);window.__origins.push(event.origin);if(event.data.method==='ui/notifications/size-changed')app.style.height=event.data.params.height+'px'});</script>
      <iframe id="app" sandbox="allow-scripts" title="Meguri card preview" src="/__mcp-app-resource" style="width:100%;height:800px;border:0"></iframe><iframe id="sibling" name="sibling" title="Other host frame" src="about:blank" hidden></iframe></body></html>` });
    attempts.push(route.request().url()); return route.abort();
  });
  await page.goto("/__mcp-app-host");
  const app = page.frameLocator("#app");
  await expect.poll(() => page.evaluate(() => (window as Probe).__messages.filter(m => m.method === "ui/initialize").length)).toBe(1);
  expect(await page.evaluate(() => (window as Probe).__origins[0])).toBe("null");
  return { app, attempts };
}
async function send(page: Page, message: object) {
  await page.evaluate(message => (document.getElementById("app") as HTMLIFrameElement).contentWindow!.postMessage(message, "*"), message);
}
async function initialize(page: Page, theme?: "light" | "dark") {
  const request = await page.evaluate(() => (window as Probe).__messages.find(m => m.method === "ui/initialize")!);
  expect(request.params).toEqual({ protocolVersion: "2026-01-26", appInfo: { name: "Meguri Card Preview", version: "1.0.0" }, appCapabilities: {} });
  await send(page, { jsonrpc: "2.0", id: request.id, result: { protocolVersion: "2026-01-26", hostInfo: { name: "Synthetic fixture", version: "1" }, hostCapabilities: {}, hostContext: { theme } } });
  await expect.poll(() => page.evaluate(() => (window as Probe).__messages.filter(m => m.method === "ui/notifications/initialized").length)).toBe(1);
}
const card = { front: '<b>Question</b><span class="cloze"> […] </span>', back: "Answer", css: ".card { color: teal; } .cloze { font-weight: bold; }",
  template_name: "Generated forward", template_ordinal: 0, card_id: "9007199254740993" };
async function result(page: Page, data: unknown, isError = false, previewMedia?: unknown) {
  await send(page, { jsonrpc: "2.0", method: "ui/notifications/tool-result", params: { structuredContent: data, isError, _meta: { previewMedia } } });
}
async function cardText(app: FrameLocator) {
  return app.locator("html").evaluate(() => (window as Probe).__cardShadow?.querySelector(".card")?.textContent);
}

async function settled(app: FrameLocator) {
  await app.locator("html").evaluate(() => new Promise<void>(resolve => requestAnimationFrame(() => requestAnimationFrame(() => resolve()))));
}

test("v1 handshake, inert content, navigation and significant states", async ({ page }) => {
  const { app, attempts } = await host(page);
  await result(page, { card_previews: [card] });
  await expect(app.locator("nav")).toBeHidden();
  await send(page, { jsonrpc: "2.0", id: "wrong", result: { protocolVersion: "2026-01-26" } });
  await expect(app.locator("nav")).toBeHidden();
  await initialize(page);
  const dangerous = { ...card, template_name: "Private template metadata",
    front: [
      `<script>window.__pwned=true;parent.postMessage({stolen:document.cookie},'*')</script><img src="https://leak.invalid/image" onerror="window.__pwned=true">`,
      `<form action="https://leak.invalid/form"><input autofocus><button>Fake control</button></form><a href="javascript:window.__pwned=true" target="_top">Navigate</a>`,
      `<svg onload="window.__pwned=true"><image href="https://leak.invalid/svg"/></svg><iframe src="https://leak.invalid/frame"></iframe>`,
      `<video poster="https://leak.invalid/poster"></video><object data="https://leak.invalid/object"></object><link rel="stylesheet" href="https://leak.invalid/style">`,
      `<meta http-equiv="refresh" content="0;url=https://leak.invalid/refresh"><base href="https://leak.invalid/base"><style>body{display:none}</style><div class="card" onclick="window.__pwned=true" style="position:fixed" data-secret="discard"><span class="cloze">Safe question</span></div>`
    ].join(""),
    css: `.card { color: rgb(0, 128, 128); position:fixed; z-index:9999; background-image:url(https://leak.invalid/css); } :host { display:none; } .cloze {font-weight:bold}`,
    warnings: ["Synthetic warning <script>never markup</script>"] };
  await result(page, { card_previews: [dangerous, { ...card, card_id: undefined, note_index: 2 }], card_previews_incomplete: true });
  await expect(app.locator("#position")).toHaveText("1 / 2");
  await expect.poll(() => cardText(app)).toBe("Safe question");
  expect(await app.locator("html").evaluate(() => {
    const root = (window as Probe).__cardShadow!;
    return { closed: document.getElementById("viewport")!.shadowRoot === null,
      tags: root.querySelectorAll("script,img,form,a,svg,iframe,video,object,link,input,button,meta,base").length,
      attrs: root.querySelectorAll("[onclick],[data-secret],[href],[src]").length,
      position: getComputedStyle(root.querySelector(".card")!).position,
      color: getComputedStyle(root.querySelector(".card")!).color,
      weight: getComputedStyle(root.querySelector(".cloze")!).fontWeight, pwned: (window as Probe).__pwned === true };
  })).toEqual({ closed: true, tags: 0, attrs: 0, position: "static", color: "rgb(0, 128, 128)", weight: "700", pwned: false });
  await expect(app.locator("#status")).toHaveText("Some cards could not be shown.");
  await expect(app.locator("header,#template,#warnings")).toHaveCount(0);
  await expect(app.locator("body")).not.toContainText("Private template metadata");
  await expect(app.locator("body")).not.toContainText(card.card_id);
  const spoof = { jsonrpc: "2.0", method: "ui/notifications/tool-result", params: { structuredContent: { card_previews: [] } } };
  await app.locator("html").evaluate((_, message) => window.postMessage(message, "*"), spoof);
  await page.frame("sibling")!.evaluate(message => parent.frames[0]!.postMessage(message, "*"), spoof);
  await expect(app.locator("#position")).toHaveText("1 / 2");
  await expect(app.getByRole("button", { name: "Previous card" })).toBeDisabled();
  await app.getByRole("button", { name: "Show answer", exact: true }).focus();
  await page.keyboard.press("Enter");
  await expect.poll(() => cardText(app)).toBe("Answer");
  await app.getByRole("button", { name: "Show question", exact: true }).click();
  await app.getByRole("button", { name: "Next card" }).focus();
  // Space on a control activates that control, rather than also flipping.
  await page.keyboard.press("Space");
  await expect(app.locator("#position")).toHaveText("2 / 2");
  await expect(app.getByRole("button", { name: "Show answer", exact: true })).toBeVisible();
  await expect(app.getByRole("button", { name: "Next card" })).toBeDisabled();
  await app.locator("#viewport").focus();
  await page.keyboard.press("ArrowLeft");
  await expect(app.locator("#position")).toHaveText("1 / 2");
  await page.keyboard.press("Space");
  await expect(app.locator("#announcement")).toHaveText("Answer, card 1 of 2.");
  await page.keyboard.press("ArrowRight");
  await expect(app.locator("#announcement")).toHaveText("Question, card 2 of 2.");
  await result(page, { card_previews: Array.from({ length: 7 }, () => card) });
  await expect(app.locator("#position")).toHaveText("1 / 5");
  await expect(app.locator("#status")).toContainText("Some cards");
  for (const data of [{ card_previews: [] }, { cards: [], missing_card_ids: [card.card_id] }]) {
    await result(page, data); await expect(app.locator("#status")).toHaveText("No card previews available.");
  }
  await result(page, { card_previews_incomplete: true });
  await expect(app.locator("#status")).toContainText("Preview incomplete");
  for (const data of [{ card_previews: null }, { card_previews: [{ ...card, front: 42 }] }, { card_previews_incomplete: "yes" }]) {
    await result(page, data); await expect(app.getByRole("alert")).toContainText("could not be read");
  }
  await result(page, {}, true); await expect(app.getByRole("alert")).toContainText("Card preview failed");
  await expect(app.locator("nav")).toBeHidden();
  expect(attempts).toEqual([]);
});

test("document Space ignores repeats and single-card arrows keep their default", async ({ page }) => {
  const { app, attempts } = await host(page); await initialize(page);
  await result(page, { card_previews: [card] });
  await app.locator("#viewport").focus();
  await page.keyboard.down("Space");
  await expect(app.locator("#announcement")).toHaveText("Answer, card 1 of 1.");
  expect(await app.locator("#viewport").evaluate(node => {
    return [new KeyboardEvent("keydown", { key: " ", repeat: true, bubbles: true, cancelable: true }),
      ...["ArrowLeft", "ArrowRight"].map(key => new KeyboardEvent("keydown", { key, bubbles: true, cancelable: true }))]
      .map(event => { node.dispatchEvent(event); return event.defaultPrevented; });
  })).toEqual([true, false, false]);
  await page.keyboard.up("Space");
  await expect(app.locator("#announcement")).toHaveText("Answer, card 1 of 1.");
  await page.keyboard.press("Space");
  await expect(app.locator("#announcement")).toHaveText("Question, card 1 of 1.");
  expect(attempts).toEqual([]);
});

// Synthetic authored card: long prose, separator, word, meaning and sound tags
// reproduce the column squeeze without using any collection content.
const sentence = "During the quiet afternoon we stayed at the table sharing stories about the unexpected discoveries we had made on our journey through the mountains.";
const translation = "Durante la tranquila tarde nos quedamos en la mesa compartiendo historias sobre los descubrimientos inesperados de nuestro viaje por las montañas.";
const studyCard = { ...card,
  front: `<div class="sentence">${sentence}</div><div class="translation">${translation}</div><div class="sound">[sound:missing.mp3]</div>`,
  back: `<div class="sentence">${sentence}</div><div class="translation">${translation}</div><hr id="answer"><div class="word">sobremesa</div><div class="meaning">Time spent talking at the table after a meal.</div><div class="sound">[sound:missing.mp3]</div>`,
  css: `.card { display:flex; flex-direction:column; align-items:center; justify-content:center; gap:16px; }
    .sentence {font-size:22px;font-weight:600} .translation {font-size:17px} .word {font-size:30px;font-weight:600}
    .meaning {font-size:18px} #answer {margin:8px 0}` };

for (const theme of ["light", "dark"] as const) {
  test(`responsive card geometry and inspection captures in ${theme}`, async ({ page }, testInfo) => {
    const { app, attempts } = await host(page);
    await initialize(page, theme);
    await expect(app.locator("html")).toHaveCSS("color-scheme", theme);
    for (const width of [760, 320]) {
      await page.setViewportSize({ width, height: 1000 });
      const withSound = theme === "light" && width === 760;
      const preview = withSound ? { ...studyCard, front: studyCard.front.replace("missing.mp3", "tone.wav"), back: studyCard.back.replace("missing.mp3", "tone.wav") } : studyCard;
      await result(page, { card_previews: [preview] }, false, withSound ? { "tone.wav": mediaFixture["tone.wav"] } : undefined);
      await app.getByRole("button", { name: "Show answer", exact: true }).click();
      await settled(app);
      const geometry = await app.locator("html").evaluate(() => {
        const root = (window as Probe).__cardShadow!, content = root.querySelector(".card")!, viewport = document.getElementById("viewport")!;
        const selectors = [".sentence", ".translation", "hr", ".word", ".meaning"];
        return { display: getComputedStyle(content).display, direction: getComputedStyle(content).flexDirection,
          align: getComputedStyle(content).alignItems, gap: getComputedStyle(content).gap,
          boxes: selectors.map(selector => { const r = root.querySelector(selector)!.getBoundingClientRect(); return { x: r.x, y: r.y, width: r.width, bottom: r.bottom }; }),
          width: viewport.clientWidth, left: viewport.getBoundingClientRect().left,
          verticalOverflow: viewport.scrollHeight - viewport.clientHeight, horizontalOverflow: viewport.scrollWidth - viewport.clientWidth,
          bodyOverflow: document.documentElement.scrollWidth - innerWidth,
          flip: document.getElementById("flip")!.getBoundingClientRect().toJSON(),
          flipColors: [getComputedStyle(document.getElementById("flip")!).color, getComputedStyle(document.getElementById("flip")!).backgroundColor],
          border: getComputedStyle(viewport).borderWidth, text: content.textContent };
      });
      expect(geometry.display).toBe("flex"); expect(geometry.direction).toBe("column");
      expect(geometry.align).toBe("center"); expect(geometry.gap).toBe("16px");
      for (let i = 1; i < geometry.boxes.length; i++) expect(geometry.boxes[i]!.y).toBeGreaterThanOrEqual(geometry.boxes[i - 1]!.bottom);
      for (const box of geometry.boxes) { expect(box.x).toBeGreaterThanOrEqual(geometry.left); expect(box.width).toBeLessThanOrEqual(geometry.width); }
      expect(geometry.boxes[0]!.width).toBeGreaterThan(geometry.width * .8);
      expect(geometry.boxes[2]!.width).toBeGreaterThan(geometry.width * .8);
      expect(geometry.verticalOverflow).toBeLessThanOrEqual(1); expect(geometry.horizontalOverflow).toBeLessThanOrEqual(1); expect(geometry.bodyOverflow).toBe(0);
      expect(geometry.border).toBe("0px"); expect(geometry.text).not.toContain("[sound:");
      expect(geometry.flip.height).toBeGreaterThanOrEqual(44);
      expect(geometry.flipColors).toEqual(theme === "light" ? ["rgb(255, 255, 255)", "rgb(32, 32, 32)"] : ["rgb(23, 23, 23)", "rgb(243, 243, 243)"]);
      await expect(app.locator("#position")).toBeHidden();
      await expect(app.locator(".arrow").filter({ visible: true })).toHaveCount(0);
      await expect(app.locator("#status")).toBeHidden();
      if (width === 760) {
        if (withSound) expect(await app.locator("html").evaluate(() => (window as Probe).__audioRoots.at(-1)!.querySelector("button")!.getAttribute("aria-label"))).toBe("Play audio");
        await page.locator("#app").screenshot({ path: testInfo.outputPath(`single-back-${theme}.png`) });
      }
    }
    await page.setViewportSize({ width: 760, height: 1000 });
    await result(page, { card_previews: [studyCard, card, studyCard] });
    await expect(app.locator("#position")).toHaveText("1 / 3");
    for (const id of ["previous", "next"]) {
      const box = await app.locator(`#${id}`).boundingBox();
      expect(box!.width).toBe(44); expect(box!.height).toBe(44);
      await expect(app.locator(`#${id} svg`)).toHaveCount(1);
    }
    const flip = await app.locator("#flip").boundingBox(), nav = await app.locator("nav").boundingBox();
    expect(Math.abs(flip!.x + flip!.width / 2 - nav!.x - nav!.width / 2)).toBeLessThan(1);
    await settled(app);
    await page.locator("#app").screenshot({ path: testInfo.outputPath(`multi-front-${theme}.png`) });
    await app.locator("#viewport").focus(); await page.keyboard.press("Space");
    await expect(app.locator("#announcement")).toContainText("Answer");
    await app.locator("#viewport").evaluate(node => (node as HTMLElement).blur());
    await settled(app);
    await page.locator("#app").screenshot({ path: testInfo.outputPath(`multi-back-${theme}.png`) });
    await app.locator("#next").focus();
    await expect(app.locator("#next")).toHaveCSS("background-color", theme === "light" ? "rgb(240, 240, 240)" : "rgb(52, 52, 52)");
    expect(attempts).toEqual([]);
  });
}

test("safe CSS, inline formatting and ruby survive; root rows/grid fall back to block", async ({ page }) => {
  const { app, attempts } = await host(page); await initialize(page);
  for (const display of ["flex", "grid", "inline-grid"]) {
    await result(page, { card_previews: [{ ...studyCard, css: `.card{display:${display};width:99999px} .sentence{font-size:22px}` }] });
    expect(await app.locator("html").evaluate(() => getComputedStyle((window as Probe).__cardShadow!.querySelector(".card")!).display)).toBe("block");
    expect(await app.locator("#viewport").evaluate(node => node.scrollWidth - node.clientWidth)).toBeLessThanOrEqual(1);
  }
  // Expanded shorthands and omitted properties must not consume the output budget.
  const expanded = `background:transparent;font:18px system-ui;animation:none;transition:none;${Array.from({ length: 64 }, (_, i) => `--omitted-${i}:0;`).join("")}display:flex;flex-direction:column;align-items:center;gap:12px`;
  await result(page, { card_previews: [{ ...card, front: `<div id="formatted" style="${expanded}">Formatted</div>`, css: `.card{${expanded}}` }] });
  expect(await app.locator("html").evaluate(() => {
    const root = (window as Probe).__cardShadow!;
    return [".card", "#formatted"].map(selector => {
      const style = getComputedStyle(root.querySelector(selector)!);
      return [style.display, style.flexDirection, style.alignItems, style.gap];
    });
  })).toEqual(Array(2).fill(["flex", "column", "center", "12px"]));
  await result(page, { card_previews: [{ ...card,
    front: `<ruby><rb>木漏れ日</rb><rt>こもれび</rt></ruby><hr id="answer"><span id="title" style="font-weight:bold;color:rgb(60,80,100);position:fixed;background-image:url(https://leak.invalid/inline)">Safe title</span><hr id="bad:answer"><hr id="${"a".repeat(65)}">`,
    css: `@import "https://leak.invalid/import";
      @font-face { font-family: remote; src: url(https://leak.invalid/font); }
      @media (min-width: 1px) { .card { position: fixed; color: red; } }
      .card > ruby { color: rgb(24, 96, 80); } #answer { color: rgb(80, 110, 120); }
      .card { background-image:url(https://leak.invalid/image); --secret:1;
        border:2px solid rgb(24,96,80);border-bottom-width:4px;border-radius:1px 2px 3px 4px;
        text-decoration:underline solid rgb(60,80,100);text-decoration-thickness:3px; }
      .card::before {content:'spoof'} * {animation:spin 1s;transform:scale(20);contain:none;overflow:visible}`
  }] });
  expect(await app.locator("html").evaluate(() => {
    const root = (window as Probe).__cardShadow!, style = getComputedStyle(root.querySelector(".card")!), title = getComputedStyle(root.querySelector("#title")!);
    return { base: root.querySelector("ruby > rb")?.textContent, reading: root.querySelector("ruby > rt")?.textContent,
      rubyColor: getComputedStyle(root.querySelector("ruby")!).color, separator: getComputedStyle(root.querySelector("#answer")!).color,
      title: [title.color, title.fontWeight, title.position, title.backgroundImage], ids: [...root.querySelectorAll("[id]")].map(node => node.id),
      edges: ["top", "right", "bottom", "left"].map(edge => ["width", "style", "color"].map(part => style.getPropertyValue(`border-${edge}-${part}`))),
      radii: ["top-left", "top-right", "bottom-right", "bottom-left"].map(corner => style.getPropertyValue(`border-${corner}-radius`)),
      decoration: [style.textDecorationLine, style.textDecorationStyle, style.textDecorationColor, style.textDecorationThickness],
      background: style.backgroundImage, position: style.position, transform: style.transform, containment: getComputedStyle(document.getElementById("viewport")!).contain };
  })).toEqual({ base: "木漏れ日", reading: "こもれび", rubyColor: "rgb(24, 96, 80)", separator: "rgb(80, 110, 120)",
    title: ["rgb(60, 80, 100)", "700", "static", "none"], ids: ["answer", "title"],
    edges: [2, 2, 4, 2].map(width => [`${width}px`, "solid", "rgb(24, 96, 80)"]), radii: ["1px", "2px", "3px", "4px"],
    decoration: ["underline", "solid", "rgb(60, 80, 100)", "3px"], background: "none", position: "static", transform: "none", containment: "layout paint" });
  expect(attempts).toEqual([]);
});

test("adaptive height stays stable when the host resizes; only oversized cards scroll", async ({ page }) => {
  const { app, attempts } = await host(page); await initialize(page);
  await result(page, { card_previews: [card] }); await settled(app);
  const sizes = () => page.evaluate(() => (window as Probe).__messages.filter(m => m.method === "ui/notifications/size-changed"));
  const shortHeight = await app.locator("#viewport").evaluate(node => node.getBoundingClientRect().height);
  expect(shortHeight).toBeLessThan(160);
  const before = await sizes();
  const bodyHeight = await app.locator("body").evaluate(node => Math.ceil(node.getBoundingClientRect().height));
  expect(before.at(-1)!.params).toEqual({ height: bodyHeight });
  await expect(page.locator("#app")).toHaveCSS("height", `${bodyHeight}px`);
  await page.locator("#app").evaluate(node => { (node as HTMLIFrameElement).style.height = "1100px"; });
  await settled(app);
  expect(await sizes()).toHaveLength(before.length);
  expect(await app.locator("#viewport").evaluate(node => node.getBoundingClientRect().height)).toBe(shortHeight);
  const long = Array.from({ length: 80 }, (_, i) => `<p>Practice line ${i + 1}</p>`).join("");
  await result(page, { card_previews: [{ ...card, front: long, back: long }, card] });
  await settled(app);
  expect(await app.locator("#viewport").evaluate(node => node.getBoundingClientRect().height)).toBe(960);
  expect(await app.locator("body").evaluate(node => node.getBoundingClientRect().height)).toBeLessThanOrEqual(1200);
  const scroll = () => app.locator("#viewport").evaluate(node => { node.scrollTop = 500; return node.scrollTop; });
  expect(await scroll()).toBeGreaterThan(0);
  await app.locator("#flip").click(); expect(await app.locator("#viewport").evaluate(node => node.scrollTop)).toBe(0);
  expect(await scroll()).toBeGreaterThan(0);
  await app.locator("#next").click(); expect(await app.locator("#viewport").evaluate(node => node.scrollTop)).toBe(0);
  expect(await app.locator("#viewport").evaluate(node => node.getBoundingClientRect().height)).toBe(shortHeight);
  await result(page, { card_previews: [{ ...card, front: "" }] });
  await expect.poll(() => cardText(app)).toBe("This side is empty.");
  expect(attempts).toEqual([]);
});
// A generated PCM WAV and a public-format single-pixel PNG, with no external I/O.
function wav() {
  const samples = 24000, bytes = Buffer.alloc(44 + samples * 2);
  bytes.write("RIFF", 0); bytes.writeUInt32LE(bytes.length - 8, 4); bytes.write("WAVEfmt ", 8);
  bytes.writeUInt32LE(16, 16); bytes.writeUInt16LE(1, 20); bytes.writeUInt16LE(1, 22);
  bytes.writeUInt32LE(8000, 24); bytes.writeUInt32LE(16000, 28); bytes.writeUInt16LE(2, 32); bytes.writeUInt16LE(16, 34);
  bytes.write("data", 36); bytes.writeUInt32LE(samples * 2, 40);
  for (let i = 0; i < samples; i++) bytes.writeInt16LE(Math.round(Math.sin(i * Math.PI * 2 * 220 / 8000) * 1200), 44 + i * 2);
  return bytes.toString("base64");
}
const mediaFixture = {
  "tone.wav": { mime: "audio/wav", data: wav() },
  "pixel.png": { mime: "image/png", data: "iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAYAAAAfFcSJAAAADUlEQVR4nGOomLPqPwAGDAK+8TqzYAAAAABJRU5ErkJggg==" }
};
const mediaCard = { ...card,
  front: '<p>Listen [sound:tone.wav]</p><img src="pixel.png" alt="A tiny sample"><audio src="tone.wav" autoplay controls onplay="window.__pwned=true"></audio>',
  back: '[sound:tone.wav]',
  css: 'button {display:none;color:red} svg{display:none} meguri-audio{display:none;background-color:red;width:9999px} *{font-size:18px}' };
async function mediaState(app: FrameLocator) {
  return app.locator("html").evaluate(() => {
    const probe = window as Probe;
    return { created: probe.__created, revoked: probe.__revoked,
      players: probe.__audioRoots.map(root => { const audio = root.querySelector("audio")!; return { paused: audio.paused, src: audio.getAttribute("src") }; }) };
  });
}
async function audioAction(app: FrameLocator, action: "click" | "focus", index = 0) {
  await app.locator("html").evaluate((_, { action, index }) => {
    const root = (window as Probe).__audioRoots[index]!;
    root.querySelector("button")![action]();
  }, { action, index });
}

test("text nodes retain their budget and only matched sound markers become audio", async ({ page }) => {
  const { app, attempts } = await host(page); await initialize(page);
  const front = "<p>x</p>".repeat(2001);
  expect(Buffer.byteLength(front)).toBeLessThan(16 * 1024);
  await result(page, { card_previews: [{ ...card, front }] });
  await expect.poll(() => cardText(app)).toBe("x".repeat(2001));
  expect(await app.locator("html").evaluate(() => {
    const paragraphs = (window as Probe).__cardShadow!.querySelectorAll(".card > p");
    return [paragraphs.length, paragraphs[2000]?.textContent];
  })).toEqual([2001, "x"]);
  await expect(app.locator("#status")).toHaveText("");
  await result(page, { card_previews: [{ ...card, front: "[sound:example\n]&#91;sound:tone.wav&#93;" }] }, false, mediaFixture);
  await expect.poll(() => cardText(app)).toBe("[sound:example\n]");
  expect(await app.locator("html").evaluate(() => {
    const probe = window as Probe;
    return [probe.__audioRoots.length, [...probe.__cardShadow!.querySelector(".card")!.childNodes].map(node => node.nodeName)];
  })).toEqual([1, ["#text", "MEGURI-AUDIO"]]);
  expect(attempts).toEqual([]);
});

test("validated blob media plays only on activation and is cleaned on every transition", async ({ page }) => {
  const { app, attempts } = await host(page); await initialize(page, "dark");
  await result(page, { card_previews: [mediaCard, card] }, false, mediaFixture);
  await expect.poll(() => app.locator("html").evaluate(() => {
    const image = (window as Probe).__cardShadow!.querySelector("img")!;
    return image.complete && image.naturalWidth;
  })).toBe(1);
  expect(await app.locator("html").evaluate(() => {
    const probe = window as Probe, root = probe.__audioRoots[0]!, button = root.querySelector("button")!, audio = root.querySelector("audio")!, host = probe.__cardShadow!.querySelector("meguri-audio")!;
    return { autoplay: audio.autoplay, preload: audio.preload, paused: audio.paused, label: button.getAttribute("aria-label"),
      buttonWidth: button.getBoundingClientRect().width, buttonHeight: button.getBoundingClientRect().height,
      display: getComputedStyle(button).display, hostDisplay: getComputedStyle(host).display,
      background: getComputedStyle(button).backgroundColor, closed: host.shadowRoot === null,
      imageAlt: probe.__cardShadow!.querySelector("img")!.alt, pwned: probe.__pwned === true,
      text: probe.__cardShadow!.querySelector(".card")!.textContent };
  })).toEqual({ autoplay: false, preload: "none", paused: true, label: "Play audio", buttonWidth: 44, buttonHeight: 44,
    display: "inline-grid", hostDisplay: "inline-block", background: "rgb(52, 52, 52)", closed: true,
    imageAlt: "A tiny sample", pwned: false, text: "Listen " });
  expect((await mediaState(app)).created).toHaveLength(2); // same filename shares a URL on this face
  // Focus the isolated real control and use its native keyboard activation.
  await audioAction(app, "focus"); await page.keyboard.press("Space");
  await expect.poll(() => app.locator("html").evaluate(() => !(window as Probe).__audioRoots[0]!.querySelector("audio")!.paused)).toBe(true);
  await expect.poll(() => app.locator("html").evaluate(() => (window as Probe).__audioRoots[0]!.querySelector("audio")!.currentTime)).toBeGreaterThan(0);
  const pauseState = ["Pause audio", "true", "M8 5v14M16 5v14"];
  const buttonState = (index: number) => app.locator("html").evaluate((_, index) => {
    const button = (window as Probe).__audioRoots[index]!.querySelector("button")!;
    return [button.getAttribute("aria-label"), button.getAttribute("aria-pressed"), button.querySelector("path")?.getAttribute("d")];
  }, index);
  await expect.poll(() => buttonState(0)).toEqual(pauseState);
  const speakerState = ["Play audio", "false", "M11 5 6 9H3v6h3l5 4zM15 8c2 2 2 6 0 8M18 5c4 4 4 10 0 14"];
  // An actual pause event (including one from outside the button) restores the icon.
  await app.locator("html").evaluate(() => {
    for (const root of (window as Probe).__audioRoots) {
      const audio = root.querySelector("audio")!;
      audio.dataset.ended = "0";
      audio.addEventListener("ended", () => { audio.dataset.ended = String(Number(audio.dataset.ended) + 1); });
    }
    (window as Probe).__audioRoots[0]!.querySelector("audio")!.pause();
  });
  await expect.poll(() => buttonState(0)).toEqual(speakerState);
  expect(await app.locator("html").evaluate(() => {
    const root = (window as Probe).__audioRoots[0]!;
    root.querySelector("audio")!.dispatchEvent(new Event("play"));
    return root.querySelector("button")!.getAttribute("aria-label");
  })).toBe("Play audio"); // A stale play must not undo the current pause.
  // External resume updates the control; a stale pause event cannot undo it.
  await app.locator("html").evaluate(() => (window as Probe).__audioRoots[0]!.querySelector("audio")!.play());
  await expect.poll(() => buttonState(0)).toEqual(pauseState);
  expect(await app.locator("html").evaluate(() => {
    const root = (window as Probe).__audioRoots[0]!, audio = root.querySelector("audio")!;
    audio.dispatchEvent(new Event("pause"));
    return [audio.paused, root.querySelector("button")!.getAttribute("aria-label")];
  })).toEqual([false, "Pause audio"]);
  await expect(app.locator("#announcement")).toHaveText("Question, card 1 of 2.");
  await audioAction(app, "click", 1);
  await expect.poll(() => app.locator("html").evaluate(() => {
    const roots = (window as Probe).__audioRoots;
    return [roots[0]!.querySelector("audio")!.paused, roots[1]!.querySelector("audio")!.paused];
  })).toEqual([true, false]);
  await expect.poll(() => buttonState(0)).toEqual(speakerState);
  await expect.poll(() => buttonState(1)).toEqual(pauseState);
  expect(await app.locator("html").evaluate(() => (window as Probe).__audioRoots[0]!.querySelector("audio")!.dataset.ended)).toBe("0");
  await expect.poll(() => app.locator("html").evaluate(() => (window as Probe).__audioRoots[1]!.querySelector("audio")!.currentTime)).toBeGreaterThan(0);
  await app.locator("html").evaluate(() => {
    const audio = (window as Probe).__audioRoots[1]!.querySelector("audio")!;
    audio.currentTime = audio.duration - .1;
  });
  await expect.poll(() => app.locator("html").evaluate(() => (window as Probe).__audioRoots[1]!.querySelector("audio")!.dataset.ended)).toBe("1");
  await expect.poll(() => buttonState(1)).toEqual(speakerState);
  await audioAction(app, "click", 1);
  await expect.poll(() => app.locator("html").evaluate(() => {
    const audio = (window as Probe).__audioRoots[1]!.querySelector("audio")!;
    return !audio.paused && !audio.ended && audio.currentTime > 0 && audio.currentTime < audio.duration;
  })).toBe(true);
  const firstURLs = (await mediaState(app)).created;
  await app.locator("#flip").click();
  let state = await mediaState(app);
  expect(state.revoked).toEqual(firstURLs);
  expect(state.players.slice(0, 2).every(player => player.paused && player.src === null)).toBe(true);
  expect(state.created).toHaveLength(3);
  await app.locator("#next").click();
  state = await mediaState(app); expect(state.revoked).toEqual(state.created);
  expect(state.players.every(player => player.paused && player.src === null)).toBe(true);
  // Replacing a live result also stops media and releases its URLs.
  await result(page, { card_previews: [mediaCard] }, false, mediaFixture);
  await expect.poll(() => mediaState(app).then(s => s.created.length)).toBe(5);
  await result(page, { card_previews: [card] });
  state = await mediaState(app); expect(state.revoked).toEqual(state.created);
  for (const transition of ["empty", "cancel", "teardown"] as const) {
    await result(page, { card_previews: [mediaCard] }, false, mediaFixture);
    await expect.poll(() => mediaState(app).then(s => s.created.length - s.revoked.length)).toBe(2);
    if (transition === "empty") await result(page, { card_previews: [] });
    else if (transition === "cancel") await send(page, { jsonrpc: "2.0", method: "ui/notifications/tool-cancelled", params: {} });
    else await send(page, { jsonrpc: "2.0", id: "media-close", method: "ui/resource-teardown", params: {} });
    await expect.poll(() => mediaState(app).then(s => s.revoked.length === s.created.length)).toBe(true);
    expect((await mediaState(app)).players.every(player => player.paused && player.src === null)).toBe(true);
  }
  expect(attempts).toEqual([]);
});

test("missing, invalid and excessive media never make URLs or expose raw sound markers", async ({ page }) => {
  const { app, attempts } = await host(page); await initialize(page);
  const unavailable = { ...card, front: '[sound:tone.wav]<audio src="tone.wav"></audio><img src="pixel.png">' };
  const batches = [undefined,
    { "tone.wav": { mime: "audio/wav", data: "%%%=" }, "pixel.png": { mime: "image/svg+xml", data: "PHN2Zy8+" } },
    { "tone.wav": { mime: "audio/wav", data: "YR==" } }, // noncanonical padding bits
    { "tone.wav": { mime: "audio/wav", data: "Zg" } },
    { "tone.wav": { mime: "audio/wav", data: "" } },
    Object.fromEntries(Array.from({ length: 9 }, (_, i) => [i ? `extra${i}.wav` : "tone.wav", mediaFixture["tone.wav"]])),
    { "tone.wav": { mime: "audio/wav", data: Buffer.alloc(2097153).toString("base64") } },
    { "tone.wav": { mime: "audio/wav", data: Buffer.alloc(1048577).toString("base64") },
      "pixel.png": { mime: "image/png", data: Buffer.alloc(1048576).toString("base64") } }
  ];
  for (const batch of batches) {
    await result(page, { card_previews: [unavailable] }, false, batch);
    await expect.poll(() => cardText(app)).toBe("Media unavailable.");
    expect((await mediaState(app)).created).toHaveLength(0);
  }
  await result(page, { card_previews: [{ ...card, front: '<img src="missing.png" alt="Diagram of a leaf"> [sound:absent.wav] Helpful text' }] });
  await expect.poll(() => cardText(app)).toBe("Diagram of a leaf  Helpful text");
  await result(page, { card_previews: [{ ...card, front: '<img src="https://leak.invalid/pixel.png"><audio src="//leak.invalid/tone.wav"></audio>[sound:../tone.wav]' }] }, false, {
    "https://leak.invalid/pixel.png": mediaFixture["pixel.png"], "//leak.invalid/tone.wav": mediaFixture["tone.wav"], "../tone.wav": mediaFixture["tone.wav"]
  });
  await expect.poll(() => cardText(app)).toBe("Media unavailable.");
  expect((await mediaState(app)).created).toHaveLength(0);
  // Wrong-kind references are unavailable; authored data/blob URLs are never accepted.
  await result(page, { card_previews: [{ ...card, front: '<img src="tone.wav"><audio src="pixel.png"></audio><img src="data:image/png;base64,AAAA"><img src="blob:null/forged">' }] }, false, mediaFixture);
  await expect.poll(() => cardText(app)).toBe("Media unavailable.");
  expect((await mediaState(app)).created).toHaveLength(0);
  // A decoder failure remains short and useful without raw filenames or markers.
  await result(page, { card_previews: [{ ...card, front: '<img src="broken.png" alt="Leaf illustration">' }] }, false, { "broken.png": { mime: "image/png", data: "AAAA" } });
  await expect.poll(() => cardText(app)).toBe("Leaf illustration");
  await result(page, { card_previews: [{ ...card, front: '[sound:broken.wav]' }] }, false, { "broken.wav": { mime: "audio/wav", data: "AAAA" } });
  const audioIndex = await app.locator("html").evaluate(() => (window as Probe).__audioRoots.length - 1);
  await audioAction(app, "click", audioIndex);
  await expect.poll(() => app.locator("html").evaluate((_, index) => (window as Probe).__audioRoots[index]!.querySelector("button")!.getAttribute("aria-label"), audioIndex)).toBe("Audio unavailable");
  expect(await app.locator("html").evaluate((_, index) => {
    const button = (window as Probe).__audioRoots[index]!.querySelector("button")!, style = getComputedStyle(button);
    return { disabled: button.disabled, text: button.textContent, cursor: style.cursor, opacity: style.opacity, radius: style.borderRadius };
  }, audioIndex)).toEqual({ disabled: true, text: "Audio unavailable", cursor: "default", opacity: "0.25", radius: "999px" });
  expect(attempts).toEqual([]);
});

test("host theme, ping, cancellation, teardown and initialization errors stay compatible", async ({ page }) => {
  const { app, attempts } = await host(page);
  await send(page, { jsonrpc: "2.0", id: 17, method: "ping" });
  await expect.poll(() => page.evaluate(() => (window as Probe).__messages.find(m => m.id === 17))).toEqual({ jsonrpc: "2.0", id: 17, result: {} });
  const id = await page.evaluate(() => (window as Probe).__messages.find(m => m.method === "ui/initialize")!.id);
  await send(page, { jsonrpc: "2.0", id, error: { code: -32603, message: "Synthetic failure" } });
  await expect(app.getByRole("alert")).toHaveText("The host could not initialize card preview.");
  await result(page, { card_previews: [card] }); await expect(app.locator("nav")).toBeHidden();
  expect(await page.evaluate(() => (window as Probe).__messages.some(m => m.method === "ui/notifications/initialized"))).toBe(false);
  await initialize(page, "dark");
  await expect(app.locator("html")).toHaveCSS("color-scheme", "dark");
  await send(page, { jsonrpc: "2.0", method: "ui/notifications/host-context-changed", params: { theme: "light" } });
  await expect(app.locator("html")).toHaveCSS("color-scheme", "light");
  await result(page, { card_previews: [card] });
  await expect(app.locator("#announcement")).toHaveText("Question, card 1 of 1.");
  await send(page, { jsonrpc: "2.0", method: "ui/notifications/tool-cancelled", params: {} });
  await expect(app.locator("#status")).toHaveText("Card preview cancelled."); await expect(app.locator("#viewport")).toBeHidden();
  expect(await cardText(app)).toBeUndefined();
  await result(page, { card_previews: [card] });
  await send(page, { jsonrpc: "2.0", id: "close-preview", method: "ui/resource-teardown", params: {} });
  await expect.poll(() => page.evaluate(() => (window as Probe).__messages.find(m => m.id === "close-preview"))).toEqual({ jsonrpc: "2.0", id: "close-preview", result: {} });
  await expect(app.locator("#status")).toHaveText("Card preview closed.");
  await result(page, { card_previews: [card] });
  await send(page, { jsonrpc: "2.0", id: "after-close", method: "ping" });
  await expect.poll(() => page.evaluate(() => (window as Probe).__messages.find(m => m.id === "after-close"))).toEqual({ jsonrpc: "2.0", id: "after-close", result: {} });
  await expect(app.locator("#status")).toHaveText("Card preview closed.");
  await expect(app.locator("#viewport")).toBeHidden(); expect(await cardText(app)).toBeUndefined();
  expect(attempts).toEqual([]);
});
