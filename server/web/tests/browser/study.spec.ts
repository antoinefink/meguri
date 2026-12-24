// SPDX-License-Identifier: MIT
// Synthetic browser UI fixtures only. W14 backend authority, receipt durability,
// scheduler parity and hostile-frame isolation are separate integration checks.
import { test, expect } from "@playwright/test";
import type { Page, TestInfo } from "@playwright/test";
import type { Action, AnswerRequest, Head, Overview, Started, StudyCard, SyncedSettings } from "../../src/study-types";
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
async function fixture(page: Page, origin: string) {
  const state = {
    account: "synthetic-study-a", enabled: true, signedIn: true, session: "session-one", generation: "generation-one", head: head([card("1"), card("2"), card("3")]),
    studied: { cards: 0, answers: 0, milliseconds: 0 }, settings: { ...settings }, requests: [] as { name: string; body: Record<string, unknown> }[], answers: [] as AnswerRequest[],
    answerGate: null as Promise<void> | null, answerError: false, responseLost: false, changed: false, notCurrent: false, leech: false, limit: false, empty: false, nothing: false,
    startError: "", prepareError: "", refreshError: "", editConflict: false, actionError: false, customNone: false, revision: "revision-one", title: "Synthetic front", fields: { Front: "Synthetic front", Back: "Synthetic back" },
    history: [] as Head[], receipts: new Map<string, object>(), actionReceipts: new Map<string, Head>(), syncedWrites: [] as object[], deckActions: [] as object[],
  };
  const overview = (): Overview => ({ generation: state.generation, server_now: now,
    decks: state.empty ? [] : [{ deck_id: "10", name: "Languages", filtered: false, counts: state.nothing ? { new: 0, learning: 0, review: 0 } : { new: 2, learning: 1, review: 3 }, total_cards: 24, suspended: 2, buried: 3,
      children: [{ deck_id: "11", name: "Languages::Words", filtered: false, counts: { new: 1, learning: 0, review: 2 }, total_cards: 12, suspended: 1, buried: 1, children: [] }] },
      { deck_id: "20", name: "Temporary", filtered: true, counts: { new: 0, learning: 0, review: 0 }, total_cards: 0, suspended: 0, buried: 0, children: [] }],
    waiting: state.nothing ? { new: 0, learning: 0, review: 0 } : { new: 2, learning: 1, review: 3 }, estimated_seconds: 180, next_learning_at: null, next_day_at: now + 57600000,
    studied_today: { cards: 12, milliseconds: 240000 }, activity: [{ day: 0, new: 2, learning: 4, review: 6 }, { day: -1, new: 1, learning: 0, review: 17 }] });
  const started = (): Started => ({ session_id: state.session, generation: state.generation, head: structuredClone(state.head), resumed: true, studied: { ...state.studied }, time_limit_seconds: 1200 });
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
      if (name === "detail") return reply({ account_id: state.account, card: { card_id: "1", note_id: "101", title: state.title, field: null, excerpt: [], deck: "Languages", template: "Forward" }, note: { note_id: "101", note_type_id: "1000", fields: state.fields, tags: ["synthetic"], revision: state.revision }, field_names: ["Front", "Back"], sibling_ids: ["1", "4"], confirmation: "delete-one" });
      if (name === "edit") { if (state.editConflict) return error("note_conflict"); expect(body.session_id).toBe(state.session); expect(body.revision).toBe(state.revision); Object.assign(state.fields, body.fields); state.revision = "revision-two"; state.head.cards[0] = { ...state.head.cards[0]!, note_revision: state.revision, render_key: "edited-render", question_html: `<p>${state.fields.Front}</p>` }; return reply({ account_id: state.account, note_id: "101", revision: state.revision }); }
    }
    if (name === "overview") return reply(overview());
    if (name === "prepare") { expect(body).toEqual({ generation: state.generation }); return state.prepareError ? error(state.prepareError, 503) : reply(null); }
    if (name === "start") return state.startError ? error(state.startError) : reply(started());
    if (name === "settings") { Object.assign(state.settings, body.changes); if (Object.keys(body.changes as object).length) state.syncedWrites.push(body); return reply(state.settings); }
    if (name === "refresh") { expect(body.minutes_west).toEqual(expect.any(Number)); return state.refreshError ? error(state.refreshError) : reply({ head: state.head, shown: "unchanged", day_changed: false, last_answer_id: state.answers.at(-1)?.answer_id ?? null }); }
    if (name === "answer") {
      const answer = body as unknown as AnswerRequest; state.answers.push(structuredClone(answer));
      await state.answerGate;
      if (!state.signedIn) return error("authentication_failed", 401);
      if (state.answerError) return route.abort("failed");
      const saved = state.receipts.get(answer.answer_id); if (saved) return reply(saved);
      expect(answer.render_key).toBe(`render-${answer.card_id}`); expect(answer.state_token).toBe(`state-${answer.card_id}`); expect(answer.minutes_west).toEqual(expect.any(Number));
      const before = structuredClone(state.head); state.history.push(before);
      if (state.changed) { state.head.cards[0] = { ...state.head.cards[0]!, state_token: "changed-token", labels: { again: "2m", hard: "7d", good: "20d", easy: "30d" } }; return reply({ result: "changed", head: state.head }); }
      state.head = head(state.head.cards.filter(item => item.card_id !== answer.card_id));
      if (state.notCurrent) return reply({ result: "not_current", head: state.head });
      state.studied = { cards: state.studied.cards + 1, answers: state.studied.answers + 1, milliseconds: state.studied.milliseconds + answer.taken_milliseconds };
      state.head.undo = { step_id: `undo-${state.studied.answers}`, name: `answer (${answer.rating === "good" ? "Good" : answer.rating})` };
      const result = { result: "accepted", head: structuredClone(state.head), day_changed: false, time_limit_reached: state.limit, leech: state.leech ? { card_id: answer.card_id, question: `Question ${answer.card_id}`, lapses: 8, suspended: true } : null };
      state.receipts.set(answer.answer_id, result);
      if (state.responseLost) { state.responseLost = false; return route.abort("failed"); }
      return reply(result);
    }
    if (name === "action") {
      if (state.actionError) return route.abort("failed");
      const saved = state.actionReceipts.get(String(body.action_id)); if (saved) return reply({ head: saved });
      const action = body.action as Action; state.history.push(structuredClone(state.head)); const current = state.head.cards[0]!;
      if (action.kind === "flag") current.flag = action.flag;
      else if (action.kind === "mark") current.marked = action.marked;
      else if (action.kind === "delete_note") { expect(action.note_card_count).toBe(2); expect(action.note_revision).toBe(current.note_revision); state.head = head(state.head.cards.slice(1)); }
      else state.head = head(state.head.cards.slice(1));
      state.head.undo = { step_id: "undo-action", name: action.kind.replaceAll("_", " ") }; state.actionReceipts.set(String(body.action_id), structuredClone(state.head)); return reply({ head: state.head });
    }
    if (name === "undo") { const previous = state.history.pop(); if (previous) state.head = previous; state.head.redo = { step_id: "redo-one", name: "answer" }; state.studied = { cards: 0, answers: 0, milliseconds: 0 }; return reply({ head: state.head }); }
    if (name === "redo") { state.head = head([card("2"), card("3")]); state.head.undo = { step_id: "undo-again", name: "answer" }; return reply({ head: state.head }); }
    if (name === "card-info") return reply({ deck: "Languages", note_type: "Basic", card_type: "Forward", state: "review", added_at: now - 86400000, due: "Today", interval: "15d", reviews: 9, lapses: 2, history: [{ at: now - 100000, rating: "good", interval: "15d", milliseconds: 5000 }] });
    if (name === "deck-action") { state.deckActions.push(body); return reply(null); }
    if (name === "custom") { expect(body.action_id).toEqual(expect.any(String)); return reply(state.customNone ? { result: "no_cards" } : { result: "started", started: started() }); }
    if (name === "end") return reply(null);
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
async function reveal(page: Page) { await page.getByRole("button", { name: "Show answer", exact: true }).click(); await expect(page.getByRole("button", { name: "Good, 15d", exact: true })).toBeVisible(); }
for (const width of [1280, 390, 320]) {
  test(`study, deck, activity and settings at ${width}px`, async ({ page, baseURL }, info) => {
    await page.setViewportSize({ width, height: 900 }); await fixture(page, baseURL!); await page.goto("/");
    await expect(page).toHaveURL(/\/study$/); await expect(page.getByText("6 cards", { exact: true })).toBeVisible();
    const nav = page.getByRole("navigation", { name: "Account", exact: true }); await expect(nav.getByRole("link").first()).toHaveText("Study");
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
    await page.getByRole("button", { name: "Edit note", exact: true }).click(); await expect(page.getByLabel("Front", { exact: true })).toBeVisible(); await capture(page, info, `review-edit-${width}`);
    await page.getByLabel("Front", { exact: true }).fill("Unsaved synthetic text"); await page.getByRole("button", { name: "Cancel", exact: true }).click(); await expect(page.getByRole("dialog", { name: "Discard your changes?" })).toBeVisible(); await capture(page, info, `discard-${width}`); await page.getByRole("button", { name: "Discard", exact: true }).click();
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
  await page.goBack(); await expect(page.getByRole("dialog", { name: "Leave without confirming your answer?" })).toBeVisible(); await page.getByRole("button", { name: "Stay here" }).click();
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
  const state = await fixture(page, baseURL!); await start(page); await reveal(page); await page.getByRole("button", { name: "Edit note", exact: true }).click(); await page.getByLabel("Front", { exact: true }).fill("New synthetic front"); state.editConflict = true;
  await page.getByRole("button", { name: "Save changes", exact: true }).click(); await expect(page.getByRole("alert").filter({ hasText: "Your draft is still here" })).toBeVisible(); await expect(page.getByLabel("Front", { exact: true })).toHaveValue("New synthetic front"); await expect(page.getByRole("button", { name: "Save changes", exact: true })).toBeDisabled();
});
for (const sameAccount of [true, false]) test(`sign-in expiry ${sameAccount ? "retains" : "discards"} the pending grade`, async ({ page, baseURL }, info) => {
  const state = await fixture(page, baseURL!); await start(page); await reveal(page); state.signedIn = false; await page.getByRole("button", { name: "Good, 15d", exact: true }).click();
  const signIn = page.getByRole("dialog", { name: "Sign in to continue" }); await expect(signIn).toBeVisible(); await page.keyboard.press("Escape"); await expect(signIn).toBeVisible(); await capture(page, info, "state-signed-out");
  if (!sameAccount) state.account = "synthetic-study-b";
  await signIn.getByLabel("Username", { exact: true }).fill("synthetic.study"); await signIn.getByLabel("Password", { exact: true }).fill("Synthetic password only 2026"); await signIn.getByRole("button", { name: "Sign in", exact: true }).click();
  if (sameAccount) { await expect(question(page, "2")).toBeVisible(); expect(state.answers).toHaveLength(1); expect(state.studied.answers).toBe(1); }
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
test("filtered operations, custom retry IDs and synced setting replies", async ({ page, baseURL }, info) => {
  const state = await fixture(page, baseURL!); await page.goto("/study/deck?id=20"); await expect(page.getByRole("button", { name: "Rebuild", exact: true })).toBeVisible(); await capture(page, info, "filtered-deck"); await page.getByRole("button", { name: "Rebuild", exact: true }).click(); await expect.poll(() => state.deckActions.length).toBe(1);
  await page.goto("/study/deck?id=10"); await page.getByRole("button", { name: "Custom study", exact: true }).click(); await capture(page, info, "custom-study"); state.customNone = true;
  await page.getByLabel("Practice all cards", { exact: false }).check(); await page.getByRole("dialog").getByRole("button", { name: "Study", exact: true }).click(); await expect(page.getByText("There are no cards to practice.", { exact: true })).toBeVisible(); await page.getByRole("button", { name: "Cancel", exact: true }).click();
  await page.goto("/study/settings"); await page.getByRole("switch", { name: "Stop audio when answering" }).uncheck(); await expect.poll(() => state.syncedWrites.length).toBe(1); await expect(page.getByRole("switch", { name: "Stop audio when answering" })).not.toBeChecked();
});
test("study availability gates navigation and direct routes", async ({ page, baseURL }) => {
  const state = await fixture(page, baseURL!); state.enabled = false; await page.goto("/study"); await expect(page).toHaveURL(/\/collection$/); await expect(page.getByRole("link", { name: "Study", exact: true })).toHaveCount(0); expect(state.requests.filter(item => item.name === "start")).toHaveLength(0);
});
test("system dark appearance applies to the site while the template stays isolated", async ({ page, baseURL }, info) => {
  await fixture(page, baseURL!); await page.emulateMedia({ colorScheme: "dark", reducedMotion: "reduce" }); await page.goto("/study"); await expect(page.locator("html")).toHaveAttribute("data-theme", "dark"); await capture(page, info, "study-dark-desktop"); await start(page); await expect(question(page)).toBeVisible(); await capture(page, info, "review-dark-desktop");
});

test("keyboard layouts honor typed actions before digit positions, and single keys can be disabled", async ({ page, baseURL }) => {
  const state = await fixture(page, baseURL!); await start(page); await reveal(page);
  // AZERTY '-' is on a digit position. The typed bury command must win.
  await page.evaluate(() => window.dispatchEvent(new KeyboardEvent("keydown", { key: "-", code: "Digit6", bubbles: true, cancelable: true })));
  await expect.poll(() => state.requests.filter(item => item.name === "action").length).toBe(1);
  expect(state.requests.find(item => item.name === "action")!.body.action).toEqual({ kind: "bury_card", card_id: "1" });
  await expect(question(page, "2")).toBeVisible(); await page.keyboard.press("u"); await expect(question(page)).toBeVisible();
  // German AltGr Q produces '@' with Ctrl+Alt; it still means suspend.
  await page.evaluate(() => window.dispatchEvent(new KeyboardEvent("keydown", { key: "@", code: "KeyQ", ctrlKey: true, altKey: true, bubbles: true, cancelable: true })));
  await expect.poll(() => state.requests.filter(item => item.name === "action").length).toBe(2);
  expect(state.requests.filter(item => item.name === "action").at(-1)!.body.action).toEqual({ kind: "suspend_card", card_id: "1" });
});
test("single-key preferences leave Space and Enter available", async ({ page, baseURL }) => {
  const state = await fixture(page, baseURL!); await page.goto("/study/settings"); await page.getByRole("switch", { name: "Single-key shortcuts" }).uncheck(); await start(page);
  await page.keyboard.press("e"); await expect(page.getByRole("complementary", { name: "Edit note" })).toHaveCount(0);
  await page.keyboard.press("Space"); await expect(page.getByRole("button", { name: "Good, 15d", exact: true })).toBeVisible(); await page.keyboard.press("1"); expect(state.answers).toHaveLength(0);
  await page.keyboard.press("Enter"); await expect(question(page, "2")).toBeVisible(); expect(state.answers).toHaveLength(1);
});
test("action retries retain the action ID, and revision-bound deletion is confirmed", async ({ page, baseURL }) => {
  const state = await fixture(page, baseURL!); await start(page); state.actionError = true; await page.keyboard.press("-"); await expect(page.getByRole("button", { name: "Try again", exact: true })).toBeVisible();
  state.actionError = false; await page.getByRole("button", { name: "Try again", exact: true }).click(); await expect(question(page, "2")).toBeVisible();
  const writes = state.requests.filter(item => item.name === "action"); expect(writes).toHaveLength(2); expect(writes[0]!.body).toEqual(writes[1]!.body);
  await page.getByRole("button", { name: "More", exact: true }).click(); await page.getByRole("menuitem", { name: "Delete note", exact: true }).click(); await page.getByRole("dialog").getByRole("button", { name: "Delete note", exact: true }).click();
  await expect(question(page, "3")).toBeVisible(); expect(state.requests.filter(item => item.name === "action").at(-1)!.body.action).toEqual({ kind: "delete_note", note_id: "102", note_revision: "revision-one", note_card_count: 2 });
});
test("a saved edit redraws on the same side and uses the returned revision", async ({ page, baseURL }) => {
  const state = await fixture(page, baseURL!); await start(page); await reveal(page); await page.getByRole("button", { name: "Edit note", exact: true }).click(); await page.getByLabel("Front", { exact: true }).fill("Edited synthetic question"); await page.getByRole("button", { name: "Save changes", exact: true }).click();
  await expect(page.getByRole("complementary", { name: "Edit note" })).toHaveCount(0); await expect(page.getByRole("button", { name: "Good, 15d", exact: true })).toBeEnabled(); expect(state.revision).toBe("revision-two");
  await page.getByRole("button", { name: "Edit note", exact: true }).click(); await expect(page.getByLabel("Front", { exact: true })).toHaveValue("Edited synthetic question");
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
  const state = await fixture(page, baseURL!), held = gate(); state.answerGate = held.promise; await page.clock.install(); await start(page); await reveal(page);
  await page.getByRole("button", { name: "Good, 15d", exact: true }).click(); await expect.poll(() => state.answers.length).toBe(1); await page.clock.runFor(8001);
  await expect(page.getByRole("button", { name: "Try again", exact: true })).toBeVisible(); expect(state.answers).toHaveLength(1); held.release(); await expect(question(page, "2")).toBeVisible();
});

test.describe("touch review", () => {
  test.use({ hasTouch: true, viewport: { width: 390, height: 844 } });
  test("a real touch reveals, then rates, while mouse clicks do not", async ({ page, baseURL }) => {
    const state = await fixture(page, baseURL!); await page.clock.install(); await start(page);
    const field = question(page); await field.click(); await expect(page.getByRole("button", { name: "Show answer", exact: true })).toBeVisible();
    await field.tap(); await expect(page.getByRole("button", { name: "Good, 15d", exact: true })).toBeVisible();
    // Advance the clock beyond the reveal's deliberate second-tap exclusion.
    await page.clock.runFor(251);
    const frame = page.frameLocator("iframe").locator("body"), bounds = await frame.boundingBox();
    expect(bounds).not.toBeNull(); await page.touchscreen.tap(bounds!.x + bounds!.width * .75, bounds!.y + Math.min(bounds!.height / 2, 100));
    await expect.poll(() => state.answers.length).toBe(1); expect(state.answers[0]!.rating).toBe("good");
  });
});
