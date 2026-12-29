// SPDX-License-Identifier: MIT
// Synthetic browser UI fixtures only. W14 backend authority, receipt durability,
// scheduler parity and hostile-frame isolation are separate integration checks.
import { test, expect } from "@playwright/test";
import type { Page, TestInfo } from "@playwright/test";
import type { Action, AnswerRequest, Head, Overview, Recovery, Started, StudyCard, SyncedSettings, ToFrame } from "../../src/study-types";
import type { BrowseDetail } from "../../src/api";
import { accountMenu, openAccountMenu } from "./navigation";
const now = Date.UTC(2026, 11, 24, 12);
const settings: SyncedSettings = { show_play_buttons: true, interrupt_audio: true, learn_ahead_minutes: 20, rollover_hour: 4 };
function card(id: string): StudyCard {
  return { card_id: id, note_id: String(100 + Number(id)), note_revision: "revision-one", kind: "review", state_token: `state-${id}`, render_key: `render-${id}`,
    practice: false, labels: { again: "1m", hard: "6d", good: "15d", easy: "24d" }, predicted_next: { again: String(Number(id) + 1), hard: String(Number(id) + 1), good: String(Number(id) + 1), easy: String(Number(id) + 1) },
    flag: 0, marked: false, note_card_count: 2, question_html: `<div>Question ${id}</div>`, answer_html: `<div>Question ${id}</div><hr id="answer"><div>Answer ${id}</div>`, css: ".card { font-family: sans-serif; font-size: 24px; text-align: center; padding: 2rem; }", body_class: "card", typed_answer: false,
    media: [], audio: { question: [], answer: [], autoplay: false }, max_answer_milliseconds: 60000 };
}
function head(cards: StudyCard[]): Head { return { cards, server_now: now, valid_until: now + 600000, counts: { new: 0, learning: 0, review: cards.length }, state: cards.length ? { kind: "active" } : { kind: "finished", more_ready: false }, undo: null, redo: null }; }
function gate() { let release!: () => void; const promise = new Promise<void>(resolve => { release = resolve; }); return { promise, release }; }
declare global {
  interface Window {
    __holdAnswerShown: boolean;
    __releaseAnswerShown?: () => void;
    __studyAudio: { played: string[]; players: { paused: boolean; end: () => void }[] };
    __studyShows: Extract<ToFrame, { m: "show" }>[];
    __studyFrameConnections: number;
  }
}
async function holdAnswerShown(page: Page) {
  await page.addInitScript(() => {
    if (window !== window.top) return;
    window.__holdAnswerShown = true;
    // This test holds a valid acknowledgement; keep the presentation watchdog
    // from replacing the iframe while grading gates are inspected.
    const timer = window.setTimeout.bind(window);
    window.setTimeout = ((handler: TimerHandler, delay?: number, ...args: unknown[]) => timer(handler, delay === 5000 && window.__holdAnswerShown ? 30000 : delay, ...args)) as typeof window.setTimeout;
    const Channel = window.MessageChannel;
    window.MessageChannel = class extends Channel {
      constructor() {
        super(); const port = this.port1;
        port.addEventListener("message", event => {
          if (window.__holdAnswerShown && event.data?.m === "shown" && event.data.side === "answer") {
            event.stopImmediatePropagation();
            window.__releaseAnswerShown = () => { window.__holdAnswerShown = false; port.dispatchEvent(new MessageEvent("message", { data: event.data })); };
          }
        });
      }
    };
  });
}
// Deliberately no audio bytes or playback: record the production playlist's
// requests and drive clip completion independently of browser media timing.
async function mockAudio(page: Page) {
  await page.addInitScript(() => {
    if (window !== window.top) return;
    const state = window.__studyAudio = { played: [] as string[], players: [] as { paused: boolean; end: () => void }[] };
    const blobs = new Map<string, Blob>(), create = URL.createObjectURL.bind(URL), revoke = URL.revokeObjectURL.bind(URL);
    URL.createObjectURL = blob => { const url = create(blob); if (blob instanceof Blob) blobs.set(url, blob); return url; };
    URL.revokeObjectURL = url => { blobs.delete(url); revoke(url); };
    class Clip {
      paused = true; currentTime = 0; duration = 10;
      onended: (() => void) | null = null; onerror: (() => void) | null = null; onpause: (() => void) | null = null;
      constructor(public src = "") {}
      async play() { this.paused = false; state.played.push(await blobs.get(this.src)!.text()); state.players.push(this); }
      pause() { this.paused = true; this.onpause?.(); }
      end() { this.paused = true; this.onended?.(); }
    }
    window.Audio = Clip as unknown as typeof Audio;
  });
  await page.route("**/api/me/study/media", route => route.fulfill({ contentType: "application/octet-stream", body: String(route.request().postDataJSON().name) }));
}
function audible(id: string) {
  const value = card(id);
  value.audio = { autoplay: true, question: [{ index: 0, media_name: `q${id}-first` }, { index: 1, media_name: `q${id}-waiting` }], answer: [{ index: 0, media_name: `a${id}-first` }, { index: 1, media_name: `a${id}-waiting` }] };
  return value;
}
async function fixture(page: Page, origin: string) {
  const state = {
    account: "synthetic-study-a", enabled: true, signedIn: true, session: "session-one", generation: "generation-one", head: head([card("1"), card("2"), card("3")]),
    studied: { cards: 0, answers: 0, milliseconds: 0 }, settings: { ...settings }, requests: [] as { name: string; body: Record<string, unknown> }[], answers: [] as AnswerRequest[],
    answerGate: null as Promise<void> | null, prepareGate: null as Promise<void> | null, answerError: false, responseLost: false, answerSession: "", dayChanged: false, changed: false, notCurrent: false, leech: false, limit: false, empty: false, nothing: false,
    overviewError: "", startError: "", prepareError: "", refreshError: "", resumeError: "", resumeResult: "resumed" as "resumed" | "expired" | "displaced", customReceiptOnly: false, recovery: { scope: { all: true } } as Recovery,
    settingsError: "", repeat: false, editConflict: false, actionError: false, actionGone: false, rebuilt: false, endError: "" as "" | "lost" | "session_gone", deckActionError: false, customNone: false, customResponseLost: false, customIncreases: 0, revision: "revision-one", title: "Synthetic front", fields: { Front: "Synthetic front", Back: "Synthetic back" },
    activity: [{ day: 0, new: 2, learning: 4, review: 6 }, { day: -1, new: 1, learning: 0, review: 17 }],
    history: [] as Head[], receipts: new Map<string, object>(), customReceipts: new Map<string, object>(), actionReceipts: new Map<string, Head>(), syncedWrites: [] as object[], deckActions: [] as object[],
  };
  const overview = (): Overview => ({ generation: state.generation, server_now: now,
    decks: state.empty ? [] : [{ deck_id: "10", name: "Languages", filtered: false, counts: state.nothing ? { new: 0, learning: 0, review: 0 } : { new: 2, learning: 1, review: 3 }, total_cards: 24, suspended: 2, buried: 3,
      children: [{ deck_id: "11", name: "Languages::Words", filtered: false, counts: state.nothing ? { new: 0, learning: 0, review: 0 } : { new: 1, learning: 0, review: 2 }, total_cards: 12, suspended: 1, buried: 1, children: [] }] },
      { deck_id: "20", name: "Temporary", filtered: true, counts: { new: 0, learning: 0, review: 0 }, total_cards: 0, suspended: 0, buried: 0, children: [] }],
    waiting: state.nothing ? { new: 0, learning: 0, review: 0 } : { new: 2, learning: 1, review: 3 }, estimated_seconds: 180, next_learning_at: null, next_day_at: now + 57600000,
    studied_today: { cards: 12, milliseconds: 240000 }, activity: state.activity });
  const started = (): Started => ({ session_id: state.session, generation: state.generation, head: structuredClone(state.head), resumed: true, studied: { ...state.studied }, time_limit_seconds: 1200, recovery: state.recovery });
  await page.context().addCookies([{ name: "__Host-meguri-session", value: "synthetic-study-cookie", url: origin, secure: true, httpOnly: true, sameSite: "Strict" }]);
  await page.route("**/api/**", async route => {
    const request = route.request(), path = new URL(request.url()).pathname;
    const reply = (data: unknown) => route.fulfill({ contentType: "application/json", body: JSON.stringify({ data }) });
    const error = (code: string, status = 409) => route.fulfill({ status, contentType: "application/json", body: JSON.stringify({ error: { code } }) });
    const identity = () => ({ id: state.account, username: "synthetic.study", role: "member", server_url: origin, study: state.enabled });
    if (path === "/api/status") return reply({ setup_required: false, passkeys: false });
    if (path === "/api/me") return state.signedIn ? reply(identity()) : error("authentication_failed", 401);
    if (path === "/api/login") { state.signedIn = true; return reply(identity()); }
    if (!state.signedIn) return error("authentication_failed", 401);
    if (path === "/api/logout") { state.signedIn = false; return reply(null); }
    if (!path.includes("/study/") && !path.includes("/browse/")) return reply({ account_id: state.account, backups: [] });
    expect(request.method()).toBe("POST");
    expect(request.headers()["origin"]).toBe(origin);
    expect(request.headers()["cookie"]).toContain("__Host-meguri-session=synthetic-study-cookie");
    expect(request.headers()["x-meguri-expected-account"]).toBe(state.account);
    const name = path.split("/").at(-1)!, body = request.postDataJSON() as Record<string, unknown>;
    state.requests.push({ name, body });
    if (path.includes("/browse/")) {
      if (name === "catalog") return reply({ account_id: state.account, generation: state.generation, decks: [{ deck_id: "10", name: "Languages", filtered: false }, { deck_id: "11", name: "Languages::Words", filtered: false }, { deck_id: "20", name: "Temporary", filtered: true }], note_types: [], next_cursor: null });
      if (name === "page") return reply({ account_id: state.account, cards: [], next_cursor: null, examined_through: null });
      if (name === "detail") return reply({ account_id: state.account, card: { card_id: "1", note_id: "101", title: state.title, field: null, excerpt: [], deck: "Languages", template: "Forward", state: "review" }, note: { note_id: "101", note_type_id: "1000", fields: state.fields, tags: ["synthetic"], revision: state.revision }, field_names: ["Front", "Back"], sibling_ids: ["1", "4"], confirmation: "delete-one", card_revision: "card-revision-one", lapses: 2 } satisfies BrowseDetail);
      if (name === "edit") { if (state.editConflict) return error("note_conflict"); expect(body.session_id).toBe(state.session); expect(body.revision).toBe(state.revision); Object.assign(state.fields, body.fields); state.revision = "revision-two"; state.head.cards[0] = { ...state.head.cards[0]!, note_revision: state.revision, render_key: "edited-render", question_html: `<p>${state.fields.Front}</p>` }; return reply({ account_id: state.account, note_id: "101", revision: state.revision }); }
    }
    if (name === "overview") return state.overviewError ? error(state.overviewError, 503) : reply(overview());
    if (["prepare", "start", "custom", "deck-action"].includes(name)) {
      expect(body.generation).toEqual(expect.any(String));
      if (body.generation !== state.generation) return error("generation_changed");
    }
    if (name === "prepare") { expect(body).toEqual({ generation: state.generation }); await state.prepareGate; return state.prepareError ? error(state.prepareError, 503) : reply(null); }
    if (name === "start") return state.startError ? error(state.startError) : reply(started());
    if (name === "resume") {
      expect(body.minutes_west).toEqual(expect.any(Number));
      if (state.resumeError) return error(state.resumeError, 503);
      if (state.resumeResult !== "resumed") return reply({ result: state.resumeResult });
      if (body.session_id !== null && body.session_id !== state.session && !state.rebuilt) return reply({ result: "displaced" });
      return reply({ result: "resumed", started: started() });
    }
    if (name === "settings") {
      const writing = Object.keys(body.changes as object).length > 0;
      if (writing) {
        expect(body.minutes_west).toEqual(expect.any(Number));
        if (body.generation !== state.generation) return error("generation_changed");
      } else expect(body).toEqual({ changes: {} });
      if (state.settingsError) return error(state.settingsError, 503);
      Object.assign(state.settings, body.changes); if (writing) state.syncedWrites.push(body); return reply(state.settings);
    }
    if (name === "refresh") { expect(body.minutes_west).toEqual(expect.any(Number)); return state.refreshError ? error(state.refreshError) : reply({ head: state.head, shown: "unchanged", day_changed: false, last_answer_id: [...state.receipts.keys()].at(-1) ?? null }); }
    if (name === "answer") {
      const answer = body as unknown as AnswerRequest; state.answers.push(structuredClone(answer));
      await state.answerGate;
      if (!state.signedIn) return error("authentication_failed", 401);
      if (state.answerError) return route.abort("failed");
      if (state.answerSession) state.session = state.answerSession;
      const saved = state.receipts.get(answer.answer_id); if (saved) return reply(saved);
      expect(answer.render_key).toBe(`render-${answer.card_id}`); expect(answer.state_token).toBe(`state-${answer.card_id}`); expect(answer.minutes_west).toEqual(expect.any(Number));
      const before = structuredClone(state.head); state.history.push(before);
      if (state.changed) { state.head.cards[0] = { ...state.head.cards[0]!, state_token: "changed-token", labels: { again: "2m", hard: "7d", good: "20d", easy: "30d" } }; return reply({ result: "changed", head: state.head, session_id: state.answerSession || undefined }); }
      const remaining = state.head.cards.filter(item => item.card_id !== answer.card_id);
      if (state.repeat) remaining.unshift({ ...before.cards[0]!, state_token: "repeat-state" });
      state.head = head(remaining);
      if (state.notCurrent) return reply({ result: "not_current", head: state.head });
      state.studied = { cards: state.studied.cards + 1, answers: state.studied.answers + 1, milliseconds: state.studied.milliseconds + answer.taken_milliseconds };
      state.head.undo = { step_id: `undo-${state.studied.answers}`, name: `answer (${answer.rating === "good" ? "Good" : answer.rating})` };
      const result = { result: "accepted", head: structuredClone(state.head), session_id: state.answerSession || undefined, day_changed: state.dayChanged, time_limit_reached: state.limit, leech: state.leech ? { card_id: answer.card_id, question: `Question ${answer.card_id}`, lapses: 8, suspended: true } : null };
      state.receipts.set(answer.answer_id, result);
      if (state.responseLost) { state.responseLost = false; return route.abort("failed"); }
      return reply(result);
    }
    if (name === "action") {
      if (state.actionError) return route.abort("failed");
      if (state.actionGone) { state.actionGone = false; state.session = "session-two"; state.rebuilt = true; return error("session_gone"); }
      const saved = state.actionReceipts.get(String(body.action_id)); if (saved) return reply({ head: saved });
      const action = body.action as Action; state.history.push(structuredClone(state.head)); const current = state.head.cards[0]!;
      if (action.kind === "flag") current.flag = action.flag;
      else if (action.kind === "mark") current.marked = action.marked;
      else if (action.kind === "delete_note") { expect(action.note_card_count).toBe(2); expect(action.note_revision).toBe(current.note_revision); state.head = head(state.head.cards.slice(1)); }
      else state.head = head(state.head.cards.slice(1));
      state.head.undo = { step_id: "undo-action", name: action.kind.replaceAll("_", " ") }; state.actionReceipts.set(String(body.action_id), structuredClone(state.head)); return reply({ head: state.head });
    }
    if (name === "undo") { const previous = state.history.pop(); if (previous) state.head = previous; state.head.redo = { step_id: "redo-one", name: "answer" }; state.studied = { cards: 0, answers: 0, milliseconds: 0 }; return reply({ head: state.head }); }
    if (name === "redo") { state.head = head([card("2"), card("3")].map(item => ({ ...item, practice: "practice_deck_id" in state.recovery }))); state.head.undo = { step_id: "undo-again", name: "answer" }; state.studied = { cards: 1, answers: 1, milliseconds: 3000 }; return reply({ head: state.head }); }
    if (name === "card-info") return reply({ deck: "Languages", note_type: "Basic", card_type: "Forward", state: "review", added_at: now - 86400000, due: "Today", interval: "15d", reviews: 9, lapses: 2, history: [{ at: now - 100000, rating: "good", interval: "15d", milliseconds: 5000 }] });
    if (name === "deck-action") { if (state.deckActionError) return route.abort("failed"); state.deckActions.push(body); return reply(null); }
    if (name === "custom") {
      expect(body.action_id).toEqual(expect.any(String));
      const saved = state.customReceipts.get(String(body.action_id)); if (saved) return reply(saved);
      if (state.customNone) return reply({ result: "no_cards" });
      const custom = body.custom as { kind: string; count?: number };
      if (custom.kind === "more_new") state.customIncreases += custom.count!;
      state.recovery = { practice_deck_id: String(body.deck_id) };
      state.head.cards = state.head.cards.map(item => ({ ...item, practice: true }));
      const result = { result: "started", started: { ...started(), head: state.customReceiptOnly ? null : structuredClone(state.head) } };
      state.customReceipts.set(String(body.action_id), result);
      if (state.customResponseLost) { state.customResponseLost = false; return route.abort("failed"); }
      return reply(result);
    }
    if (name === "end") return state.endError === "lost" ? route.abort("failed") : state.endError ? error(state.endError) : reply(null);
    return error("invalid_request", 400);
  });
  return state;
}
async function capture(page: Page, info: TestInfo, name: string) {
  if (process.env.MEGURI_STUDY_CAPTURE === "1") {
    const path = info.outputPath(`${name}.png`); await page.screenshot({ path, fullPage: true }); await info.attach(name, { path, contentType: "image/png" });
  }
}
const question = (page: Page, id = "1") => page.frameLocator("iframe").getByText(`Question ${id}`, { exact: true });
async function start(page: Page) { await page.goto("/study"); await page.getByRole("button", { name: "Study", exact: true }).click(); await expect(question(page)).toBeVisible(); }
async function reveal(page: Page, practice = false) { await page.getByRole("button", { name: "Show answer", exact: true }).click(); await expect(page.getByRole("button", { name: practice ? "Good" : "Good, 15d", exact: true })).toBeVisible(); }
async function practice(page: Page) {
  await page.goto("/study/deck?id=10"); await page.getByRole("button", { name: "Custom study", exact: true }).click();
  await page.getByLabel("Practice all cards", { exact: false }).check(); await page.getByRole("dialog").getByRole("button", { name: "Study", exact: true }).click();
  await expect(question(page)).toBeVisible();
}

