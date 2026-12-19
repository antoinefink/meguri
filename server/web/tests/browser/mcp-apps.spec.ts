// SPDX-License-Identifier: MIT
// Exercise the shared static resource; transport suites cover authenticated reads.
import { test, expect } from "@playwright/test";
import type { FrameLocator, Page } from "@playwright/test";
import { createHash } from "node:crypto";
import { readFileSync } from "node:fs";

type RPC = { jsonrpc: string; id?: string | number; method?: string; params?: unknown; result?: unknown };
type Probe = Window & typeof globalThis & { __messages: RPC[]; __origins: string[]; __cardShadow?: ShadowRoot; __pwned?: boolean };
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
    const attach = Element.prototype.attachShadow;
    Element.prototype.attachShadow = function (this: Element, options: ShadowRootInit) {
      const root = attach.call(this, options);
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
async function result(page: Page, data: unknown, isError = false) {
  await send(page, { jsonrpc: "2.0", method: "ui/notifications/tool-result", params: { structuredContent: data, isError } });
}
async function cardText(app: FrameLocator) {
  return app.locator("html").evaluate(() => (window as Probe).__cardShadow?.querySelector(".card")?.textContent);
}

test("MCP App handshakes, flips and navigates; card content stays inert and contained", async ({ page }) => {
  const { app, attempts } = await host(page);
  await result(page, { card_previews: [card] });
  await expect(app.getByRole("button", { name: "Show back" })).toHaveCount(0);
  await send(page, { jsonrpc: "2.0", id: "wrong", result: { protocolVersion: "2026-01-26" } });
  await expect(app.getByRole("status")).toHaveText("Connecting to card preview…");
  await initialize(page);
  const dangerous = { ...card, template_name: "<img src=https://leak.invalid/title>",
    front: [
      `<script>window.__pwned=true;parent.postMessage({stolen:document.cookie},'*')</script><img src="https://leak.invalid/image" onerror="window.__pwned=true">`,
      `<form action="https://leak.invalid/form"><input autofocus><button>Fake control</button></form><a href="javascript:window.__pwned=true" target="_top">Navigate</a>`,
      `<svg onload="window.__pwned=true"><image href="https://leak.invalid/svg"/></svg><iframe src="https://leak.invalid/frame"></iframe>`,
      `<video poster="https://leak.invalid/poster"></video><object data="https://leak.invalid/object"></object><link rel="stylesheet" href="https://leak.invalid/style">`,
      `<meta http-equiv="refresh" content="0;url=https://leak.invalid/refresh"><base href="https://leak.invalid/base"><style>body{display:none}</style><div class="card" onclick="window.__pwned=true" style="position:fixed" data-secret="discard"><span class="cloze">Safe question</span></div>`
    ].join(""),
    css: `.card { color: rgb(0, 128, 128); position:fixed; z-index:9999; background-image:url(https://leak.invalid/css); } :host { display:none; } .cloze {font-weight:bold}`,
    warnings: ["Synthetic warning <script>never markup</script>"] };
  await result(page, { card_previews: [dangerous, { ...card, card_id: undefined, note_index: 2, template_name: "Generated reverse", css: '@import "https://leak.invalid/import"; .card{display:none}' }], card_previews_incomplete: true });
  await expect(app.locator("#position")).toHaveText("1 of 2 · Front");
  await expect.poll(() => cardText(app)).toBe("Safe question");
  expect(await app.locator("html").evaluate(() => {
    const shadow = (window as Probe).__cardShadow!;
    return { closed: document.getElementById("viewport")!.shadowRoot === null,
      tags: [...shadow.querySelectorAll("script,img,form,a,svg,iframe,video,object,link,input,button,meta,base")].length,
      attributes: [...shadow.querySelectorAll("[onclick],[style],[data-secret],[href],[src]")].length,
      color: getComputedStyle(shadow.querySelector(".card")!).color,
      clozeWeight: getComputedStyle(shadow.querySelector(".cloze")!).fontWeight,
      pwned: (window as Probe).__pwned === true };
  })).toEqual({ closed: true, tags: 0, attributes: 0, color: "rgb(0, 128, 128)", clozeWeight: "700", pwned: false });
  await expect(app.getByRole("status")).toContainText("Preview incomplete");
  await expect(app.getByLabel("Preview warnings")).toContainText("active content was omitted");
  await expect(app.getByRole("button", { name: "Previous", exact: true })).toBeDisabled();
  const spoof = { jsonrpc: "2.0", method: "ui/notifications/tool-result", params: { structuredContent: { card_previews: [] } } };
  await app.locator("html").evaluate((_, message) => window.postMessage(message, "*"), spoof);
  await page.frame("sibling")!.evaluate(message => parent.frames[0]!.postMessage(message, "*"), spoof);
  await expect(app.locator("#position")).toHaveText("1 of 2 · Front");
  await app.getByRole("button", { name: "Show back", exact: true }).focus();
  await page.keyboard.press("Enter"); await expect.poll(() => cardText(app)).toBe("Answer");
  await app.getByRole("button", { name: "Show front", exact: true }).click();
  await expect.poll(() => cardText(app)).toBe("Safe question");
  await app.getByRole("button", { name: "Next", exact: true }).click();
  await expect(app.locator("#position")).toHaveText("2 of 2 · Front");
  await expect(app.locator("#template")).toContainText("Draft note 3");
  await expect(app.getByRole("button", { name: "Next", exact: true })).toBeDisabled();
  await app.getByRole("button", { name: "Previous", exact: true }).click();
  for (const scheme of ["light", "dark"] as const) {
    await page.emulateMedia({ colorScheme: scheme }); await page.setViewportSize({ width: 320, height: 900 });
    expect(await app.locator("html").evaluate(() => document.documentElement.scrollWidth <= innerWidth)).toBe(true);
    await expect(app.getByRole("button", { name: "Show back", exact: true })).toBeVisible();
  }
  await expect.poll(() => page.evaluate(() => (window as Probe).__messages.filter(m => m.method === "ui/notifications/size-changed").length)).toBeGreaterThan(0);
  expect(attempts).toEqual([]);
  expect(await page.evaluate(() => (window as Probe).__messages.every(m => ["ui/initialize", "ui/notifications/initialized", "ui/notifications/size-changed"].includes(m.method!)))).toBe(true);
  await result(page, { card_previews: Array.from({ length: 7 }, () => card) });
  await expect(app.locator("#position")).toHaveText("1 of 5 · Front");
  await expect(app.getByRole("status")).toContainText("Preview incomplete");
  await result(page, { card_previews: [] }); await expect(app.getByRole("status")).toHaveText("No card previews available.");
  await result(page, { cards: [], missing_card_ids: [card.card_id] }); await expect(app.getByRole("status")).toHaveText("No card previews available.");
  await result(page, { card_previews_incomplete: true }); await expect(app.getByRole("status")).toHaveText("Preview incomplete. No cards could be previewed.");
  await result(page, { card_previews: [], card_previews_incomplete: true }); await expect(app.getByRole("status")).toContainText("Preview incomplete");
  await result(page, { card_previews: null }); await expect(app.getByRole("alert")).toContainText("could not be read");
  await result(page, { card_previews: [{ ...card, front: 42 }] }); await expect(app.getByRole("alert")).toContainText("could not be read");
  await result(page, {}, true); await expect(app.getByRole("alert")).toContainText("Card preview failed");
  await expect(app.getByRole("button")).toHaveCount(0);
});

test("card CSS keeps simple rules around unsupported rules, ruby and shadow-local IDs", async ({ page }) => {
  const { app, attempts } = await host(page);
  await initialize(page);
  await result(page, { card_previews: [{ ...card,
    front: `<ruby><rb>木漏れ日</rb><rt>こもれび</rt></ruby><hr id="answer"><span id="title">Safe title</span><hr id="bad:answer"><hr id="${"a".repeat(65)}">`,
    css: `@import "https://leak.invalid/import";
      @font-face { font-family: remote; src: url(https://leak.invalid/font); }
      @media (min-width: 1px) { .card { position: fixed; color: red; } }
      .card > ruby { color: rgb(24, 96, 80); }
      #answer { color: rgb(80, 110, 120); }
      #title { color: rgb(60, 80, 100); }
      .card { background-image: url(https://leak.invalid/image); --secret: 1; }
      .card > span { font-weight: bold; }`,
    warnings: ["untrusted_html_css_requires_sandbox", "missing_media", "Synthetic warning <script>never markup</script>"]
  }] });
  await expect.poll(() => app.locator("html").evaluate(() => {
    const root = (window as Probe).__cardShadow!;
    return { base: root.querySelector("ruby > rb")?.textContent,
      reading: root.querySelector("ruby > rt")?.textContent,
      rubyColor: getComputedStyle(root.querySelector("ruby")!).color,
      separator: getComputedStyle(root.querySelector("#answer")!).color,
      titleColor: getComputedStyle(root.querySelector("#title")!).color,
      weight: getComputedStyle(root.querySelector("span")!).fontWeight,
      ids: [...root.querySelectorAll("[id]")].map(node => node.id),
      hostTitle: document.getElementById("title")!.textContent,
      background: getComputedStyle(root.querySelector(".card")!).backgroundImage };
  })).toEqual({ base: "木漏れ日", reading: "こもれび", rubyColor: "rgb(24, 96, 80)",
    separator: "rgb(80, 110, 120)", titleColor: "rgb(60, 80, 100)", weight: "700",
    ids: ["answer", "title"], hostTitle: "Card preview", background: "none" });
  await expect(app.getByLabel("Preview warnings")).toContainText("Missing media");
  await expect(app.getByLabel("Preview warnings")).toContainText("Synthetic warning <script>never markup</script>");
  await expect(app.getByLabel("Preview warnings")).not.toContainText("untrusted_html_css_requires_sandbox");
  await expect(app.getByRole("heading", { name: "Card preview" })).toBeVisible();
  expect(attempts).toEqual([]);
});

test("flipping and moving to the next card reset the preview scroll", async ({ page }) => {
  const { app, attempts } = await host(page);
  await initialize(page);
  const long = Array.from({ length: 60 }, (_, i) => `<p>Practice line ${i + 1}</p>`).join("");
  await result(page, { card_previews: [{ ...card, front: long, back: long }, card] });
  await expect(app.locator("#position")).toHaveText("1 of 2 · Front");
  const scroll = () => app.locator("html").evaluate(() => { const viewport = document.getElementById("viewport")!; viewport.scrollTop = 500; return viewport.scrollTop; });
  expect(await scroll()).toBeGreaterThan(0);
  await app.getByRole("button", { name: "Show back", exact: true }).click();
  await expect(app.locator("#position")).toHaveText("1 of 2 · Back");
  expect(await app.locator("#viewport").evaluate(node => node.scrollTop)).toBe(0);
  expect(await scroll()).toBeGreaterThan(0);
  await app.getByRole("button", { name: "Next", exact: true }).click();
  await expect(app.locator("#position")).toHaveText("2 of 2 · Front");
  expect(await app.locator("#viewport").evaluate(node => node.scrollTop)).toBe(0);
  expect(attempts).toEqual([]);
});

test("safe CSSOM border and text-decoration longhands survive filtering", async ({ page }) => {
  const { app, attempts } = await host(page);
  await initialize(page);
  await result(page, { card_previews: [{ ...card, front: "Safe formatting",
    css: `.card { border: 2px solid rgb(24, 96, 80); border-bottom-width: 4px;
      border-radius: 1px 2px 3px 4px; text-decoration: underline solid rgb(60, 80, 100);
      text-decoration-thickness: 3px; }`
  }] });
  await expect.poll(() => app.locator("html").evaluate(() => {
    const style = getComputedStyle((window as Probe).__cardShadow!.querySelector(".card")!);
    return { edges: ["top", "right", "bottom", "left"].map(edge =>
      ["width", "style", "color"].map(part => style.getPropertyValue(`border-${edge}-${part}`))),
      radii: ["top-left", "top-right", "bottom-right", "bottom-left"].map(corner => style.getPropertyValue(`border-${corner}-radius`)),
      decoration: [style.textDecorationLine, style.textDecorationStyle, style.textDecorationColor, style.textDecorationThickness] };
  })).toEqual({ edges: [2, 2, 4, 2].map(width => [`${width}px`, "solid", "rgb(24, 96, 80)"]),
    radii: ["1px", "2px", "3px", "4px"], decoration: ["underline", "solid", "rgb(60, 80, 100)", "3px"] });
  await expect(app.getByLabel("Preview warnings")).toBeHidden();
  expect(attempts).toEqual([]);
});

test("host theme, ping, cancellation, teardown and height negotiation work in an opaque frame", async ({ page }) => {
  await page.emulateMedia({ colorScheme: "light" });
  const { app, attempts } = await host(page);
  await send(page, { jsonrpc: "2.0", id: 17, method: "ping" });
  await expect.poll(() => page.evaluate(() => (window as Probe).__messages.find(m => m.id === 17))).toEqual({ jsonrpc: "2.0", id: 17, result: {} });
  await initialize(page, "dark");
  await expect(app.locator("html")).toHaveCSS("color-scheme", "dark");
  await send(page, { jsonrpc: "2.0", method: "ui/notifications/host-context-changed", params: { theme: "light" } });
  await expect(app.locator("html")).toHaveCSS("color-scheme", "light");
  await result(page, { card_previews: [card] });
  await expect(app.locator("#position")).toHaveText("1 of 1 · Front");
  const settle = () => app.locator("html").evaluate(() => new Promise<void>(resolve =>
    requestAnimationFrame(() => requestAnimationFrame(() => requestAnimationFrame(() => resolve())))));
  await settle();
  const height = await app.locator("#viewport").evaluate(node => node.getBoundingClientRect().height);
  const sizeMessages = () => page.evaluate(() => (window as Probe).__messages.filter(m => m.method === "ui/notifications/size-changed"));
  const sizes = await sizeMessages();
  expect(sizes.length).toBeGreaterThan(0);
  const bodyHeight = await app.locator("body").evaluate(node => Math.ceil(node.scrollHeight));
  expect(sizes.at(-1)!.params).toEqual({ height: bodyHeight });
  await expect(page.locator("#app")).toHaveCSS("height", `${bodyHeight}px`);
  await page.locator("#app").evaluate(node => { (node as HTMLIFrameElement).style.height = "1100px"; });
  await settle();
  expect(await app.locator("#viewport").evaluate(node => node.getBoundingClientRect().height)).toBe(height);
  expect(await sizeMessages()).toHaveLength(sizes.length);
  await send(page, { jsonrpc: "2.0", method: "ui/notifications/tool-cancelled", params: {} });
  await expect(app.getByRole("status")).toHaveText("Card preview cancelled.");
  await expect(app.locator("#viewport")).toBeHidden();
  expect(await cardText(app)).toBeUndefined();
  await expect(app.getByRole("button")).toHaveCount(0);
  await result(page, { card_previews: [card] });
  await expect(app.locator("#position")).toHaveText("1 of 1 · Front");
  await send(page, { jsonrpc: "2.0", id: "close-preview", method: "ui/resource-teardown", params: {} });
  await expect.poll(() => page.evaluate(() => (window as Probe).__messages.find(m => m.id === "close-preview"))).toEqual({ jsonrpc: "2.0", id: "close-preview", result: {} });
  await expect(app.getByRole("status")).toHaveText("Card preview closed.");
  await expect(app.locator("#viewport")).toBeHidden();
  expect(await cardText(app)).toBeUndefined();
  await expect(app.getByRole("button")).toHaveCount(0);
  await result(page, { card_previews: [card] });
  await send(page, { jsonrpc: "2.0", id: "after-close", method: "ping" });
  await expect.poll(() => page.evaluate(() => (window as Probe).__messages.find(m => m.id === "after-close"))).toEqual({ jsonrpc: "2.0", id: "after-close", result: {} });
  await expect(app.getByRole("status")).toHaveText("Card preview closed.");
  expect(attempts).toEqual([]);
});

test("a Spanish vocabulary card has useful front and back captures in light mode", async ({ page }) => {
  await page.emulateMedia({ colorScheme: "light" });
  const { app, attempts } = await host(page);
  await initialize(page);
  await result(page, { card_previews: [{ ...card, template_name: "Spanish · Everyday discoveries",
    front: '<p class="eyebrow">SPANISH VOCABULARY</p><div class="word">sobremesa</div><p class="prompt">What does this word mean?</p>',
    back: '<p class="eyebrow">SPANISH VOCABULARY</p><div class="word">sobremesa</div><hr id="answer"><p class="meaning">Time spent talking at the table after a meal.</p><p class="prompt">A conversation that continues after lunch.</p>',
    css: `.card { background-color: #fbf8f2; color: #233e39; font-family: Georgia, serif; padding: 2rem; }
      .eyebrow { font-family: system-ui; font-size: .75rem; letter-spacing: .15em; color: #617d73; margin: 0 0 1.75rem; }
      .word { font-size: 3rem; line-height: 1.8; margin: 1rem 0; }
      .card > .prompt { font-family: system-ui; font-size: 1rem; color: #617d73; }
      .meaning { font-size: 1.5rem; margin: 1.25rem 0 .5rem; }
      #answer { color: #d3ded5; margin: 1.25rem 0; }`,
    warnings: ["untrusted_html_css_requires_sandbox"]
  }] });
  await expect(app.locator("#position")).toHaveText("1 of 1 · Front");
  await expect.poll(() => cardText(app)).toContain("What does this word mean?");
  await expect(app.getByLabel("Preview warnings")).toBeHidden();
  await page.locator("#app").screenshot({ path: "/out/mcp-card-front.png" });
  await app.getByRole("button", { name: "Show back", exact: true }).click();
  await expect(app.locator("#position")).toHaveText("1 of 1 · Back");
  await expect.poll(() => cardText(app)).toContain("Time spent talking at the table after a meal.");
  await expect(app.getByLabel("Preview warnings")).toBeHidden();
  await page.locator("#app").screenshot({ path: "/out/mcp-card-back.png" });
  expect(attempts).toEqual([]);
});

test("MCP App initialization errors never announce initialized or expose tool content", async ({ page }) => {
  const { app } = await host(page);
  const id = await page.evaluate(() => (window as Probe).__messages[0]!.id);
  await send(page, { jsonrpc: "2.0", id, error: { code: -32603, message: "Synthetic failure" } });
  await expect(app.getByRole("alert")).toHaveText("The host could not initialize card preview.");
  await result(page, { card_previews: [card] });
  await expect(app.getByRole("button")).toHaveCount(0);
  expect(await page.evaluate(() => (window as Probe).__messages.some(m => m.method === "ui/notifications/initialized"))).toBe(false);
});
