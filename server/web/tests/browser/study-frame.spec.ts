// SPDX-License-Identifier: MIT
// Synthetic cards against the production fixed document and its real headers.
// This harness is test-only; the shell protocol's admission has focused unit tests.
import { test, expect } from "@playwright/test";
import type { Page } from "@playwright/test";
import type { MathManifest, createMathComponents } from "../../src/study-frame-math";
import type { Started, StudyCard } from "../../src/study-types";
import { readFile } from "node:fs/promises";
import { stripTypeScriptTypes } from "node:module";

declare global {
  interface Window {
    __studyFrameMath: ReturnType<typeof createMathComponents>;
    __studyFrameMathPath: string;
    __studyFrameTest: { port: MessagePort | null; events: { data: Record<string, unknown>; active: boolean }[]; ready: number; loads: number; key: string };
    __studyFrameNavigation: { shown: { key: string; side: string }[]; violations: { directive: string; uri: string }[] };
  }
}
async function open(page: Page) {
  await page.goto("/login");
  // Use the production parent transport, with the exact generated identifier
  // from the production document. No pinned runtime mount or test endpoint.
  const response = await page.request.get("/study/card-frame");
  expect(response.status()).toBe(200);
  const manifest: MathManifest = JSON.parse((await response.text()).match(/const componentManifest = ([^\n]+);/)![1]!);
  const transport = stripTypeScriptTypes(await readFile(new URL("../../src/study-frame-math.ts", import.meta.url), "utf8")).replace(/^export /gm, "");
  await page.evaluate(transport + "\nwindow.__studyFrameMath = createMathComponents(" + JSON.stringify(manifest) + ");\nwindow.__studyFrameMathPath = " + JSON.stringify(manifest.path) + ";");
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
      const ownPort = channel.port1;
      const componentMessage = window.__studyFrameMath.channel(ownPort, () => state.key, () => state.port === ownPort && frame.isConnected,
        () => {}, () => { state.events.push({ data: { m: "script_error", key: state.key }, active: false }); });
      channel.port1.onmessage = event => {
        if (componentMessage(event.data)) return;
        state.events.push({ data: event.data as Record<string, unknown>, active: navigator.userActivation.isActive });
        if (event.data?.m === "ready") state.ready++;
      };
      frame.contentWindow!.postMessage({ m: "connect" }, "*", [channel.port2]);
    });
    frame.src = "/study/card-frame";
    const before = document.createElement("button"), after = document.createElement("button");
    before.id = "before-synthetic-frame"; before.textContent = "Before synthetic card";
    after.id = "after-synthetic-frame"; after.textContent = "After synthetic card";
    // Keep the sandbox in view even while the full-height login shell exists.
    const harness = document.createElement("div");
    harness.style.cssText = "position:fixed;inset:0;z-index:2147483647;background:white;display:flex;flex-direction:column;align-items:flex-start";
    harness.append(before, frame, after);
    document.body.append(harness);
  });
  await expect.poll(() => page.evaluate(() => window.__studyFrameTest.ready)).toBe(1);
}
type Media = { name: string; type: string; bytes: number[] };
async function show(page: Page, html: string, side: "question" | "answer" = "question", css = "", media: Media[] = [], review_extra?: string) {
  const key = await page.evaluate(({ html, side, css, media, review_extra }) => {
    const state = window.__studyFrameTest, key = crypto.randomUUID(); state.key = key;
    const files = media.map(file => ({ ...file, bytes: new Uint8Array(file.bytes).buffer }));
    state.port!.postMessage({ m: "show", key, side, html, css, review_extra, media: files, body_class: "card card1", dark: false, zoom: 1 }, files.map(file => file.bytes));
    return key;
  }, { html, side, css, media, review_extra });
  await expect.poll(() => page.evaluate(key => window.__studyFrameTest.events.some(event => event.data.m === "shown" && event.data.key === key), key)).toBe(true);
  return key;
}
const card = (page: Page) => page.frameLocator("#synthetic-frame");
async function expectMathExpression(page: Page, id: string) {
  const expression = card(page).locator(`#${id}`);
  // MathJax 4 can split one expression into sibling SVGs at this width.
  await expect(expression.locator("mjx-container")).toHaveCount(1);
  const output = expression.locator("mjx-container svg");
  expect(await output.count()).toBeGreaterThan(0);
  for (const svg of await output.all()) {
    await expect(svg).toBeVisible();
    expect(await svg.evaluate(element => {
      const bounds = element.getBoundingClientRect();
      return bounds.width > 0 && bounds.height > 0;
    })).toBe(true);
  }
  await expect(card(page).locator(`#${id} mjx-assistive-mml math`)).toHaveCount(1);
  await expect(expression.getByRole("math")).toHaveCount(1);
  await expect(expression.getByRole("img")).toHaveCount(0);
  await expect(card(page).locator(`#${id} [data-meguri-math-error]`)).toHaveCount(0);
}