test("the first frame load can fail its handshake and recover in the same reviewer", async ({ page, baseURL }) => {
  await fixture(page, baseURL!);
  await page.addInitScript(() => {
    if (window !== window.top) return;
    window.__studyFrameConnections = 0;
    const Channel = window.MessageChannel;
    window.MessageChannel = class extends Channel {
      constructor() {
        super(); const port = this.port1;
        port.addEventListener("message", event => {
          if (event.data?.m !== "ready") return;
          if (++window.__studyFrameConnections === 1) {
            document.querySelector("iframe")!.dataset.recovery = "first-load";
            event.stopImmediatePropagation(); port.dispatchEvent(new MessageEvent("messageerror"));
          }
        });
      }
    };
  });
  await start(page);
  expect(await page.evaluate(() => window.__studyFrameConnections)).toBe(2);
  await expect(page.locator("iframe")).toHaveAttribute("data-recovery", "first-load");
  await expect(page.getByText("This card could not be displayed. Its text is shown below.", { exact: true })).toHaveCount(0);
  await expect(page.getByRole("button", { name: "Show answer", exact: true })).toBeEnabled(); await reveal(page);
  await expect(page.frameLocator("iframe").getByText("Answer 1", { exact: true })).toBeVisible();
  await expect(page.getByRole("button", { name: "Good, 15d", exact: true })).toBeEnabled();
});

test("an oversized card keeps the immediate trusted text fallback usable", async ({ page, baseURL }) => {
  const state = await fixture(page, baseURL!);
  state.head.cards[0]!.css = "/*" + "x".repeat(1024 * 1024) + "*/";
  await page.goto("/study"); await page.getByRole("button", { name: "Study", exact: true }).click();
  await expect(page.getByText("This card could not be displayed. Its text is shown below.", { exact: true })).toBeVisible();
  await expect(page.locator("iframe")).toHaveCount(0);
  await expect(page.getByRole("region", { name: "Question", exact: true })).toContainText("Question 1");
  await reveal(page);
  await expect(page.getByRole("region", { name: "Answer", exact: true })).toContainText("Answer 1");
  await expect(page.getByRole("button", { name: "Good, 15d", exact: true })).toBeEnabled();
});

for (const code of ["collection_busy", "service_unavailable"]) test(`initial overview retry repeats only the failed read (${code})`, async ({ page, baseURL }) => {
  const state = await fixture(page, baseURL!); state.overviewError = code;
  await page.goto("/study");
  const retry = page.getByRole("button", { name: "Try again", exact: true });
  await expect(retry).toBeVisible(); expect(state.requests.map(item => item.name)).toEqual(["overview"]);
  state.overviewError = ""; await retry.click();
  await expect(page.getByText("6 cards in 1 deck · about 3 min", { exact: true })).toBeVisible(); await expect(retry).toHaveCount(0);
  expect(state.requests.map(item => item.name)).toEqual(["overview", "overview"]);
});

for (const operation of ["start", "deck-action"] as const) test(`overview retry does not repeat a successful ${operation}`, async ({ page, baseURL }) => {
  const state = await fixture(page, baseURL!);
  if (operation === "start") {
    await start(page); await page.getByRole("button", { name: "Decks", exact: true }).click();
    await expect(page.getByText("6 cards in 1 deck · about 3 min", { exact: true })).toBeVisible();
  } else {
    await page.goto("/study/deck?id=20"); await page.getByRole("button", { name: "Rebuild", exact: true }).click();
    await expect(page.getByText("Deck rebuilt", { exact: true })).toBeVisible();
  }
  expect(state.requests.filter(item => item.name === operation)).toHaveLength(1);
  state.overviewError = "service_unavailable";
  await page.evaluate(() => document.dispatchEvent(new Event("visibilitychange")));
  const retry = page.getByRole("button", { name: "Try again", exact: true }); await expect(retry).toBeVisible();
  const before = state.requests.length;
  state.overviewError = ""; await retry.click(); await expect(retry).toHaveCount(0);
  expect(state.requests.slice(before).map(item => item.name)).toEqual(["overview"]);
  expect(state.requests.filter(item => item.name === operation)).toHaveLength(1);
});

test("query-bearing deck and Browse navigation retains the query and matches the pathname", async ({ page, baseURL }) => {
  const state = await fixture(page, baseURL!); await page.goto("/study");
  await page.getByRole("button", { name: "Languages", exact: true }).click();
  await expect(page).toHaveURL(/\/study\/deck\?id=10$/); await expect(page.getByRole("heading", { name: "Languages", exact: true })).toBeVisible();
  await page.getByRole("button", { name: "Suspended", exact: false }).click();
  await expect(page).toHaveURL(/\/browse\?study_deck_id=10&state=suspended$/); await expect(page.getByRole("heading", { name: "Browse", exact: true })).toBeVisible();
  await expect(page.locator("#browse-deck")).toHaveValue("10");
  await expect(page.getByText("Cards currently in Languages and its subdecks.", { exact: false })).toBeVisible();
  await expect.poll(() => state.requests.filter(item => item.name === "page").at(-1)?.body).toMatchObject({ study_deck_id: "10", deck_id: null, state: "suspended" });
  await expect(page.getByText("Page not found", { exact: true })).toHaveCount(0);
  await page.goBack(); await expect(page.getByRole("heading", { name: "Languages", exact: true })).toBeVisible();
});

for (const deck of ["10", "20"]) for (const [label, filter] of [["All cards", null], ["Suspended", "suspended"], ["Buried until tomorrow", "buried"]] as const) test(`deck ${deck} ${label} opens Browse with current study membership`, async ({ page, baseURL }) => {
  const state = await fixture(page, baseURL!); await page.goto(`/study/deck?id=${deck}`);
  await page.getByRole("button", { name: new RegExp(`^${label}`) }).click();
  await expect(page).toHaveURL(`/browse?study_deck_id=${deck}${filter ? `&state=${filter}` : ""}`);
  await expect(page.locator("#browse-deck")).toHaveValue(deck);
  await expect(page.locator("#browse-state")).toHaveValue(filter ?? "");
  await expect.poll(() => state.requests.filter(item => item.name === "page").at(-1)?.body).toEqual({ query: "", field: null, deck_id: null, study_deck_id: deck, ...(filter ? { state: filter } : {}), limit: 50 });
});

test("practice totals after undo, redo and summary are read from the bound session", async ({ page, baseURL }) => {
  const state = await fixture(page, baseURL!); await practice(page); await reveal(page, true);
  await page.getByRole("button", { name: "Good", exact: true }).click(); await expect(question(page, "2")).toBeVisible();
  await page.getByRole("button", { name: "Undo", exact: true }).click(); await expect(question(page)).toBeVisible();
  await expect.poll(() => state.requests.filter(item => item.name === "resume").length).toBe(1);
  expect(state.studied).toEqual({ cards: 0, answers: 0, milliseconds: 0 });
  await expect(page.getByRole("button", { name: "Show answer", exact: true })).toBeEnabled();
  await page.getByRole("region", { name: "Question", exact: true }).focus(); await page.keyboard.press("Shift+U");
  await expect(question(page, "2")).toBeVisible(); await expect.poll(() => state.requests.filter(item => item.name === "resume").length).toBe(2);
  expect(state.studied).toEqual({ cards: 1, answers: 1, milliseconds: 3000 });
  await expect(page.getByRole("button", { name: "Show answer", exact: true })).toBeEnabled(); await page.getByRole("button", { name: "Decks", exact: true }).click();
  const summary = page.getByRole("region", { name: "Session finished" });
  await expect(summary).toBeVisible(); await expect.poll(() => state.requests.filter(item => item.name === "resume").length).toBe(3);
  await expect(summary.getByRole("heading", { name: "1", exact: true })).toBeVisible(); await expect(summary.getByText("card in 3 seconds", { exact: true })).toBeVisible();
  expect(state.requests.filter(item => item.name === "start")).toHaveLength(0);
  for (const read of state.requests.filter(item => item.name === "resume")) expect(read.body.session_id).toBe("session-one");
  expect(state.head.cards.every(item => item.practice)).toBe(true);
});

test("reload restores the question and authoritative totals using only non-card metadata", async ({ page, baseURL }) => {
  const state = await fixture(page, baseURL!); await practice(page); await reveal(page, true);
  state.studied = { cards: 7, answers: 9, milliseconds: 120000 };
  await page.reload(); await expect(question(page)).toBeVisible(); await expect(page.getByRole("button", { name: "Show answer", exact: true })).toBeVisible();
  expect(state.requests.filter(item => item.name === "start")).toHaveLength(0);
  const stored = await page.evaluate(account => JSON.parse(sessionStorage.getItem(`meguri.study.resume.${account}`)!), state.account);
  expect(stored).toEqual({ session_id: state.session, generation: state.generation, recovery: { practice_deck_id: "10" } });
  await page.getByRole("button", { name: "Decks", exact: true }).click(); await expect(page.getByRole("region", { name: "Session finished" }).getByRole("heading", { name: "7", exact: true })).toBeVisible();
});

test("a fresh session route discovers a live session and returns to Study when unavailable", async ({ page, baseURL }) => {
  const state = await fixture(page, baseURL!); await page.goto("/study/session"); await expect(question(page)).toBeVisible();
  expect(state.requests.find(item => item.name === "resume")?.body).toMatchObject({ session_id: null, generation: null, recovery: null });
  state.resumeResult = "expired"; await page.reload(); await expect(page).toHaveURL(/\/study$/);
  await expect(page.getByText("This study session is no longer available. Choose what to study.", { exact: true })).toBeVisible();
  expect(state.requests.filter(item => item.name === "start")).toHaveLength(0);
});

for (const reload of [false, true]) test(`a displaced client returns to Study without starting or ending the newer session (reload=${reload})`, async ({ page, baseURL }) => {
  const state = await fixture(page, baseURL!); await start(page);
  const starts = state.requests.filter(item => item.name === "start").length;
  state.session = "newer-context-session"; state.refreshError = "session_gone";
  if (reload) await page.reload(); else await page.evaluate(() => document.dispatchEvent(new Event("visibilitychange")));
  await expect(page).toHaveURL(/\/study$/); await expect(page.getByText("Another tab took over this study session.", { exact: true })).toBeVisible();
  expect(state.session).toBe("newer-context-session"); expect(state.requests.filter(item => item.name === "start")).toHaveLength(starts);
  expect(state.requests.filter(item => item.name === "end")).toHaveLength(0);
});

test("a receipt-only custom result recovers practice before mounting Review", async ({ page, baseURL }) => {
  const state = await fixture(page, baseURL!); state.customReceiptOnly = true; await practice(page);
  expect(state.requests.filter(item => item.name === "custom")).toHaveLength(1); expect(state.requests.filter(item => item.name === "start")).toHaveLength(0);
  expect(state.requests.find(item => item.name === "resume")?.body).toMatchObject({ session_id: state.session, generation: state.generation, recovery: { practice_deck_id: "10" } });
  await expect(page.getByRole("button", { name: "Show answer", exact: true })).toBeVisible();
});

for (const receipt of [false, true]) test(`failed recovery retries only resume (custom receipt=${receipt})`, async ({ page, baseURL }) => {
  const state = await fixture(page, baseURL!); state.resumeError = "service_unavailable";
  if (receipt) {
    state.customReceiptOnly = true;
    await page.goto("/study/deck?id=10"); await page.getByRole("button", { name: "Custom study", exact: true }).click();
    await page.getByLabel("Practice all cards", { exact: false }).check(); await page.getByRole("dialog").getByRole("button", { name: "Study", exact: true }).click();
  } else await page.goto("/study/session");
  await expect.poll(() => state.requests.filter(item => item.name === "resume").length).toBe(1);
  const retry = page.getByRole("button", { name: "Try again", exact: true }); await expect(retry).toBeVisible();
  await expect(retry).toBeEnabled();
  const before = state.requests.length;
  state.resumeError = ""; await retry.click(); await expect(question(page)).toBeVisible();
  // Mounting Review also reads its settings and refreshes the recovered head.
  expect(state.requests.slice(before).filter(item => item.name !== "settings" && item.name !== "refresh").map(item => item.name)).toEqual(["resume"]);
  expect(state.requests.filter(item => item.name === "custom")).toHaveLength(receipt ? 1 : 0);
});

test("receipt recovery cannot replace a newer session", async ({ page, baseURL }) => {
  const state = await fixture(page, baseURL!); state.customReceiptOnly = true; state.resumeResult = "displaced";
  await page.goto("/study/deck?id=10"); await page.getByRole("button", { name: "Custom study", exact: true }).click();
  await page.getByLabel("Practice all cards", { exact: false }).check(); await page.getByRole("dialog").getByRole("button", { name: "Study", exact: true }).click();
  await expect(page).toHaveURL(/\/study$/); await expect(page.getByText("Another tab took over this study session.", { exact: true })).toBeVisible();
  await expect(page.locator("iframe")).toHaveCount(0); expect(state.requests.filter(item => item.name === "start")).toHaveLength(0);
});

test("answer media and the current answer acknowledgement both gate every grading route", async ({ page, baseURL }) => {
  const state = await fixture(page, baseURL!), held = gate();
  state.head.cards[0]!.answer_html += '<img src="answer-only.svg" alt="Synthetic answer image">'; state.head.cards[0]!.media = ["answer-only.svg"];
  await page.route("**/api/me/study/media", async route => { await held.promise; await route.fulfill({ contentType: "image/svg+xml", body: '<svg xmlns="http://www.w3.org/2000/svg" width="10" height="10"/>' }); });
  await holdAnswerShown(page); await start(page); await reveal(page);
  const good = page.getByRole("button", { name: "Good, 15d", exact: true });
  await expect(good).toBeDisabled();
  const tryGrading = async () => {
    await page.getByRole("region", { name: "Answer", exact: true }).focus();
    for (const key of ["Space", "Enter", "1"]) await page.keyboard.press(key);
    await good.evaluate(button => (button as HTMLButtonElement).click());
    expect(state.answers).toHaveLength(0);
  };
  await tryGrading(); held.release();
  await expect(page.frameLocator("iframe").getByText("Answer 1", { exact: true })).toBeVisible();
  await expect.poll(() => page.evaluate(() => typeof window.__releaseAnswerShown)).toBe("function");
  await expect(good).toBeDisabled(); await tryGrading();
  await page.evaluate(() => window.__releaseAnswerShown!()); await expect(good).toBeEnabled(); await good.click();
  await expect.poll(() => state.answers.length).toBe(1);
});

for (const recovery of ["retry", "refresh", "busy"] as const) test(`a failed settings read recovers through ${recovery}`, async ({ page, baseURL }) => {
  const state = await fixture(page, baseURL!); state.settingsError = recovery === "busy" ? "collection_busy" : "service_unavailable";
  await start(page);
  const reads = () => state.requests.filter(item => item.name === "settings");
  await expect.poll(() => reads().length).toBe(1);
  if (recovery === "busy") await expect(page.getByRole("dialog", { name: "The collection is busy" })).toBeVisible();
  else { await reveal(page); await expect(page.getByRole("button", { name: "Good, 15d", exact: true })).toBeDisabled(); }
  expect(state.answers).toHaveLength(0); state.settingsError = "";
  if (recovery === "busy") await page.getByRole("dialog", { name: "The collection is busy" }).getByRole("button", { name: "Try again", exact: true }).click();
  else await page.getByRole("button", { name: recovery === "refresh" ? "Refresh" : "Try again", exact: true }).click();
  await expect.poll(() => reads().length).toBe(2); expect(reads().map(item => item.body)).toEqual([{ changes: {} }, { changes: {} }]);
  if (recovery === "busy") await reveal(page);
  const good = page.getByRole("button", { name: "Good, 15d", exact: true }); await expect(good).toBeEnabled(); await good.click();
  await expect.poll(() => state.answers.length).toBe(1);
});

