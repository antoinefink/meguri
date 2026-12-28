// SPDX-License-Identifier: MIT
// W14: compiled website and actual Rust HTTPS service, with synthetic sync only.
import { test, expect } from "@playwright/test";
import type { APIRequestContext, Page, Response, TestInfo } from "@playwright/test";
import { DatabaseSync } from "node:sqlite";
import { mkdtempSync, readFileSync, rmSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { createHash } from "node:crypto";
import { zstdCompressSync, zstdDecompressSync } from "node:zlib";

test.use({ timezoneId: "UTC" });
const rootPassword = " Synthetic initial password ";
const memberPassword = "Synthetic study password 2026";
const username = "maya.rivera";
const decks = ["Spanish vocabulary", "Everyday Spanish", "World geography"] as const;
const samples = [
  ["el viaje", "the trip", "El viaje en tren dura dos horas."],
  ["la ventana", "the window", "Abre la ventana para que entre aire."],
  ["la biblioteca", "the library", "Estudio en la biblioteca por la tarde."],
  ["Buenos días", "Good morning", "Buenos días, ¿cómo estás?"],
  ["Hasta mañana", "See you tomorrow", "Hasta mañana, que descanses."],
  ["Por favor", "Please", "Un vaso de agua, por favor."],
  ["Capital of Portugal", "Lisbon", "Lisbon stands beside the Tagus estuary."],
  ["Largest ocean", "Pacific Ocean", "The Pacific lies between Asia and the Americas."],
  ["River through Cairo", "Nile", "The Nile flows north towards the Mediterranean."],
] as const;
const firstCardId = "1704067200001";
type Counts = { new: number; learning: number; review: number };
type Card = { card_id: string; note_id: string; state_token: string; render_key: string; labels: Record<string, string> };
type Head = { cards: Card[]; counts: Counts; server_now: number; valid_until: number;
  undo: { step_id: string } | null; redo: { step_id: string } | null; state: { kind: string } };
type Overview = { generation: string; server_now: number; waiting: Counts;
  decks: { deck_id: string; name: string; counts: Counts; total_cards: number }[]; studied_today: { cards: number } };
type Started = { session_id: string; generation: string; head: Head };
type Answered = { result: string; head: Head };
type Chunk = { done: boolean; cards: unknown[][]; notes: unknown[][]; revlog: unknown[][] };
type Changes = { decks: [{ id: number; newToday: [number, number] }[], unknown[]] };

// Small protobuf encoder for the documented P6 record fields. No external assets
// or stock templates: these templates and examples are authored for this test.
function varint(value: number): Buffer {
  const bytes: number[] = [];
  do { const next = value % 128; value = Math.floor(value / 128); bytes.push(next | (value ? 128 : 0)); } while (value);
  return Buffer.from(bytes);
}
function integer(field: number, value: number): Buffer { return Buffer.concat([varint(field * 8), varint(value)]); }
function bytes(field: number, value: Buffer | string): Buffer {
  const payload = typeof value === "string" ? Buffer.from(value) : value;
  return Buffer.concat([varint(field * 8 + 2), varint(payload.length), payload]);
}
function float(field: number, value: number): Buffer {
  const payload = Buffer.alloc(4); payload.writeFloatLE(value);
  return Buffer.concat([varint(field * 8 + 5), payload]);
}
function collection(): Buffer {
  const directory = mkdtempSync(join(tmpdir(), "meguri-web-study-"));
  const path = join(directory, "synthetic.anki2");
  let db: DatabaseSync | undefined;
  try {
    db = new DatabaseSync(path);
    db.exec(readFileSync("/collection-schema.sql", "utf8").replaceAll("COLLATE unicase", "COLLATE NOCASE"));
    // Prepared full upload: rows start at USN 0, col.usn has advanced to 1,
    // and mod/scm/ls share the upload preparation timestamp (one-way O6.2).
    db.exec("INSERT INTO col VALUES(1,1704067200,1704067200000,1704067200000,18,0,1,1704067200000,'','','','','')");
    // Put rollover at least eleven hours away without altering either clock.
    const config: Record<string, number | boolean> = { fsrs: true, schedVer: 2, sched2021: true,
      creationOffset: 0, localOffset: 0, rollover: (new Date().getUTCHours() + 12) % 24,
      collapseTime: 0, timeLim: 0, nextPos: samples.length + 1, loadBalancerEnabled: false };
    for (const [key, value] of Object.entries(config)) {
      db.prepare("INSERT INTO config VALUES(?,0,1704067200,?)").run(key, Buffer.from(JSON.stringify(value)));
    }
    for (const [index, name] of decks.entries()) {
      db.prepare("INSERT INTO decks VALUES(?,?,1704067200,0,?,?)")
        .run(index + 1, name, Buffer.alloc(0), bytes(1, integer(1, 1)));
    }
    // One learning step makes Good graduate a new card. Default FSRS parameters
    // are selected by empty parameter lists; every bounded option is valid.
    const preset = Buffer.concat([
      bytes(1, Buffer.from([0, 0, 128, 63])), // packed [1.0] minutes
      bytes(2, Buffer.from([0, 0, 32, 65])), // packed [10.0] minutes
      integer(9, 20), integer(10, 200), float(11, 2.5), float(12, 1.3), float(13, 1.2),
      float(15, 1), integer(16, 36500), integer(17, 1), integer(18, 1), integer(19, 4),
      integer(21, 1), integer(22, 8), integer(24, 60), float(37, 0.9), float(40, 0.9), integer(44, 1),
    ]);
    db.prepare("INSERT INTO deck_config VALUES(1,'Daily practice',1704067200,0,?)").run(preset);
    const css = `.card { font-family: system-ui, sans-serif; font-size: 24px; line-height: 1.6;
      text-align: center; padding: 2rem 1rem; color: #233149; background: #fffaf1; }
      .topic { font-size: 14px; letter-spacing: .08em; text-transform: uppercase; color: #786347; }
      .term { font-size: 34px; font-weight: 600; margin: 1.5rem 0; }
      .translation { font-size: 28px; color: #31614a; } .example { font-size: 20px; }
      #answer { border: 0; border-top: 1px solid #d5c9b6; margin: 2rem auto; max-width: 24rem; }
      .nightMode { background: #202735; color: #f5ecd9; }
      .nightMode .topic { color: #c9b99b; } .nightMode .translation { color: #a4d5b6; }`;
    db.prepare("INSERT INTO notetypes VALUES(10,'Basic study note',1704067200,0,?)").run(bytes(3, css));
    for (const [ord, name] of ["Front", "Back", "Example"].entries()) {
      db.prepare("INSERT INTO fields VALUES(10,?,?,?)").run(ord, name, Buffer.alloc(0));
    }
    const question = '<div class="topic">{{Deck}}</div><div class="term">{{Front}}</div>';
    const answer = '{{FrontSide}}<hr id="answer"><div class="translation">{{Back}}</div><p class="example">{{Example}}</p>';
    db.prepare("INSERT INTO templates VALUES(10,0,'Recall',1704067200,0,?)")
      .run(Buffer.concat([bytes(1, question), bytes(2, answer)]));
    for (const [index, fields] of samples.entries()) {
      const note = 1704067200000 + index * 2, card = note + 1;
      const checksum = createHash("sha1").update(fields[0]).digest().readUInt32BE();
      db.prepare("INSERT INTO notes VALUES(?,?,10,1704067200,0,'',?,?,?,0,'')")
        .run(note, `study${index + 1}`, fields.join("\x1f"), fields[0], checksum);
      db.prepare("INSERT INTO cards VALUES(?,?,?,0,1704067200,0,0,0,?,0,0,0,0,0,0,0,0,'{}')")
        .run(card, note, Math.floor(index / 3) + 1, index + 1);
    }
    db.close(); db = undefined;
    return readFileSync(path);
  } finally { db?.close(); rmSync(directory, { recursive: true, force: true }); }
}

async function wire(request: APIRequestContext, origin: string, key: string, method: string, body: object | Buffer): Promise<Buffer> {
  const response = await request.post(`${origin}/sync/${method}`, {
    headers: { "anki-sync": JSON.stringify({ v: 11, k: key, c: "synthetic-browser-study", s: "study-web" }), "Content-Type": "application/octet-stream" },
    data: zstdCompressSync(Buffer.isBuffer(body) ? body : Buffer.from(JSON.stringify(body))),
  });
  expect(response.status(), `Synthetic sync ${method} HTTP status`).toBe(200);
  return zstdDecompressSync(await response.body());
}
async function native<T>(request: APIRequestContext, origin: string, key: string, method: string, body: object): Promise<T> {
  return JSON.parse((await wire(request, origin, key, method, body)).toString()) as T;
}
async function round(request: APIRequestContext, origin: string, key: string, min: number, reviews: number) {
  const meta = await native<{ usn: number }>(request, origin, key, "meta", { v: 11, cv: "synthetic" });
  await native(request, origin, key, "start", { minUsn: min, lnewer: false, graves: null });
  try {
    const changes = await native<Changes>(request, origin, key, "applyChanges", { changes: { models: [], decks: [[], []], tags: [] } });
    const chunk = { cards: [], notes: [], revlog: [], ...await native<Partial<Chunk> & { done: boolean }>(request, origin, key, "chunk", {}) } as Chunk;
    expect(chunk.done, "The small collection fits one incremental chunk").toBe(true);
    await native(request, origin, key, "applyChunk", { chunk: { done: true } });
    const counts = [[0, 0, 0], samples.length, samples.length, reviews, 0, 1, decks.length, 1];
    const sanity = await native<{ status: string; c: unknown; s: unknown }>(request, origin, key, "sanityCheck2", { client: counts });
    expect(sanity).toEqual({ status: "ok", c: counts, s: counts });
    expect(await native<number>(request, origin, key, "finish", {})).toBeGreaterThan(0);
    // Selection is inclusive; successful finish stores U + 1 as the peer's
    // next minUsn (normal-sync N9), excluding rows this round already delivered.
    return { min: meta.usn + 1, changes, chunk };
  } catch (error) {
    // Release a real sync round on assertion failure; never retry the test.
    await native(request, origin, key, "abort", {}).catch(() => undefined);
    throw error;
  }
}

async function captureMatrix(page: Page, testInfo: TestInfo, state: string, secrets: string[], verify: () => Promise<void>) {
  for (const [size, viewport] of [["desktop", { width: 1280, height: 900 }], ["phone", { width: 390, height: 844 }]] as const) {
    await page.setViewportSize(viewport);
    for (const theme of ["light", "dark"] as const) {
      await page.emulateMedia({ colorScheme: theme, reducedMotion: "reduce" });
      await verify();
      for (const frame of page.frames()) await frame.evaluate(async () => { await document.fonts.ready; });
      await page.evaluate(() => new Promise<void>(resolve => requestAnimationFrame(() => requestAnimationFrame(() => resolve()))));
      await expect(page.locator('input[type="password"]')).toHaveCount(0);
      const visible = (await Promise.all(page.frames().map(frame => frame.evaluate(() => [document.body.innerText,
        ...Array.from(document.querySelectorAll<HTMLInputElement | HTMLTextAreaElement | HTMLSelectElement>("input, textarea, select"), control => control.value),
      ].join("\n"))))).join("\n");
      expect(secrets.every(secret => !visible.includes(secret)), "Screenshots exclude credentials and capability URLs").toBe(true);
      expect(await page.evaluate(() => document.documentElement.scrollWidth <= innerWidth), "The page fits the viewport").toBe(true);
      const name = `study-real-${state}-${size}-${theme}`;
      const path = testInfo.outputPath(`${name}.png`);
      await page.screenshot({ path, fullPage: false });
      await testInfo.attach(name, { path, contentType: "image/png" });
    }
  }
}

test("real Study overview, deck, card, Good, history and incremental persistence", async ({ page, browser, baseURL }, testInfo) => {
  const admin = await browser.newContext({ ignoreHTTPSErrors: true });
  try {
    const origin = baseURL!, headers = { Origin: origin };
    const secrets = [rootPassword, memberPassword];
    const status = await (await admin.request.get(`${origin}/api/status`)).json() as { data: { setup_required: boolean } };
    if (status.data.setup_required) {
      const fixture = JSON.parse(readFileSync("/fixture/fixture.json", "utf8")) as { setup_token: string };
      secrets.push(fixture.setup_token);
      expect((await admin.request.post(`${origin}/api/setup`, { headers, data: { token: fixture.setup_token, username: "root.admin", password: rootPassword } })).status()).toBe(201);
    }
    expect((await admin.request.post(`${origin}/api/login`, { headers, data: { username: "root.admin", password: rootPassword } })).status()).toBe(200);
    const inviteResponse = await admin.request.post(`${origin}/api/admin/invitations`, { headers, data: {} });
    expect(inviteResponse.ok(), "Synthetic invitation creation succeeds").toBe(true);
    const invitation = await inviteResponse.json() as { data: { url: string } };
    const token = new URL(invitation.data.url).hash.slice(7);
    secrets.push(invitation.data.url, token);
    expect((await admin.request.post(`${origin}/api/invitations/claim`, { headers, data: { token, username, password: memberPassword } })).status()).toBe(201);
    const host = await native<{ key: string }>(admin.request, origin, "", "hostKey", { u: username, p: memberPassword });
    secrets.push(host.key);
    expect((await wire(admin.request, origin, host.key, "upload", collection())).toString() === "OK", "Synthetic full upload succeeds").toBe(true);
    const baseline = await round(admin.request, origin, host.key, 0, 0);
    expect(baseline.chunk.cards.length).toBe(samples.length);
    expect(baseline.chunk.notes.length).toBe(samples.length);
    expect(baseline.chunk.revlog.length).toBe(0);
    expect(new Set(baseline.chunk.cards.map(row => row[0])).size).toBe(samples.length);
    expect(new Set(baseline.chunk.notes.map(row => row[0])).size).toBe(samples.length);

    await page.goto("/study"); await expect(page).toHaveURL(/\/login$/);
    await page.getByLabel("Username", { exact: true }).fill(username);
    function responseFor(name: string) {
      return page.waitForResponse(response => new URL(response.url()).pathname === `/api/me/study/${name}` && response.request().method() === "POST");
    }
    await page.getByLabel("Password", { exact: true }).fill(memberPassword);
    const signedInOverview = responseFor("overview");
    await page.getByRole("button", { name: "Sign in", exact: true }).click();
    await expect(page).toHaveURL(/\/study$/);
    // Sign-in opens Study, which reads its own overview. Let it finish, or the
    // wait below can catch that response just as its page goes away.
    expect(await (await signedInOverview).finished()).toBeNull();
    const me = await (await page.request.get(`${origin}/api/me`)).json() as { data: { id: string; study: boolean } };
    expect(me.data.study, "The Rust browser fixture must enable W14 study").toBe(true);
    const accountId = me.data.id;
    async function data<T>(response: Response): Promise<T> {
      const requestHeaders = await response.request().allHeaders();
      expect(requestHeaders.origin === origin, "Study uses the exact configured Origin").toBe(true);
      expect(requestHeaders["x-meguri-expected-account"] === accountId, "Study binds the expected account").toBe(true);
      expect(requestHeaders.cookie?.includes("__Host-meguri-session=") === true, "Study uses its browser session cookie").toBe(true);
      expect(response.status(), "Study HTTP status (response content is never logged)").toBe(200);
      expect(response.headers()["cache-control"]).toBe("no-store");
      return (await response.json() as { data: T }).data;
    }
    const overviewResponse = responseFor("overview");
    await page.goto("/study");
    const overview = await data<Overview>(await overviewResponse);
    expect(typeof overview.generation).toBe("string");
    expect(Number.isFinite(overview.server_now)).toBe(true);
    expect(overview.waiting).toEqual({ new: samples.length, learning: 0, review: 0 });
    expect(overview.decks.length).toBe(decks.length);
    const deck = overview.decks.find(item => item.name === decks[0]);
    expect(Boolean(deck && typeof deck.deck_id === "string" && deck.total_cards === 3 && deck.counts.new === 3), "Target deck has three available cards").toBe(true);
    const deckButton = (item: Overview["decks"][number]) => page.getByRole("button", {
      name: page.viewportSize()!.width <= 768
        ? `Open ${item.name}, ${item.counts.new + item.counts.learning + item.counts.review} cards`
        : item.name,
      exact: true,
    });
    const verifyOverview = async (value: Overview) => {
      await expect(page).toHaveURL(/\/study$/);
      await expect(page.getByRole("heading", { name: "Study", exact: true })).toBeVisible();
      for (const name of decks) await expect(deckButton(value.decks.find(item => item.name === name)!)).toBeVisible();
      await expect(page.getByText("Reviews from your other devices appear here after those devices sync.", { exact: true })).toBeVisible();
    };
    await captureMatrix(page, testInfo, "overview", secrets, () => verifyOverview(overview));
    await deckButton(deck!).click();
    // The breadcrumb is also named Study; start from the deck's study section.
    const deckStudy = page.locator("section").filter({ has: page.getByRole("button", { name: "Custom study", exact: true }) })
      .getByRole("button", { name: "Study", exact: true });
    await captureMatrix(page, testInfo, "deck", secrets, async () => {
      await expect(page).toHaveURL(url => url.pathname === "/study/deck" && url.searchParams.get("id") === deck!.deck_id);
      await expect(page.getByRole("heading", { name: decks[0], exact: true })).toBeVisible();
      await expect(deckStudy).toBeEnabled();
      await expect(page.getByRole("button", { name: "Custom study", exact: true })).toBeVisible();
      await expect(page.getByRole("button", { name: /^All cards(?:$|\s)/ })).toBeVisible();
    });

    const prepareResponse = responseFor("prepare"), startResponse = responseFor("start");
    await deckStudy.click();
    const prepared = await prepareResponse;
    expect(prepared.request().postDataJSON().generation === overview.generation, "Prepare uses the displayed generation").toBe(true);
    expect(await data<null>(prepared)).toBeNull();
    const startedResponse = await startResponse, started = await data<Started>(startedResponse);
    const startBody = startedResponse.request().postDataJSON();
    expect(startBody.generation === overview.generation, "Start uses the same displayed generation as prepare").toBe(true);
    expect(startBody.scope.deck_id === deck!.deck_id && startBody.minutes_west === 0, "Deck study uses string scope and UTC offset").toBe(true);
    expect(typeof started.session_id).toBe("string");
    expect(started.generation === overview.generation).toBe(true);
    expect(Array.isArray(started.head.cards)).toBe(true);
    expect(started.head.cards.length).toBeGreaterThan(0);
    expect(started.head.cards.length).toBeLessThanOrEqual(3);
    expect(started.head.counts).toEqual({ new: 3, learning: 0, review: 0 });
    expect(Number.isFinite(started.head.server_now) && started.head.valid_until >= started.head.server_now).toBe(true);
    const first = started.head.cards[0]!;
    expect(first.card_id === firstCardId && [first.card_id, first.note_id, first.state_token, first.render_key].every(id => typeof id === "string" && id.length > 0), "Ordered queue exposes opaque string identities").toBe(true);
    const frame = page.frameLocator('iframe[sandbox="allow-scripts"]');
    async function verifyCard(side: "Question" | "Answer") {
      await expect(page).toHaveURL(/\/study\/session$/);
      await expect(page.getByRole("region", { name: side, exact: true })).toBeVisible();
      await expect(page.locator('iframe[sandbox="allow-scripts"]')).toHaveCount(1);
      const region = page.locator(".study-frame-region");
      const verifyFrameBounds = async () => {
        await expect.poll(() => page.locator(".st-rv").evaluate(review => {
          const header = review.querySelector(".st-rbar")!.getBoundingClientRect();
          const ratings = review.querySelector(".st-answer")!.getBoundingClientRect();
          const container = review.querySelector(".study-frame-region")!;
          const bounds = container.getBoundingClientRect();
          const card = container.querySelector("iframe")!.getBoundingClientRect();
          const warnings = Array.from(container.querySelectorAll(":scope > p")).reduce((height, warning) => {
            const style = getComputedStyle(warning);
            return height + warning.getBoundingClientRect().height + parseFloat(style.marginTop) + parseFloat(style.marginBottom);
          }, 0);
          return Math.max(Math.abs(bounds.top - header.bottom), Math.abs(bounds.bottom - ratings.top),
            Math.abs(card.top - bounds.top - warnings), Math.abs(card.bottom - bounds.bottom),
            Math.abs(card.left - bounds.left), Math.abs(card.right - bounds.right));
        }), "The card fills the space between the review header and ratings, below any warnings").toBeLessThanOrEqual(1);
      };
      await verifyFrameBounds();
      // Exercise wrapped warning banners without changing the real card or captures.
      await region.evaluate(container => {
        for (const text of ["This card could not be displayed normally. Showing its text.",
          "This card uses content from the internet, which is not loaded here."]) {
          const warning = document.createElement("p");
          warning.dataset.layoutWarning = "true";
          warning.textContent = text;
          container.insertBefore(warning, container.querySelector("iframe"));
        }
      });
      try { await verifyFrameBounds(); }
      finally { await region.locator("[data-layout-warning]").evaluateAll(warnings => warnings.forEach(warning => warning.remove())); }
      await expect(page.locator('iframe[sandbox="allow-scripts"]')).toBeInViewport({ ratio: 1 });
      await expect(frame.locator(".term")).toBeVisible();
      expect(await frame.locator(".term").innerText() === samples[0][0], "The actual first question rendered in the isolated card").toBe(true);
      if (side === "Question") {
        await expect(page.getByRole("button", { name: "Show answer", exact: true })).toBeEnabled();
        await expect(frame.locator(".translation")).toHaveCount(0);
      } else {
        await expect(frame.locator(".translation")).toBeVisible();
        await expect(frame.locator(".translation")).toBeInViewport({ ratio: 1 });
        await expect(frame.locator(".example")).toBeInViewport({ ratio: 1 });
        expect(await frame.locator(".translation").innerText() === samples[0][1], "The template rendered its answer").toBe(true);
        expect(await frame.locator(".example").innerText() === samples[0][2], "The example rendered below the answer").toBe(true);
        for (const name of ["Again", "Hard", "Good", "Easy"]) await expect(page.getByRole("button", { name: new RegExp(`^${name}(?:,|\\s)`) })).toBeEnabled();
      }
    }
    await captureMatrix(page, testInfo, "question", secrets, () => verifyCard("Question"));
    // Reveal is local: observe real requests without intercepting any response.
    const revealedRequests: string[] = [];
    const observeReveal = (request: import("@playwright/test").Request) => {
      if (new URL(request.url()).pathname.startsWith("/api/me/study/")) revealedRequests.push(new URL(request.url()).pathname);
    };
    page.on("request", observeReveal);
    try {
      await page.getByRole("button", { name: "Show answer", exact: true }).click();
      await verifyCard("Answer");
      expect(revealedRequests.length, "Show answer performs no study request").toBe(0);
    } finally { page.off("request", observeReveal); }
    await captureMatrix(page, testInfo, "answer", secrets, () => verifyCard("Answer"));
    const answerResponse = responseFor("answer");
    await page.getByRole("button", { name: /^Good(?:,|\s)/ }).click();
    const gradedResponse = await answerResponse, graded = await data<Answered>(gradedResponse);
    const gradeBody = gradedResponse.request().postDataJSON();
    expect(gradeBody.session_id === started.session_id && gradeBody.card_id === first.card_id && gradeBody.state_token === first.state_token
      && gradeBody.render_key === first.render_key && gradeBody.minutes_west === 0 && gradeBody.rating === "good"
      && typeof gradeBody.answer_id === "string" && gradeBody.answer_id.length > 0, "Good submits the displayed offer exactly").toBe(true);
    expect(graded.result).toBe("accepted");
    expect(graded.head.counts).toEqual({ new: 2, learning: 0, review: 0 });
    expect(graded.head.cards[0]?.card_id !== first.card_id, "A confirmed answer advances the card").toBe(true);
    expect(graded.head.undo !== null, "The confirmed answer is undoable before sync delivery").toBe(true);
    const undoResponse = responseFor("undo");
    await page.getByRole("button", { name: /^Undo(?:$|\s)/ }).click();
    const undoneResponse = await undoResponse, undone = await data<{ head: Head }>(undoneResponse);
    expect(undoneResponse.request().postDataJSON().step_id === graded.head.undo!.step_id, "Undo consumes the advertised step").toBe(true);
    expect(undone.head.cards[0]?.card_id === first.card_id, "Undo restores the question").toBe(true);
    expect(undone.head.counts).toEqual({ new: 3, learning: 0, review: 0 });
    await verifyCard("Question");
    expect(undone.head.redo, "Undo advertises the required inverse step (W14.5)").not.toBeNull();
    expect(undone.head.redo!.step_id, "Undo creates a fresh inverse step").not.toBe(graded.head.undo!.step_id);
    const redoResponse = responseFor("redo");
    // History shortcuts belong to the trusted shell, outside the card sandbox.
    await page.getByRole("region", { name: "Question", exact: true }).press("Shift+U");
    const redoneResponse = await redoResponse, redone = await data<{ head: Head }>(redoneResponse);
    expect(redoneResponse.request().postDataJSON().step_id === undone.head.redo!.step_id, "Redo consumes the advertised inverse step").toBe(true);
    expect(redone.head.counts).toEqual({ new: 2, learning: 0, review: 0 });
    expect(redone.head.cards[0]?.card_id !== first.card_id, "Redo advances back to the next question").toBe(true);
    await expect(page.getByRole("button", { name: "Show answer", exact: true })).toBeEnabled();
    expect(await frame.locator(".term").innerText() === samples[1][0], "The next real card appears on its question side").toBe(true);

    // History delivery intentionally follows undo/redo: W14.5 then retires any
    // step which could remove the history already sent to a device.
    const saved = await round(admin.request, origin, host.key, baseline.min, 1);
    expect(saved.chunk.cards.length).toBe(1);
    expect(saved.chunk.notes.length).toBe(0);
    expect(saved.chunk.revlog.length).toBe(1);
    const card = saved.chunk.cards[0]!, history = saved.chunk.revlog[0]!;
    expect(String(card[0]) === first.card_id && card[6] === 2 && card[7] === 2 && Number(card[9]) > 0 && card[11] === 1 && card[12] === 0,
      "Incremental sync returns one graduated card with one review and no lapse").toBe(true);
    const memory = JSON.parse(String(card[17])) as { s?: number; d?: number };
    expect(Number(memory.s) > 0 && Number(memory.d) > 0, "The persisted card carries FSRS memory").toBe(true);
    expect(String(history[1]) === first.card_id && history[3] === 3 && Number(history[4]) > 0 && history[8] === 0
      && Number(history[7]) > 0 && Number(history[7]) <= 60_000 && card[5] === history[2] && Number(card[5]) >= baseline.min,
      "The single Good history row and scheduling row have published sync stamps").toBe(true);
    const deckCounters = saved.changes.decks[0].find(item => String(item.id) === deck!.deck_id);
    expect(deckCounters?.newToday[1] === 1, "Incremental sync publishes the restored daily count exactly once").toBe(true);
    const reread = await round(admin.request, origin, host.key, saved.min, 1);
    expect(reread.chunk.cards.length + reread.chunk.notes.length + reread.chunk.revlog.length, "An unchanged incremental reread emits no duplicate rows").toBe(0);
    const peerCards = new Map(baseline.chunk.cards.map(row => [String(row[0]), row]));
    for (const row of saved.chunk.cards) peerCards.set(String(row[0]), row);
    expect(peerCards.size).toBe(samples.length);
    expect(new Set(saved.chunk.revlog.map(row => String(row[0]))).size).toBe(1);

    const finalOverviewResponse = responseFor("overview");
    // A fresh page load checks collection persistence independently of the
    // session summary, whose exit controls are outside this test's scope.
    await page.goto("/study");
    const finalOverview = await data<Overview>(await finalOverviewResponse);
    await verifyOverview(finalOverview);
    expect(finalOverview.waiting).toEqual({ new: samples.length - 1, learning: 0, review: 0 });
    expect(finalOverview.studied_today.cards).toBe(1);
    expect(testInfo.attachments.filter(item => item.name.startsWith("study-real-")).length).toBe(16);

    // Keep the existing persistence assertions above independent of these
    // generation fences. All requests below use this synthetic account only.
    const study = (name: string, body: object) => page.request.post(`${origin}/api/me/study/${name}`, {
      headers: { Origin: origin, "X-Meguri-Expected-Account": accountId }, data: body,
    });
    const operations = [
      { name: "start", body: { generation: finalOverview.generation, scope: { deck_id: deck!.deck_id }, minutes_west: 0 } },
      { name: "custom", body: { generation: finalOverview.generation, action_id: "synthetic-generation-custom", deck_id: deck!.deck_id, custom: { kind: "more_new", count: 1 }, minutes_west: 0 } },
      { name: "deck-action", body: { generation: finalOverview.generation, action_id: "synthetic-generation-unbury", action: { kind: "unbury", deck_id: deck!.deck_id }, minutes_west: 0 } },
    ];
    expect((await study("prepare", { generation: finalOverview.generation })).status()).toBe(200);
    for (const { name, body } of operations) expect((await study(name, body)).status(), `${name} accepts the current generation`).toBe(200);
    // Replacement retains the same deck IDs. Neither old receipts nor a fresh
    // action ID may make a request target that new collection implicitly.
    expect((await wire(admin.request, origin, host.key, "upload", collection())).toString() === "OK").toBe(true);
    const replacementReply = await study("overview", { minutes_west: 0 });
    expect(replacementReply.status()).toBe(200);
    const replacement = (await replacementReply.json() as { data: Overview }).data;
    expect(replacement.generation === finalOverview.generation, "A full replacement changes generation").toBe(false);
    const replacementBaseline = await round(admin.request, origin, host.key, 0, 0);
    for (const { name, body } of operations) {
      const attempts = "action_id" in body ? [body, { ...body, action_id: `${body.action_id}-unseen` }] : [body];
      for (const attempt of attempts) {
        const rejected = await study(name, attempt);
        expect(rejected.status(), `${name} rejects the stale overview generation`).toBe(409);
        expect((await rejected.json() as { error: { code: string } }).error.code).toBe("generation_changed");
      }
    }
    const unchanged = await round(admin.request, origin, host.key, replacementBaseline.min, 0);
    expect(unchanged.chunk.cards.length + unchanged.chunk.notes.length + unchanged.chunk.revlog.length,
      "Rejected stale requests publish no collection rows").toBe(0);
    for (const item of unchanged.changes.decks[0]) expect(item.newToday[1], "Rejected custom study does not change daily counts").toBe(0);
  } finally { await admin.close(); }
});