for (const framesBeforePause of [0, 1]) {
  test(`shown waits for hooks but survives rAF paused after ${framesBeforePause} frames`, async ({ page }) => {
    await open(page);
    await card(page).locator("#qa").evaluate((_, frames) => {
      const original = window.requestAnimationFrame;
      const pending: FrameRequestCallback[] = [];
      window.requestAnimationFrame = callback => {
        if (frames-- > 0) queueMicrotask(() => callback(performance.now()));
        else pending.push(callback);
        return pending.length;
      };
      (window as unknown as { syntheticResumePaint: () => void }).syntheticResumePaint = () => {
        window.requestAnimationFrame = original;
        for (const callback of pending.splice(0)) callback(performance.now());
      };
    }, framesBeforePause);
    const showing = show(page, `<p id="state">pending</p><script>
      onShownHook.push(() => new Promise(resolve => {
        window.syntheticReleaseShown = () => { $('#state').text('settled'); resolve(); };
        setTimeout(() => $('#state').attr('data-waited','yes'), 120);
      }));
    </script>`);
    // The paint deadline must not acknowledge a still-pending shown hook.
    await expect(card(page).locator("#state")).toHaveAttribute("data-waited", "yes");
    expect(await page.evaluate(() => window.__studyFrameTest.events.filter(event => event.data.m === "shown"))).toHaveLength(0);
    await card(page).locator("#state").evaluate(() => {
      (window as unknown as { syntheticReleaseShown: () => void }).syntheticReleaseShown();
    });
    const key = await showing;
    await expect(card(page).locator("#state")).toHaveText("settled");
    // A late paint completion must not send a second notification.
    await card(page).locator("#state").evaluate(async () => {
      (window as unknown as { syntheticResumePaint: () => void }).syntheticResumePaint();
      await new Promise<void>(resolve => requestAnimationFrame(() => requestAnimationFrame(() => resolve())));
    });
    expect(await page.evaluate(key => window.__studyFrameTest.events.filter(event => event.data.m === "shown" && event.data.key === key).map(event => event.data), key))
      .toEqual([{ m: "shown", key, side: "question" }]);
  });
}

test("reviewExtra runs in authored order before the question, stays after qa through reveal, and leaves with the card", async ({ page }) => {
  await open(page);
  const extra = `<div id="rx"></div><style>#styled{color:rgb(7,8,9)}</style>
    <script>
      window.syntheticExtraRuns=(window.syntheticExtraRuns||0)+1;
      window.syntheticOrder=window.syntheticOrder||[]; window.syntheticOrder.push('extra first');
      $('#rx').attr('data-empty',String(document.getElementById('qa').childNodes.length===0));
      $('#rx').attr('data-libraries',String($===jQuery && typeof MathJax.typesetPromise==='function' && typeof require==='function'));
    </script><script>throw new Error('synthetic extra secret');</script>
    <script>window.syntheticOrder.push('extra last');</script>`;
  const html = `<style>#styled{color:rgb(1,2,3)}</style><p id="styled">Question</p><p id="order"></p>
    <script>window.syntheticOrder.push('question');$('#order').text(JSON.stringify(window.syntheticOrder));</script>`;
  await show(page, html, "question", "#styled{color:rgb(4,5,6)}", [], extra);
  await expect(card(page).locator("#rx")).toHaveCount(1);
  await expect(card(page).locator("#rx")).toHaveAttribute("data-empty", "true");
  await expect(card(page).locator("#rx")).toHaveAttribute("data-libraries", "true");
  await expect(card(page).locator("#order")).toHaveText('["extra first","extra last","question"]');
  expect(await card(page).locator("#rx").evaluate(() => (window as unknown as { syntheticExtraRuns: number }).syntheticExtraRuns)).toBe(1);
  await expect(card(page).locator("#styled")).toHaveCSS("color", "rgb(7, 8, 9)");
  expect(await card(page).locator("#qa").evaluate(element => element.nextElementSibling?.id)).toBe("rx");
  const errors = await page.evaluate(() => window.__studyFrameTest.events.filter(event => event.data.m === "script_error"));
  expect(errors).toHaveLength(1); expect(Object.keys(errors[0]!.data).sort()).toEqual(["key", "m"]);
  await card(page).locator("#rx").evaluate(element => { element.setAttribute("data-retained", "yes"); });
  await show(page, `<p id="order"></p><script>window.syntheticOrder.push('answer');$('#order').text(JSON.stringify(window.syntheticOrder));</script>`,
    "answer", "", [], '<div id="replacement"></div><script>window.syntheticExtraRuns++;</script>');
  await expect(card(page).locator("#order")).toHaveText('["extra first","extra last","question","answer"]');
  await expect(card(page).locator("#rx")).toHaveAttribute("data-retained", "yes");
  await expect(card(page).locator("#replacement")).toHaveCount(0);
  expect(await card(page).locator("#rx").evaluate(() => (window as unknown as { syntheticExtraRuns: number }).syntheticExtraRuns)).toBe(1);
  // An appearance update uses the same showing and must not run either script again.
  await page.evaluate(() => {
    const state = window.__studyFrameTest;
    state.port!.postMessage({ m: "show", key: state.key, side: "answer", html: "", css: "", review_extra: '<div id="duplicate"></div>',
      body_class: "", dark: true, zoom: 1.25, media: [] });
  });
  await expect(card(page).locator("html")).toHaveAttribute("data-bs-theme", "dark");
  await expect(card(page).locator("#duplicate")).toHaveCount(0);
  await expect(card(page).locator("#rx")).toHaveCount(1);
  await page.evaluate(() => { (document.getElementById("synthetic-frame") as HTMLIFrameElement).src = "/study/card-frame"; });
  await expect.poll(() => page.evaluate(() => window.__studyFrameTest.ready)).toBe(2);
  await show(page, '<p id="new-card"></p><script>$("#new-card").text(typeof window.syntheticExtraRuns);</script>');
  await expect(card(page).locator("#rx")).toHaveCount(0);
  await expect(card(page).locator("#new-card")).toHaveText("undefined");
  expect(await page.locator("#rx").count()).toBe(0);
});