for (const recovery of ["dismiss", "busy cancel", "close layer"] as const) test(`settings recovery stays available after ${recovery}`, async ({ page, baseURL }) => {
  const state = await fixture(page, baseURL!); state.settingsError = recovery === "busy cancel" ? "collection_busy" : "service_unavailable";
  await start(page);
  if (recovery === "busy cancel") {
    const busy = page.getByRole("dialog", { name: "The collection is busy" }); await expect(busy).toBeVisible();
    await busy.getByRole("button", { name: "Cancel", exact: true }).click(); await expect(busy).toHaveCount(0);
  } else {
    await expect(page.getByRole("button", { name: "Dismiss", exact: true })).toBeVisible();
    if (recovery === "dismiss") await page.getByRole("button", { name: "Dismiss", exact: true }).click();
    else {
      await page.getByRole("button", { name: "More", exact: true }).click(); await page.getByRole("menuitem", { name: "Card info I", exact: true }).click();
      const info = page.getByRole("dialog", { name: "Card info", exact: true }); await expect(info.getByText("Basic", { exact: true })).toBeVisible();
      await info.getByRole("button", { name: "Close", exact: true }).click(); await expect(info).toHaveCount(0);
    }
  }
  await reveal(page);
  const grades = page.getByRole("group", { name: "Rate your answer", exact: true }).getByRole("button");
  await expect(grades).toHaveCount(4); for (const grade of await grades.all()) await expect(grade).toBeDisabled();
  const reads = () => state.requests.filter(item => item.name === "settings"); expect(reads()).toHaveLength(1);
  await expect(page.getByText("Study settings could not be loaded. Refresh before grading.", { exact: true })).toBeVisible();
  await expect(page.getByRole("button", { name: "Dismiss", exact: true })).toHaveCount(0);
  await expect(page.getByRole("button", { name: "Try again", exact: true })).toHaveCount(0);
  const refresh = page.getByRole("button", { name: "Refresh", exact: true }); await expect(refresh).toHaveCount(1); await expect(refresh).toBeVisible();
  const held = gate(); let attempts = 0;
  await page.route("**/api/me/study/settings", async route => { attempts++; await held.promise; await route.fallback(); });
  state.settingsError = ""; const before = state.requests.length; await refresh.click();
  await expect.poll(() => attempts).toBe(1); for (const grade of await grades.all()) await expect(grade).toBeDisabled();
  expect(state.answers).toHaveLength(0); held.release();
  for (const grade of await grades.all()) await expect(grade).toBeEnabled();
  expect(reads().map(item => item.body)).toEqual([{ changes: {} }, { changes: {} }]);
  expect(state.requests.slice(before).map(item => item.name)).toEqual(["settings", "refresh"]);
  await expect(refresh).toHaveCount(0); await expect(page.getByText("Study settings could not be loaded. Refresh before grading.", { exact: true })).toHaveCount(0);
  await page.getByRole("button", { name: "Good, 15d", exact: true }).click(); await expect.poll(() => state.answers.length).toBe(1);
});

for (const predicted of [false, true]) test(`same-render repetition resets runtime, typed input and autoplay (${predicted ? "predicted" : "confirmed"})`, async ({ page, baseURL }) => {
  const state = await fixture(page, baseURL!); await mockAudio(page);
  const repeated = audible("1"); repeated.typed_answer = true;
  repeated.predicted_next = { again: predicted ? "1" : null, hard: null, good: predicted ? "1" : null, easy: null };
  const script = '<div id="presentation-count"></div><script>window.syntheticCount=(window.syntheticCount||0)+1;document.getElementById("presentation-count").textContent=String(window.syntheticCount);</script>';
  repeated.question_html += '[[type:Front]]' + script; repeated.answer_html += '[[type:Front]]' + script;
  state.head = head([repeated]); state.repeat = true;
  const held = gate(); state.answerGate = held.promise;
  await start(page); await expect(page.frameLocator("iframe").locator("#presentation-count")).toHaveText("1");
  await page.locator("iframe").evaluate(frame => { frame.dataset.sameElement = "retained"; });
  await page.frameLocator("iframe").getByRole("textbox", { name: "Type answer" }).fill("Synthetic typed answer");
  await expect.poll(() => page.evaluate(() => window.__studyAudio.played)).toEqual(["q1-first"]);
  await reveal(page); await expect(page.frameLocator("iframe").locator("#presentation-count")).toHaveText("2");
  await expect(page.frameLocator("iframe").locator("#typeans")).toHaveText("Synthetic typed answer");
  await page.getByRole("button", { name: "Good, 15d", exact: true }).click();
  if (predicted) {
    await expect(page.frameLocator("iframe").locator("#presentation-count")).toHaveText("1");
    await reveal(page); await expect(page.frameLocator("iframe").locator("#presentation-count")).toHaveText("2");
    await expect(page.getByRole("button", { name: "Good, 15d", exact: true })).toBeDisabled();
  }
  held.release(); await expect.poll(() => state.studied.answers).toBe(1);
  if (predicted) {
    // Confirmation keeps the speculative showing and its revealed side.
    await expect(page.getByRole("button", { name: "Good, 15d", exact: true })).toBeEnabled();
    await expect(page.frameLocator("iframe").locator("#presentation-count")).toHaveText("2");
  } else {
    await expect(page.getByRole("button", { name: "Show answer", exact: true })).toBeEnabled();
    await expect(page.frameLocator("iframe").locator("#presentation-count")).toHaveText("1");
    await expect(page.frameLocator("iframe").getByRole("textbox", { name: "Type answer" })).toHaveValue("");
  }
  await expect.poll(() => page.evaluate(() => window.__studyAudio.played.filter(name => name === "q1-first").length)).toBe(2);
  await expect(page.locator("iframe")).toHaveAttribute("data-same-element", "retained");
  await page.getByRole("button", { name: "Undo", exact: true }).click();
  await expect(page.getByRole("button", { name: "Show answer", exact: true })).toBeEnabled();
  await expect(page.frameLocator("iframe").locator("#presentation-count")).toHaveText("1");
  await expect(page.frameLocator("iframe").getByRole("textbox", { name: "Type answer" })).toHaveValue("");
  await expect(page.locator("iframe")).toHaveAttribute("data-same-element", "retained");
});

for (const interrupt of [false, true]) test(`side and card transitions replace waiting audio (interrupt ${interrupt})`, async ({ page, baseURL }) => {
  const state = await fixture(page, baseURL!); state.settings.interrupt_audio = interrupt; state.head = head([audible("1"), audible("2"), audible("3")]);
  await mockAudio(page); await start(page);
  const played = () => page.evaluate(() => window.__studyAudio.played);
  await expect.poll(played).toEqual(["q1-first"]); await reveal(page);
  if (interrupt) await expect.poll(played).toEqual(["q1-first", "a1-first"]);
  else {
    await expect(page.getByRole("button", { name: "Good, 15d", exact: true })).toBeEnabled();
    expect(await played()).toEqual(["q1-first"]);
    expect(await page.evaluate(() => window.__studyAudio.players[0]!.paused)).toBe(false);
    await page.evaluate(() => window.__studyAudio.players[0]!.end());
    await expect.poll(played).toEqual(["q1-first", "a1-first"]);
  }
  await page.getByRole("button", { name: "Good, 15d", exact: true }).click();
  await expect(question(page, "2")).toBeVisible();
  if (!interrupt) {
    await expect(page.getByRole("button", { name: "Show answer", exact: true })).toBeEnabled();
    expect(await played()).toEqual(["q1-first", "a1-first"]);
    expect(await page.evaluate(() => window.__studyAudio.players[1]!.paused)).toBe(false);
    await page.evaluate(() => window.__studyAudio.players[1]!.end());
  }
  await expect.poll(played).toEqual(["q1-first", "a1-first", "q2-first"]);
  await page.evaluate(() => window.__studyAudio.players[2]!.end());
  await expect.poll(played).toEqual(["q1-first", "a1-first", "q2-first", "q2-waiting"]);
  expect(await page.evaluate(() => window.__studyAudio.players[0]!.paused)).toBe(true);
});

test("a later card replaces queued answer audio before the preserved clip ends", async ({ page, baseURL }) => {
  const state = await fixture(page, baseURL!); state.settings.interrupt_audio = false; state.head = head([audible("1"), audible("2")]);
  await mockAudio(page); await start(page); await expect.poll(() => page.evaluate(() => window.__studyAudio.played)).toEqual(["q1-first"]);
  await reveal(page); await page.getByRole("button", { name: "Good, 15d", exact: true }).click();
  await expect(question(page, "2")).toBeVisible(); await expect(page.getByRole("button", { name: "Show answer", exact: true })).toBeEnabled();
  await page.evaluate(() => window.__studyAudio.players[0]!.end());
  await expect.poll(() => page.evaluate(() => window.__studyAudio.played)).toEqual(["q1-first", "q2-first"]);
});
test("activity shades heavy study days relative to each other", async ({ page, baseURL }, info) => {
  const state = await fixture(page, baseURL!);
  state.activity = Array.from({ length: 175 }, (_, index) => ({ day: -index, new: 0, learning: 0, review: 200 + index * 37 % 175 }));
  await page.goto("/"); const grid = page.getByRole("grid"); await expect(grid).toBeVisible();
  const colors = new Set<string>();
  for (const level of [1, 2, 3, 4]) {
    const cells = grid.locator(`.l${level}`); expect(await cells.count()).toBeGreaterThan(35);
    colors.add(await cells.first().evaluate(cell => getComputedStyle(cell).backgroundColor));
  }
  expect(colors.size).toBe(4); await capture(page, info, "activity-levels");
});
for (const [width, height] of [[1280, 900], [1280, 420], [320, 700]] as const) test(`a day's details open beside it inside a ${width} by ${height} window`, async ({ page, baseURL }, info) => {
  await page.setViewportSize({ width, height }); await fixture(page, baseURL!); await page.goto("/");
  const grid = page.getByRole("grid"), days = grid.getByRole("gridcell"), details = page.locator(".st-callout");
  await expect(grid).toBeVisible();
  const size = () => page.evaluate(() => [document.documentElement.scrollHeight, document.documentElement.scrollWidth]), before = await size();
  // The grid's last rows end at the window's end, where nothing fits below.
  await grid.evaluate(element => element.scrollIntoView({ block: "end" }));
  const sides = new Set<string>();
  for (const index of [0, 3, 6, 87, 90, 168, 174]) {
    await days.nth(index).hover(); await expect(details).toBeVisible();
    const day = (await days.nth(index).boundingBox())!, box = (await details.boundingBox())!;
    expect(box.x).toBeGreaterThanOrEqual(0); expect(box.x + box.width).toBeLessThanOrEqual(width);
    expect(box.y).toBeGreaterThanOrEqual(0); expect(box.y + box.height).toBeLessThanOrEqual(height);
    const under = Math.abs(box.y - day.y - day.height - 8) < 1, over = Math.abs(day.y - box.y - box.height - 8) < 1;
    expect(under || over).toBe(true); sides.add(under ? "under" : "over");
    expect(box.x).toBeLessThanOrEqual(day.x + day.width); expect(box.x + box.width).toBeGreaterThanOrEqual(day.x);
    expect(await size()).toEqual(before);
  }
  await capture(page, info, `activity-details-${width}-${height}`);
  // The grid may end above the window's end where the page is short.
  if (height === 420) expect(sides.has("over")).toBe(true);
  await page.mouse.move(1, 1); await expect(details).toHaveCount(0);
});
test("the details stay open between days and follow the page as it scrolls", async ({ page, baseURL }) => {
  await page.setViewportSize({ width: 1280, height: 500 }); await fixture(page, baseURL!); await page.goto("/");
  const grid = page.getByRole("grid"), days = grid.getByRole("gridcell"), details = page.locator(".st-callout"); await expect(grid).toBeVisible();
  const first = (await days.nth(0).boundingBox())!, second = (await days.nth(1).boundingBox())!;
  await days.nth(0).hover(); await expect(details).toBeVisible();
  await page.mouse.move(first.x + first.width / 2, (first.y + first.height + second.y) / 2); await expect(details).toBeVisible();
  await page.mouse.move(1, 1); await expect(details).toHaveCount(0);
  await grid.focus(); await page.keyboard.press("ArrowLeft"); await expect(details).toBeVisible();
  const day = page.locator('[role="gridcell"][aria-selected="true"]');
  const distance = async () => { const cell = (await day.boundingBox())!, box = (await details.boundingBox())!; return Math.min(Math.abs(box.y - cell.y - cell.height - 8), Math.abs(cell.y - box.y - box.height - 8)); };
  expect(await distance()).toBeLessThan(1);
  const top = async () => (await day.boundingBox())!.y, start = await top();
  await page.evaluate(() => { document.body.style.paddingBottom = "1500px"; window.scrollBy(0, 40); });
  await expect.poll(top).toBeCloseTo(start - 40, 0); await expect.poll(distance).toBeLessThan(1);
  // A day that scrolled away takes its details along, and brings them back.
  await page.evaluate(() => window.scrollBy(0, 1000)); await expect(details).toBeHidden();
  await page.evaluate(() => window.scrollBy(0, -1000)); await expect(details).toBeVisible(); expect(await distance()).toBeLessThan(1);
});
for (const width of [1280, 390, 320]) {
  test(`study, deck, activity and settings at ${width}px`, async ({ page, baseURL }, info) => {
    await page.setViewportSize({ width, height: 900 }); await fixture(page, baseURL!); await page.goto("/");
    await expect(page).toHaveURL(/\/study$/); await expect(page.getByText("6 cards in 1 deck · about 3 min", { exact: true })).toBeVisible();
    const nav = page.getByRole("navigation", { name: "Account", exact: true }); await expect(nav.getByRole("link").first()).toHaveText("Study");
    if (width < 1280) {
      await expect(nav.getByRole("link")).toHaveText(["Study", "Browse"]);
      await openAccountMenu(page); await expect(page.getByRole("group", { name: "Signed-in account", exact: true }).getByRole("link")).toHaveText(["Collection", "Connection", "Security"]);
      await capture(page, info, `account-menu-${width}`); await page.keyboard.press("Escape");
    }
    await capture(page, info, `study-${width}`);
    const grid = page.getByRole("grid"); await grid.focus(); await page.keyboard.press("ArrowLeft"); await expect(page.getByRole("status").filter({ hasText: "reviews" })).toBeVisible(); await page.keyboard.press("Escape");
    await page.getByRole("button", { name: "Languages", exact: true }).click(); await expect(page.getByRole("heading", { name: "Languages", exact: true })).toBeVisible();
    await expect(page.getByRole("button", { name: "Suspended" })).toContainText("2"); await capture(page, info, `deck-${width}`);
    await page.getByRole("button", { name: "Unbury", exact: true }).click();
    await page.getByRole("link", { name: "Study", exact: true }).click(); await page.getByRole("button", { name: "Study settings", exact: true }).click();
    await expect(page.getByRole("heading", { name: "In this browser" })).toBeVisible(); await capture(page, info, `study-settings-${width}`);
    expect(await page.evaluate(() => document.documentElement.scrollWidth <= innerWidth)).toBe(true);
    await page.getByRole("switch", { name: "Single-key shortcuts" }).uncheck(); await page.reload(); await expect(page.getByRole("switch", { name: "Single-key shortcuts" })).not.toBeChecked();
  });
  test(`question, answer, menu, edit, dialogs and summary at ${width}px`, async ({ page, baseURL }, info) => {
    await page.setViewportSize({ width, height: 900 }); const state = await fixture(page, baseURL!); await start(page);
    await expect(page.getByRole("complementary")).toHaveCount(0); await capture(page, info, `review-question-${width}`); await reveal(page); await capture(page, info, `review-answer-${width}`);
    await page.getByRole("button", { name: "More", exact: true }).click(); await capture(page, info, `review-menu-${width}`); await page.keyboard.press("End"); await expect(page.getByRole("menuitem", { name: "Delete note" })).toBeFocused(); await page.keyboard.press("Escape");
    await page.getByRole("button", { name: "Edit note", exact: true }).click(); await expect(page.getByRole("textbox", { name: "Front", exact: true })).toBeVisible(); await capture(page, info, `review-edit-${width}`);
    await page.getByRole("textbox", { name: "Front", exact: true }).fill("Unsaved synthetic text"); await page.getByRole("button", { name: "Cancel", exact: true }).click(); await expect(page.getByRole("dialog", { name: "Discard your changes?" })).toBeVisible(); await capture(page, info, `discard-${width}`); await page.getByRole("button", { name: "Discard", exact: true }).click();
    await page.keyboard.press("d"); const due = page.getByRole("dialog", { name: "Set due date" }); await expect(due).toBeVisible(); await expect(due.getByRole("button", { name: "Set due date", exact: true })).toBeDisabled(); await due.getByLabel("Days from today").fill("3-7!"); await expect(due.getByRole("button", { name: "Set due date", exact: true })).toBeEnabled(); await capture(page, info, `set-due-date-${width}`); await page.keyboard.press("Escape");
    await page.keyboard.press("g"); await expect(page.getByRole("dialog", { name: "Forget this card?" })).toBeVisible(); await capture(page, info, `forget-card-${width}`); await page.keyboard.press("Escape");
    await page.keyboard.press("i"); await expect(page.getByRole("dialog", { name: "Card info", exact: true }).getByText("Basic", { exact: true })).toBeVisible(); await capture(page, info, `card-info-${width}`); await page.keyboard.press("Escape");
    await page.keyboard.press("?"); await expect(page.getByRole("dialog", { name: "Keyboard shortcuts" })).toBeVisible(); await capture(page, info, `shortcuts-${width}`); await page.keyboard.press("Escape");
    await page.getByRole("button", { name: "More", exact: true }).click(); await page.getByRole("menuitem", { name: "Delete note", exact: true }).click(); await expect(page.getByRole("dialog", { name: /Delete/ })).toBeVisible(); await capture(page, info, `delete-note-${width}`); await page.keyboard.press("Escape");
    await page.getByRole("button", { name: "Good, 15d", exact: true }).click(); await expect(question(page, "2")).toBeVisible(); await expect.poll(() => state.studied.answers).toBe(1);
    await page.getByRole("button", { name: "Decks", exact: true }).click(); await expect(page.getByRole("region", { name: "Session finished" })).toBeVisible(); await capture(page, info, `session-end-${width}`);
    await page.getByRole("button", { name: "Undo last answer", exact: true }).click(); await expect(question(page)).toBeVisible(); await expect(page.getByRole("button", { name: "Show answer", exact: true })).toBeVisible();
    expect(state.requests.findIndex(item => item.name === "prepare")).toBeLessThan(state.requests.findIndex(item => item.name === "start"));
  });
}

