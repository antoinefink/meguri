// SPDX-License-Identifier: MIT
import { useCallback, useEffect, useLayoutEffect, useRef, useState } from "react";
import type { KeyboardEvent as ReactKeyboardEvent, ReactNode } from "react";
import { api, asError, browseApi, errorMessage } from "./api";
import type { BrowseDetail, Me } from "./api";
import { CredentialsForm } from "./forms";
import { minutesWest, requestId, studyApi, studyMedia } from "./study-api";
import { readBrowserSettings } from "./study-preferences";
import { StudyFrame } from "./study-frame";
import type { StudyProps } from "./study";
import type { Action, ActionRequest, Answered, AnswerRequest, CardInfo, FromFrame, Head, Leech, Rating, RefreshRequest, ResumeRequest, Started, StudyCard, SyncedSettings } from "./study-types";
import { clockTime, duration, Shortcuts, StudyButton, StudyDialog, StudyIcon, StudyLoading, total } from "./study-ui";
type Pending = { predicted: boolean; request: AnswerRequest; card: StudyCard; milliseconds: number; before: Started["studied"] };
type Layer = "due" | "forget" | "delete" | "info" | "keys" | "signedout" | "replaced" | "limit" | "leave" | "discard" | "busy" | "link" | null;
type Editor = { detail: BrowseDetail; fields: Record<string, string>; tags: string; conflict: boolean };
const ratings: Rating[] = ["again", "hard", "good", "easy"];
const ratingNames: Record<Rating, string> = { again: "Again", hard: "Hard", good: "Good", easy: "Easy" };
const actionNames: Record<Action["kind"], string> = { flag: "Flag changed", mark: "Note marked", bury_card: "Card buried", bury_note: "Note buried", suspend_card: "Card suspended", suspend_note: "Note suspended", set_due: "Due date set", forget: "Card forgotten", delete_note: "Note deleted" };
// This conversion is used only for the trusted page's plain-text failure view.
// Card markup is never mounted into the account document.
function plainText(html: string) { return html.replace(/<script\b[^>]*>[\s\S]*?<\/script>/gi, "").replace(/<style\b[^>]*>[\s\S]*?<\/style>/gi, "").replace(/<[^>]*>/g, " ").replace(/\s+/g, " ").trim(); }
export function StudyReview(props: StudyProps & { started: Started; onSession: (session: Started) => void; onDone: () => void; onLost: (message: string) => void }) {
  const { me, started } = props;
  const [head, setHead] = useState(started.head), [card, setCard] = useState<StudyCard | null>(started.head.cards[0] ?? null), [side, setSide] = useState<"question" | "answer">("question");
  const [sessionId, setSessionId] = useState(started.session_id), [stats, setStats] = useState(started.studied);
  const [pending, setPending] = useState<Pending | null>(null), [failed, setFailed] = useState(false), [working, setWorking] = useState(false), [refreshing, setRefreshing] = useState(false);
  const [summary, setSummary] = useState(false), [layer, setLayer] = useState<Layer>(null), [menu, setMenu] = useState(false), [leech, setLeech] = useState<Leech | null>(null), [leechOpen, openLeech] = useState(false);
  const [message, setMessage] = useState(""), [announcement, setAnnouncement] = useState(""), [info, setInfo] = useState<CardInfo | null>(null), [infoId, setInfoId] = useState<string | null>(null), [previous, setPrevious] = useState<string | null>(null);
  const [editor, setEditor] = useState<Editor | null>(null), [editorOpening, setEditorOpening] = useState(false), [due, setDue] = useState(""), [restorePosition, setRestorePosition] = useState(true), [resetCounts, setResetCounts] = useState(false);
  const [link, setLink] = useState(""), [frameFailed, setFrameFailed] = useState(false), [framePlain, setFramePlain] = useState(false), [audioBlocked, setAudioBlocked] = useState(false), [playing, setPlaying] = useState(false);
  const [local] = useState(() => readBrowserSettings(me.id)), [synced, setSynced] = useState<SyncedSettings | null>(null), [dark, setDark] = useState(() => matchMedia("(prefers-color-scheme: dark)").matches);
  const [announcementSerial, setAnnouncementSerial] = useState(0);
  const [identityReady, setIdentityReady] = useState(true), [identityError, setIdentityError] = useState("");
  const identityAllowed = useRef(true), identityCheck = useRef<AbortController | null>(null), signInRequired = useRef(false);
  const actionTarget = useRef<StudyCard | null>(null), infoTarget = useRef<string | null>(null);
  const [showing, setShowing] = useState(0), [presented, setPresented] = useState<{ showing: number; side: "question" | "answer" } | null>(null);
  function announce(text: string) { setAnnouncement(text); setAnnouncementSerial(value => value + 1); }
  const current = useRef({ head, card, side, showing, pending, layer, menu, editor, leechOpen, summary, working, refreshing, sessionId, stats });
  current.current = { head, card, side, showing, pending, layer, menu, editor, leechOpen, summary, working, refreshing, sessionId, stats };
  const alive = useRef(true), lifetime = useRef(new AbortController()), mutation = useRef(false), refreshRequest = useRef<Promise<void> | null>(null);
  const pendingRef = useRef<Pending | null>(null), sent = useRef(0), lastRated = useRef(-Infinity), revealedAt = useRef(-Infinity), shown = useRef<typeof presented>(null), elapsed = useRef(0), heartbeat = useRef(performance.now());
  const wallHeartbeat = useRef(Date.now());
  const projection = useRef({ at: performance.now(), wall: Date.now(), offset: minutesWest(), head: started.head }), needsRefresh = useRef(true), generation = useRef(started.generation);
  const lastFlag = useRef(false), region = useRef<HTMLDivElement>(null), menuButton = useRef<HTMLButtonElement>(null), menuRef = useRef<HTMLDivElement>(null), leechButton = useRef<HTMLButtonElement>(null);
  const autoplayed = useRef(new Set<string>()), queuedAudio = useRef<{ showing: number; side: "question" | "answer" } | null>(null), audioList = useRef(0);
  const cardSeen = useRef(new Set<string>()), audio = useRef<HTMLAudioElement | null>(null), audioUrls = useRef(new Set<string>()), audioEpoch = useRef(0);
  const mediaCache = useRef(new Map<string, Promise<Blob>>()), activeMedia = useRef(new Set<string>()), actionRetry = useRef<ActionRequest | null>(null), operationRetry = useRef<(() => Promise<void>) | null>(null);
  const endRequested = useRef(false), bypassGuard = useRef(false), retryingAnswer = useRef(false);
  const settingsRetry = useRef<(() => Promise<void>) | null>(null), settingsRequest = useRef<Promise<void> | null>(null);
  const dueValid = /^(0|[1-9]\d*)(-(0|[1-9]\d*))?!?$/.test(due) && (() => { const parts = due.replace(/!$/, "").split("-").map(Number); return parts.every(n => Number.isSafeInteger(n) && n <= 2147483647) && (parts.length === 1 || parts[0]! <= parts[1]!); })();
  const dirty = !!editor && (Object.entries(editor.fields).some(([name, value]) => value !== editor.detail.note.fields[name]) || editor.tags.trim() !== editor.detail.note.tags.join(" "));
  const layersOpen = !!layer || menu || !!editor || editorOpening || leechOpen;
  const disabled = working || refreshing || !!actionRetry.current || !!pending || !!editor || editorOpening || !!layer || menu || leechOpen || !synced || presented?.showing !== showing || presented?.side !== "answer";

  function isShown() { return shown.current?.showing === current.current.showing && shown.current?.side === current.current.side; }
  function clearShown() { shown.current = null; setPresented(null); }
  function markShown() {
    if (!identityAllowed.current || signInRequired.current) return;
    const value = { showing: current.current.showing, side: current.current.side };
    shown.current = value; setPresented(value); heartbeat.current = performance.now();
    focusCard();
  }

  function stopAudio() {
    queuedAudio.current = null; audioList.current++; audioEpoch.current++; if (audio.current) { audio.current.pause(); audio.current.src = ""; audio.current = null; }
    for (const url of audioUrls.current) URL.revokeObjectURL(url); audioUrls.current.clear(); if (alive.current) setPlaying(false);
  }
  function transitionAudio() {
    queuedAudio.current = null; audioList.current++;
    if (synced?.interrupt_audio || !audio.current || audio.current.paused) stopAudio();
  }
  function beginShowing() {
    const next = current.current.showing + 1; current.current.showing = next; setShowing(next);
    transitionAudio(); clearShown(); elapsed.current = 0; heartbeat.current = performance.now(); wallHeartbeat.current = Date.now();
    setFrameFailed(false); setAudioBlocked(false); autoplayed.current.clear(); lastFlag.current = false; setAnnouncement("");
  }
  function clearPrivate() {
    identityAllowed.current = false; setIdentityReady(false); setIdentityError(""); setMessage(""); setAnnouncement(""); setLink(""); setPrevious(null); setInfoId(null); infoTarget.current = null;
    pendingRef.current = null; setPending(null); setCard(null); setEditor(null); setLeech(null); setInfo(null); setHead(value => ({ ...value, cards: [], undo: null, redo: null })); actionRetry.current = null; operationRetry.current = null; settingsRetry.current = null; actionTarget.current = null; mediaCache.current.clear(); activeMedia.current.clear();
    lifetime.current.abort(); stopAudio(); clearShown(); generation.current = "";
  }
  function focusCard() { requestAnimationFrame(() => {
    const state = current.current;
    // Shell commands stay in the trusted page; frame messages cannot gain
    // their authority. Typed questions keep their input inside the sandbox.
    if (identityAllowed.current && !signInRequired.current && alive.current && !state.layer && !state.menu && !state.editor && !state.leechOpen && !state.summary &&
        !(state.side === "question" && state.card?.typed_answer)) region.current?.focus({ preventScroll: true });
  }); }
  function sameTarget(a: StudyCard, b: StudyCard | null) {
    return !!b && a.card_id === b.card_id && a.note_id === b.note_id && a.note_revision === b.note_revision && a.note_card_count === b.note_card_count && a.state_token === b.state_token && a.render_key === b.render_key && a.flag === b.flag && a.marked === b.marked;
  }
  function captureTarget() { actionTarget.current = current.current.card; }
  function openMenu() { captureTarget(); setMenu(true); }
  function openActionLayer(value: "due" | "forget" | "delete", target = current.current.card) { actionTarget.current = target; if (value === "due") setDue(""); setLayer(value); }
  function adopt(next: Head, mode: "keep" | "question" | "prediction" = "keep") {
    const old = current.current.card, candidate = next.cards[0] ?? null;
    if (actionTarget.current && !sameTarget(actionTarget.current, candidate)) {
      actionTarget.current = null; lastFlag.current = false; setMenu(false);
      if (["due", "forget", "delete"].includes(current.current.layer ?? "")) setLayer(null);
      // An ambiguous action keeps its original receipt ID even if its UI closes.
      if (!actionRetry.current) operationRetry.current = null;
      setMessage("This card changed on another device. The action was closed. Open it again to use the current card.");
    }
    projection.current = { head: next, at: performance.now(), wall: Date.now(), offset: minutesWest() }; needsRefresh.current = false;
    setHead(next); current.current.head = next;
    setCard(candidate); current.current.card = candidate;
    if (mode === "question" || !old || candidate?.card_id !== old.card_id) { setSide("question"); current.current.side = "question"; }
    if (mode === "question" || candidate?.render_key !== old?.render_key || candidate?.card_id !== old?.card_id) {
      beginShowing();
    }
    if (mode === "question") focusCard();
    if (next.state.kind === "finished" && !pendingRef.current) setSummary(true);
    if (next.state.kind !== "finished" && mode === "question") setSummary(false);
  }
  async function readSession(signal = lifetime.current.signal, body: ResumeRequest = { session_id: current.current.sessionId, generation: generation.current, recovery: started.recovery ?? null, minutes_west: minutesWest() }) {
    const result = await studyApi("resume", body, me.id, signal).catch(caught => {
      if (asError(caught).code !== "not_found") throw caught;
      return null;
    });
    if (!alive.current || signal.aborted || lifetime.current.signal.aborted) return null;
    if (!result || result.result !== "resumed") {
      clearPrivate(); bypassGuard.current = true;
      props.onLost(result?.result === "displaced" ? "Another tab took over this study session." : "This study session is no longer available. Choose what to study."); return null;
    }
    return result.started;
  }
  async function restart() {
    const next = await readSession();
    if (!next) return;
    if (next.generation !== generation.current) { clearPrivate(); setLayer("replaced"); return; }
    operationRetry.current = null;
    setSessionId(next.session_id); current.current.sessionId = next.session_id;
    setStats(next.studied); current.current.stats = next.studied; props.onSession(next); adopt(next.head, "question");
  }
  function fail(caught: unknown, retry: (() => Promise<void>) | null = null) {
    if (!alive.current || lifetime.current.signal.aborted) return;
    operationRetry.current = retry;
    const error = asError(caught);
    if (error.status === 401) { signInRequired.current = true; stopAudio(); setLayer("signedout"); return; }
    if (error.code === "stale_authority") { clearPrivate(); props.onIdentity(null); bypassGuard.current = true; props.go("/login", "Your account changed. Sign in again.", true); return; }
    if (error.code === "generation_changed") { clearPrivate(); setLayer("replaced"); return; }
    if (error.code === "study_unavailable") { clearPrivate(); bypassGuard.current = true; props.go("/collection", undefined, true); return; }
    if (error.code === "collection_busy") { setLayer("busy"); return; }
    if (error.code === "undo_unavailable") { setMessage("That step is no longer available. The current card has been refreshed."); void refresh(); return; }
    if (error.code === "session_gone") {
      // A replacement session must never be taken over automatically. An idle
      // session can be rebuilt only after the account's current scope is checked.
      void recoverSession(); return;
    }
    if (error.code === "clock_inconsistent") { needsRefresh.current = true; setMessage("The study clock changed. Refresh the card before trying again."); return; }
    setMessage(errorMessage(error));
  }
  async function recoverSession() {
    if (pendingRef.current) { setFailed(true); setMessage("Your last answer was not saved. Check your connection."); return; }
    try { await restart(); }
    catch (caught) { if (alive.current) fail(caught, recoverSession); }
  }
  async function refresh(waiting = false, body: RefreshRequest = { session_id: current.current.sessionId, minutes_west: minutesWest(), shown_card_id: pendingRef.current?.card.card_id ?? current.current.card?.card_id ?? null }) {
    if (!alive.current || lifetime.current.signal.aborted || !identityAllowed.current || signInRequired.current || layer === "replaced") return;
    if (refreshRequest.current) return refreshRequest.current;
    setRefreshing(true); current.current.refreshing = true;
    const job = (async () => {
      try {
        const getSettingsRetry = () => settingsRetry.current;
        const retrySettings = getSettingsRetry();
        if (retrySettings) { await retrySettings(); if (getSettingsRetry()) return; }
        const next = await studyApi("refresh", body, me.id, lifetime.current.signal);
        if (!alive.current || lifetime.current.signal.aborted) return;
        // Refreshes never infer that an unconfirmed answer failed. Only its
        // receipt ID can reconcile an ambiguous response.
        if (!pendingRef.current) adopt(next.head);
        else projection.current = { head: next.head, at: performance.now(), wall: Date.now(), offset: minutesWest() };
        needsRefresh.current = false;
        // A successful card read does not resolve a failed settings read.
        if (operationRetry.current !== settingsRetry.current) operationRetry.current = null;
        if (next.day_changed) setMessage("A new study day started. Earlier answers can no longer be undone.");
        if (waiting && next.head.state.kind === "waiting") announce("The next learning card is still waiting.");
      } catch (caught) { if (alive.current) { needsRefresh.current = true; fail(caught, () => refresh(waiting, body)); } }
      finally { if (alive.current) { setRefreshing(false); current.current.refreshing = false; } refreshRequest.current = null; }
    })();
    refreshRequest.current = job; return job;
  }
  function fresh() {
    const p = projection.current;
    const drift = Math.abs((Date.now() - p.wall) - (performance.now() - p.at));
    return drift < 2000 && !needsRefresh.current && minutesWest() === p.offset && performance.now() - p.at < p.head.valid_until - p.head.server_now;
  }
  async function confirmAnswer(waiting: Pending) {
    if (!identityAllowed.current || signInRequired.current || pendingRef.current !== waiting || retryingAnswer.current) return;
    retryingAnswer.current = true; const attempt = ++sent.current; setFailed(false);
    const timeout = setTimeout(() => { if (alive.current && pendingRef.current === waiting) { setFailed(true); retryingAnswer.current = false; } }, 8000);
    try {
      const result = await studyApi("answer", waiting.request, me.id, lifetime.current.signal);
      if (!alive.current || lifetime.current.signal.aborted || pendingRef.current !== waiting) return;
      finishAnswer(waiting, result);
    } catch (caught) {
      if (alive.current && pendingRef.current === waiting) {
        if (asError(caught).code === "session_gone") {
          pendingRef.current = null; setPending(null); current.current.pending = null; setFailed(false); void recoverSession();
        } else { setFailed(true); fail(caught, async () => { retryingAnswer.current = false; await confirmAnswer(waiting); }); }
      }
    } finally { clearTimeout(timeout); if (attempt === sent.current) retryingAnswer.current = false; }
  }
  function finishAnswer(waiting: Pending, result: Answered) {
    // A menu opened during the save could only pause. The reply's next card is
    // no change to warn about.
    operationRetry.current = null; actionTarget.current = null;
    pendingRef.current = null; setPending(null); current.current.pending = null; setFailed(false); retryingAnswer.current = false;
    if (result.session_id) {
      setSessionId(result.session_id); current.current.sessionId = result.session_id;
    }
    if (result.result === "accepted") {
      setPrevious(waiting.card.card_id);
      const distinct = !cardSeen.current.has(waiting.card.card_id); cardSeen.current.add(waiting.card.card_id);
      const next = { cards: waiting.before.cards + (distinct ? 1 : 0), answers: waiting.before.answers + 1, milliseconds: waiting.before.milliseconds + waiting.milliseconds };
      setStats(next); current.current.stats = next;
      setLeech(result.leech); openLeech(false);
      if (result.leech) announce(`Leech. The previous card was forgotten ${result.leech.lapses} times.`);
      setMessage(result.day_changed ? "A new study day started. Earlier answers can no longer be undone." : "");
      if (result.head) adopt(result.head, waiting.predicted ? "prediction" : "question");
      else void recoverAfterReceipt();
      if (result.time_limit_reached) setLayer("limit");
    } else {
      setLeech(null); openLeech(false);
      if (result.head) {
        adopt(result.head, result.result === "not_current" ? "question" : "keep");
        if (result.result === "changed") {
          if (current.current.side !== "answer") { clearShown(); transitionAudio(); }
          setSide("answer"); current.current.side = "answer"; elapsed.current = 0; heartbeat.current = performance.now();
        }
      } else void recoverAfterReceipt();
      setMessage(result.result === "changed" ? "This card changed on another device. Please answer again." : "You already answered this card on another device. This answer was not saved.");
    }
    if (result.session_id) props.onSession({ ...started, session_id: result.session_id, head: result.head ?? current.current.head, studied: current.current.stats });
    focusCard();
  }
  async function recoverAfterReceipt() { try { await restart(); } catch (caught) { if (alive.current) fail(caught, recoverAfterReceipt); } }
  function reveal() {
    const state = current.current;
    if (!identityAllowed.current || signInRequired.current || !state.card || state.side !== "question" || state.layer || state.menu || state.editor || state.working || state.summary || !isShown()) return;
    clearShown(); transitionAudio(); setSide("answer"); current.current.side = "answer"; revealedAt.current = performance.now(); announce("Answer shown"); focusCard();
  }
  function rate(rating: Rating) {
    const state = current.current, now = performance.now();
    if (!identityAllowed.current || signInRequired.current || actionRetry.current) return;
    if (!state.card || state.side !== "answer" || pendingRef.current || mutation.current || state.refreshing || state.layer || state.menu || state.editor || state.leechOpen || state.summary || !synced || !isShown() || now - lastRated.current < 120) return;
    if (!fresh()) { void refresh(); return; }
    lastRated.current = now;
    const tail = now - heartbeat.current;
    if (tail >= 0 && tail < 2000 && document.visibilityState === "visible") elapsed.current += tail;
    heartbeat.current = now; wallHeartbeat.current = Date.now();
    const taken = Math.min(elapsed.current, state.card.max_answer_milliseconds);
    const waiting: Pending = { predicted: false, card: state.card, milliseconds: taken, before: state.stats, request: {
      session_id: state.sessionId, minutes_west: minutesWest(), answer_id: requestId(), card_id: state.card.card_id, state_token: state.card.state_token, render_key: state.card.render_key, rating,
      answered_at: Date.now(), taken_milliseconds: Math.max(0, Math.floor(taken)),
    } };
    pendingRef.current = waiting; setPending(waiting); current.current.pending = waiting; setLeech(null); openLeech(false);
    if (synced.interrupt_audio) stopAudio();
    const prediction = state.card.predicted_next[rating], next = state.head.cards.find(item => item.card_id === prediction);
    if (next) { waiting.predicted = true; setCard(next); current.current.card = next; setSide("question"); current.current.side = "question"; beginShowing(); }
    // Keep the last card visible, with its ratings disabled, until confirmed.
    void confirmAnswer(waiting); focusCard();
  }
  async function goBackToPending() {
    const waiting = pendingRef.current; if (!identityAllowed.current || signInRequired.current || !waiting || mutation.current) return;
    setRefreshing(true); mutation.current = true;
    try {
      const result = await studyApi("refresh", { session_id: current.current.sessionId, shown_card_id: waiting.card.card_id, minutes_west: minutesWest() }, me.id, lifetime.current.signal);
      if (!alive.current || lifetime.current.signal.aborted || pendingRef.current !== waiting) return;
      operationRetry.current = null;
      if (result.last_answer_id === waiting.request.answer_id) {
        retryingAnswer.current = false; void confirmAnswer(waiting);
      } else {
        const restored = result.head.cards.find(item => item.card_id === waiting.card.card_id) ?? waiting.card;
        setCard(restored); current.current.card = restored; setSide("answer"); current.current.side = "answer"; beginShowing();
        setMessage("Your last answer was not saved. Check your connection."); setFailed(true);
        // Still ambiguous: keep the original request and block competing writes.
      }
    } catch (caught) { if (alive.current) fail(caught, goBackToPending); }
    finally { mutation.current = false; if (alive.current) setRefreshing(false); }
  }
  async function mutationJob(job: () => Promise<void>) {
    if (!identityAllowed.current || signInRequired.current || mutation.current || pendingRef.current) return;
    mutation.current = true; setWorking(true); current.current.working = true; setMessage(""); operationRetry.current = null;
    try { await job(); }
    catch (caught) { if (alive.current) {
      const code = asError(caught).code;
      if (["invalid_request", "not_found", "note_conflict", "generation_changed", "collection_busy", "session_gone"].includes(code)) actionRetry.current = null;
      needsRefresh.current = true; fail(caught, () => mutationJob(job));
    } }
    finally { mutation.current = false; if (alive.current) { setWorking(false); current.current.working = false; } }
  }
  function action(value: Action) {
    if (!identityAllowed.current || signInRequired.current || mutation.current || pendingRef.current) return;
    setMenu(false);
    const old = actionRetry.current;
    if (!old && actionTarget.current && !sameTarget(actionTarget.current, current.current.card)) return;
    const request: ActionRequest = old && JSON.stringify(old.action) === JSON.stringify(value) ? old : { session_id: current.current.sessionId, action_id: requestId(), action: value };
    if (old && old !== request) { setMessage("Confirm the previous action before making another change."); return; }
    const originalTarget = actionTarget.current ?? current.current.card;
    actionRetry.current = request;
    void mutationJob(async () => {
      if (!actionRetry.current && originalTarget && !sameTarget(originalTarget, current.current.card)) {
        actionTarget.current = null; setLayer(null); setMessage("This card changed on another device. The action was closed. Open it again to use the current card."); return;
      }
      actionRetry.current = request;
      const result = await studyApi("action", request, me.id, lifetime.current.signal); if (!alive.current || lifetime.current.signal.aborted) return;
      actionRetry.current = null; actionTarget.current = null; operationRetry.current = null; setLayer(signInRequired.current ? "signedout" : null);
      if (value.kind !== "flag" && value.kind !== "mark") { setLeech(null); openLeech(false); }
      if (result.head) adopt(result.head, value.kind === "flag" || value.kind === "mark" ? "keep" : "question"); else await recoverAfterReceipt();
      announce(value.kind === "flag" ? value.flag === 0 ? "Flag removed" : `Flag ${value.flag}` : value.kind === "mark" && !value.marked ? "Mark removed" : actionNames[value.kind]);
    });
  }
  function history(direction: "undo" | "redo") {
    const step = current.current.head[direction]; if (!step || pendingRef.current || actionRetry.current || mutation.current || editor || layer) return;
    setMenu(false);
    void mutationJob(async () => {
      const result = await studyApi(direction, { session_id: current.current.sessionId, step_id: step.step_id }, me.id, lifetime.current.signal); if (!alive.current || lifetime.current.signal.aborted) return;
      cardSeen.current.clear(); setLeech(null); openLeech(false); if (result.head) adopt(result.head, "question");
      await recoverAfterReceipt();
      if (alive.current && !lifetime.current.signal.aborted) announce(`${direction === "undo" ? "Undid" : "Redid"} ${step.name}`);
    });
  }
  async function openInfo(id: string | null) {
    if (!identityAllowed.current || signInRequired.current || !id || pendingRef.current || mutation.current) return;
    operationRetry.current = null; actionTarget.current = null; infoTarget.current = id; setMenu(false); setInfo(null); setInfoId(id); setLayer("info");
    try { const result = await studyApi("card-info", { card_id: id }, me.id, lifetime.current.signal); if (alive.current && !lifetime.current.signal.aborted && infoTarget.current === id && current.current.layer === "info") { operationRetry.current = null; setInfo(result); } }
    catch (caught) { if (alive.current) fail(caught, () => openInfo(id)); }
  }
  async function edit(shownCard = current.current.card) {
    if (!identityAllowed.current || signInRequired.current || !shownCard || pendingRef.current || actionRetry.current || mutation.current || editor || !sameTarget(shownCard, current.current.card)) return;
    operationRetry.current = null; actionTarget.current = null; setMenu(false); setEditorOpening(true);
    try {
      const result = await browseApi("detail", { card_id: shownCard.card_id }, me.id, lifetime.current.signal);
      if (!alive.current || lifetime.current.signal.aborted || !sameTarget(shownCard, current.current.card)) return;
      if (!("note" in result)) { setMessage(result.card.unavailable); return; }
      setEditor({ detail: result, fields: { ...result.note.fields }, tags: result.note.tags.join(" "), conflict: false });
    } catch (caught) { if (alive.current) fail(caught, () => edit(shownCard)); }
    finally { if (alive.current) setEditorOpening(false); }
  }
  function closeEditor() { if (working) return; operationRetry.current = null; if (dirty) setLayer("discard"); else { setEditor(null); focusCard(); } }
  async function saveEditor() {
    const draft = current.current.editor; if (!draft || draft.conflict || mutation.current || !dirty) return;
    void mutationJob(async () => {
      const note = draft.detail.note, tags = [...new Set(draft.tags.split(/\s+/u).filter(Boolean))];
      const fields = Object.fromEntries(Object.entries(draft.fields).filter(([name, value]) => value !== note.fields[name]));
      const has = (values: string[], tag: string) => values.some(value => value.toLocaleLowerCase() === tag.toLocaleLowerCase());
      try {
        const committed = await browseApi("edit", { session_id: current.current.sessionId, note_id: note.note_id, revision: note.revision, fields, add_tags: tags.filter(tag => !has(note.tags, tag)), remove_tags: note.tags.filter(tag => !has(tags, tag)) }, me.id, lifetime.current.signal);
        if (!alive.current || lifetime.current.signal.aborted) return;
        setEditor({ ...draft, fields: { ...draft.fields }, tags: tags.join(" "), detail: { ...draft.detail, note: { ...note, revision: committed.revision, fields: { ...draft.fields }, tags } } });
        const body: RefreshRequest = { session_id: current.current.sessionId, shown_card_id: current.current.card?.card_id ?? null, minutes_west: minutesWest() };
        const refreshEdited = async () => {
          try {
            const result = await studyApi("refresh", body, me.id, lifetime.current.signal);
            if (alive.current && !lifetime.current.signal.aborted) { operationRetry.current = null; adopt(result.head); setEditor(null); announce("Note saved"); focusCard(); }
          } catch (caught) { if (alive.current) fail(caught, refreshEdited); }
        };
        await refreshEdited();
      } catch (caught) {
        if (asError(caught).code === "note_conflict" || asError(caught).code === "conflict") { if (alive.current) setEditor({ ...draft, conflict: true }); }
        else throw caught;
      }
    });
  }
  const media = useCallback((name: string): Promise<Blob> => {
    if (!identityAllowed.current || signInRequired.current || !activeMedia.current.has(name) || !alive.current || lifetime.current.signal.aborted) return Promise.reject(new Error("Media unavailable"));
    let cached = mediaCache.current.get(name);
    if (!cached) {
      cached = studyMedia({ session_id: current.current.sessionId, name }, me.id, lifetime.current.signal).catch(caught => {
        mediaCache.current.delete(name); if (alive.current && (asError(caught).status === 401 || asError(caught).code === "stale_authority" || asError(caught).code === "generation_changed")) fail(caught);
        throw caught;
      });
      mediaCache.current.set(name, cached);
    }
    return cached;
  }, [me.id]);
  async function playAudio(which: "question" | "answer" = current.current.side, only?: number, automatic = false) {
    const shownCard = current.current.card; if (!identityAllowed.current || signInRequired.current || !shownCard) return;
    if (automatic && !synced?.interrupt_audio && audio.current && !audio.current.paused) { audioList.current++; queuedAudio.current = { showing: current.current.showing, side: which }; return; }
    const items = shownCard.audio[which].filter(item => only === undefined || item.index === only);
    stopAudio(); const epoch = audioEpoch.current, list = audioList.current; setAudioBlocked(false);
    for (const item of items) {
      if (list !== audioList.current) break;
      if (item.media_name === null) continue;
      try {
        const blob = await media(item.media_name); if (!identityAllowed.current || signInRequired.current || !alive.current || epoch !== audioEpoch.current || list !== audioList.current) return;
        const url = URL.createObjectURL(blob); audioUrls.current.add(url); const player = new Audio(url); audio.current = player;
        const ended = new Promise<void>(resolve => { player.onended = () => resolve(); player.onerror = () => resolve(); player.onpause = () => { if (epoch !== audioEpoch.current) resolve(); }; });
        await player.play();
        if (!identityAllowed.current || signInRequired.current || epoch !== audioEpoch.current) { player.pause(); return; }
        setPlaying(true); await ended;
        if (epoch !== audioEpoch.current || !alive.current) return; audio.current = null; URL.revokeObjectURL(url); audioUrls.current.delete(url);
      } catch { if (alive.current && epoch === audioEpoch.current) { setAudioBlocked(true); setPlaying(false); } return; }
    }
    if (alive.current && epoch === audioEpoch.current) {
      setPlaying(false); const queued = queuedAudio.current; queuedAudio.current = null;
      if (queued && current.current.showing === queued.showing && current.current.side === queued.side) void playAudio(queued.side, undefined, true);
    }
  }
  function finish() {
    setMenu(false); openLeech(false);
    if (pendingRef.current) { setLayer("leave"); return; }
    if (dirty) { setLayer("discard"); return; }
    stopAudio(); setEditor(null);
    if (current.current.stats.answers === 0) { void done(); return; }
    setSummary(true); setLayer(null);
  }
  async function done() {
    if (pendingRef.current || mutation.current || endRequested.current) return;
    endRequested.current = true;
    await mutationJob(async () => {
      // Nothing is unsaved here. A session that already ended, or a lost
      // connection, must not keep the member in review.
      try { await studyApi("end", { session_id: current.current.sessionId }, me.id, lifetime.current.signal); }
      catch (caught) { if (!["session_gone", "connection_lost"].includes(asError(caught).code)) throw caught; }
      if (!alive.current || lifetime.current.signal.aborted) return; bypassGuard.current = true; stopAudio(); props.onDone();
    });
    endRequested.current = false;
  }
  function reauthenticated(identity: Me) {
    identityCheck.current?.abort(); identityCheck.current = null;
    if (identity.id !== me.id) { clearPrivate(); bypassGuard.current = true; props.onIdentity(identity); props.go(identity.study ? "/study" : "/collection", undefined, true); return; }
    signInRequired.current = false; identityAllowed.current = true; setIdentityReady(true); setIdentityError("");
    props.onIdentity(identity); setLayer(null); needsRefresh.current = true;
    if (pendingRef.current) { retryingAnswer.current = false; void confirmAnswer(pendingRef.current); }
    else void refreshAfterSignin();
  }
  async function refreshAfterSignin() { try { await restart(); } catch (caught) { if (alive.current) fail(caught, refreshAfterSignin); } }
  async function revalidateIdentity() {
    identityCheck.current?.abort();
    const controller = new AbortController(); identityCheck.current = controller; setIdentityError("");
    try {
      const identity = await api<Me>("/api/me", undefined, controller.signal);
      if (!alive.current || controller.signal.aborted || lifetime.current.signal.aborted) return;
      if (identity.id !== me.id) { clearPrivate(); bypassGuard.current = true; props.onIdentity(identity); props.go(identity.study ? "/study" : "/collection", undefined, true); return; }
      identityAllowed.current = true; setIdentityReady(true);
      // Returning to a tab never reissues an ambiguous write. Its original
      // request remains available for an explicit retry after identity is known.
      if (!signInRequired.current && !pendingRef.current) await refresh();
    } catch (caught) {
      if (!alive.current || controller.signal.aborted || lifetime.current.signal.aborted) return;
      if (asError(caught).status === 401) { signInRequired.current = true; setLayer("signedout"); }
      else setIdentityError("Your account could not be checked. Check your connection and try again.");
    } finally { if (identityCheck.current === controller) identityCheck.current = null; }
  }
  function requestLink(href: string) {
    try { const url = new URL(href); if (!["http:", "https:"].includes(url.protocol) || url.username || url.password) return; setLink(url.href); setLayer("link"); }
    catch { /* Invalid untrusted destinations have no effect. */ }
  }
  function frameMessage(message: FromFrame, renderKey: string, showingId: number) {
    if (!identityAllowed.current || signInRequired.current || current.current.showing !== showingId || current.current.card?.render_key !== renderKey || !alive.current) return;
    if (message.m === "shown") {
      if (message.side !== current.current.side) return;
      markShown();
      const autoplayKey = `${showingId}:${message.side}`;
      if (local.autoplay && current.current.card.audio.autoplay && !autoplayed.current.has(autoplayKey)) { autoplayed.current.add(autoplayKey); void playAudio(message.side, undefined, true); }
    } else if (message.m === "tap" && local.tap && !layersOpen) {
      if (current.current.side === "question") reveal(); else if (performance.now() - revealedAt.current >= 250) rate(message.x < .5 ? "again" : "good");
    } else if (message.m === "play") {
      if (message.side === current.current.side && current.current.card.audio[message.side].some(item => item.index === message.index)) void playAudio(message.side, message.index);
    } else if (message.m === "link") requestLink(message.href);
    else if (message.m === "key") {
      // The untrusted frame can reveal, grade and control audio. Editing,
      // deletion, account navigation and settings require shell input.
      if (current.current.card.typed_answer && current.current.side === "question") { if (message.typed === "Enter") reveal(); return; }
      handleKey({ key: message.typed, code: message.code, shiftKey: message.shift, altKey: message.alt, ctrlKey: message.ctrl, metaKey: message.meta, repeat: false, isComposing: false, preventDefault: () => {}, target: null }, true);
    }
  }
  type KeyInput = Pick<KeyboardEvent, "key" | "code" | "shiftKey" | "altKey" | "ctrlKey" | "metaKey" | "repeat" | "isComposing" | "preventDefault" | "target">;
  function handleKey(event: KeyInput, fromFrame = false) {
    if (!identityAllowed.current || signInRequired.current || event.repeat || event.isComposing || event.key === "Dead" || event.key === "Process") return;
    const target = event.target instanceof HTMLElement ? event.target : null;
    const text = target?.closest("input, textarea, select, [contenteditable=true]");
    const command = (event.metaKey || event.ctrlKey) && !event.altKey;
    if (editor) {
      if (command && event.key === "Enter") { event.preventDefault(); void saveEditor(); }
      else if (event.key === "Escape" && !layer) { event.preventDefault(); closeEditor(); }
      return;
    }
    if (text || layer || menu || leechOpen || working || editorOpening || refreshing) return;
    if (event.key === "Escape") { if (!fromFrame) { event.preventDefault(); finish(); } return; }
    if (target?.closest("button, a") && (event.key === " " || event.key === "Enter")) return;
    if (summary) { if (!fromFrame && (event.key === " " || event.key === "Enter")) { event.preventDefault(); void done(); } return; }
    if (command) { if (!fromFrame && event.key.toLowerCase() === "z") { event.preventDefault(); history(event.shiftKey ? "redo" : "undo"); } return; }
    if (event.key === " " || event.key === "Enter") { event.preventDefault(); if (side === "question") reveal(); else rate("good"); return; }
    if (!local.keys) return;
    if (lastFlag.current && !fromFrame) {
      lastFlag.current = false;
      const target = actionTarget.current;
      if (/^[0-7]$/.test(event.key) && target) { event.preventDefault(); const flag = Number(event.key) as StudyCard["flag"]; action({ kind: "flag", card_id: target.card_id, flag: target.flag === flag ? 0 : flag }); return; }
      actionTarget.current = null;
    }
    // Characters win over physical digit positions, notably '-' on AZERTY.
    const handlers: Record<string, () => void> = {
      r: () => void playAudio(), "5": () => { if (audio.current) { audio.current.pause(); setPlaying(false); } },
      "6": () => { if (audio.current) audio.current.currentTime = Math.max(0, audio.current.currentTime - 5); }, "7": () => { if (audio.current) audio.current.currentTime = Math.min(audio.current.duration || Infinity, audio.current.currentTime + 5); },
    };
    if (!fromFrame) Object.assign(handlers, {
      u: () => history("undo"), U: () => history("redo"), e: () => void edit(), f: () => { captureTarget(); lastFlag.current = true; announce("Choose a flag, 0 to 7"); },
      "*": () => card && action({ kind: "mark", note_id: card.note_id, marked: !card.marked }),
      "-": () => card && action({ kind: "bury_card", card_id: card.card_id }), "=": () => card && card.note_card_count > 1 && action({ kind: "bury_note", note_id: card.note_id }),
      "@": () => card && action({ kind: "suspend_card", card_id: card.card_id }), "!": () => card && card.note_card_count > 1 && action({ kind: "suspend_note", note_id: card.note_id }),
      d: () => openActionLayer("due"), g: () => openActionLayer("forget"), i: () => void openInfo(card?.card_id ?? null), p: () => void openInfo(previous),
      m: openMenu, "?": () => setLayer("keys"),
    });
    if (handlers[event.key]) { event.preventDefault(); if (!pendingRef.current || ["r", "5", "6", "7", "?"].includes(event.key)) handlers[event.key]!(); return; }
    const digit = /^[1-4]$/.test(event.key) ? Number(event.key) : /^Digit[1-4]$/.test(event.code) && !event.altKey && !event.ctrlKey && !event.metaKey ? Number(event.code.slice(-1)) : 0;
    if (digit) { event.preventDefault(); rate(ratings[digit - 1]!); }
  }
  activeMedia.current = new Set(head.cards.flatMap(item => [...item.media, ...item.audio.question, ...item.audio.answer].flatMap(value => typeof value === "string" ? [value] : value.media_name === null ? [] : [value.media_name])));
  useEffect(() => {
    for (const name of mediaCache.current.keys()) if (!identityAllowed.current || signInRequired.current || !activeMedia.current.has(name)) mediaCache.current.delete(name);
  }, [head]);
  async function loadSettings() {
    if (!alive.current || lifetime.current.signal.aborted || !identityAllowed.current || signInRequired.current || current.current.layer === "replaced") return;
    if (settingsRequest.current) return settingsRequest.current;
    const retry = settingsRetry.current;
    const job = (async () => {
      try {
        const value = await studyApi("settings", { changes: {} }, me.id, lifetime.current.signal);
        if (!alive.current || lifetime.current.signal.aborted) return;
        settingsRetry.current = null; setSynced(value);
        // Only dismiss the error belonging to this settings recovery.
        if (retry && operationRetry.current === retry) { operationRetry.current = null; setMessage(""); }
      } catch (caught) {
        if (alive.current && !lifetime.current.signal.aborted) { settingsRetry.current = loadSettings; fail(caught, loadSettings); }
      } finally { settingsRequest.current = null; }
    })();
    settingsRequest.current = job; return job;
  }
  useEffect(() => {
    const controller = lifetime.current;
    void loadSettings();
    const appearance = matchMedia("(prefers-color-scheme: dark)"), changed = () => setDark(appearance.matches);
    appearance.addEventListener("change", changed);
    const expired = () => { if (alive.current) { signInRequired.current = true; stopAudio(); setLayer("signedout"); } };
    window.addEventListener("meguri-study-signout", expired);
    return () => { alive.current = false; controller.abort(); identityCheck.current?.abort(); appearance.removeEventListener("change", changed); window.removeEventListener("meguri-study-signout", expired); stopAudio(); mediaCache.current.clear(); activeMedia.current.clear(); pendingRef.current = null; };
  }, [me.id]);
  useEffect(() => {
    if (typeof BroadcastChannel === "undefined") return;
    const channel = new BroadcastChannel(`meguri.study.${me.id}`);
    channel.onmessage = event => {
      const value: unknown = event.data;
      if (!value || typeof value !== "object" || !("session" in value) || typeof value.session !== "string") return;
      if (value.session !== current.current.sessionId && alive.current) {
        clearPrivate(); bypassGuard.current = true; props.onLost("Another tab took over this study session.");
      }
    };
    channel.postMessage({ session: sessionId }); return () => channel.close();
  }, [sessionId, me.id]);
  useEffect(() => {
    const key = (event: KeyboardEvent) => { if (!event.defaultPrevented) handleKey(event); };
    window.addEventListener("keydown", key); return () => window.removeEventListener("keydown", key);
  });
  const navigationState = useRef({ dirty, finish });
  useLayoutEffect(() => { navigationState.current = { dirty, finish }; });
  useLayoutEffect(() => {
    props.guardNavigation(() => {
      if (bypassGuard.current) return true;
      if (pendingRef.current) { setLayer("leave"); return false; }
      if (navigationState.current.dirty) { setLayer("discard"); return false; }
      if (mutation.current) return false;
      navigationState.current.finish(); return false;
    });
    const unload = (event: BeforeUnloadEvent) => { if (pendingRef.current || navigationState.current.dirty || mutation.current) { event.preventDefault(); event.returnValue = ""; } };
    window.addEventListener("beforeunload", unload);
    return () => { props.guardNavigation(null); window.removeEventListener("beforeunload", unload); };
  }, [props.guardNavigation]);
  useEffect(() => {
    const beat = setInterval(() => {
      const now = performance.now(), delta = now - heartbeat.current, wallDelta = Date.now() - wallHeartbeat.current; heartbeat.current = now; wallHeartbeat.current = Date.now();
      const state = current.current;
      if (delta > 2000 || wallDelta > 2000 || Math.abs(wallDelta - delta) > 2000) { needsRefresh.current = true; if (!state.layer && !pendingRef.current) void refresh(); return; }
      if (isShown() && document.visibilityState === "visible" && !state.layer && !state.editor && !state.leechOpen && !state.summary) elapsed.current += Math.max(0, delta);
      if (minutesWest() !== projection.current.offset) { needsRefresh.current = true; if (!state.layer && !pendingRef.current) void refresh(); }
    }, 250);
    const visible = () => {
      heartbeat.current = performance.now(); wallHeartbeat.current = Date.now(); needsRefresh.current = true;
      identityAllowed.current = false; setIdentityReady(false); stopAudio(); clearShown();
      identityCheck.current?.abort(); identityCheck.current = null;
      if (document.visibilityState === "visible") void revalidateIdentity();
    };
    document.addEventListener("visibilitychange", visible);
    return () => { clearInterval(beat); document.removeEventListener("visibilitychange", visible); };
  });
  useEffect(() => {
    if (pending || layer === "signedout" || layer === "replaced" || summary) return;
    const boundary = Math.min(head.valid_until, head.state.kind === "waiting" ? head.state.ready_at : Infinity);
    const delta = boundary - head.server_now - (performance.now() - projection.current.at);
    const timer = setTimeout(() => { needsRefresh.current = true; void refresh(); }, Math.min(2147483647, Math.max(1000, delta)));
    return () => clearTimeout(timer);
  }, [head, pending, layer, summary]);
  useEffect(() => { if (needsRefresh.current && !pending && !layer) void refresh(); }, []);
  useEffect(() => {
    if (!summary || pendingRef.current || layer === "replaced" || layer === "signedout") return;
    const controller = new AbortController();
    const body: ResumeRequest = { session_id: current.current.sessionId, generation: generation.current, recovery: started.recovery ?? null, minutes_west: minutesWest() };
    const resume = async () => { await readSession(controller.signal, body).then(result => {
      if (!result) return;
      if (!alive.current || controller.signal.aborted || lifetime.current.signal.aborted) return;
      if (result.generation !== generation.current) return;
      const rebuilt = result.session_id !== current.current.sessionId;
      setSessionId(result.session_id); current.current.sessionId = result.session_id;
      setStats(result.studied); current.current.stats = result.studied; props.onSession(result);
      operationRetry.current = null;
      if (rebuilt) adopt(result.head, "question");
    }).catch(caught => { if (alive.current && !controller.signal.aborted && !lifetime.current.signal.aborted) fail(caught, resume); }); };
    void resume();
    return () => controller.abort();
  }, [summary, pending]);
  useLayoutEffect(() => {
    if (menu) { menuRef.current?.querySelector<HTMLButtonElement>("button:not(:disabled)")?.focus(); }
  }, [menu]);
  // While an answer is saved, More is only there to pause a clip that goes on.
  // Its card can change with the reply, so it closes then.
  useEffect(() => { if (!pending && menu) { actionTarget.current = null; setMenu(false); menuButton.current?.focus(); } }, [pending]);
  // The clip can also end by itself, which leaves nothing in it to choose.
  useEffect(() => { if (pending && !playing && menu) { setMenu(false); focusCard(); } }, [playing]);
  // The trusted text fallback acknowledges only after that side is committed.
  useLayoutEffect(() => { if (frameFailed) markShown(); }, [frameFailed, showing, side]);
  useEffect(() => {
    if (!menu && !leechOpen) return;
    const outside = (event: PointerEvent) => {
      if (menu && !menuRef.current?.contains(event.target as Node) && !menuButton.current?.contains(event.target as Node)) { actionTarget.current = null; setMenu(false); }
      if (leechOpen && !(event.target as Element).closest?.(".st-leech-pop") && !leechButton.current?.contains(event.target as Node)) openLeech(false);
    };
    const escape = (event: KeyboardEvent) => { if (event.key === "Escape") { event.preventDefault(); event.stopImmediatePropagation(); if (menu) actionTarget.current = null; setMenu(false); openLeech(false); (menu ? menuButton : leechButton).current?.focus(); } };
    document.addEventListener("pointerdown", outside); window.addEventListener("keydown", escape, true);
    return () => { document.removeEventListener("pointerdown", outside); window.removeEventListener("keydown", escape, true); };
  }, [menu, leechOpen]);
  function menuKeys(event: ReactKeyboardEvent) {
    const buttons = Array.from(menuRef.current?.querySelectorAll<HTMLButtonElement>("button:not(:disabled)") ?? []);
    const index = buttons.indexOf(document.activeElement as HTMLButtonElement);
    const next = event.key === "Home" ? 0 : event.key === "End" ? buttons.length - 1 : event.key === "ArrowDown" ? (index + 1) % buttons.length : event.key === "ArrowUp" ? (index + buttons.length - 1) % buttons.length : -1;
    if (next >= 0) { event.preventDefault(); buttons[next]?.focus(); }
  }
  // The card's own play buttons are enough. Offer one here only when the shown
  // side has none: hidden by the setting, or replaced by the card's text.
  const cardPlays = !frameFailed && !framePlain && !!card && (side === "question" ? card.question_html : card.answer_html).includes(" data-audio-index=");
  const pauseAudio = () => { actionTarget.current = null; audio.current?.pause(); setPlaying(false); };
  const menuItem = (label: string, key: string, run: () => void, off = false, danger = false, whileSaving = false) => <button role="menuitem" key={label} disabled={off || (!!pending && !whileSaving) || working} className={danger ? "red" : ""} onClick={() => { setMenu(false); menuButton.current?.focus(); run(); }}><span>{label}</span>{key && <kbd className="st-hint">{key}</kbd>}</button>;
  const closeLayer = () => { if (!working) {
    operationRetry.current = null; actionTarget.current = null; infoTarget.current = null; lastFlag.current = false;
    setLayer(signInRequired.current ? "signedout" : null);
    setMessage(actionRetry.current ? "The previous action may already have been saved. Try again to confirm it." : "");
  } };
  const failedOperation = operationRetry.current;
  const failedRetry = failedOperation ? async () => {
    if (operationRetry.current !== failedOperation || !alive.current || lifetime.current.signal.aborted || !identityAllowed.current || signInRequired.current || mutation.current) return;
    await failedOperation();
  } : null;
  // Read retries keep their own callback; the locked action remains available
  // after a read succeeds or its message is dismissed.
  const previousAction = working ? null : actionRetry.current;
  const retryOperation = failedRetry ?? (previousAction ? async () => {
    if (!alive.current || lifetime.current.signal.aborted || actionRetry.current !== previousAction) return;
    action(previousAction.action);
  } : null);
  const settingsRecovery = !synced && !!settingsRetry.current;
  const recoveryMessage = message || (previousAction ? "The previous action may already have been saved. Try again to confirm it." : settingsRecovery ? "Study settings could not be loaded. Refresh before grading." : "");
  const target = actionTarget.current;
  const pendingStrip = pending && (failed ? <><span>Your last answer was not saved. Check your connection.</span><div className="st-row"><StudyButton secondary disabled={refreshing} onClick={() => void confirmAnswer(pending)}>Try again</StudyButton><StudyButton secondary disabled={refreshing} onClick={() => void goBackToPending()}>Go back to that card</StudyButton></div></> : <span role="status">Saving answer…</span>);
  const elapsedSummary = duration(stats.milliseconds);
  const progress = stats.answers / Math.max(1, stats.answers + total(head.counts));
  let body: ReactNode;
  if (summary && !pending) body = <section className="st-done" tabIndex={-1} aria-label="Session finished"><div className="st-hero">{stats.cards > 0 ? <><h1>{stats.cards}</h1><p>{stats.cards === 1 ? "card" : "cards"} in {elapsedSummary}</p></> : <><h1 className="st-finished-title">Finished for now</h1><p>Nothing is left to study here.</p></>}</div>
    <div className="st-row">{(head.state.kind !== "finished" || head.state.more_ready) && <StudyButton secondary disabled={working || refreshing} onClick={() => { setSummary(false); void refresh(); focusCard(); }}>Keep going</StudyButton>}<StudyButton disabled={working} onClick={() => void done()}>{stats.answers === 0 ? "Back to decks" : "Done"}</StudyButton></div>
    {head.undo && <StudyButton plain disabled={working || refreshing} title={`Undo ${head.undo.name}`} onClick={() => history("undo")}>{/answer/i.test(head.undo.name) ? "Undo last answer" : `Undo ${head.undo.name}`}</StudyButton>}
    {recoveryMessage && <p className="outcome" role="status">{recoveryMessage} {(message || previousAction) && retryOperation && <StudyButton plain onClick={() => void retryOperation()}>Try again</StudyButton>}{settingsRecovery && <StudyButton secondary disabled={refreshing} onClick={() => void refresh()}>Refresh</StudyButton>}</p>}
  </section>;
  else body = <div className="st-rv">
    <header className="st-rbar"><StudyButton plain title="Decks" aria-label="Decks" onClick={finish}><StudyIcon name="back" /><span className="st-label">Decks</span></StudyButton><StudyButton plain disabled={!head.undo || !!pending || working || refreshing || !!editor || !!layer} title={head.undo ? `Undo ${head.undo.name}` : "Nothing to undo"} aria-label="Undo" onClick={() => history("undo")}><StudyIcon name="undo" /><span className="st-label">Undo</span></StudyButton><span className="st-spacer" />
      {leech && <StudyButton plain className="st-leech" ref={leechButton} title="Leech" aria-label="Leech" aria-expanded={leechOpen} onClick={() => openLeech(!leechOpen)}><StudyIcon name="leech" /></StudyButton>}
      <StudyButton plain disabled={!card || !!pending || working || !!editor || editorOpening || !!layer} onClick={() => void edit()}>Edit note</StudyButton>
      <StudyButton plain ref={menuButton} aria-label="More" title="More" disabled={!card || (!!pending && !playing && !menu) || working || !!editor || !!layer} aria-haspopup="menu" aria-expanded={menu} onClick={() => { if (menu) { actionTarget.current = null; setMenu(false); } else openMenu(); }}><StudyIcon name="more" /></StudyButton>
    </header>
    <div className={`st-rbody ${editor ? "editing" : ""}`}>
      <div className="st-scroller" ref={region} role="region" tabIndex={-1} aria-label={side === "question" ? "Question" : "Answer"}>
        {card ? <>
          <div className="st-marks" aria-label={[card.flag ? `Flag ${card.flag}` : "", card.marked ? "Marked" : ""].filter(Boolean).join(", ") || undefined}>{card.flag > 0 && <span className={`st-f${card.flag}`}><StudyIcon name="flag" /></span>}{card.marked && <StudyIcon name="mark" />}</div>
          {frameFailed ? <div className="st-card-fallback"><p className="muted">This card could not be displayed. Its text is shown below.</p><p>{plainText(side === "question" ? card.question_html : card.answer_html)}</p></div>
            : <StudyFrame card={card} showing={showing} side={side} zoom={local.zoom / 100} dark={dark} media={media} onMessage={event => frameMessage(event, card.render_key, showing)} onFailure={() => { if (current.current.showing === showing) setFrameFailed(true); }} onPlain={setFramePlain} />}
          {((audioBlocked || synced?.show_play_buttons) && card.audio[side].length > 0) && <div className="st-audio">{!cardPlays && card.audio[side].some(item => item.media_name !== null) && <StudyButton secondary onClick={() => void playAudio()}><StudyIcon name="play" />Play audio</StudyButton>}{card.audio[side].filter(item => item.media_name === null).map(item => <span className="muted" key={item.index}>Sound not found</span>)}</div>}
        </> : head.state.kind === "waiting" ? <section className="st-wait"><h1>Waiting for learning</h1><p>Your next learning card is ready at {clockTime(head.state.ready_at)}.</p><p className="muted">It appears here on its own. You can also stop now and come back later.</p><div className="st-row"><StudyButton secondary disabled={!!pending || working} onClick={finish}>Finish for now</StudyButton><StudyButton disabled={!!pending || refreshing || working} onClick={() => void refresh(true)}>Study it now</StudyButton></div></section> : <StudyLoading />}
      </div>
      {(editorOpening || editor) && <aside className="st-editor" aria-label="Edit note">{!editor ? <StudyLoading /> : <form id="study-edit" className="st-stack" onSubmit={event => { event.preventDefault(); void saveEditor(); }}>
        <h2>Edit note</h2>{editor.conflict && <p className="outcome error" role="alert">This note changed on another device. Your draft is still here. Copy anything you want to keep, then close and open it again.</p>}
        {editor.detail.field_names.map((name, index) => <label className="st-field" key={name}>{name}<textarea autoFocus={index === 0} rows={3} value={editor.fields[name] ?? ""} disabled={working} onChange={event => setEditor({ ...editor, fields: { ...editor.fields, [name]: event.target.value } })} /></label>)}
        <label className="st-field">Tags<input value={editor.tags} disabled={working} onChange={event => setEditor({ ...editor, tags: event.target.value })} /></label>
        <p className="muted st-small">{editor.detail.sibling_ids.length} cards use this note. Field markup is kept as written.</p>
        {message && <p role="alert">{message}</p>}<div className="st-row"><StudyButton type="submit" disabled={working || !dirty || editor.conflict}>Save changes</StudyButton><StudyButton secondary disabled={working} onClick={closeEditor}>Cancel</StudyButton></div>
      </form>}</aside>}
      {(pendingStrip || recoveryMessage) && <div className={`st-strip outcome ${failed ? "error" : ""}`} role="status">{pendingStrip || <><span>{recoveryMessage}</span>{(message || previousAction) && retryOperation && <StudyButton secondary disabled={working || refreshing} onClick={() => void retryOperation?.()}>Try again</StudyButton>}{message && <StudyButton plain onClick={() => setMessage("")}>Dismiss</StudyButton>}{(needsRefresh.current || settingsRecovery) && <StudyButton secondary disabled={refreshing} onClick={() => void refresh()}>Refresh</StudyButton>}</>}</div>}
    </div>
    <footer className="st-answer">{card && (side === "question" ? <StudyButton className="st-show" disabled={working || !!layer || menu || !!editor || editorOpening || leechOpen || presented?.showing !== showing || presented?.side !== "question"} onClick={reveal}>Show answer</StudyButton> : <div className="st-rate" role="group" aria-label="Rate your answer">{ratings.map((rating, index) => <button key={rating} className={`a${index + 1}`} disabled={disabled} aria-label={`${ratingNames[rating]}${card.practice ? "" : `, ${card.labels[rating]}`}`} onClick={() => rate(rating)}><span>{ratingNames[rating]}</span>{!card.practice && <small>{card.labels[rating]}</small>}</button>)}</div>)}</footer>
    {local.progress && <div className="st-progress" role="progressbar" aria-label="Session progress" aria-valuemin={0} aria-valuemax={100} aria-valuenow={Math.round(progress * 100)}><i style={{ width: `${progress * 100}%` }} /></div>}
  </div>;
  return <div className="st-review-root">{identityReady ? body : <section className="st-stack" aria-label="Checking account"><p>{identityError || "Checking your account…"}</p>{identityError && <StudyButton onClick={() => void revalidateIdentity()}>Try again</StudyButton>}</section>}<p key={announcementSerial} className="sr-only" role="status" aria-live="polite">{identityReady ? announcement : ""}</p>
    {identityReady && !signInRequired.current && <>{menu && target && <div className="st-menu" ref={menuRef} role="menu" aria-label="More" onKeyDown={menuKeys}>
      {menuItem("Edit note", "E", () => void edit(target))}{menuItem(target.marked ? "Unmark note" : "Mark note", "*", () => action({ kind: "mark", note_id: target.note_id, marked: !target.marked }))}<hr />
      <div className="st-flags" role="group" aria-label="Flag">{Array.from({ length: 8 }, (_, i) => <button key={i} role="menuitemradio" disabled={!!pending || working} aria-label={i === 0 ? "Remove flag" : `Flag ${i}`} aria-checked={target.flag === i} className={`st-f${i}`} onClick={() => action({ kind: "flag", card_id: target.card_id, flag: target.flag === i ? 0 : i as StudyCard["flag"] })}>{i === 0 ? "×" : <StudyIcon name="flag" />}</button>)}</div><hr />
      {menuItem("Bury card", "-", () => action({ kind: "bury_card", card_id: target.card_id }))}{target.note_card_count > 1 && menuItem("Bury note", "=", () => action({ kind: "bury_note", note_id: target.note_id }))}
      {menuItem("Suspend card", "@", () => action({ kind: "suspend_card", card_id: target.card_id }))}{target.note_card_count > 1 && menuItem("Suspend note", "!", () => action({ kind: "suspend_note", note_id: target.note_id }))}<hr />
      {menuItem("Set due date", "D", () => openActionLayer("due", target))}{menuItem("Forget card", "G", () => openActionLayer("forget", target))}{menuItem("Card info", "I", () => void openInfo(target.card_id))}{menuItem("Previous card info", "P", () => void openInfo(previous), !previous)}{menuItem("Replay audio", "R", () => { actionTarget.current = null; void playAudio(); }, !target.audio[side].length)}{playing && menuItem("Pause audio", "5", pauseAudio, false, false, true)}<hr />
      {menuItem("Keyboard shortcuts", "?", () => setLayer("keys"))}<hr />{menuItem("Delete note", "", () => { if (target.note_card_count > 1) openActionLayer("delete", target); else action({ kind: "delete_note", note_id: target.note_id, note_revision: target.note_revision, note_card_count: target.note_card_count }); }, false, true)}
    </div>}
    {leechOpen && leech && <section className="st-menu st-leech-pop st-stack" aria-label="Leech details"><h2>Leech</h2><p className="st-leech-question">{leech.question}</p><p className="muted st-small">Previous card · forgotten {leech.lapses} times</p><p>{leech.suspended ? "Tagged “leech” and suspended until you unsuspend it." : "Tagged “leech” so you can rework it later."}</p><StudyButton secondary disabled={dirty || working} onClick={() => { if (dirty || mutation.current) return; const path = `/browse?card_id=${encodeURIComponent(leech.card_id)}`; if (pendingRef.current) { setLayer("leave"); return; } bypassGuard.current = true; stopAudio(); props.go(path); }}>Show in Browse</StudyButton></section>}
    {layer === "keys" && <Shortcuts singleKeys={local.keys} close={closeLayer} />}
    {layer === "due" && target && <StudyDialog title="Set due date" close={closeLayer} locked={working}><form className="st-stack" onSubmit={event => { event.preventDefault(); if (dueValid) action({ kind: "set_due", card_id: target.card_id, days: due }); }}><label className="st-field">Days from today<input value={due} onChange={event => setDue(event.target.value)} disabled={working} aria-describedby="study-due-help" /></label><p className="muted st-small" id="study-due-help">0 is today. 3-7 picks a random day in that range. Add ! to also change the interval.</p>{message && <p role="alert">{message}</p>}<div className="st-actions"><StudyButton secondary disabled={working} onClick={closeLayer}>Cancel</StudyButton><StudyButton type="submit" disabled={!dueValid || working}>Set due date</StudyButton></div></form></StudyDialog>}
    {layer === "forget" && target && <StudyDialog title="Forget this card?" close={closeLayer} locked={working}><p>The card becomes new again. Its review history is kept.</p><label><input type="checkbox" checked={restorePosition} disabled={working} onChange={event => setRestorePosition(event.target.checked)} /> Restore original position</label><label><input type="checkbox" checked={resetCounts} disabled={working} onChange={event => setResetCounts(event.target.checked)} /> Reset repetition and lapse counts</label>{message && <p role="alert">{message}</p>}<div className="st-actions"><StudyButton secondary disabled={working} onClick={closeLayer}>Cancel</StudyButton><StudyButton disabled={working} onClick={() => action({ kind: "forget", card_id: target.card_id, restore_position: restorePosition, reset_counts: resetCounts })}>Forget card</StudyButton></div></StudyDialog>}
    {layer === "delete" && target && <StudyDialog title={`Delete “${plainText(target.question_html).slice(0, 100)}”?`} close={closeLayer} locked={working}><p>Its {target.note_card_count} cards will also be deleted. Your other devices remove them when they sync.</p>{message && <p role="alert">{message}</p>}<div className="st-actions"><StudyButton secondary disabled={working} onClick={closeLayer}>Cancel</StudyButton><StudyButton danger disabled={working} onClick={() => action({ kind: "delete_note", note_id: target.note_id, note_revision: target.note_revision, note_card_count: target.note_card_count })}>Delete note</StudyButton></div></StudyDialog>}
    {layer === "info" && <StudyDialog title={infoId === previous ? "Previous card info" : "Card info"} close={closeLayer} wide>{!info ? <><StudyLoading />{message && <p role="alert">{message} {failedRetry && <StudyButton secondary onClick={() => void failedRetry()}>Try again</StudyButton>}</p>}</> : <><dl className="st-facts">{[["Deck", info.deck], ["Note type", info.note_type], ["Card type", info.card_type], ["State", info.state], ["Added", new Date(info.added_at).toLocaleString()], ["Due", info.due ?? "—"], ["Interval", info.interval ?? "—"], ["Reviews", String(info.reviews)], ["Lapses", String(info.lapses)]].map(([label, value]) => <div key={label}><dt>{label}</dt><dd>{value}</dd></div>)}</dl><h3>History</h3><div className="st-history"><table><thead><tr><th>Date</th><th>Rating</th><th>Interval</th><th>Time</th></tr></thead><tbody>{info.history.map((row, i) => <tr key={i}><td>{new Date(row.at).toLocaleString()}</td><td>{row.rating ? ratingNames[row.rating] : "—"}</td><td>{row.interval}</td><td>{duration(row.milliseconds)}</td></tr>)}</tbody></table>{info.history.length === 0 && <p className="muted">No reviews yet</p>}</div></>}<div className="st-actions"><StudyButton secondary onClick={closeLayer}>Close</StudyButton></div></StudyDialog>}
    </>}
    {(signInRequired.current && layer !== "leave") && <StudyDialog title="Sign in to continue" close={() => {}} locked><p>Your session ended. {pending ? "Your last answer is waiting on this page and is saved after you sign in." : "Sign in to continue studying."}</p><CredentialsForm mode="login" token="" clearToken={() => {}} onLogin={reauthenticated} onSuccess={() => {}} support={props.support} link={(href, label) => <a href={href} onClick={event => { if (pendingRef.current) { event.preventDefault(); setLayer("leave"); } }}>{label}</a>} /><StudyButton secondary onClick={() => setLayer("leave")}>Leave without saving</StudyButton></StudyDialog>}
    {layer === "replaced" && <StudyDialog title="Your collection was replaced" close={() => {}} locked><p>A device uploaded a new copy, or a backup was restored. This answer was not saved. Start again with the current collection.</p><div className="st-actions"><StudyButton onClick={() => { bypassGuard.current = true; props.onDone(); }}>Back to Study</StudyButton></div></StudyDialog>}
    {identityReady && !signInRequired.current && layer === "limit" && <StudyDialog title={`${Math.max(1, Math.floor((started.time_limit_seconds ?? stats.milliseconds / 1000) / 60))} minutes`} close={closeLayer}><p>You studied {stats.cards} cards in {Math.max(1, Math.floor(stats.milliseconds / 60000))} minutes.</p><div className="st-actions"><StudyButton secondary onClick={() => { setLayer(null); setSummary(true); stopAudio(); }}>Finish</StudyButton><StudyButton onClick={() => { setLayer(null); focusCard(); }}>Continue</StudyButton></div></StudyDialog>}
    {layer === "leave" && <StudyDialog title="Leave without confirming your answer?" close={closeLayer}><p>Your last answer may already have been saved. Leaving discards the waiting answer on this page. You can check the current queue when you return.</p><div className="st-actions"><StudyButton secondary onClick={closeLayer}>Stay here</StudyButton><StudyButton danger onClick={() => { clearPrivate(); bypassGuard.current = true; props.onDone(); }}>Leave without saving</StudyButton></div></StudyDialog>}
    {identityReady && !signInRequired.current && layer === "discard" && <StudyDialog title="Discard your changes?" close={closeLayer}><p>The note keeps its saved text.</p><div className="st-actions"><StudyButton secondary onClick={closeLayer}>Keep editing</StudyButton><StudyButton danger onClick={() => { setEditor(null); setLayer(null); focusCard(); }}>Discard</StudyButton></div></StudyDialog>}
    {!signInRequired.current && layer === "busy" && <StudyDialog title="The collection is busy" close={closeLayer}><p>A device is syncing. Wait for it to finish, then start again.</p><div className="st-actions"><StudyButton secondary onClick={closeLayer}>Cancel</StudyButton><StudyButton disabled={!failedRetry} onClick={() => { setLayer(null); void failedRetry?.(); }}>Try again</StudyButton></div></StudyDialog>}
    {identityReady && !signInRequired.current && layer === "link" && <StudyDialog title="Open this link?" close={closeLayer}><p>The card asks to open this address in a new tab.</p><p className="st-link-destination">{link}</p><div className="st-actions"><StudyButton secondary onClick={closeLayer}>Cancel</StudyButton><StudyButton onClick={() => { window.open(link, "_blank", "noopener,noreferrer"); setLayer(null); }}>Open link</StudyButton></div></StudyDialog>}
  </div>;
}