test("scripts that a proxy adds to the document are not run as the card's", async ({ page }) => {
  const added = `<script>window.syntheticAdded=(window.syntheticAdded||0)+1;</script><script type="module" src="https://outside.invalid/analytics.js"></script>`;
  await page.route("**/study/card-frame", async route => {
    const response = await route.fetch(), body = await response.text();
    await route.fulfill({ response, body: body.replace("</body>", () => added + "</body>") });
  });
  await open(page);
  const extra = '<div id="rx"></div><script>document.getElementById("rx").textContent="ran";</script>';
  await show(page, '<p id="added"></p><script>$("#added").text(String(window.syntheticAdded));</script>', "question", "", [], extra);
  // The browser ran the inline one once, with the document. The card's own still run.
  await expect(card(page).locator("#added")).toHaveText("1");
  await expect(card(page).locator("#rx")).toHaveText("ran");
  await show(page, "<p>Synthetic answer</p>", "answer");
  expect(await page.evaluate(() => window.__studyFrameTest.events.map(event => event.data.m))).toEqual(["ready", "shown", "shown"]);
  await show(page, '<script src="https://outside.invalid/card.js"></script>');
  await expect.poll(() => page.evaluate(() => window.__studyFrameTest.events.some(event => event.data.m === "blocked_remote"))).toBe(true);
});

test("reviewExtra uses the same isolated authority and rejects a non-string wire value", async ({ page }) => {
  const escaped: string[] = [];
  await page.route("https://outside.invalid/**", route => { escaped.push(route.request().url()); return route.abort(); });
  let apiCalls = 0;
  await page.route("**/api/me?extra=1", route => { apiCalls++; return route.fulfill({ json: { data: null } }); });
  await open(page);
  await page.evaluate(() => window.__studyFrameTest.port!.postMessage({ m: "show", key: "invalid-extra", side: "question",
    html: '<script>window.syntheticInvalidExtra=true;</script>', css: "", review_extra: {}, body_class: "", dark: false, zoom: 1, media: [] }));
  const extra = `<div id="extra-isolation"></div><img src="https://outside.invalid/extra-image">
    <script>
      var result={};
      for (var pair of [['cookie',()=>document.cookie],['storage',()=>localStorage.length],['parent',()=>parent.document.body.textContent]]) {
        try { result[pair[0]]=pair[1](); } catch { result[pair[0]]='blocked'; }
      }
      result.rtc=typeof RTCPeerConnection; result.invalid=typeof window.syntheticInvalidExtra;
      document.getElementById('extra-isolation').textContent=JSON.stringify(result);
      fetch('/api/me?extra=1').catch(()=>{}); fetch('https://outside.invalid/extra-fetch').catch(()=>{});
      try { window.open('https://outside.invalid/extra-popup'); } catch {}
      try { top.location='https://outside.invalid/extra-top'; } catch {}
      window.postMessage({m:'connect'},'*',[new MessageChannel().port2]);
      bridgeCommand('delete'); bridgeCommand('edit');
    </script>`;
  const url = page.url(), pages = page.context().pages().length;
  await show(page, '<p>Usable question</p>', "question", "", [], extra);
  expect(JSON.parse(await card(page).locator("#extra-isolation").innerText())).toEqual({ cookie: "blocked", storage: "blocked", parent: "blocked", rtc: "undefined", invalid: "undefined" });
  await expect(card(page).getByText("Usable question")).toBeVisible();
  expect(escaped).toEqual([]); expect(apiCalls).toBe(0); expect(page.url()).toBe(url); expect(page.context().pages()).toHaveLength(pages);
  expect(await page.evaluate(() => window.__studyFrameTest.ready)).toBe(1);
  expect(await page.evaluate(() => localStorage.getItem("frame-isolation-sentinel"))).toBe("synthetic-parent-value");
  const events = await page.evaluate(() => window.__studyFrameTest.events.map(event => event.data.m));
  expect(events).toContain("blocked_remote");
  expect(events.every(kind => ["ready", "blocked_remote", "shown"].includes(String(kind)))).toBe(true);
});

test("jQuery and the lazy MathJax API exist before the first template, without loading components for ordinary text", async ({ page }) => {
  await open(page);
  const requests: string[] = [];
  page.on("request", request => requests.push(request.url()));
  await show(page, `<div id="libraries"></div><script>
    $('#libraries').text(JSON.stringify({version: $.fn.jquery, alias: $ === jQuery,
      typeset: typeof MathJax.typeset, promise: typeof MathJax.typesetPromise,
      clear: typeof MathJax.typesetClear, engine: MathJax.version || null}));
  </script>`);
  expect(JSON.parse(await card(page).locator("#libraries").innerText())).toEqual({
    version: "3.7.1", alias: true, typeset: "function", promise: "function", clear: "function", engine: null,
  });
  expect(requests).toEqual([]);
  expect(await page.evaluate(() => typeof (window as unknown as { MathJax?: unknown }).MathJax)).toBe("undefined");
});