test("one pending grade, lost response retry and guarded Back keep the original offer", async ({ page, baseURL }, info) => {
  const state = await fixture(page, baseURL!), held = gate(); state.answerGate = held.promise; await start(page); await reveal(page);
  await page.getByRole("button", { name: "Good, 15d", exact: true }).click(); await expect(question(page, "2")).toBeVisible(); await reveal(page); await expect(page.getByRole("button", { name: "Good, 15d", exact: true })).toBeDisabled();
  const sessionURL = page.url(); await page.evaluate(() => history.back()); await expect(page.getByRole("dialog", { name: "Leave without confirming your answer?" })).toBeVisible(); await expect(page).toHaveURL(sessionURL); await page.getByRole("button", { name: "Stay here" }).click();
  state.responseLost = true; held.release(); await expect(page.getByRole("button", { name: "Try again", exact: true })).toBeVisible(); await capture(page, info, "pending-answer");
  await page.getByRole("button", { name: "Try again", exact: true }).click(); await expect(page.getByRole("button", { name: "Good, 15d", exact: true })).toBeEnabled(); expect(state.answers).toHaveLength(2); expect(state.answers[0]).toEqual(state.answers[1]); expect(state.studied.answers).toBe(1);
});
test("the final grade keeps recovery visible and does not complete before confirmation", async ({ page, baseURL }) => {
  const state = await fixture(page, baseURL!); state.head = head([card("1")]); state.answerError = true; await start(page); await reveal(page); await page.getByRole("button", { name: "Good, 15d", exact: true }).click();
  await expect(page.getByRole("button", { name: "Try again", exact: true })).toBeVisible(); await expect(page.getByRole("button", { name: "Done", exact: true })).toHaveCount(0);
  state.answerError = false; await page.getByRole("button", { name: "Try again", exact: true }).click(); await expect(page.getByRole("button", { name: "Done", exact: true })).toBeVisible();
});
for (const result of ["changed", "not_current"] as const) test(`${result} preserves or replaces the actual offer`, async ({ page, baseURL }) => {
  const state = await fixture(page, baseURL!); state.changed = result === "changed"; state.notCurrent = result === "not_current"; await start(page); await reveal(page); await page.getByRole("button", { name: "Good, 15d", exact: true }).click();
  await expect(page.getByText(result === "changed" ? "This card changed on another device. Please answer again." : "You already answered this card on another device. This answer was not saved.", { exact: true })).toBeVisible();
  if (result === "changed") { await expect(question(page)).toBeVisible(); await expect(page.getByRole("button", { name: "Good, 20d", exact: true })).toBeEnabled(); }
  else { await expect(question(page, "2")).toBeVisible(); await expect(page.getByRole("button", { name: "Show answer", exact: true })).toBeVisible(); }
  expect(state.studied.answers).toBe(0);
});
test("waiting refresh rechecks readiness; the card appears only when the server offers it", async ({ page, baseURL }, info) => {
  const state = await fixture(page, baseURL!); state.head = { ...head([]), state: { kind: "waiting", ready_at: now + 120000 } }; await page.goto("/study"); await page.getByRole("button", { name: "Study", exact: true }).click();
  await expect(page.getByRole("heading", { name: "Waiting for learning" })).toBeVisible(); await capture(page, info, "state-waiting"); await page.getByRole("button", { name: "Study it now" }).click(); await expect(page.getByRole("status").filter({ hasText: "still waiting" })).toBeVisible();
  state.head = head([card("1")]); await page.getByRole("button", { name: "Study it now" }).click(); await expect(question(page)).toBeVisible();
});
test("leech and time limit are nonblocking until opened", async ({ page, baseURL }, info) => {
  const state = await fixture(page, baseURL!); state.leech = true; await start(page); await reveal(page); await page.getByRole("button", { name: "Good, 15d", exact: true }).click(); await expect(question(page, "2")).toBeVisible();
  await page.getByRole("button", { name: "Leech", exact: true }).click(); await expect(page.getByRole("region", { name: "Leech details" })).toBeVisible(); await capture(page, info, "state-leech"); await page.keyboard.press("Escape");
  state.limit = true; await reveal(page); await page.getByRole("button", { name: "Good, 15d", exact: true }).click(); await expect(page.getByRole("dialog", { name: "20 minutes" })).toBeVisible(); await capture(page, info, "state-time-limit"); await page.getByRole("button", { name: "Continue", exact: true }).click(); await expect(page.getByRole("button", { name: "Leech", exact: true })).toBeVisible();
});
test("review edit binds the revision and session, keeps a conflict draft and preserves answer side", async ({ page, baseURL }) => {
  const state = await fixture(page, baseURL!); await start(page); await reveal(page); await page.getByRole("button", { name: "Edit note", exact: true }).click(); await page.getByRole("textbox", { name: "Front", exact: true }).fill("New synthetic front"); state.editConflict = true;
  await page.getByRole("button", { name: "Save changes", exact: true }).click(); await expect(page.getByRole("alert").filter({ hasText: "Your draft is still here" })).toBeVisible(); await expect(page.getByRole("textbox", { name: "Front", exact: true })).toHaveValue("New synthetic front"); await expect(page.getByRole("button", { name: "Save changes", exact: true })).toBeDisabled();
});
test("leech Browse navigation waits for a dirty draft and the entire save", async ({ page, baseURL }) => {
  const state = await fixture(page, baseURL!); state.leech = true;
  await start(page); await reveal(page); await page.getByRole("button", { name: "Good, 15d", exact: true }).click();
  await expect(question(page, "2")).toBeVisible(); await expect(page.getByRole("button", { name: "Edit note", exact: true })).toBeEnabled();
  await page.getByRole("button", { name: "Edit note", exact: true }).click();
  const front = page.getByRole("textbox", { name: "Front", exact: true }); await front.fill("Keep this synthetic draft");
  await page.getByRole("button", { name: "Leech", exact: true }).click();
  const browse = page.getByRole("button", { name: "Show in Browse", exact: true }); await expect(browse).toBeDisabled();
  await browse.evaluate(button => (button as HTMLButtonElement).click());
  await expect(page).toHaveURL(/\/study\/session$/); await expect(front).toHaveValue("Keep this synthetic draft");
  const held = gate();
  await page.route("**/api/me/study/refresh", async route => { await held.promise; await route.fallback(); });
  await page.getByRole("button", { name: "Save changes", exact: true }).click();
  await expect.poll(() => state.revision).toBe("revision-two"); await expect(front).toBeDisabled();
  await page.getByRole("button", { name: "Leech", exact: true }).click(); await expect(browse).toBeDisabled();
  await browse.evaluate(button => (button as HTMLButtonElement).click()); await expect(page).toHaveURL(/\/study\/session$/);
  held.release(); await expect(page.getByRole("complementary", { name: "Edit note" })).toHaveCount(0);
  expect(state.fields.Front).toBe("Keep this synthetic draft"); await expect(browse).toBeEnabled(); await browse.click();
  await expect(page).toHaveURL(/\/browse\?card_id=1$/);
});

for (const outcome of ["accepted", "changed"] as const) test(`same-account recovery retains the ${outcome} outcome when the session ID rotates`, async ({ page, baseURL }) => {
  const state = await fixture(page, baseURL!); await start(page); await reveal(page);
  state.signedIn = false;
  const submitted = page.waitForRequest("**/api/me/study/answer");
  await page.getByRole("button", { name: "Good, 15d", exact: true }).click(); const original = (await submitted).postDataJSON();
  const signIn = page.getByRole("dialog", { name: "Sign in to continue" }); await expect(signIn).toBeVisible();
  state.answerSession = "session-after-signin"; state.changed = outcome === "changed";
  state.leech = outcome === "accepted"; state.limit = outcome === "accepted"; state.dayChanged = outcome === "accepted";
  await signIn.getByLabel("Username", { exact: true }).fill("synthetic.study"); await signIn.getByLabel("Password", { exact: true }).fill("Synthetic password only 2026"); await signIn.getByRole("button", { name: "Sign in", exact: true }).click();
  await expect(signIn).toHaveCount(0);
  await expect.poll(() => page.evaluate(account => JSON.parse(sessionStorage.getItem(`meguri.study.resume.${account}`)!), state.account)).toEqual({ session_id: state.answerSession, generation: state.generation, recovery: state.recovery });
  expect(state.answers).toEqual([original]);
  if (outcome === "changed") {
    await expect(page.getByText("This card changed on another device. Please answer again.", { exact: true })).toBeVisible();
    await expect(page.frameLocator("iframe").getByText("Answer 1", { exact: true })).toBeVisible();
    await expect(page.getByRole("button", { name: "Good, 20d", exact: true })).toBeEnabled(); expect(state.studied.answers).toBe(0);
  } else {
    const limit = page.getByRole("dialog", { name: "20 minutes", exact: true }); await expect(limit).toBeVisible();
    await expect(limit).toContainText("You studied 1 cards"); expect(state.studied.answers).toBe(1);
    await limit.getByRole("button", { name: "Continue", exact: true }).click();
    await expect(question(page, "2")).toBeVisible();
    await expect(page.getByText("A new study day started. Earlier answers can no longer be undone.", { exact: true })).toBeVisible();
    await page.getByRole("button", { name: "Leech", exact: true }).click();
    await expect(page.getByRole("region", { name: "Leech details" })).toContainText("Question 1"); await page.keyboard.press("Escape");
    await page.getByRole("button", { name: "More", exact: true }).click(); await page.getByRole("menuitem", { name: "Previous card info P", exact: true }).click();
    await expect(page.getByRole("dialog", { name: "Previous card info", exact: true })).toBeVisible();
    expect(state.requests.filter(item => item.name === "card-info").at(-1)!.body.card_id).toBe("1"); await page.keyboard.press("Escape");
    await page.getByRole("button", { name: "Decks", exact: true }).click();
    const summary = page.getByRole("region", { name: "Session finished" }); await expect(summary.getByRole("heading", { name: "1", exact: true })).toBeVisible();
    await page.getByRole("button", { name: "Done", exact: true }).click(); await expect(page).toHaveURL(/\/study$/);
    // Starting explicitly resets review state even if the server reuses its ID.
    state.head = head([card("1"), card("2")]); state.studied = { cards: 0, answers: 0, milliseconds: 0 };
    state.leech = false; state.limit = false; state.dayChanged = false;
    await page.getByRole("button", { name: "Study", exact: true }).click(); await expect(question(page)).toBeVisible();
    await expect(page.getByRole("button", { name: "Show answer", exact: true })).toBeEnabled();
    await expect(page.getByRole("button", { name: "Leech", exact: true })).toHaveCount(0); await expect(summary).toHaveCount(0);
    await page.getByRole("button", { name: "Decks", exact: true }).click(); await expect(page).toHaveURL(/\/study$/);
  }
  for (const request of state.requests.filter(item => item.name === "resume" || item.name === "end")) expect(request.body.session_id).toBe(state.answerSession);
});

for (const sameAccount of [true, false]) test(`sign-in expiry ${sameAccount ? "retains" : "discards"} the pending grade`, async ({ page, baseURL }, info) => {
  const state = await fixture(page, baseURL!); await start(page); await reveal(page); state.signedIn = false; await page.getByRole("button", { name: "Good, 15d", exact: true }).click();
  const signIn = page.getByRole("dialog", { name: "Sign in to continue" }); await expect(signIn).toBeVisible(); await page.keyboard.press("Escape"); await expect(signIn).toBeVisible(); await capture(page, info, "state-signed-out");
  if (!sameAccount) state.account = "synthetic-study-b";
  await signIn.getByLabel("Username", { exact: true }).fill("synthetic.study"); await signIn.getByLabel("Password", { exact: true }).fill("Synthetic password only 2026"); await signIn.getByRole("button", { name: "Sign in", exact: true }).click();
  if (sameAccount) { await expect(question(page, "2")).toBeVisible(); await expect(page.getByRole("button", { name: "Undo", exact: true })).toBeEnabled(); expect(state.answers).toHaveLength(1); expect(state.studied.answers).toBe(1); }
  else { await expect(page).toHaveURL(/\/study$/); expect(state.studied.answers).toBe(0); await expect(page.locator("iframe")).toHaveCount(0); }
});
test("replacement drops the pending grade and locks its dialog", async ({ page, baseURL }, info) => {
  const state = await fixture(page, baseURL!); await start(page); state.refreshError = "generation_changed"; await page.evaluate(() => document.dispatchEvent(new Event("visibilitychange")));
  await expect(page.getByRole("dialog", { name: "Your collection was replaced" })).toBeVisible(); await page.keyboard.press("Escape"); await expect(page.getByRole("dialog", { name: "Your collection was replaced" })).toBeVisible(); await capture(page, info, "state-replaced"); await expect(page.locator("iframe")).toHaveCount(0);
});
for (const special of ["empty", "nothing", "busy", "unsupported", "prepare"] as const) test(`${special} screen and recovery`, async ({ page, baseURL }, info) => {
  const state = await fixture(page, baseURL!); state.empty = special === "empty"; state.nothing = special === "nothing"; state.startError = special === "busy" ? "collection_busy" : special === "unsupported" ? "preset_unsupported" : ""; state.prepareError = special === "prepare" ? "fsrs_prepare_failed" : "";
  await page.goto("/study");
  if (special === "empty") await expect(page.getByRole("heading", { name: "No cards yet" })).toBeVisible();
  else if (special === "nothing") await expect(page.getByRole("heading", { name: "Nothing to study right now" })).toBeVisible();
  else { await page.getByRole("button", { name: "Study", exact: true }).click(); await expect(page.getByRole("dialog")).toBeVisible(); expect(state.answers).toHaveLength(0); }
  await capture(page, info, `state-${special}`);
});
for (const direct of [true, false]) test(`settings bind overview generation and browser offset (direct=${direct})`, async ({ page, baseURL }) => {
  const state = await fixture(page, baseURL!);
  await page.addInitScript(() => { Date.prototype.getTimezoneOffset = () => -720; });
  if (direct) await page.goto("/study/settings");
  else { await page.goto("/study"); await page.getByRole("button", { name: "Study settings", exact: true }).click(); }
  const rollover = page.getByLabel("Next day starts at", { exact: false });
  await expect(rollover).toHaveValue("4"); await rollover.selectOption("0");
  await expect.poll(() => state.syncedWrites.length).toBe(1);
  expect(state.syncedWrites[0]).toEqual({ changes: { rollover_hour: 0 }, generation: "generation-one", minutes_west: -720 });
  expect(state.requests.filter(item => item.name === "overview").every(item => item.body.minutes_west === -720)).toBe(true);
  expect(state.requests.filter(item => item.name === "prepare" || item.name === "start")).toHaveLength(0);
});

test("settings save retry retains the original generation and reports replacement", async ({ page, baseURL }) => {
  const state = await fixture(page, baseURL!); await page.goto("/study/settings");
  const interrupt = page.getByRole("switch", { name: "Stop audio when answering" });
  await expect(interrupt).toBeChecked(); state.settingsError = "storage_unavailable";
  await interrupt.click(); await expect(page.getByRole("alert")).toBeVisible(); await expect(interrupt).toBeEnabled();
  state.generation = "generation-replacement"; state.settingsError = "";
  await interrupt.click(); await expect(page).toHaveURL(/\/study$/);
  await expect(page.getByText("The collection changed. Choose what to study.", { exact: true })).toBeVisible();
  const writes = state.requests.filter(item => item.name === "settings" && Object.keys(item.body.changes as object).length);
  expect(writes).toHaveLength(2); expect(writes[1]!.body).toEqual(writes[0]!.body);
  expect(writes[1]!.body.generation).toBe("generation-one");
  expect(state.syncedWrites).toHaveLength(0); expect(state.settings.interrupt_audio).toBe(true);
});

for (const replaced of [false, true]) test(`settings read retry preserves its generation binding (replaced=${replaced})`, async ({ page, baseURL }) => {
  const state = await fixture(page, baseURL!); state.settingsError = "storage_unavailable";
  await page.goto("/study/settings"); await expect(page.getByRole("alert")).toBeVisible();
  state.settingsError = ""; if (replaced) state.generation = "generation-replacement";
  await page.getByRole("button", { name: "Try again", exact: true }).click();
  if (replaced) {
    await expect(page).toHaveURL(/\/study$/);
    await expect(page.getByText("The collection changed. Choose what to study.", { exact: true })).toBeVisible();
    expect(state.requests.filter(item => item.name === "settings")).toHaveLength(1);
  } else {
    await expect(page.getByRole("switch", { name: "Stop audio when answering" })).toBeEnabled();
    expect(state.requests.filter(item => item.name === "settings")).toHaveLength(2);
  }
  expect(state.syncedWrites).toHaveLength(0);
});

