// SPDX-License-Identifier: MIT
// Synthetic cards against the production fixed document and its real headers.
// This harness is test-only; the shell protocol's admission has focused unit tests.
import { test, expect } from "@playwright/test";
import type { Page } from "@playwright/test";
import { readFile } from "node:fs/promises";

declare global {
  interface Window {
    __studyFrameTest: { port: MessagePort | null; events: { data: Record<string, unknown>; active: boolean }[]; ready: number; loads: number; key: string };
  }
}
async function open(page: Page) {
  await page.goto("/login");
  await page.evaluate(() => {
    localStorage.setItem("frame-isolation-sentinel", "synthetic-parent-value");
    document.cookie = "synthetic-frame-cookie=parent-only; Secure; SameSite=Strict; Path=/";
    const frame = document.createElement("iframe");
    frame.id = "synthetic-frame"; frame.title = "Synthetic card";
    frame.setAttribute("sandbox", "allow-scripts"); frame.referrerPolicy = "no-referrer"; frame.allow = "";
    frame.style.width = "600px"; frame.style.height = "400px";
    const state = window.__studyFrameTest = { port: null as MessagePort | null, events: [] as { data: Record<string, unknown>; active: boolean }[], ready: 0, loads: 0, key: "" };
    frame.addEventListener("load", () => {
      state.loads++; state.port?.close();
      const channel = new MessageChannel(); state.port = channel.port1;
      channel.port1.onmessage = event => {
        state.events.push({ data: event.data as Record<string, unknown>, active: navigator.userActivation.isActive });
        if (event.data?.m === "ready") state.ready++;
      };
      frame.contentWindow!.postMessage({ m: "connect" }, "*", [channel.port2]);
    });
    frame.src = "/study/card-frame";
    const before = document.createElement("button"), after = document.createElement("button");
    before.id = "before-synthetic-frame"; before.textContent = "Before synthetic card";
    after.id = "after-synthetic-frame"; after.textContent = "After synthetic card";
    document.body.append(before, frame, after);
  });
  await expect.poll(() => page.evaluate(() => window.__studyFrameTest.ready)).toBe(1);
}
type Media = { name: string; type: string; bytes: number[] };
async function show(page: Page, html: string, side: "question" | "answer" = "question", css = "", media: Media[] = []) {
  const key = await page.evaluate(({ html, side, css, media }) => {
    const state = window.__studyFrameTest, key = crypto.randomUUID(); state.key = key;
    const files = media.map(file => ({ ...file, bytes: new Uint8Array(file.bytes).buffer }));
    state.port!.postMessage({ m: "show", key, side, html, css, media: files, body_class: "card card1", dark: false, zoom: 1 }, files.map(file => file.bytes));
    return key;
  }, { html, side, css, media });
  await expect.poll(() => page.evaluate(key => window.__studyFrameTest.events.some(event => event.data.m === "shown" && event.data.key === key), key)).toBe(true);
  return key;
}
const card = (page: Page) => page.frameLocator("#synthetic-frame");