test("real AMS, chemistry, dynamic SVG glyphs and assistive MathML render offline and clear across reveal", async ({ page }) => {
  await open(page);
  const requests: string[] = [];
  page.on("request", request => { expect(request.frame()).toBe(page.mainFrame()); requests.push(request.url()); });
  await show(page, String.raw`<div id="math">\(x^2 + \alpha\)</div>
    <div id="ams">\[\begin{align}a&amp;=b\\c&amp;=d\end{align}\]</div>
    <div id="cases">\[f(x)=\begin{cases}x&amp;x&gt;0\\0&amp;x\le0\end{cases}\]</div>
    <div id="chem">\(\ce{H2O + CO2 -> H2CO3}\)</div>
    <div id="glyph">\(\mathfrak{ABC}\)</div><p id="dollars">$x$</p>`);
  for (const id of ["math", "ams", "cases", "chem", "glyph"]) {
    await expectMathExpression(page, id);
  }
  await expect(card(page).locator("#dollars")).toHaveText("$x$");
  expect(await card(page).locator("#math").evaluate(() => (window as unknown as { MathJax: { version: string } }).MathJax.version)).toBe("4.1.3");
  await show(page, String.raw`<div id="answer">\(\ce{NaCl}\)</div>
    <script>MathJax.startup.promise.then(()=>{$('#answer').attr('data-started','yes')});</script>`, "answer");
  await expect(card(page).locator("#math")).toHaveCount(0);
  await expect(card(page).locator("#answer svg")).toHaveCount(1);
  await expect(card(page).locator("#answer")).toHaveAttribute("data-started", "yes");
  expect(await card(page).locator("#answer").evaluate(() => {
    const engine = (window as unknown as { MathJax: { startup: { document: { math: Iterable<unknown> } } } }).MathJax;
    return [...engine.startup.document.math].length;
  })).toBe(1);
  expect(requests).toEqual([new URL(await page.evaluate(() => window.__studyFrameMathPath), page.url()).href]);
  expect(await page.evaluate(() => window.__studyFrameTest.events.filter(event => ["script_error", "blocked_remote"].includes(String(event.data.m))))).toEqual([]);
});

test("unsupported TeX retains its source and cannot load a remote or unbundled extension", async ({ page }) => {
  await open(page);
  const requests: string[] = [];
  page.on("request", request => { expect(request.frame()).toBe(page.mainFrame()); requests.push(request.url()); });
  await show(page, String.raw`<div id="good">\(a+b\)</div>
    <div id="bad">\(\require{color}\color{red}{x}\)</div>
    <div id="remote">\(\require{https://outside.invalid/extension}\)</div>`);
  await expectMathExpression(page, "good");
  for (const id of ["bad", "remote"]) {
    await expect(card(page).locator(`#${id} [data-meguri-math-error]`)).toHaveAttribute("aria-label", "Formula could not be rendered");
    await expect(card(page).locator(`#${id} code`)).toContainText(String.raw`\require{`);
  }
  await show(page, "<p>Answer remains usable</p>", "answer");
  await expect(card(page).getByText("Answer remains usable")).toBeVisible();
  expect(requests).toEqual([new URL(await page.evaluate(() => window.__studyFrameMathPath), page.url()).href]);
});

test("successive fresh math documents reuse one inert parent download and send only demanded components", async ({ page }) => {
  await open(page);
  const requests: string[] = [];
  page.on("request", request => {
    if (request.url().endsWith("/study/card-frame")) return;
    expect(request.frame()).toBe(page.mainFrame()); requests.push(request.url());
  });
  await show(page, "<p>Plain question</p>");
  expect(requests).toEqual([]);
  // Unsolicited component sources cannot execute, even for an inventory key.
  await page.evaluate(() => {
    const state = window.__studyFrameTest;
    state.port!.postMessage({ m: "math_component", key: state.key, component: "tex-svg.js", source: "window.syntheticInjected = true" });
    state.port!.postMessage({ m: "math_component", key: state.key, component: "https://outside.invalid/evil.js", source: "window.syntheticInjected = true" });
  });
  await show(page, String.raw`<div id="first-math">\(x^2\)</div>`);
  await expectMathExpression(page, "first-math");
  expect(await card(page).locator("#qa").evaluate(() => typeof (window as unknown as { syntheticInjected?: unknown }).syntheticInjected)).toBe("undefined");
  const expected = [new URL(await page.evaluate(() => window.__studyFrameMathPath), page.url()).href];
  expect(requests).toEqual(expected);
  await page.evaluate(() => { (document.getElementById("synthetic-frame") as HTMLIFrameElement).src = "/study/card-frame"; });
  await expect.poll(() => page.evaluate(() => window.__studyFrameTest.ready)).toBe(2);
  await show(page, String.raw`<div id="next-math">\(\ce{NaCl} + \mathfrak{ABC}\)</div>`);
  await expectMathExpression(page, "next-math");
  expect(requests).toEqual(expected);
  expect(await page.evaluate(() => typeof (window as unknown as { MathJax?: unknown }).MathJax)).toBe("undefined");
  expect(await page.evaluate(() => window.__studyFrameTest.events.filter(event => ["script_error", "blocked_remote"].includes(String(event.data.m))))).toEqual([]);
});