test("forgotten custom study admits 30 days and rejects 31 before Prepare", async ({ page, baseURL }) => {
  const state = await fixture(page, baseURL!); state.customNone = true;
  await page.goto("/study/deck?id=10"); await page.getByRole("button", { name: "Custom study", exact: true }).click();
  const dialog = page.getByRole("dialog", { name: "Custom study" });
  await dialog.getByLabel("Review forgotten cards", { exact: false }).check();
  const days = dialog.getByRole("spinbutton", { name: "Days", exact: true }), submit = dialog.getByRole("button", { name: "Study", exact: true });
  await expect(days).toHaveAttribute("min", "1"); await expect(days).toHaveAttribute("max", "30");
  await days.fill("31"); await expect(submit).toBeDisabled();
  // Bypass native form validity and the disabled button to exercise the handler.
  await dialog.locator("form").evaluate(form => form.dispatchEvent(new Event("submit", { bubbles: true, cancelable: true })));
  expect(state.requests.filter(item => item.name === "prepare" || item.name === "custom")).toHaveLength(0);
  await days.fill("30"); await expect(submit).toBeEnabled(); await submit.click();
  await expect(dialog.getByRole("status")).toBeVisible();
  expect(state.requests.filter(item => item.name === "prepare")).toHaveLength(1);
  const custom = state.requests.filter(item => item.name === "custom");
  expect(custom).toHaveLength(1); expect(custom[0]!.body.custom).toEqual({ kind: "forgotten", days: 30 });
  expect(state.requests.findIndex(item => item.name === "prepare")).toBeLessThan(state.requests.findIndex(item => item.name === "custom"));
});

test("filtered operations, custom retry IDs and synced setting replies", async ({ page, baseURL }, info) => {
  const state = await fixture(page, baseURL!); await page.goto("/study/deck?id=20"); await expect(page.getByRole("button", { name: "Rebuild", exact: true })).toBeVisible(); await capture(page, info, "filtered-deck"); await page.getByRole("button", { name: "Rebuild", exact: true }).click(); await expect.poll(() => state.deckActions.length).toBe(1);
  await page.goto("/study/deck?id=10"); await page.getByRole("button", { name: "Custom study", exact: true }).click(); await capture(page, info, "custom-study"); state.customNone = true;
  await page.getByLabel("Practice all cards", { exact: false }).check(); await page.getByRole("dialog").getByRole("button", { name: "Study", exact: true }).click(); await expect(page.getByText("There are no cards to practice.", { exact: true })).toBeVisible(); await page.getByRole("button", { name: "Cancel", exact: true }).click();
  await page.goto("/study/settings"); const interrupt = page.getByRole("switch", { name: "Stop audio when answering" });
  await expect(interrupt).toBeChecked(); await interrupt.click(); await expect.poll(() => state.syncedWrites.length).toBe(1); await expect(interrupt).not.toBeChecked(); await expect(interrupt).toBeEnabled(); expect(state.settings.interrupt_audio).toBe(false);
});

for (const operation of ["start", "custom"] as const) test(`${operation} retains the displayed generation after prepare`, async ({ page, baseURL }) => {
  const state = await fixture(page, baseURL!), held = gate(); state.prepareGate = held.promise;
  await page.goto("/study/deck?id=10");
  await expect(page.getByRole("button", { name: "Custom study", exact: true })).toBeVisible();
  const generation = state.generation;
  if (operation === "custom") {
    await page.getByRole("button", { name: "Custom study", exact: true }).click();
    await page.getByRole("dialog").getByRole("button", { name: "Study", exact: true }).click();
  } else await page.locator(".st-row").filter({ has: page.getByRole("button", { name: "Custom study", exact: true }) }).getByRole("button", { name: "Study", exact: true }).click();
  await expect.poll(() => state.requests.filter(item => item.name === "prepare").length).toBe(1);
  state.generation = "replacement-generation"; held.release();
  await expect.poll(() => state.requests.filter(item => item.name === operation).length).toBe(1);
  expect(state.requests.find(item => item.name === operation)!.body.generation).toBe(generation);
  await expect(page).toHaveURL(/\/study$/); await expect(page.locator("iframe")).toHaveCount(0);
  expect(state.customIncreases).toBe(0);
});

test("deck-action retries retain their complete request, including generation", async ({ page, baseURL }) => {
  const state = await fixture(page, baseURL!); state.deckActionError = true;
  await page.goto("/study/deck?id=20"); await page.getByRole("button", { name: "Rebuild", exact: true }).click();
  await expect(page.getByRole("button", { name: "Try again", exact: true })).toBeVisible();
  state.deckActionError = false; await page.getByRole("button", { name: "Try again", exact: true }).click();
  await expect(page.getByText("Deck rebuilt", { exact: true })).toBeVisible();
  const writes = state.requests.filter(item => item.name === "deck-action");
  expect(writes).toHaveLength(2); expect(writes[0]!.body).toEqual(writes[1]!.body);
  expect(writes[0]!.body.generation).toBe(state.generation);
});

test("reopening unresolved custom study retries the same increase once", async ({ page, baseURL }) => {
  const state = await fixture(page, baseURL!); state.customResponseLost = true;
  await page.goto("/study/deck?id=10"); await page.getByRole("button", { name: "Custom study", exact: true }).click();
  const dialog = page.getByRole("dialog", { name: "Custom study" });
  await dialog.getByLabel("Number of cards", { exact: true }).fill("7"); await dialog.getByRole("button", { name: "Study", exact: true }).click();
  await expect(dialog.getByText(/This request is unresolved/)).toBeVisible(); expect(state.customIncreases).toBe(7);
  await dialog.getByRole("button", { name: "Cancel", exact: true }).click();
  // An overview refresh can clear the generic retry; the operation still belongs
  // to the custom dialog and must survive its close/reopen cycle.
  const reads = state.requests.filter(item => item.name === "overview").length;
  await page.evaluate(() => document.dispatchEvent(new Event("visibilitychange")));
  await expect.poll(() => state.requests.filter(item => item.name === "overview").length).toBeGreaterThan(reads);
  await expect(page.getByRole("button", { name: "Try again", exact: true })).toHaveCount(0);
  await page.getByRole("button", { name: "Custom study", exact: true }).click();
  await expect(dialog.getByLabel("Number of cards", { exact: true })).toHaveValue("7");
  await expect(dialog.getByLabel("Number of cards", { exact: true })).toBeDisabled();
  await expect(dialog.getByLabel("Practice all cards", { exact: false })).toBeDisabled();
  await expect(dialog.getByRole("combobox", { name: "Deck", exact: true })).toBeDisabled();
  await dialog.getByRole("button", { name: "Try again", exact: true }).click(); await expect(question(page)).toBeVisible();
  const writes = state.requests.filter(item => item.name === "custom");
  expect(writes).toHaveLength(2); expect(writes[0]!.body).toEqual(writes[1]!.body);
  expect(writes[0]!.body).toMatchObject({ generation: state.generation, deck_id: "10", custom: { kind: "more_new", count: 7 } });
  expect(state.requests.filter(item => item.name === "prepare")).toHaveLength(1);
  expect(state.customIncreases).toBe(7);
});

test("the account menu closes from anywhere, shows a pending sign-out and gives way to the sidebar", async ({ page, baseURL }) => {
  await page.setViewportSize({ width: 390, height: 844 }); await fixture(page, baseURL!); await page.goto("/study");
  const trigger = accountMenu(page), panel = page.getByRole("group", { name: "Signed-in account", exact: true });
  // A press on plain text moves focus to the page and keeps the menu open.
  await openAccountMenu(page); await panel.getByText("Signed in as").click(); await expect(panel).toBeVisible();
  await page.keyboard.press("Escape"); await expect(panel).toHaveCount(0); await expect(trigger).toBeFocused();
  const held = gate(); let fail = true;
  await page.route("**/api/logout", async route => { await held.promise; if (fail) { fail = false; await route.abort("failed"); } else await route.fallback(); });
  await openAccountMenu(page); await panel.getByRole("button", { name: "Sign out", exact: true }).click();
  await expect(panel.getByRole("button", { name: "Signing out…", exact: true })).toBeDisabled();
  held.release(); await expect(page.getByRole("alert")).toBeFocused(); await expect(panel).toHaveCount(0); await expect(page).toHaveURL(/\/study$/);
  await openAccountMenu(page); await page.setViewportSize({ width: 1280, height: 900 });
  await expect(trigger).toHaveCount(0); await expect(page.getByRole("navigation", { name: "Account", exact: true }).getByRole("link")).toHaveCount(5);
  await page.setViewportSize({ width: 390, height: 844 }); await expect(trigger).toHaveAttribute("aria-expanded", "false");
  await openAccountMenu(page); await panel.getByRole("button", { name: "Sign out", exact: true }).click(); await expect(page).toHaveURL(/\/login$/);
});

test("without Study the bar keeps Collection beside Browse", async ({ page, baseURL }) => {
  await page.setViewportSize({ width: 390, height: 844 }); const state = await fixture(page, baseURL!); state.enabled = false; await page.goto("/"); await expect(page).toHaveURL(/\/collection$/);
  const nav = page.getByRole("navigation", { name: "Account", exact: true });
  await expect(nav.getByRole("link")).toHaveText(["Collection", "Browse"]); await expect(nav.getByRole("link", { name: "Collection", exact: true })).toHaveAttribute("aria-current", "page");
  await openAccountMenu(page); await expect(page.getByRole("group", { name: "Signed-in account", exact: true }).getByRole("link")).toHaveText(["Connection", "Security"]);
});

for (const exit of ["sidebar", "cards", "back", "study", "unbury", "signout"] as const) test(`an unresolved custom request guards ${exit} without submitting again`, async ({ page, baseURL }) => {
  const state = await fixture(page, baseURL!); state.customResponseLost = true;
  await page.goto("/study"); await page.getByRole("button", { name: "Languages", exact: true }).click();
  await page.getByRole("button", { name: "Custom study", exact: true }).click();
  const dialog = page.getByRole("dialog", { name: "Custom study" });
  await dialog.getByLabel("Number of cards", { exact: true }).fill("7"); await dialog.getByRole("button", { name: "Study", exact: true }).click();
  await expect(dialog.getByText(/This request is unresolved/)).toBeVisible();
  const original = structuredClone(state.requests.find(item => item.name === "custom")!.body);
  await dialog.getByRole("button", { name: "Cancel", exact: true }).click();
  if (exit === "sidebar") await page.getByRole("link", { name: "Browse", exact: true }).click();
  else if (exit === "cards") await page.getByRole("button", { name: /^All cards/ }).click();
  else if (exit === "back") await page.goBack();
  else if (exit === "study") await page.getByRole("button", { name: "Study", exact: true }).last().click();
  else if (exit === "unbury") await page.getByRole("button", { name: "Unbury", exact: true }).click();
  else await page.getByRole("button", { name: "Sign out", exact: true }).click();
  await expect(page).toHaveURL(/\/study\/deck\?id=10$/);
  await expect(dialog.getByText(/This request is unresolved/)).toBeVisible();
  await expect(dialog.getByLabel("Number of cards", { exact: true })).toHaveValue("7");
  await expect(dialog.getByLabel("Number of cards", { exact: true })).toBeDisabled();
  expect(state.signedIn).toBe(true); expect(state.customIncreases).toBe(7);
  expect(state.requests.filter(item => item.name === "custom").map(item => item.body)).toEqual([original]);
  expect(state.requests.filter(item => ["start", "deck-action"].includes(item.name))).toHaveLength(0);
  await dialog.getByRole("button", { name: "Try again", exact: true }).click(); await expect(question(page)).toBeVisible();
  expect(state.requests.filter(item => item.name === "custom").map(item => item.body)).toEqual([original, original]);
  expect(state.requests.filter(item => item.name === "prepare")).toHaveLength(1); expect(state.customIncreases).toBe(7);
});

test("an unresolved custom request warns on unload without persisting it and confirmed abandonment releases navigation", async ({ page, baseURL }) => {
  const state = await fixture(page, baseURL!); state.customResponseLost = true;
  await page.addInitScript(account => {
    if (window !== window.top) return;
    localStorage.setItem(`meguri.study.decks.${account}`, "{malformed");
    sessionStorage.setItem(`meguri.study.resume.${account}`, JSON.stringify({ session_id: [], generation: 1 }));
  }, state.account);
  await page.goto("/study/deck?id=10");
  const storage = () => page.evaluate(() => ({ local: { ...localStorage }, session: { ...sessionStorage } }));
  const before = await storage();
  const warns = () => page.evaluate(() => {
    const event = new Event("beforeunload", { cancelable: true }); window.dispatchEvent(event); return event.defaultPrevented;
  });
  expect(await warns()).toBe(false);
  await page.getByRole("button", { name: "Custom study", exact: true }).click();
  const dialog = page.getByRole("dialog", { name: "Custom study" });
  await dialog.getByRole("button", { name: "Study", exact: true }).click();
  await expect(dialog.getByText(/This request is unresolved/)).toBeVisible();
  const original = structuredClone(state.requests.find(item => item.name === "custom")!.body);
  await dialog.getByRole("button", { name: "Cancel", exact: true }).click();
  expect(await warns()).toBe(true); expect(await storage()).toEqual(before);
  expect(state.requests.filter(item => item.name === "custom").map(item => item.body)).toEqual([original]);
  await page.getByRole("link", { name: "Browse", exact: true }).click();
  await dialog.getByRole("button", { name: "Abandon request", exact: true }).click();
  await expect(dialog.getByRole("alert").filter({ hasText: "Starting another request may increase today’s limit again." })).toBeVisible();
  await dialog.getByRole("button", { name: "Keep request", exact: true }).click(); expect(await warns()).toBe(true);
  await dialog.getByRole("button", { name: "Abandon request", exact: true }).click();
  await dialog.getByRole("button", { name: "Confirm abandonment", exact: true }).click();
  await expect(dialog.getByLabel("Number of cards", { exact: true })).toBeEnabled(); expect(await warns()).toBe(false);
  await dialog.getByRole("button", { name: "Cancel", exact: true }).click();
  await page.getByRole("link", { name: "Browse", exact: true }).click(); await expect(page).toHaveURL(/\/browse$/);
  await page.getByRole("link", { name: "Study", exact: true }).click();
  await page.getByRole("button", { name: "Languages", exact: true }).click();
  await page.getByRole("button", { name: "Custom study", exact: true }).click();
  await dialog.getByLabel("Number of cards", { exact: true }).fill("3");
  await dialog.getByRole("button", { name: "Study", exact: true }).click(); await expect(question(page)).toBeVisible();
  const writes = state.requests.filter(item => item.name === "custom"); expect(writes).toHaveLength(2);
  expect(writes[1]!.body.action_id).not.toBe(original.action_id); expect(writes[1]!.body.custom).toEqual({ kind: "more_new", count: 3 });
  expect(state.customIncreases).toBe(13);
});

test("a different account discards the unresolved custom request and its exit guard without auto-submission", async ({ page, baseURL }) => {
  const state = await fixture(page, baseURL!); state.customResponseLost = true;
  await page.goto("/study/deck?id=10"); await page.getByRole("button", { name: "Custom study", exact: true }).click();
  const dialog = page.getByRole("dialog", { name: "Custom study" });
  await dialog.getByLabel("Number of cards", { exact: true }).fill("7"); await dialog.getByRole("button", { name: "Study", exact: true }).click();
  await expect(dialog.getByText(/This request is unresolved/)).toBeVisible();
  const original = structuredClone(state.requests.find(item => item.name === "custom")!.body);
  await dialog.getByRole("button", { name: "Cancel", exact: true }).click();
  await page.evaluate(() => window.dispatchEvent(new Event("meguri-study-signout")));
  const signIn = page.getByRole("dialog", { name: "Sign in to continue" }); await expect(signIn).toBeVisible();
  state.account = "synthetic-study-b"; state.generation = "generation-two";
  await signIn.getByLabel("Username", { exact: true }).fill("synthetic.study"); await signIn.getByLabel("Password", { exact: true }).fill("Synthetic password only 2026");
  await signIn.getByRole("button", { name: "Sign in", exact: true }).click(); await expect(signIn).toHaveCount(0);
  await page.getByRole("button", { name: "Custom study", exact: true }).click();
  await expect(dialog.getByLabel("Number of cards", { exact: true })).toBeEnabled();
  await expect(dialog.getByLabel("Number of cards", { exact: true })).toHaveValue("10");
  expect(state.requests.filter(item => item.name === "custom").map(item => item.body)).toEqual([original]);
  await dialog.getByRole("button", { name: "Cancel", exact: true }).click();
  await page.getByRole("link", { name: "Browse", exact: true }).click(); await expect(page).toHaveURL(/\/browse$/);
  await page.getByRole("link", { name: "Study", exact: true }).click(); await page.getByRole("button", { name: "Languages", exact: true }).click();
  await page.getByRole("button", { name: "Custom study", exact: true }).click();
  await dialog.getByRole("button", { name: "Study", exact: true }).click(); await expect(question(page)).toBeVisible();
  const writes = state.requests.filter(item => item.name === "custom"); expect(writes).toHaveLength(2);
  expect(writes[1]!.body.action_id).not.toBe(original.action_id); expect(writes[1]!.body.generation).toBe(state.generation);
});

test("an unresolved custom request needs confirmed abandonment before another increase", async ({ page, baseURL }) => {
  const state = await fixture(page, baseURL!); state.customResponseLost = true;
  await page.goto("/study/deck?id=10"); await page.getByRole("button", { name: "Custom study", exact: true }).click();
  const dialog = page.getByRole("dialog", { name: "Custom study" });
  await dialog.getByRole("button", { name: "Study", exact: true }).click();
  await expect(dialog.getByText(/This request is unresolved/)).toBeVisible();
  await dialog.getByRole("button", { name: "Abandon request", exact: true }).click();
  await expect(dialog.getByRole("alert").filter({ hasText: "Starting another request may increase today’s limit again." })).toBeVisible();
  await dialog.getByRole("button", { name: "Keep request", exact: true }).click();
  await expect(dialog.getByLabel("Number of cards", { exact: true })).toBeDisabled();
  expect(state.requests.filter(item => item.name === "custom")).toHaveLength(1);
  await dialog.getByRole("button", { name: "Abandon request", exact: true }).click();
  await dialog.getByRole("button", { name: "Confirm abandonment", exact: true }).click();
  await dialog.getByLabel("Number of cards", { exact: true }).fill("3");
  await dialog.getByRole("button", { name: "Study", exact: true }).click(); await expect(question(page)).toBeVisible();
  const writes = state.requests.filter(item => item.name === "custom");
  expect(writes).toHaveLength(2); expect(writes[0]!.body.action_id).not.toBe(writes[1]!.body.action_id);
  expect(writes[1]!.body.custom).toEqual({ kind: "more_new", count: 3 }); expect(state.customIncreases).toBe(13);
});