test("only the exact fixed document has the sandbox policy; all study pages keep DENY", async ({ request }) => {
  const response = await request.get("/study/card-frame");
  expect(response.status()).toBe(200);
  expect(response.headers()["x-frame-options"]).toBeUndefined();
  expect(response.headers()["cache-control"]).toBe("no-store");
  expect(response.headers()["referrer-policy"]).toBe("no-referrer");
  expect(response.headers()["x-content-type-options"]).toBe("nosniff");
  expect(response.headers()["content-security-policy"]).toBe("sandbox allow-scripts; default-src 'none'; script-src 'unsafe-inline' 'unsafe-eval'; style-src 'unsafe-inline'; img-src blob: data:; media-src blob: data:; font-src blob: data:; connect-src 'none'; form-action 'none'; base-uri 'none'; frame-ancestors 'self'");
  for (const path of ["/study", "/study/deck?id=synthetic", "/study/session", "/study/settings", "/login"]) {
    const shell = await request.get(path);
    expect(shell.status()).toBe(200); expect(shell.headers()["x-frame-options"]).toBe("DENY");
    expect(shell.headers()["content-security-policy"]).toContain("frame-src 'self'");
    expect(shell.headers()["content-security-policy"]).not.toContain("unsafe-inline");
  }
  for (const path of ["/study/card-frame/", "/study/card-frame?unexpected=1", "/card-frame.html"]) expect((await request.get(path)).status()).not.toBe(200);
});
test("scripts work but cookies, storage, parent access and WebRTC do not", async ({ page }) => {
  await open(page);
  await show(page, `<div id="results"></div><script>
    var result = {};
    for (var pair of [['cookie', () => document.cookie], ['local', () => localStorage.length], ['session', () => sessionStorage.length], ['parent', () => parent.document.body.textContent]]) {
      try { result[pair[0]] = pair[1](); } catch { result[pair[0]] = 'blocked'; }
    }
    result.rtc = typeof RTCPeerConnection; result.webkitRtc = typeof webkitRTCPeerConnection;
    result.eval = eval('2 + 3'); result.ready = document.readyState;
    document.getElementById('results').textContent = JSON.stringify(result);
  </script>`);
  expect(JSON.parse(await card(page).locator("#results").innerText())).toEqual({ cookie: "blocked", local: "blocked", session: "blocked", parent: "blocked", rtc: "undefined", webkitRtc: "undefined", eval: 5, ready: "complete" });
  expect(await page.evaluate(() => localStorage.getItem("frame-isolation-sentinel"))).toBe("synthetic-parent-value");
});
test("hostile network, form, navigation and popup attempts never reach a destination", async ({ page }) => {
  const escaped: string[] = [];
  await page.route("https://outside.invalid/**", route => { escaped.push(route.request().url()); return route.abort(); });
  let apiCalls = 0;
  await page.route("**/api/me?hostile-frame=1", route => { apiCalls++; return route.fulfill({ json: { data: null } }); });
  await open(page);
  const url = page.url(), pages = page.context().pages().length;
  await show(page, `<style>@font-face{font-family:hostile;src:url(https://outside.invalid/font)}p{font-family:hostile;background:url(https://outside.invalid/css)}</style>
    <p>Network attempts</p><img src="https://outside.invalid/image"><video src="https://outside.invalid/video"></video>
    <form action="https://outside.invalid/form" method="post"><input name="data" value="synthetic"></form>
    <script>
      fetch('/api/me?hostile-frame=1').catch(() => {}); fetch('https://outside.invalid/fetch').catch(() => {});
      try { navigator.sendBeacon('https://outside.invalid/beacon','synthetic'); } catch {}
      try { new WebSocket('wss://outside.invalid/socket'); } catch {}
      try { document.querySelector('form').submit(); } catch {}
      try { window.open('https://outside.invalid/popup'); } catch {}
      try { top.location = 'https://outside.invalid/top'; } catch {}
      setTimeout(() => { try { location.href = 'https://outside.invalid/frame'; } catch {} }, 0);
    </script>`);
  await expect(card(page).getByText("Network attempts")).toBeVisible();
  expect(escaped).toEqual([]); expect(apiCalls).toBe(0); expect(page.url()).toBe(url); expect(page.context().pages()).toHaveLength(pages);
  expect(await page.evaluate(() => window.__studyFrameTest.loads)).toBe(1);
  await expect.poll(() => page.evaluate(() => window.__studyFrameTest.events.some(event => event.data.m === "blocked_remote"))).toBe(true);
});
test("a reveal keeps script state; a new card destroys it and cannot rebind the old port", async ({ page }) => {
  await open(page);
  await show(page, `<div id="counter"></div><script>window.syntheticCounter=1;window.syntheticTimer=setInterval(()=>{},100);document.getElementById('counter').textContent='first';</script>`);
  await show(page, `<div id="counter"></div><script>window.syntheticCounter++;document.getElementById('counter').textContent=String(window.syntheticCounter);</script>`, "answer");
  await expect(card(page).locator("#counter")).toHaveText("2");
  await page.evaluate(() => {
    const frame = document.getElementById("synthetic-frame") as HTMLIFrameElement;
    frame.dataset.identity = "same-element"; frame.src = "/study/card-frame";
  });
  await expect.poll(() => page.evaluate(() => window.__studyFrameTest.ready)).toBe(2);
  await show(page, `<div id="counter"></div><script>document.getElementById('counter').textContent=typeof window.syntheticCounter;</script>`);
  await expect(card(page).locator("#counter")).toHaveText("undefined");
  expect(await page.locator("#synthetic-frame").getAttribute("data-identity")).toBe("same-element");
  // Card scripts cannot obtain the private port by sending another connect.
  await card(page).locator("#counter").evaluate(() => window.postMessage({ m: "connect" }, "*", [new MessageChannel().port2]));
  expect(await page.evaluate(() => window.__studyFrameTest.ready)).toBe(2);
});
test("blob images, CSS URLs and a custom font load without an authenticated frame request", async ({ page }) => {
  await open(page);
  const image = [...Buffer.from('<svg xmlns="http://www.w3.org/2000/svg" width="20" height="10"><rect width="20" height="10" fill="red"/></svg>')];
  const font = [...await readFile(new URL("../../src/IBMPlexSans-Variable.woff2", import.meta.url))];
  await show(page, '<img id="image" src="./synthetic%20image.svg"><p id="font">Synthetic font</p><img src="missing.png">', "question",
    '@font-face{font-family:Synthetic;src:url(/synthetic.woff2)}#font{font-family:Synthetic;background-image:url("synthetic%20image.svg")}',
    [{ name: "synthetic image.svg", type: "image/svg+xml", bytes: image }, { name: "synthetic.woff2", type: "font/woff2", bytes: font }]);
  expect(await card(page).locator("#image").evaluate(element => (element as HTMLImageElement).naturalWidth)).toBe(20);
  expect(await card(page).locator("#image").getAttribute("src")).toMatch(/^blob:/);
  expect(await card(page).locator("#font").evaluate(element => getComputedStyle(element).backgroundImage)).toContain("blob:");
  await expect.poll(() => card(page).locator("#font").evaluate(() => document.fonts.check('16px Synthetic'))).toBe(true);
  await expect(card(page).getByText("missing.png", { exact: true })).toBeVisible();
});
test("script errors preserve later scripts and hooks, with no error text leaving the frame", async ({ page }) => {
  await open(page);
  await show(page, `<div id="result">before</div><script>throw new Error('synthetic card secret');</script>
    <script>onUpdateHook.push(()=>{document.getElementById('result').textContent='updated';});onShownHook.push(()=>{document.getElementById('result').textContent+=' shown';});</script>`);
  await expect(card(page).locator("#result")).toHaveText("updated shown");
  const errors = await page.evaluate(() => window.__studyFrameTest.events.filter(event => event.data.m === "script_error"));
  expect(errors).toHaveLength(1); expect(Object.keys(errors[0]!.data).sort()).toEqual(["key", "m"]);
});
test("links only request shell confirmation and real frame input activates the parent", async ({ page }) => {
  await open(page);
  await show(page, '<a href="https://outside.invalid/complete?q=value#fragment">External link</a><button data-audio-index="0" data-side="question">Play synthetic audio</button>');
  expect(await page.evaluate(() => navigator.userActivation.isActive)).toBe(false);
  const pages = page.context().pages().length;
  await card(page).getByRole("link", { name: "External link" }).click();
  const links = await page.evaluate(() => window.__studyFrameTest.events.filter(event => event.data.m === "link"));
  expect(links).toHaveLength(1); expect(links[0]!.active).toBe(true); expect(links[0]!.data.href).toBe("https://outside.invalid/complete?q=value#fragment");
  expect(page.context().pages()).toHaveLength(pages);
  await card(page).getByRole("button", { name: "Play synthetic audio" }).click();
  const play = await page.evaluate(() => window.__studyFrameTest.events.filter(event => event.data.m === "play"));
  expect(play).toHaveLength(1); expect(play[0]!.active).toBe(true);
});
test("fields and composition never turn letters into shortcuts, and Tab leaves the frame", async ({ page }) => {
  await open(page);
  await show(page, '<input id="typeans" aria-label="Type answer"><button>Last control</button>');
  await card(page).getByRole("textbox").fill("synthetic typed answer");
  await card(page).getByRole("textbox").press("1");
  expect(await page.evaluate(() => window.__studyFrameTest.events.filter(event => event.data.m === "key"))).toHaveLength(0);
  await card(page).getByRole("textbox").dispatchEvent("compositionstart");
  await card(page).getByRole("textbox").press("Enter");
  expect(await page.evaluate(() => window.__studyFrameTest.events.filter(event => event.data.m === "key"))).toHaveLength(0);
  await card(page).getByRole("textbox").dispatchEvent("compositionend");
  await card(page).getByRole("textbox").press("Enter");
  await expect.poll(() => page.evaluate(() => window.__studyFrameTest.events.filter(event => event.data.m === "key").length)).toBe(1);
  await card(page).getByRole("textbox").focus();
  await page.keyboard.press("Shift+Tab");
  await expect(page.locator("#before-synthetic-frame")).toBeFocused();
  await card(page).getByRole("button", { name: "Last control" }).focus();
  await page.keyboard.press("Tab");
  await expect(page.locator("#after-synthetic-frame")).toBeFocused();
});