test("only the exact fixed document has the sandbox policy; all study pages keep DENY", async ({ request }) => {
  const response = await request.get("/study/card-frame");
  expect(response.status()).toBe(200);
  expect((await response.body()).length).toBeLessThan(256 * 1024);
  expect(response.headers()["x-frame-options"]).toBeUndefined();
  expect(response.headers()["cache-control"]).toBe("no-store");
  expect(response.headers()["referrer-policy"]).toBe("no-referrer");
  expect(response.headers()["x-content-type-options"]).toBe("nosniff");
  expect(response.headers()["content-security-policy"]).toBe("sandbox allow-scripts; default-src 'none'; script-src 'unsafe-inline' 'unsafe-eval'; style-src 'unsafe-inline'; img-src blob: data:; media-src blob: data:; font-src blob: data:; connect-src 'none'; form-action 'none'; base-uri 'none'; frame-ancestors 'self'");
  for (const path of ["/study", "/study/deck?id=synthetic", "/study/session", "/study/settings", "/login"]) {
    const shell = await request.get(path);
    expect(shell.status()).toBe(200); expect(shell.headers()["x-frame-options"]).toBe("DENY");
    expect(shell.headers()["content-security-policy"]).toContain("frame-src 'self'; media-src 'self' blob:");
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
test("a script cannot hold a nested document, which would have its own WebRTC", async ({ page }) => {
  await open(page);
  await show(page, `<div id="host"></div><div id="nested"></div><script>
    var made = '<script>parent.postMessage("nested ran", "*")<\\/script>', ran = 0;
    addEventListener('message', event => { if (event.data === 'nested ran') ran++; });
    function add(root) { var frame = document.createElement('iframe'); frame.srcdoc = made; root.appendChild(frame); return frame; }
    var shadow = document.getElementById('host').attachShadow({ mode: 'closed' }), frames = [add(document.body), add(shadow)];
    var wrapper = document.createElement('p'); frames.push(add(wrapper)); document.body.appendChild(wrapper);
    setTimeout(() => { document.getElementById('nested').textContent = JSON.stringify([ran, frames.filter(frame => frame.isConnected).length]); }, 300);
  </script>`);
  await expect(card(page).locator("#nested")).toHaveText("[0,0]");
});
test("hostile network, form, top navigation and popup attempts never reach a destination", async ({ page }) => {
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
    </script>`);
  await expect(card(page).getByText("Network attempts")).toBeVisible();
  expect(escaped).toEqual([]); expect(apiCalls).toBe(0); expect(page.url()).toBe(url); expect(page.context().pages()).toHaveLength(pages);
  expect(await page.evaluate(() => window.__studyFrameTest.loads)).toBe(1);
  await expect.poll(() => page.evaluate(() => window.__studyFrameTest.events.some(event => event.data.m === "blocked_remote"))).toBe(true);
});
test("explicit frame navigation is CSP-blocked without traffic and the product recovers for review", async ({ page, baseURL }) => {
  const escaped: string[] = [], unexpected: string[] = [];
  // Context routing also catches a popup's first request if isolation regresses.
  await page.context().route("https://outside.invalid/**", route => { escaped.push(route.request().url()); return route.abort(); });
  await page.addInitScript(() => {
    if (window !== window.top) return;
    const state = window.__studyFrameNavigation = { shown: [] as { key: string; side: string }[], violations: [] as { directive: string; uri: string }[] };
    document.addEventListener("securitypolicyviolation", event => {
      state.violations.push({ directive: event.effectiveDirective, uri: event.blockedURI });
    });
    const Channel = window.MessageChannel;
    window.MessageChannel = class extends Channel {
      constructor() {
        super();
        this.port1.addEventListener("message", event => {
          // Keep replacement documents broken to exercise terminal fallback
          // after the normal reload and the text-only frame have both failed.
          if (event.data?.m === "ready" && state.shown.length) {
            event.stopImmediatePropagation(); this.port1.dispatchEvent(new MessageEvent("messageerror")); return;
          }
          if (event.data?.m === "shown") state.shown.push({ key: event.data.key, side: event.data.side });
        });
      }
    };
  });
  const now = Date.now();
  const value: StudyCard = {
    card_id: "1", note_id: "101", note_revision: "synthetic-revision", kind: "review", state_token: "synthetic-state", render_key: "synthetic-render",
    practice: false, labels: { again: "1m", hard: "6d", good: "15d", easy: "24d" }, predicted_next: { again: null, hard: null, good: null, easy: null },
    flag: 0, marked: false, note_card_count: 1, css: "", body_class: "card", typed_answer: false, media: [],
    audio: { question: [], answer: [], autoplay: false }, max_answer_milliseconds: 60000,
    question_html: `<p>Navigation question</p><button id="navigate">Attempt frame navigation</button><script>
      document.getElementById('navigate').onclick = () => {
        try { window.open('https://outside.invalid/popup'); } catch {}
        try { top.location = 'https://outside.invalid/top'; } catch {}
        try { location.href = 'https://outside.invalid/frame'; } catch {}
      };
    </script>`,
    answer_html: "<p>Navigation question</p><hr id=answer><p>Recovered answer</p>",
  };
  const started: Started = { session_id: "synthetic-session", generation: "synthetic-generation", resumed: true,
    studied: { cards: 0, answers: 0, milliseconds: 0 }, time_limit_seconds: null, recovery: { scope: { all: true } },
    head: { cards: [value], server_now: now, valid_until: now + 600000, counts: { new: 0, learning: 0, review: 1 }, state: { kind: "active" }, undo: null, redo: null } };
  await page.route("**/api/**", route => {
    const path = new URL(route.request().url()).pathname;
    const reply = (data: unknown) => route.fulfill({ json: { data } });
    if (path === "/api/status") return reply({ setup_required: false, passkeys: false });
    if (path === "/api/me") return reply({ id: "synthetic-frame-account", username: "synthetic.frame", role: "member", server_url: baseURL, study: true });
    if (path === "/api/me/study/resume") return reply({ result: "resumed", started });
    if (path === "/api/me/study/settings") return reply({ show_play_buttons: true, interrupt_audio: true, learn_ahead_minutes: 20, rollover_hour: 4 });
    if (path === "/api/me/study/refresh") return reply({ head: started.head, shown: "unchanged", day_changed: false, last_answer_id: null });
    unexpected.push(route.request().url()); return route.abort();
  });
  await page.goto("/study/session");
  const url = page.url(), pages = page.context().pages().length;
  await expect.poll(() => page.evaluate(() => window.__studyFrameNavigation.shown)).toEqual([{ key: expect.any(String), side: "question" }]);
  await expect(page.getByRole("button", { name: "Show answer", exact: true })).toBeEnabled();
  await page.frameLocator("iframe").getByRole("button", { name: "Attempt frame navigation" }).click();
  await expect.poll(() => page.evaluate(() => window.__studyFrameNavigation.violations.filter(event => event.directive === "frame-src")))
    .toEqual([{ directive: "frame-src", uri: expect.stringMatching(/^https:\/\/outside\.invalid(?:\/|$)/) }]);
  // Exercise StudyReview/StudyFrame recovery, not the fixed-document harness.
  await expect(page.getByText("This card could not be displayed. Its text is shown below.", { exact: true })).toBeVisible();
  await expect(page.locator("iframe")).toHaveCount(0);
  await expect(page.getByRole("region", { name: "Question", exact: true })).toContainText("Navigation question");
  await page.getByRole("button", { name: "Show answer", exact: true }).click();
  await expect(page.getByRole("region", { name: "Answer", exact: true })).toContainText("Recovered answer");
  for (const name of ["Again, 1m", "Hard, 6d", "Good, 15d", "Easy, 24d"]) await expect(page.getByRole("button", { name, exact: true })).toBeEnabled();
  expect(escaped).toEqual([]); expect(unexpected).toEqual([]);
  expect(page.url()).toBe(url); expect(page.context().pages()).toHaveLength(pages);
  expect(await page.evaluate(() => window.__studyFrameNavigation.shown)).toHaveLength(1);
});
test("a reveal keeps script state; a new card destroys it and cannot rebind the old port", async ({ page }) => {
  await open(page);
  await show(page, `<div id="counter"></div><script>window.name='synthetic previous card';window.syntheticCounter=1;window.syntheticTimer=setInterval(()=>{},100);document.getElementById('counter').textContent='first';</script>`);
  await show(page, `<div id="counter"></div><div id="card-name"></div><script>window.syntheticCounter++;document.getElementById('counter').textContent=String(window.syntheticCounter);document.getElementById('card-name').textContent=window.name;</script>`, "answer");
  await expect(card(page).locator("#counter")).toHaveText("2");
  await expect(card(page).locator("#card-name")).toHaveText("synthetic previous card");
  await page.evaluate(() => {
    const frame = document.getElementById("synthetic-frame") as HTMLIFrameElement;
    frame.dataset.identity = "same-element"; frame.src = "/study/card-frame";
  });
  await expect.poll(() => page.evaluate(() => window.__studyFrameTest.ready)).toBe(2);
  await show(page, `<div id="counter"></div><div id="card-name"></div><script>document.getElementById('counter').textContent=typeof window.syntheticCounter;document.getElementById('card-name').textContent=JSON.stringify(window.name);</script>`);
  await expect(card(page).locator("#counter")).toHaveText("undefined");
  await expect(card(page).locator("#card-name")).toHaveText('""');
  expect(await page.locator("#synthetic-frame").getAttribute("data-identity")).toBe("same-element");
  // Card scripts cannot obtain the private port by sending another connect.
  await card(page).locator("#counter").evaluate(() => window.postMessage({ m: "connect" }, "*", [new MessageChannel().port2]));
  expect(await page.evaluate(() => window.__studyFrameTest.ready)).toBe(2);
  await card(page).locator("#counter").evaluate(() => {
    window.addEventListener("message", function delivered(event) {
      if (event.source !== parent || event.data?.m !== "synthetic-connect-delivered") return;
      window.removeEventListener("message", delivered);
      event.ports[0]!.postMessage("delivered");
    });
  });
  const secondChannel = await page.evaluateHandle(async () => {
    const frame = document.getElementById("synthetic-frame") as HTMLIFrameElement;
    const channel = new MessageChannel(), delivery = new MessageChannel(), events: unknown[] = [];
    channel.port1.onmessage = event => events.push(event.data);
    const delivered = new Promise<void>(resolve => { delivery.port1.onmessage = () => resolve(); });
    frame.contentWindow!.postMessage({ m: "connect" }, "*", [channel.port2]);
    // Same-target window messages are delivered in order, before the next show.
    frame.contentWindow!.postMessage({ m: "synthetic-connect-delivered" }, "*", [delivery.port2]);
    await delivered; delivery.port1.close();
    return { port: channel.port1, events };
  });
  await show(page, '<p id="original-channel">Original channel remains usable</p>', "answer");
  await expect(card(page).locator("#original-channel")).toHaveText("Original channel remains usable");
  expect(await page.evaluate(() => window.__studyFrameTest.ready)).toBe(2);
  expect(await secondChannel.evaluate(state => state.events)).toEqual([]);
  await secondChannel.evaluate(state => state.port.close());
  await secondChannel.dispose();
});
test("body classes survive a live reveal and initialize an answer in a replacement document after editing", async ({ page }) => {
  await open(page);
  const css = "body.card.card1 #styled{color:rgb(7,8,9)}body.authored-question #styled{font-weight:700}";
  await show(page, `<p id="styled">Question</p><script>
    onUpdateHook.push(() => document.body.classList.add('authored-question'));
  </script>`, "question", css);
  await expect(card(page).locator("body")).toHaveClass("card card1 authored-question");
  await expect(card(page).locator("#styled")).toHaveCSS("color", "rgb(7, 8, 9)");
  await show(page, '<p id="styled">Answer</p>', "answer", css);
  await expect(card(page).locator("body")).toHaveClass("card card1 authored-question");
  await expect(card(page).locator("#styled")).toHaveCSS("font-weight", "700");
  // A saved edit replaces the document while keeping the answer side selected.
  await page.evaluate(() => { (document.getElementById("synthetic-frame") as HTMLIFrameElement).src = "/study/card-frame"; });
  await expect.poll(() => page.evaluate(() => window.__studyFrameTest.ready)).toBe(2);
  await show(page, '<p id="styled">Edited answer</p>', "answer", css);
  await expect(card(page).locator("body")).toHaveClass("card card1");
  await expect(card(page).locator("#styled")).toHaveText("Edited answer");
  await expect(card(page).locator("#styled")).toHaveCSS("color", "rgb(7, 8, 9)");
  expect(await page.evaluate(() => window.__studyFrameTest.events.filter(event => ["script_error", "blocked_remote"].includes(String(event.data.m))))).toEqual([]);
});

test("CSS fragment references keep inline SVG paint in stylesheets, style tags and inline styles without warnings", async ({ page }) => {
  await open(page);
  const requests: string[] = [];
  page.on("request", request => requests.push(request.url()));
  await show(page, `<style>#from-style-tag{fill:url('#svg-gradient')}</style>
    <svg xmlns="http://www.w3.org/2000/svg" width="60" height="20">
      <defs><linearGradient id="svg-gradient"><stop stop-color="red"/><stop offset="1" stop-color="blue"/></linearGradient></defs>
      <rect id="from-stylesheet" width="20" height="20"/>
      <rect id="from-style-tag" x="20" width="20" height="20"/>
      <rect id="from-inline-style" x="40" width="20" height="20" style="fill:url(#svg-gradient)"/>
    </svg>`, "question", String.raw`#from-stylesheet{fill:url(\23 svg-gradient)}`);
  expect(await card(page).locator("#card-style").textContent()).toBe('#from-stylesheet{fill:url("#svg-gradient")}');
  expect(await card(page).locator("#qa style").textContent()).toBe('#from-style-tag{fill:url("#svg-gradient")}');
  await expect(card(page).locator("#from-inline-style")).toHaveAttribute("style", 'fill:url("#svg-gradient")');
  for (const id of ["from-stylesheet", "from-style-tag", "from-inline-style"]) {
    await expect(card(page).locator("#" + id)).toBeVisible();
    expect(await card(page).locator("#" + id).evaluate(element => getComputedStyle(element).fill)).toContain('#svg-gradient');
  }
  expect(requests).toEqual([]);
  expect(await page.evaluate(() => window.__studyFrameTest.events.filter(event => ["script_error", "blocked_remote"].includes(String(event.data.m))))).toEqual([]);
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
test("side selection and blob rewriting agree on entities, CSS escapes and URL suffixes", async ({ page }) => {
  await open(page);
  // Run the production selector in a browser DOM. This fixed-document harness
  // does not exercise React lifecycle/recovery; it covers the actual selector
  // and bootstrap rewriter together, without a test-only production endpoint.
  const selector = stripTypeScriptTypes(await readFile(new URL("../../src/study-frame-media.ts", import.meta.url), "utf8")).replace(/^export /gm, "");
  const html = `<img id="entity" src="./caf&#233;%20a&amp;b.svg?rev=1#part">
    <img id="percent" src="100%wrong.svg?rev=1"><img id="once" src="/x%2520y.svg#part">
    <img id="set" srcset="small.svg?rev=1 1x, large.svg#part 2x">
    <div id="inline" style="background-image:url(&quot;a&amp;b.svg?rev=1&quot;)">Inline</div>
    <style>#styled{background-image:url(\\e9.svg#part)}</style><p id="styled">Styled</p>
    <p id="font">Synthetic font</p><p>opposite.svg</p><script>window.syntheticMention='opposite.svg';</script>
    <img src="denied.svg"><img src="%ff.svg"><img src="nested/path.svg">`;
  const css = String.raw`/* url(opposite.svg) */ @font-face{font-family:Canonical;src:URL('my\20 font.woff2?rev=1#font')}#font{font-family:Canonical;background-image:url("100%wrong.svg#part")}p::after{content:"url(opposite.svg)"}`;
  const extra = `<img id="extra-image" src="extra.svg"><style>
    @font-face{font-family:Extra;src:url(extra.woff2)}#extra-font{font-family:Extra;background-image:url(extra.svg)}</style>
    <p id="extra-font">Extra font</p><img src="extra-denied.svg"><script src="opposite.svg"></script>
    <script>window.syntheticExtraMention='opposite.svg';</script>`;
  const expected = ["café a&b.svg", "100%wrong.svg", "x%20y.svg", "small.svg", "large.svg", "a&b.svg", "é.svg", "my font.woff2", "extra.svg", "extra.woff2"];
  const allowed = [...expected, "opposite.svg", "path.svg"];
  const selected = await card(page).locator("#qa").evaluate((_, { selector, html, css, allowed, extra }) => {
    const select = new Function("html", "css", "allowed", "extra", selector + "\nreturn sideMedia(html, css, allowed, extra);") as (html: string, css: string, allowed: string[], extra: string) => string[];
    return select(html, css, allowed, extra);
  }, { selector, html, css, allowed, extra });
  expect(selected).toEqual(expected);
  const image = [...Buffer.from('<svg xmlns="http://www.w3.org/2000/svg" width="20" height="10"><rect width="20" height="10" fill="red"/></svg>')];
  const font = [...await readFile(new URL("../../src/IBMPlexSans-Variable.woff2", import.meta.url))];
  await show(page, html, "question", css, selected.map(name => ({ name,
    type: name.endsWith("woff2") ? "font/woff2" : "image/svg+xml", bytes: name.endsWith("woff2") ? font : image })), extra);
  for (const id of ["entity", "percent", "once", "set"]) {
    await expect.poll(() => card(page).locator("#" + id).evaluate(element => (element as HTMLImageElement).naturalWidth)).toBe(20);
  }
  expect(await card(page).locator("#entity").getAttribute("src")).toMatch(/^blob:.*#part$/);
  for (const id of ["inline", "styled", "font"]) {
    expect(await card(page).locator("#" + id).evaluate(element => getComputedStyle(element).backgroundImage)).toContain("blob:");
  }
  await expect.poll(() => card(page).locator("#font").evaluate(() => document.fonts.check('16px Canonical'))).toBe(true);
  await expect.poll(() => card(page).locator("#extra-font").evaluate(() => document.fonts.check('16px Extra'))).toBe(true);
  await expect.poll(() => card(page).locator("#extra-image").evaluate(element => (element as HTMLImageElement).naturalWidth)).toBe(20);
  const extraURL = await card(page).locator("#extra-image").getAttribute("src");
  expect(extraURL).toMatch(/^blob:/);
  expect(await card(page).locator("#extra-font").evaluate(element => getComputedStyle(element).backgroundImage)).toContain(extraURL!);
  await expect(card(page).locator(".meguri-missing").getByText("denied.svg", { exact: true })).toBeVisible();
  await expect(card(page).locator(".meguri-missing").getByText("extra-denied.svg", { exact: true })).toBeVisible();
  expect(await card(page).locator("img").evaluateAll(images => images.every(image => !image.getAttribute("src") || image.getAttribute("src")!.startsWith("blob:")))).toBe(true);
  await show(page, '<p>Answer</p>', "answer");
  await expect(card(page).locator("#extra-image")).toHaveAttribute("src", extraURL!);
  // Loading a new element from the retained URL proves reveal did not revoke it.
  await card(page).locator("#extra-image").evaluate(element => {
    const image = new Image(); image.id = "extra-reloaded"; image.src = (element as HTMLImageElement).src; document.body.append(image);
  });
  await expect.poll(() => card(page).locator("#extra-reloaded").evaluate(element => (element as HTMLImageElement).naturalWidth)).toBe(20);
  await expect(card(page).locator(".meguri-missing").getByText("extra-denied.svg", { exact: true })).toBeVisible();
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
  const cdp = await page.context().newCDPSession(page);
  async function observe<T>(expression: string): Promise<T> {
    const { result } = await cdp.send("Runtime.evaluate", { expression, userGesture: false, returnByValue: true });
    return result.value as T;
  }
  // Setup evaluations grant transient activation. Let it expire, observing
  // without Playwright granting a fresh gesture before the trusted input.
  await expect.poll(() => observe<boolean>("navigator.userActivation.isActive")).toBe(false);
  expect(await observe<boolean>("navigator.userActivation.isActive")).toBe(false);
  const pages = page.context().pages().length;
  await card(page).getByRole("link", { name: "External link" }).click();
  await expect.poll(() => observe<number>("window.__studyFrameTest.events.filter(event => event.data.m === 'link').length")).toBe(1);
  const links = await observe<Window["__studyFrameTest"]["events"]>("window.__studyFrameTest.events.filter(event => event.data.m === 'link')");
  expect(links).toHaveLength(1); expect(links[0]!.active).toBe(true); expect(links[0]!.data.href).toBe("https://outside.invalid/complete?q=value#fragment");
  expect(page.context().pages()).toHaveLength(pages);
  await card(page).getByRole("button", { name: "Play synthetic audio" }).click();
  await expect.poll(() => observe<number>("window.__studyFrameTest.events.filter(event => event.data.m === 'play').length")).toBe(1);
  const play = await observe<Window["__studyFrameTest"]["events"]>("window.__studyFrameTest.events.filter(event => event.data.m === 'play')");
  expect(play).toHaveLength(1); expect(play[0]!.active).toBe(true);
  await cdp.detach();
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