test("an unresolved custom retry keeps its original generation after overview replacement", async ({ page, baseURL }) => {
  const state = await fixture(page, baseURL!); state.customResponseLost = true;
  await page.goto("/study/deck?id=10"); await page.getByRole("button", { name: "Custom study", exact: true }).click();
  const dialog = page.getByRole("dialog", { name: "Custom study" });
  await dialog.getByRole("button", { name: "Study", exact: true }).click();
  await expect(dialog.getByText(/This request is unresolved/)).toBeVisible();
  const original = state.requests.find(item => item.name === "custom")!.body;
  await dialog.getByRole("button", { name: "Cancel", exact: true }).click();
  const reads = state.requests.filter(item => item.name === "overview").length;
  state.generation = "replacement-generation";
  await page.evaluate(() => document.dispatchEvent(new Event("visibilitychange")));
  await expect.poll(() => state.requests.filter(item => item.name === "overview").length).toBeGreaterThan(reads);
  await expect(page.getByRole("button", { name: "Try again", exact: true })).toHaveCount(0);
  await page.getByRole("button", { name: "Custom study", exact: true }).click();
  await dialog.getByRole("button", { name: "Try again", exact: true }).click();
  await expect(page).toHaveURL(/\/study$/);
  const writes = state.requests.filter(item => item.name === "custom");
  expect(writes).toHaveLength(2); expect(writes[1]!.body).toEqual(original);
  expect(writes[1]!.body.generation).not.toBe(state.generation);
  expect(state.requests.filter(item => item.name === "prepare")).toHaveLength(1);
  expect(state.customIncreases).toBe(10);
  await expect(dialog.getByLabel("Number of cards", { exact: true })).toBeDisabled();
});
test("study availability gates navigation and direct routes", async ({ page, baseURL }) => {
  const state = await fixture(page, baseURL!); state.enabled = false; await page.goto("/study"); await expect(page).toHaveURL(/\/collection$/); await expect(page.getByRole("link", { name: "Study", exact: true })).toHaveCount(0); expect(state.requests.filter(item => item.name === "start")).toHaveLength(0);
});
test("acknowledged sides receive appearance changes without card content or media", async ({ page, baseURL }) => {
  const state = await fixture(page, baseURL!);
  state.head.cards[0]!.question_html += '<img id="appearance-media" src="synthetic.svg">'; state.head.cards[0]!.media = ["synthetic.svg"];
  state.head.cards[0]!.review_extra = '<div id="appearance-extra">Synthetic extra</div>';
  await page.route("**/api/me/study/media", route => route.fulfill({ contentType: "image/svg+xml", body: '<svg xmlns="http://www.w3.org/2000/svg" width="10" height="10"/>' }));
  await page.addInitScript(() => {
    if (window !== window.top) return;
    window.__studyShows = [];
    const Channel = window.MessageChannel;
    window.MessageChannel = class extends Channel {
      constructor() {
        super(); const port = this.port1, send = port.postMessage.bind(port);
        port.postMessage = (message: unknown, options?: Transferable[] | StructuredSerializeOptions) => {
          if ((message as ToFrame)?.m === "show") window.__studyShows.push(structuredClone(message) as Extract<ToFrame, { m: "show" }>);
          if (Array.isArray(options)) send(message, options); else send(message, options);
        };
      }
    };
  });
  await page.emulateMedia({ colorScheme: "light" }); await start(page);
  await expect(page.getByRole("button", { name: "Show answer", exact: true })).toBeEnabled();
  const first = await page.evaluate(() => window.__studyShows.at(-1)!); expect(first.media).toHaveLength(1);
  await page.emulateMedia({ colorScheme: "dark" });
  await expect(page.frameLocator("iframe").locator("html")).toHaveAttribute("data-bs-theme", "dark");
  expect(await page.evaluate(() => window.__studyShows.at(-1))).toEqual({ m: "show", key: first.key, side: "question", html: "", css: "", review_extra: "", body_class: "", zoom: 1, dark: true, media: [] });
  await expect(question(page)).toBeVisible(); await expect(page.frameLocator("iframe").locator("#appearance-extra")).toHaveText("Synthetic extra");
  await expect.poll(() => page.frameLocator("iframe").locator("#appearance-media").evaluate(image => (image as HTMLImageElement).naturalWidth)).toBe(10);
  await reveal(page); await expect(page.getByRole("button", { name: "Good, 15d", exact: true })).toBeEnabled();
  const answer = await page.evaluate(() => window.__studyShows.at(-1)!); expect(answer.key).not.toBe(first.key); expect(answer.html).toContain("Answer 1");
  await page.emulateMedia({ colorScheme: "light" });
  await expect(page.frameLocator("iframe").locator("html")).toHaveAttribute("data-bs-theme", "light");
  expect(await page.evaluate(() => window.__studyShows.at(-1))).toEqual({ m: "show", key: answer.key, side: "answer", html: "", css: "", review_extra: "", body_class: "", zoom: 1, dark: false, media: [] });
  await expect(page.frameLocator("iframe").getByText("Answer 1", { exact: true })).toBeVisible();
});

test("system dark appearance applies to the site while the template stays isolated", async ({ page, baseURL }, info) => {
  await fixture(page, baseURL!); await page.emulateMedia({ colorScheme: "dark", reducedMotion: "reduce" }); await page.goto("/study"); await expect(page.locator("html")).toHaveAttribute("data-theme", "dark"); await capture(page, info, "study-dark-desktop"); await start(page); await expect(question(page)).toBeVisible(); await capture(page, info, "review-dark-desktop");
});

test("keyboard layouts honor typed actions before digit positions, and single keys can be disabled", async ({ page, baseURL }) => {
  const state = await fixture(page, baseURL!); await start(page); await reveal(page);
  await expect(page.getByRole("button", { name: "Good, 15d", exact: true })).toBeEnabled(); await expect(page.getByRole("region", { name: "Answer", exact: true })).toBeFocused();
  // AZERTY '-' is on a digit position. The typed bury command must win.
  await page.evaluate(() => window.dispatchEvent(new KeyboardEvent("keydown", { key: "-", code: "Digit6", bubbles: true, cancelable: true })));
  await expect.poll(() => state.requests.filter(item => item.name === "action").length).toBe(1);
  expect(state.requests.find(item => item.name === "action")!.body.action).toEqual({ kind: "bury_card", card_id: "1" });
  await expect(question(page, "2")).toBeVisible(); await expect(page.getByRole("button", { name: "Show answer", exact: true })).toBeEnabled(); await expect(page.getByRole("region", { name: "Question", exact: true })).toBeFocused();
  await page.keyboard.press("u"); await expect(question(page)).toBeVisible(); await expect(page.getByRole("button", { name: "Show answer", exact: true })).toBeEnabled(); await expect(page.getByRole("region", { name: "Question", exact: true })).toBeFocused();
  // German AltGr Q produces '@' with Ctrl+Alt; it still means suspend.
  await page.evaluate(() => window.dispatchEvent(new KeyboardEvent("keydown", { key: "@", code: "KeyQ", ctrlKey: true, altKey: true, bubbles: true, cancelable: true })));
  await expect.poll(() => state.requests.filter(item => item.name === "action").length).toBe(2);
  expect(state.requests.filter(item => item.name === "action").at(-1)!.body.action).toEqual({ kind: "suspend_card", card_id: "1" });
});
test("single-key preferences leave Space and Enter available", async ({ page, baseURL }) => {
  const state = await fixture(page, baseURL!); await page.goto("/study/settings"); await page.getByRole("switch", { name: "Single-key shortcuts" }).uncheck(); await start(page);
  await expect(page.getByRole("button", { name: "Show answer", exact: true })).toBeEnabled(); await expect(page.getByRole("region", { name: "Question", exact: true })).toBeFocused();
  await page.keyboard.press("e"); await expect(page.getByRole("complementary", { name: "Edit note" })).toHaveCount(0);
  await page.keyboard.press("Space"); await expect(page.getByRole("button", { name: "Good, 15d", exact: true })).toBeVisible();
  await expect(page.getByRole("button", { name: "Good, 15d", exact: true })).toBeEnabled();
  await expect(page.getByRole("region", { name: "Answer", exact: true })).toBeFocused(); await page.keyboard.press("1"); expect(state.answers).toHaveLength(0);
  await page.keyboard.press("Enter"); await expect(question(page, "2")).toBeVisible(); await expect(page.getByRole("button", { name: "Undo", exact: true })).toBeEnabled(); expect(state.answers).toHaveLength(1);
});
test("action retries retain the action ID, and revision-bound deletion is confirmed", async ({ page, baseURL }) => {
  const state = await fixture(page, baseURL!); await start(page); await expect(page.getByRole("button", { name: "Show answer", exact: true })).toBeEnabled(); await expect(page.getByRole("region", { name: "Question", exact: true })).toBeFocused();
  state.actionError = true; await page.keyboard.press("-"); await expect(page.getByRole("button", { name: "Try again", exact: true })).toBeVisible();
  state.actionError = false; await page.getByRole("button", { name: "Try again", exact: true }).click(); await expect(question(page, "2")).toBeVisible();
  const writes = state.requests.filter(item => item.name === "action"); expect(writes).toHaveLength(2); expect(writes[0]!.body).toEqual(writes[1]!.body);
  await page.getByRole("button", { name: "More", exact: true }).click(); await page.getByRole("menuitem", { name: "Delete note", exact: true }).click(); await page.getByRole("dialog").getByRole("button", { name: "Delete note", exact: true }).click();
  await expect(question(page, "3")).toBeVisible(); expect(state.requests.filter(item => item.name === "action").at(-1)!.body.action).toEqual({ kind: "delete_note", note_id: "102", note_revision: "revision-one", note_card_count: 2 });
});
test("a saved edit redraws on the same side and uses the returned revision", async ({ page, baseURL }) => {
  const state = await fixture(page, baseURL!); await start(page); await reveal(page); await page.getByRole("button", { name: "Edit note", exact: true }).click(); await page.getByRole("textbox", { name: "Front", exact: true }).fill("Edited synthetic question"); await page.getByRole("button", { name: "Save changes", exact: true }).click();
  await expect(page.getByRole("complementary", { name: "Edit note" })).toHaveCount(0); await expect(page.getByRole("button", { name: "Good, 15d", exact: true })).toBeEnabled(); expect(state.revision).toBe("revision-two");
  await page.getByRole("button", { name: "Edit note", exact: true }).click(); await expect(page.getByRole("textbox", { name: "Front", exact: true })).toHaveValue("Edited synthetic question");
});

test("card links require a trusted confirmation before opening the exact destination", async ({ page, context, baseURL }, info) => {
  const state = await fixture(page, baseURL!);
  state.head.cards[0] = { ...card("1"), question_html: '<div>Question 1</div><a href="https://example.test/lesson?unit=1">Synthetic lesson</a>' };
  await context.route("https://example.test/**", route => route.fulfill({ contentType: "text/plain", body: "Synthetic link destination" }));
  await start(page); await page.frameLocator("iframe").getByRole("link", { name: "Synthetic lesson" }).click();
  const dialog = page.getByRole("dialog", { name: "Open this link?" }); await expect(dialog).toBeVisible(); await expect(dialog.getByText("https://example.test/lesson?unit=1", { exact: true })).toBeVisible(); expect(context.pages()).toHaveLength(1); await capture(page, info, "card-link-confirmation");
  const opening = context.waitForEvent("page"); await dialog.getByRole("button", { name: "Open link", exact: true }).click(); const opened = await opening; await expect(opened).toHaveURL("https://example.test/lesson?unit=1"); expect(await opened.evaluate(() => window.opener)).toBeNull(); await opened.close();
});
test("eight seconds without confirmation offers recovery without sending another request", async ({ page, baseURL }) => {
  const state = await fixture(page, baseURL!), held = gate(); state.answerGate = held.promise;
  await page.clock.install(); await start(page); await reveal(page);
  await page.getByRole("button", { name: "Good, 15d", exact: true }).click(); await expect.poll(() => state.answers.length).toBe(1);
  // Let the speculative presentation acknowledge and clear its watchdog before
  // advancing timers; iframe messages are not driven by the fake clock.
  await expect(question(page, "2")).toBeVisible(); await expect(page.getByRole("button", { name: "Show answer", exact: true })).toBeEnabled();
  const retry = page.getByRole("button", { name: "Try again", exact: true });
  await page.clock.runFor(8001); await expect(retry).toBeVisible(); expect(state.answers).toHaveLength(1);
  held.release(); await expect(question(page, "2")).toBeVisible(); await expect(retry).toHaveCount(0); expect(state.answers).toHaveLength(1);
});

test.describe("touch review", () => {
  test.use({ hasTouch: true, viewport: { width: 390, height: 844 } });
  test("a real touch reveals, then rates, while mouse clicks do not", async ({ page, baseURL }) => {
    const state = await fixture(page, baseURL!); await page.clock.install(); await start(page);
    const field = question(page); await field.click(); await expect(page.getByRole("button", { name: "Show answer", exact: true })).toBeVisible();
    await field.tap(); await expect(page.getByRole("button", { name: "Good, 15d", exact: true })).toBeVisible();
    // Let the answer presentation acknowledge before advancing its watchdog.
    await expect(page.frameLocator("iframe").getByText("Answer 1", { exact: true })).toBeVisible();
    await expect(page.getByRole("button", { name: "Good, 15d", exact: true })).toBeEnabled();
    // Advance the clock beyond the reveal's deliberate second-tap exclusion.
    await page.clock.runFor(251);
    const frame = page.frameLocator("iframe").locator("body"), bounds = await frame.boundingBox();
    expect(bounds).not.toBeNull(); await page.touchscreen.tap(bounds!.x + bounds!.width * .75, bounds!.y + Math.min(bounds!.height / 2, 100));
    await expect.poll(() => state.answers.length).toBe(1); expect(state.answers[0]!.rating).toBe("good");
  });
});

for (const cancel of ["Stay here", "Escape"] as const) test(`leaving expired sign-in then ${cancel} restores its lock and pending answer`, async ({ page, baseURL }) => {
  const state = await fixture(page, baseURL!), attempts: AnswerRequest[] = [];
  page.on("request", request => { if (new URL(request.url()).pathname === "/api/me/study/answer") attempts.push(request.postDataJSON() as AnswerRequest); });
  await start(page); await reveal(page); state.signedIn = false;
  await page.getByRole("button", { name: "Good, 15d", exact: true }).click();
  const signIn = page.getByRole("dialog", { name: "Sign in to continue" }); await expect(signIn).toBeVisible();
  await signIn.getByRole("button", { name: "Leave without saving", exact: true }).click();
  const leave = page.getByRole("dialog", { name: "Leave without confirming your answer?" }); await expect(leave).toBeVisible();
  if (cancel === "Escape") await page.keyboard.press("Escape"); else await leave.getByRole("button", { name: cancel, exact: true }).click();
  await expect(signIn).toBeVisible(); await expect(leave).toHaveCount(0);
  await page.keyboard.press("Escape"); await expect(signIn).toBeVisible(); expect(attempts).toHaveLength(1);
  await signIn.getByLabel("Username", { exact: true }).fill("synthetic.study");
  await signIn.getByLabel("Password", { exact: true }).fill("Synthetic password only 2026");
  await signIn.getByRole("button", { name: "Sign in", exact: true }).click();
  await expect(page.getByRole("button", { name: "Undo", exact: true })).toBeEnabled();
  expect(attempts).toHaveLength(2); expect(attempts[1]).toEqual(attempts[0]); expect(state.studied.answers).toBe(1);
});

test("visibility checks identity with a pending answer and hides and stops the prior account before replying", async ({ page, baseURL }) => {
  const state = await fixture(page, baseURL!); state.head = head([audible("1"), audible("2")]); state.answerError = true;
  await mockAudio(page); await start(page); await reveal(page); await page.getByRole("button", { name: "Good, 15d", exact: true }).click();
  await expect(page.getByRole("button", { name: "Try again", exact: true })).toBeVisible();
  await expect.poll(() => page.evaluate(() => window.__studyAudio.played.includes("q2-first"))).toBe(true);
  const held = gate(); let checks = 0;
  await page.route("**/api/me", async route => { checks++; await held.promise; await route.fallback(); });
  state.account = "synthetic-study-b";
  await page.evaluate(() => document.dispatchEvent(new Event("visibilitychange")));
  await expect.poll(() => checks).toBe(1); await expect(page.locator("iframe")).toHaveCount(0);
  await expect(page.getByRole("region", { name: "Checking account" })).toBeVisible();
  await expect.poll(() => page.evaluate(() => window.__studyAudio.players.every(player => player.paused))).toBe(true);
  const played = await page.evaluate(() => [...window.__studyAudio.played]);
  held.release(); await expect(page).toHaveURL(/\/study$/);
  await expect(page.locator("iframe")).toHaveCount(0); expect(state.answers).toHaveLength(1);
  expect(await page.evaluate(() => window.__studyAudio.played)).toEqual(played);
  await expect(page.getByRole("button", { name: "Go back to that card", exact: true })).toHaveCount(0);
});

test("offline identity retries keep the same-account pending request without automatically sending it", async ({ page, baseURL }) => {
  const state = await fixture(page, baseURL!); state.answerError = true;
  await start(page); await reveal(page); await page.getByRole("button", { name: "Good, 15d", exact: true }).click();
  await expect(page.getByRole("button", { name: "Try again", exact: true })).toBeVisible();
  const original = structuredClone(state.answers[0]!); let online = false, checks = 0;
  await page.route("**/api/me", route => { checks++; return online ? route.fallback() : route.abort("failed"); });
  await page.evaluate(() => document.dispatchEvent(new Event("visibilitychange")));
  const checking = page.getByRole("region", { name: "Checking account" });
  await expect(checking.getByText("Your account could not be checked. Check your connection and try again.", { exact: true })).toBeVisible();
  await expect(page.locator("iframe")).toHaveCount(0); expect(state.answers).toEqual([original]);
  await checking.getByRole("button", { name: "Try again", exact: true }).click();
  await expect.poll(() => checks).toBe(2); await expect(checking.getByRole("button", { name: "Try again", exact: true })).toBeVisible();
  expect(state.answers).toEqual([original]); online = true;
  await checking.getByRole("button", { name: "Try again", exact: true }).click();
  await expect(question(page, "2")).toBeVisible(); expect(state.answers).toEqual([original]);
  state.answerError = false; await page.getByRole("button", { name: "Try again", exact: true }).click();
  await expect(page.getByRole("button", { name: "Undo", exact: true })).toBeEnabled();
  expect(state.answers).toEqual([original, original]); expect(state.studied.answers).toBe(1);
});

for (const name of ["card-info", "detail", "refresh"] as const) for (const code of ["collection_busy", "service_unavailable"] as const) test(`cancelled busy deletion cannot be retried by a failed ${name} read (${code})`, async ({ page, baseURL }) => {
  const state = await fixture(page, baseURL!); await start(page);
  const actions: object[] = [], reads: object[] = []; let blocked = true;
  await page.route("**/api/me/study/action", route => {
    actions.push(route.request().postDataJSON());
    return route.fulfill({ status: 409, contentType: "application/json", body: JSON.stringify({ error: { code: "collection_busy" } }) });
  });
  await page.getByRole("button", { name: "More", exact: true }).click(); await page.getByRole("menuitem", { name: "Delete note", exact: true }).click();
  await page.getByRole("dialog", { name: /Delete/ }).getByRole("button", { name: "Delete note", exact: true }).click();
  const busy = page.getByRole("dialog", { name: "The collection is busy" }); await expect(busy).toBeVisible();
  await busy.getByRole("button", { name: "Cancel", exact: true }).click(); expect(actions).toHaveLength(1);
  await page.route(`**/api/me/${name === "detail" ? "browse" : "study"}/${name}`, route => {
    reads.push(route.request().postDataJSON());
    return blocked ? route.fulfill({ status: 503, contentType: "application/json", body: JSON.stringify({ error: { code } }) }) : route.fallback();
  });
  if (name === "card-info") {
    await page.getByRole("button", { name: "More", exact: true }).click(); await page.getByRole("menuitem", { name: "Card info I", exact: true }).click();
  } else if (name === "detail") await page.getByRole("button", { name: "Edit note", exact: true }).click();
  else await page.evaluate(() => document.dispatchEvent(new Event("visibilitychange")));
  const retry = code === "collection_busy" ? busy.getByRole("button", { name: "Try again", exact: true }) : name === "card-info" ? page.getByRole("dialog", { name: "Card info", exact: true }).getByRole("button", { name: "Try again", exact: true }) : page.getByRole("button", { name: "Try again", exact: true });
  await expect(retry).toBeVisible(); expect(reads).toHaveLength(1); blocked = false; await retry.click();
  if (name === "card-info") await expect(page.getByRole("dialog", { name: "Card info", exact: true }).getByText("Basic", { exact: true })).toBeVisible();
  else if (name === "detail") await expect(page.getByRole("textbox", { name: "Front", exact: true })).toHaveValue("Synthetic front");
  else await expect(page.getByRole("button", { name: "Show answer", exact: true })).toBeEnabled();
  expect(actions).toHaveLength(1); expect(state.requests.filter(item => item.name === "action")).toHaveLength(0);
  expect(reads).toHaveLength(2); expect(reads[1]).toEqual(reads[0]);
});

test("cancelling an ambiguous deletion keeps its original action ID and successful retry clears it", async ({ page, baseURL }) => {
  const state = await fixture(page, baseURL!); state.actionError = true; await start(page);
  await page.getByRole("button", { name: "More", exact: true }).click(); await page.getByRole("menuitem", { name: "Delete note", exact: true }).click();
  const deletion = page.getByRole("dialog", { name: /Delete/ }); await deletion.getByRole("button", { name: "Delete note", exact: true }).click();
  await expect(deletion.getByRole("alert")).toBeVisible(); await deletion.getByRole("button", { name: "Cancel", exact: true }).click();
  await expect(page.getByText("The previous action may already have been saved. Try again to confirm it.", { exact: true })).toBeVisible();
  const original = structuredClone(state.requests.filter(item => item.name === "action")[0]!.body);
  state.actionError = false; await page.getByRole("button", { name: "Try again", exact: true }).click();
  await expect(question(page, "2")).toBeVisible();
  expect(state.requests.filter(item => item.name === "action").map(item => item.body)).toEqual([original, original]);
  await expect(page.getByRole("button", { name: "Try again", exact: true })).toHaveCount(0);
  let blocked = true;
  await page.route("**/api/me/study/card-info", route => blocked ? route.fulfill({ status: 409, contentType: "application/json", body: JSON.stringify({ error: { code: "collection_busy" } }) }) : route.fallback());
  await page.getByRole("button", { name: "More", exact: true }).click(); await page.getByRole("menuitem", { name: "Card info I", exact: true }).click();
  const busy = page.getByRole("dialog", { name: "The collection is busy" }); await expect(busy).toBeVisible(); blocked = false;
  await busy.getByRole("button", { name: "Try again", exact: true }).click();
  await expect(page.getByRole("dialog", { name: "Card info", exact: true }).getByText("Basic", { exact: true })).toBeVisible();
  expect(state.requests.filter(item => item.name === "action").map(item => item.body)).toEqual([original, original]);
});

for (const kind of ["delete", "due", "forget", "flag", "menu"] as const) for (const change of ["target", "revision"] as const) test(`${kind} captures its target and closes with an explanation after a refresh changes its ${change}`, async ({ page, baseURL }) => {
  const state = await fixture(page, baseURL!); await start(page);
  if (kind === "delete" || kind === "menu") {
    await page.getByRole("button", { name: "More", exact: true }).click();
    if (kind === "delete") await page.getByRole("menuitem", { name: "Delete note", exact: true }).click();
  } else {
    await page.getByRole("region", { name: "Question", exact: true }).focus();
    await page.keyboard.press(kind === "due" ? "d" : kind === "forget" ? "g" : "f");
  }
  if (kind === "flag") await expect(page.getByText("Choose a flag, 0 to 7", { exact: true })).toBeAttached();
  else if (kind === "menu") await expect(page.getByRole("menu", { name: "More", exact: true })).toBeVisible();
  else await expect(page.getByRole("dialog")).toBeVisible();
  state.head = change === "target" ? head([card("2"), card("3")]) : head([{ ...card("1"), note_revision: "revision-two" }, card("2")]);
  await page.evaluate(() => document.dispatchEvent(new Event("visibilitychange")));
  await expect(page.getByText("This card changed on another device. The action was closed. Open it again to use the current card.", { exact: true })).toBeVisible();
  await expect(page.getByRole("dialog")).toHaveCount(0); await expect(page.getByRole("menu", { name: "More", exact: true })).toHaveCount(0);
  expect(state.requests.filter(item => item.name === "action")).toHaveLength(0);
  const target = structuredClone(state.head.cards[0]!);
  await page.getByRole("region", { name: "Question", exact: true }).focus();
  if (kind === "delete" || kind === "menu") {
    await page.getByRole("button", { name: "More", exact: true }).click();
    await page.getByRole("menuitem", { name: kind === "delete" ? "Delete note" : "Mark note *", exact: true }).click();
    if (kind === "delete") await page.getByRole("dialog", { name: /Delete/ }).getByRole("button", { name: "Delete note", exact: true }).click();
  } else if (kind === "due") {
    await page.keyboard.press("d"); const due = page.getByRole("dialog", { name: "Set due date", exact: true });
    await due.getByLabel("Days from today").fill("3"); await due.getByRole("button", { name: "Set due date", exact: true }).click();
  } else if (kind === "forget") {
    await page.keyboard.press("g"); await page.getByRole("dialog", { name: "Forget this card?", exact: true }).getByRole("button", { name: "Forget card", exact: true }).click();
  } else {
    // A digit alone must not finish the stale two-key flag command.
    await page.keyboard.press("3"); expect(state.requests.filter(item => item.name === "action")).toHaveLength(0);
    await page.keyboard.press("f"); await page.keyboard.press("3");
  }
  await expect.poll(() => state.requests.filter(item => item.name === "action").length).toBe(1);
  const value = state.requests.find(item => item.name === "action")!.body.action as Action;
  if (kind === "delete") expect(value).toEqual({ kind: "delete_note", note_id: target.note_id, note_revision: target.note_revision, note_card_count: target.note_card_count });
  else if (kind === "menu") expect(value).toEqual({ kind: "mark", note_id: target.note_id, marked: true });
  else expect(value).toMatchObject({ kind: kind === "due" ? "set_due" : kind, card_id: target.card_id });
});

test("a refresh changing the current card preserves the dirty editor and its original note binding", async ({ page, baseURL }) => {
  const state = await fixture(page, baseURL!); await start(page); await page.getByRole("button", { name: "Edit note", exact: true }).click();
  const front = page.getByRole("textbox", { name: "Front", exact: true }); await front.fill("Unsaved synthetic draft");
  state.head = head([card("2"), card("3")]);
  await page.evaluate(() => document.dispatchEvent(new Event("visibilitychange")));
  await expect(front).toHaveValue("Unsaved synthetic draft"); await expect(question(page, "2")).toBeVisible();
  await page.getByRole("button", { name: "Cancel", exact: true }).click();
  const discard = page.getByRole("dialog", { name: "Discard your changes?" }); await expect(discard).toBeVisible();
  await discard.getByRole("button", { name: "Keep editing", exact: true }).click(); await expect(front).toHaveValue("Unsaved synthetic draft");
  expect(state.requests.filter(item => item.name === "edit")).toHaveLength(0);
  expect(state.requests.filter(item => item.name === "detail").map(item => item.body)).toEqual([{ card_id: "1" }]);
});

test("a busy refresh after saving a note retries the read without sending the edit again", async ({ page, baseURL }) => {
  const state = await fixture(page, baseURL!); await start(page); await page.getByRole("button", { name: "Edit note", exact: true }).click();
  await page.getByRole("textbox", { name: "Front", exact: true }).fill("Saved synthetic draft");
  const reads: object[] = []; let blocked = true;
  await page.route("**/api/me/study/refresh", route => {
    reads.push(route.request().postDataJSON());
    return blocked ? route.fulfill({ status: 409, contentType: "application/json", body: JSON.stringify({ error: { code: "collection_busy" } }) }) : route.fallback();
  });
  await page.getByRole("button", { name: "Save changes", exact: true }).click();
  const busy = page.getByRole("dialog", { name: "The collection is busy" }); await expect(busy).toBeVisible();
  expect(state.requests.filter(item => item.name === "edit")).toHaveLength(1); blocked = false;
  await busy.getByRole("button", { name: "Try again", exact: true }).click();
  await expect(page.getByRole("textbox", { name: "Front", exact: true })).toHaveCount(0);
  await expect(page.frameLocator("iframe").getByText("Saved synthetic draft", { exact: true })).toBeVisible();
  expect(state.requests.filter(item => item.name === "edit")).toHaveLength(1);
  expect(reads).toHaveLength(2); expect(reads[1]).toEqual(reads[0]);
});

test("a busy resume after a committed action retries only that resume", async ({ page, baseURL }) => {
  const state = await fixture(page, baseURL!); await start(page);
  const actions: object[] = [], reads: object[] = []; let blocked = true;
  await page.route("**/api/me/study/action", route => {
    actions.push(route.request().postDataJSON()); state.head = head([card("2"), card("3")]);
    return route.fulfill({ contentType: "application/json", body: JSON.stringify({ data: { head: null } }) });
  });
  await page.route("**/api/me/study/resume", route => {
    reads.push(route.request().postDataJSON());
    return blocked ? route.fulfill({ status: 409, contentType: "application/json", body: JSON.stringify({ error: { code: "collection_busy" } }) }) : route.fallback();
  });
  await page.getByRole("button", { name: "More", exact: true }).click(); await page.getByRole("menuitem", { name: "Delete note", exact: true }).click();
  await page.getByRole("dialog", { name: /Delete/ }).getByRole("button", { name: "Delete note", exact: true }).click();
  const busy = page.getByRole("dialog", { name: "The collection is busy" }); await expect(busy).toBeVisible(); blocked = false;
  await busy.getByRole("button", { name: "Try again", exact: true }).click();
  await expect(question(page, "2")).toBeVisible(); expect(actions).toHaveLength(1);
  expect(reads).toHaveLength(2); expect(reads[1]).toEqual(reads[0]);
});

for (const committed of [false, true]) for (const recovery of ["Try again", "Go back to that card"] as const) test(`visibility refresh preserves a pending grade's original offer (committed=${committed}, recovery=${recovery})`, async ({ page, baseURL }) => {
  const state = await fixture(page, baseURL!); await start(page); await reveal(page);
  state.answerError = !committed; state.responseLost = committed;
  await page.getByRole("button", { name: "Good, 15d", exact: true }).click();
  await expect(question(page, "2")).toBeVisible();
  const retry = page.getByRole("button", { name: "Try again", exact: true }); await expect(retry).toBeVisible();
  expect(state.answers).toHaveLength(1); const original = structuredClone(state.answers[0]!);
  await page.evaluate(() => document.dispatchEvent(new Event("visibilitychange")));
  await expect(retry).toBeVisible();
  const before = state.requests.length;
  state.answerError = false; await page.getByRole("button", { name: recovery, exact: true }).click();
  if (!committed && recovery === "Go back to that card") {
    await expect(question(page, original.card_id)).toBeVisible();
    await expect(page.frameLocator("iframe").getByText(`Answer ${original.card_id}`, { exact: true })).toBeVisible();
    await expect(retry).toBeVisible();
    await expect(page.getByRole("button", { name: "Good, 15d", exact: true })).toBeDisabled();
    expect(state.requests.slice(before).map(item => item.name)).toEqual(["refresh"]);
    expect(state.requests[before]!.body.shown_card_id).toBe(original.card_id);
    expect(state.answers).toEqual([original]); expect(state.studied.answers).toBe(0);
    await retry.click();
  }
  await expect(retry).toHaveCount(0);
  expect(state.requests.slice(before).map(item => item.name)).toEqual(recovery === "Try again" ? ["answer"] : ["refresh", "answer"]);
  if (recovery === "Go back to that card") expect(state.requests[before]!.body.shown_card_id).toBe(original.card_id);
  expect(state.requests.at(-1)!.body).toEqual(original);
  expect(state.requests.at(-1)!.body.card_id).toBe(original.card_id);
  expect(state.answers).toEqual([original, original]); expect(state.studied.answers).toBe(1);
  await expect(page.getByRole("button", { name: "Undo", exact: true })).toBeEnabled();
});

test("a committed answer with a vanished scope returns to Study after receipt reconciliation", async ({ page, baseURL }) => {
  const state = await fixture(page, baseURL!); await start(page); await reveal(page);
  state.responseLost = true;
  await page.getByRole("button", { name: "Good, 15d", exact: true }).click();
  const retry = page.getByRole("button", { name: "Try again", exact: true }); await expect(retry).toBeVisible();
  const original = structuredClone(state.answers[0]!);
  state.receipts.set(original.answer_id, { ...state.receipts.get(original.answer_id), head: null });
  state.resumeError = "not_found";
  await retry.click(); await expect(page).toHaveURL(/\/study$/);
  await expect(page.getByText("This study session is no longer available. Choose what to study.", { exact: true })).toBeVisible();
  await expect(page.locator("iframe")).toHaveCount(0);
  expect(state.answers).toEqual([original, original]); expect(state.studied.answers).toBe(1);
  expect(state.requests.filter(item => item.name === "start")).toHaveLength(1);
  expect(state.requests.filter(item => item.name === "end")).toHaveLength(0);
  expect(state.requests.filter(item => item.name === "resume")).toHaveLength(1);
});

for (const committed of [false, true]) for (const refreshError of ["session_gone", "not_found", "service_unavailable"]) test(`explicit pending grade retry bypasses ${refreshError} reads after identity verification (committed=${committed})`, async ({ page, baseURL }) => {
  const state = await fixture(page, baseURL!); await start(page); await reveal(page);
  state.answerError = !committed; state.responseLost = committed;
  await page.getByRole("button", { name: "Good, 15d", exact: true }).click();
  const retry = page.getByRole("button", { name: "Try again", exact: true }); await expect(retry).toBeVisible();
  const original = structuredClone(state.answers[0]!), before = state.requests.length;
  state.refreshError = refreshError; state.resumeError = refreshError;
  const held = gate(); let checks = 0;
  await page.route("**/api/me", async route => { checks++; await held.promise; await route.fallback(); });
  await page.evaluate(() => document.dispatchEvent(new Event("visibilitychange")));
  await expect(page.getByRole("region", { name: "Checking account" })).toBeVisible();
  await expect.poll(() => checks).toBe(1); await expect(retry).toHaveCount(0);
  expect(state.answers).toEqual([original]); expect(state.requests.slice(before)).toEqual([]);
  held.release(); await expect(retry).toBeVisible();
  expect(state.answers).toEqual([original]); expect(state.requests.slice(before)).toEqual([]);
  state.answerError = false; await retry.click();
  await expect(page.getByRole("button", { name: "Undo", exact: true })).toBeEnabled(); await expect(retry).toHaveCount(0);
  expect(state.requests.slice(before).map(item => item.name)).toEqual(["answer"]);
  expect(state.answers).toEqual([original, original]); expect(state.studied.answers).toBe(1);
});

test("a pending receipt is reconciled before a vanished scope is read after tab return", async ({ page, baseURL }) => {
  const state = await fixture(page, baseURL!); await start(page); await reveal(page); state.responseLost = true;
  await page.getByRole("button", { name: "Good, 15d", exact: true }).click();
  const retry = page.getByRole("button", { name: "Try again", exact: true }); await expect(retry).toBeVisible();
  const original = structuredClone(state.answers[0]!);
  state.receipts.set(original.answer_id, { ...state.receipts.get(original.answer_id), head: null });
  state.refreshError = "session_gone"; state.resumeError = "not_found";
  await page.evaluate(() => document.dispatchEvent(new Event("visibilitychange")));
  await expect(retry).toBeVisible(); expect(state.answers).toEqual([original]);
  const before = state.requests.length; await retry.click();
  await expect(page).toHaveURL(/\/study$/);
  await expect(page.getByText("This study session is no longer available. Choose what to study.", { exact: true })).toBeVisible();
  expect(state.requests.slice(before).filter(item => ["answer", "refresh", "resume"].includes(item.name)).map(item => item.name)).toEqual(["answer", "resume"]);
  expect(state.answers).toEqual([original, original]); expect(state.studied.answers).toBe(1);
  expect(state.requests.filter(item => item.name === "start")).toHaveLength(1);
});

for (const recovery of ["Refresh", "Dismiss", "Refresh then Dismiss"]) test(`an ambiguous action retains one explicit retry after ${recovery}`, async ({ page, baseURL }) => {
  const state = await fixture(page, baseURL!); await start(page);
  const actions: Record<string, unknown>[] = [];
  await page.route("**/api/me/study/action", route => {
    actions.push(route.request().postDataJSON());
    if (actions.length === 1) { state.head = head([card("2"), card("3")]); return route.abort("failed"); }
    return route.fulfill({ contentType: "application/json", body: JSON.stringify({ data: { head: state.head } }) });
  });
  await page.getByRole("button", { name: "More", exact: true }).click();
  await page.getByRole("menuitem", { name: "Suspend card @", exact: true }).click();
  const retry = page.getByRole("button", { name: "Try again", exact: true }); await expect(retry).toBeVisible();
  const original = structuredClone(actions[0]!); expect(original.action).toEqual({ kind: "suspend_card", card_id: "1" });
  if (recovery.includes("Refresh")) {
    await page.getByRole("button", { name: "Refresh", exact: true }).click(); await expect(question(page, "2")).toBeVisible();
    await expect(page.getByRole("button", { name: "Refresh", exact: true })).toHaveCount(0);
  }
  if (recovery.includes("Dismiss")) await page.getByRole("button", { name: "Dismiss", exact: true }).click();
  await expect(retry).toHaveCount(1); await expect(retry).toBeVisible(); expect(actions).toEqual([original]);
  await page.getByRole("button", { name: "Show answer", exact: true }).click();
  await expect(page.getByRole("button", { name: "Good, 15d", exact: true })).toBeDisabled(); expect(state.answers).toHaveLength(0);
  await retry.click(); await expect(retry).toHaveCount(0); await expect(question(page, "2")).toBeVisible();
  expect(actions).toEqual([original, original]);
  await reveal(page); await expect(page.getByRole("button", { name: "Good, 15d", exact: true })).toBeEnabled();
});

for (const code of ["collection_busy", "service_unavailable"]) test(`a ${code} read retry stays separate from a cancelled ambiguous deletion`, async ({ page, baseURL }) => {
  const state = await fixture(page, baseURL!); state.actionError = true; await start(page);
  await page.getByRole("button", { name: "More", exact: true }).click(); await page.getByRole("menuitem", { name: "Delete note", exact: true }).click();
  const deletion = page.getByRole("dialog", { name: /Delete/ }); await deletion.getByRole("button", { name: "Delete note", exact: true }).click();
  await expect(deletion.getByRole("alert")).toBeVisible(); await deletion.getByRole("button", { name: "Cancel", exact: true }).click();
  const original = structuredClone(state.requests.find(item => item.name === "action")!.body);
  const reads: object[] = []; let blocked = true;
  await page.route("**/api/me/study/card-info", route => {
    reads.push(route.request().postDataJSON());
    return blocked ? route.fulfill({ status: 503, contentType: "application/json", body: JSON.stringify({ error: { code } }) }) : route.fallback();
  });
  await page.getByRole("button", { name: "More", exact: true }).click(); await page.getByRole("menuitem", { name: "Card info I", exact: true }).click();
  const dialog = page.getByRole("dialog", { name: code === "collection_busy" ? "The collection is busy" : "Card info", exact: true });
  await expect(dialog.getByRole("button", { name: "Try again", exact: true })).toBeVisible(); blocked = false;
  await dialog.getByRole("button", { name: "Try again", exact: true }).click();
  const info = page.getByRole("dialog", { name: "Card info", exact: true }); await expect(info.getByText("Basic", { exact: true })).toBeVisible();
  expect(reads).toHaveLength(2); expect(reads[1]).toEqual(reads[0]);
  expect(state.requests.filter(item => item.name === "action").map(item => item.body)).toEqual([original]);
  await info.getByRole("button", { name: "Close", exact: true }).click();
  const retry = page.getByRole("button", { name: "Try again", exact: true }); await expect(retry).toHaveCount(1);
  state.actionError = false; await retry.click(); await expect(question(page, "2")).toBeVisible(); await expect(retry).toHaveCount(0);
  expect(state.requests.filter(item => item.name === "action").map(item => item.body)).toEqual([original, original]);
});

test("the overview states today's work in one line of ordinary text", async ({ page, baseURL }) => {
  await fixture(page, baseURL!); await page.goto("/study");
  const summary = page.getByText("6 cards in 1 deck · about 3 min", { exact: true });
  await expect(summary).toBeVisible(); expect(await summary.evaluate(node => getComputedStyle(node).fontSize)).toBe("16px");
  await expect(page.getByRole("button", { name: "Study", exact: true })).toHaveCount(1);
});
test("a card with its own play button gets no second one, and the menu pauses", async ({ page, baseURL }) => {
  const state = await fixture(page, baseURL!), value = audible("1");
  value.question_html += '<a class="replay-button" href=# data-side="question" data-audio-index="0" aria-label="Play audio">Play</a>';
  state.head = head([value]); await mockAudio(page); await start(page);
  await expect.poll(() => page.evaluate(() => window.__studyAudio.played)).toEqual(["q1-first"]);
  await expect(page.frameLocator("iframe").getByLabel("Play audio")).toBeVisible();
  await expect(page.getByRole("button", { name: "Play audio", exact: true })).toHaveCount(0);
  await page.getByRole("button", { name: "More", exact: true }).click();
  await page.getByRole("menuitem", { name: "Pause audio 5", exact: true }).click();
  expect(await page.evaluate(() => window.__studyAudio.players[0]!.paused)).toBe(true);
  await page.getByRole("button", { name: "More", exact: true }).click();
  await expect(page.getByRole("menuitem", { name: "Replay audio R", exact: true })).toBeEnabled();
  await expect(page.getByRole("menuitem", { name: /^Pause audio/ })).toHaveCount(0);
});
test("a playing clip can be paused from the menu while an answer is saved", async ({ page, baseURL }) => {
  const state = await fixture(page, baseURL!), held = gate(); state.settings.interrupt_audio = false; state.answerGate = held.promise;
  state.head = head([audible("1"), card("2")]); await mockAudio(page); await start(page);
  await expect.poll(() => page.evaluate(() => window.__studyAudio.played)).toEqual(["q1-first"]);
  await reveal(page); await page.getByRole("button", { name: "Good, 15d", exact: true }).click();
  await expect(question(page, "2")).toBeVisible();
  const more = page.getByRole("button", { name: "More", exact: true }); await more.click();
  for (const name of [/^Edit note/, /^Bury card/, /^Delete note/]) await expect(page.getByRole("menuitem", { name })).toBeDisabled();
  await expect(page.getByRole("menuitemradio", { name: "Flag 1", exact: true })).toBeDisabled();
  await page.getByRole("menuitem", { name: "Pause audio 5", exact: true }).click();
  expect(await page.evaluate(() => window.__studyAudio.players[0]!.paused)).toBe(true);
  await expect(more).toBeDisabled(); held.release();
  await expect(more).toBeEnabled(); await expect(page.getByRole("menu", { name: "More", exact: true })).toHaveCount(0);
});
test("a menu opened while an answer is saved closes with the reply", async ({ page, baseURL }) => {
  const state = await fixture(page, baseURL!), held = gate(); state.settings.interrupt_audio = false; state.answerGate = held.promise;
  state.head = head([audible("1"), card("2")]); await mockAudio(page); await start(page);
  await expect.poll(() => page.evaluate(() => window.__studyAudio.played)).toEqual(["q1-first"]);
  await reveal(page); await page.getByRole("button", { name: "Good, 15d", exact: true }).click(); await expect(question(page, "2")).toBeVisible();
  await page.getByRole("button", { name: "More", exact: true }).click(); const menu = page.getByRole("menu", { name: "More", exact: true });
  await expect(menu).toBeVisible(); held.release(); await expect(menu).toHaveCount(0);
});
for (const choice of ["stay", "pause", "end"] as const) test(`a reply with another card gives no false change notice after the menu (${choice})`, async ({ page, baseURL }) => {
  const state = await fixture(page, baseURL!), held = gate(); state.settings.interrupt_audio = false; state.answerGate = held.promise;
  const value = audible("1"); value.predicted_next = { again: null, hard: null, good: null, easy: null };
  state.head = head([value, card("2")]); await mockAudio(page); await start(page);
  await expect.poll(() => page.evaluate(() => window.__studyAudio.played)).toEqual(["q1-first"]);
  await reveal(page); await page.getByRole("button", { name: "Good, 15d", exact: true }).click();
  await page.getByRole("button", { name: "More", exact: true }).click(); const menu = page.getByRole("menu", { name: "More", exact: true });
  await expect(menu).toBeVisible();
  if (choice === "pause") await page.getByRole("menuitem", { name: "Pause audio 5", exact: true }).click();
  // The queued answer clips end too, until nothing plays.
  if (choice === "end") await expect.poll(async () => { await page.evaluate(() => window.__studyAudio.players.at(-1)!.end()); return menu.count(); }).toBe(0);
  if (choice !== "stay") await expect(menu).toHaveCount(0);
  held.release(); await expect(question(page, "2")).toBeVisible(); await expect(menu).toHaveCount(0);
  await expect(page.getByText("This card changed on another device.", { exact: false })).toHaveCount(0);
});
test("blocked autoplay offers a play button when the card's are hidden", async ({ page, baseURL }) => {
  const state = await fixture(page, baseURL!); state.settings.show_play_buttons = false; state.head = head([audible("1")]);
  await mockAudio(page);
  await page.addInitScript(() => {
    if (window !== window.top) return;
    const play = window.Audio.prototype.play; let blocked = true;
    window.Audio.prototype.play = function () { if (blocked) { blocked = false; return Promise.reject(new DOMException("Synthetic", "NotAllowedError")); } return play.call(this); };
  });
  await start(page);
  const button = page.getByRole("button", { name: "Play audio", exact: true }); await expect(button).toBeVisible();
  await button.click(); await expect.poll(() => page.evaluate(() => window.__studyAudio.played)).toEqual(["q1-first"]);
  await expect(button).toHaveCount(0);
});
test("a card reduced to its text keeps a play button outside it", async ({ page, baseURL }) => {
  const state = await fixture(page, baseURL!), value = audible("1"); value.audio.autoplay = false;
  value.question_html += '<a class="replay-button" href=# data-side="question" data-audio-index="0" aria-label="Play audio">Play</a>';
  state.head = head([value]); await mockAudio(page);
  await page.addInitScript(() => {
    if (window !== window.top) return;
    // Break the first two documents; the third shows the card's text.
    const Channel = window.MessageChannel; let broken = 0;
    window.MessageChannel = class extends Channel {
      constructor() {
        super(); const port = this.port1;
        port.addEventListener("message", event => {
          if (event.data?.m === "ready" && broken < 2) { broken++; event.stopImmediatePropagation(); port.dispatchEvent(new MessageEvent("messageerror")); }
        });
      }
    };
  });
  await page.goto("/study"); await page.getByRole("button", { name: "Study", exact: true }).click();
  await expect(page.getByText("This card could not be displayed normally. Showing its text.", { exact: true })).toBeVisible();
  await page.getByRole("button", { name: "Play audio", exact: true }).click();
  await expect.poll(() => page.evaluate(() => window.__studyAudio.played)).toEqual(["q1-first"]);
  // The identity check on return starts the frame over, which now works.
  await page.evaluate(() => document.dispatchEvent(new Event("visibilitychange")));
  await expect(page.frameLocator("iframe").getByLabel("Play audio")).toBeVisible();
  await expect(page.getByRole("button", { name: "Play audio", exact: true })).toHaveCount(0);
});
test("card audio really plays under the page policy", async ({ page, baseURL }) => {
  const state = await fixture(page, baseURL!); state.head = head([audible("1"), card("2")]);
  // 0.2 s of silence: 8 kHz, mono, 8 bit.
  const wav = Buffer.alloc(44 + 1600, 128);
  wav.write("RIFF", 0); wav.writeUInt32LE(36 + 1600, 4); wav.write("WAVEfmt ", 8); wav.writeUInt32LE(16, 16); wav.writeUInt16LE(1, 20); wav.writeUInt16LE(1, 22);
  wav.writeUInt32LE(8000, 24); wav.writeUInt32LE(8000, 28); wav.writeUInt16LE(1, 32); wav.writeUInt16LE(8, 34); wav.write("data", 36); wav.writeUInt32LE(1600, 40);
  await page.route("**/api/me/study/media", route => route.fulfill({ contentType: "audio/wav", body: wav }));
  await page.addInitScript(() => {
    if (window !== window.top) return;
    const Native = window.Audio, ended = (window as unknown as { __ended: string[] }).__ended = [];
    window.Audio = class extends Native { constructor(source?: string) { super(source); this.addEventListener("ended", () => (ended as string[]).push("ended")); } };
  });
  await start(page);
  await expect.poll(() => page.evaluate(() => (window as unknown as { __ended: string[] }).__ended.length)).toBe(2);
});
test("an action on an expired session leaves grading available after recovery", async ({ page, baseURL }) => {
  const state = await fixture(page, baseURL!); await start(page); state.actionGone = true;
  await page.getByRole("button", { name: "More", exact: true }).click(); await page.getByRole("menuitem", { name: /^Mark note/ }).click();
  await expect.poll(() => state.requests.filter(item => item.name === "resume").length).toBeGreaterThan(0);
  await expect(question(page)).toBeVisible(); await reveal(page);
  await expect(page.getByRole("button", { name: "Good, 15d", exact: true })).toBeEnabled();
  await page.getByRole("button", { name: "Good, 15d", exact: true }).click(); await expect.poll(() => state.answers.length).toBe(1);
  expect(state.answers[0]!.session_id).toBe("session-two");
});
for (const endError of ["lost", "session_gone"] as const) test(`leaving an unanswered review works when ending it fails (${endError})`, async ({ page, baseURL }) => {
  const state = await fixture(page, baseURL!); await start(page); state.endError = endError;
  await page.getByRole("button", { name: /Decks/ }).first().click();
  await expect(page).toHaveURL(/\/study$/); await expect(page.getByRole("heading", { name: "Study", exact: true })).toBeVisible();
});
test("the learn ahead limit saves the finished number once", async ({ page, baseURL }) => {
  const state = await fixture(page, baseURL!); await page.goto("/study/settings");
  const field = page.getByLabel("Learn ahead limit, in minutes", { exact: false }); await expect(field).toHaveValue("20");
  await field.fill(""); await field.pressSequentially("120", { delay: 500 }); expect(state.syncedWrites).toHaveLength(0);
  await field.press("Enter"); await expect.poll(() => state.syncedWrites.length).toBe(1);
  expect((state.syncedWrites[0] as { changes: unknown }).changes).toEqual({ learn_ahead_minutes: 120 });
});
test("cancelling a busy reload returns to Study", async ({ page, baseURL }) => {
  const state = await fixture(page, baseURL!); state.resumeError = "collection_busy"; await page.goto("/study/session");
  await page.getByRole("dialog", { name: "The collection is busy" }).getByRole("button", { name: "Cancel" }).click();
  await expect(page).toHaveURL(/\/study$/); await expect(page.getByRole("button", { name: "Study", exact: true })).toBeVisible();
});
