// SPDX-License-Identifier: MIT
import { useEffect, useLayoutEffect, useRef, useState } from "react";
import type { ReactNode } from "react";
import type { Me } from "./api";
import { asError, errorMessage } from "./api";
import type { PasskeySupport } from "./passkeys";
import { CredentialsForm } from "./forms";
import { minutesWest, requestId, studyApi } from "./study-api";
import { StudyActivity } from "./study-activity";
import { StudySettings } from "./study-settings";
import { StudyReview } from "./study-review";
import type { CustomRequest, CustomStudy, DeckActionRequest, DeckNode, Overview, ReceiptStarted, ResumeMetadata, ResumeRequest, Scope, Started } from "./study-types";
import { clockTime, Count, duration, StudyButton, StudyDialog, StudyIcon, StudyLoading, total } from "./study-ui";
import "./study.css";
export interface StudyProps { me: Me; path: string; visit: number; go: (path: string, message?: string, replace?: boolean) => void; guardNavigation: (guard: (() => boolean) | null) => void; onIdentity: (me: Me | null) => void; support: PasskeySupport }
const flatten = (decks: DeckNode[]): DeckNode[] => decks.flatMap(deck => [deck, ...flatten(deck.children)]);
export function Study(props: StudyProps) {
  const { me, path, visit, go } = props;
  const [overview, setOverview] = useState<Overview | null>(null), [session, setSession] = useState<Started | null>(null);
  const [reviewKey, setReviewKey] = useState(0);
  const [busy, setBusy] = useState(false), [notice, setNotice] = useState(""), [error, setError] = useState(""), [dialog, setDialog] = useState<"busy" | "unsupported" | "prepare" | "signedout" | null>(null);
  const [customDeck, setCustomDeck] = useState<string | null>(null), [customKind, setCustomKind] = useState<CustomStudy["kind"]>("more_new"), [number, setNumber] = useState("10"), [customMessage, setCustomMessage] = useState("");
  const [customRequest, setCustomRequest] = useState<CustomRequest | null>(null), [abandonCustom, setAbandonCustom] = useState(false);
  const pendingCustom = useRef<CustomRequest | null>(null);
  function retainCustom(request: CustomRequest | null) { pendingCustom.current = request; setCustomRequest(request); }
  function allowCustomNavigation() {
    const request = pendingCustom.current;
    if (!request) return true;
    openCustom(request.deck_id); return false;
  }
  const navigate = (destination: string) => { if (allowCustomNavigation()) go(destination); };
  useLayoutEffect(() => {
    if (!customRequest) return;
    props.guardNavigation(allowCustomNavigation);
    // W14 keeps the deck selection in memory. Warn before reload or closing
    // the page rather than silently losing an ambiguous custom write.
    const unload = (event: BeforeUnloadEvent) => { if (pendingCustom.current) { event.preventDefault(); event.returnValue = ""; } };
    window.addEventListener("beforeunload", unload);
    return () => { props.guardNavigation(null); window.removeEventListener("beforeunload", unload); };
  }, [customRequest, props.guardNavigation]);
  const customMaximum = customKind === "forgotten" ? 30 : 9999;
  const customValid = customKind === "practice" || (/^[1-9]\d{0,3}$/.test(number) && Number(number) <= customMaximum);
  const [expanded, setExpanded] = useState<Record<string, boolean>>(() => { try { const stored: unknown = JSON.parse(localStorage.getItem(`meguri.study.decks.${me.id}`) ?? "{}"); return stored && typeof stored === "object" && !Array.isArray(stored) ? Object.fromEntries(Object.entries(stored).filter((entry): entry is [string, boolean] => typeof entry[1] === "boolean")) : {}; } catch { return {}; } });
  const activePath = useRef(path); activePath.current = path;
  const alive = useRef(true), writing = useRef(false), retry = useRef<(() => Promise<void>) | null>(null), read = useRef<AbortController | null>(null);
  const customPrepared = useRef(false), deckRequest = useRef<DeckActionRequest | null>(null), projectedAt = useRef(performance.now());
  const resumeKey = `meguri.study.resume.${me.id}`;
  function remember(started: Started) {
    setSession(started);
    const metadata: ResumeMetadata = { session_id: started.session_id, generation: started.generation, recovery: started.recovery ?? null };
    try { sessionStorage.setItem(resumeKey, JSON.stringify(metadata)); } catch { /* Server discovery still permits recovery without browser storage. */ }
  }
  function beginSession(started: Started) {
    setReviewKey(value => value + 1); remember(started);
  }
  function forgetSession() { setSession(null); try { sessionStorage.removeItem(resumeKey); } catch { /* Browser storage is optional. */ } }
  async function recover(metadata: ResumeMetadata | null, signal?: AbortSignal) {
    const body: ResumeRequest = { session_id: metadata?.session_id ?? null, generation: metadata?.generation ?? null, recovery: metadata?.recovery ?? null, minutes_west: minutesWest() };
    const result = await studyApi("resume", body, me.id, signal);
    if (!alive.current || signal?.aborted) return;
    if (result.result === "resumed") { beginSession(result.started); go("/study/session", undefined, true); }
    else { forgetSession(); go("/study", result.result === "displaced" ? "Another tab took over this study session." : "This study session is no longer available. Choose what to study.", true); }
  }
  function fail(caught: unknown, operation: () => Promise<void> = load) {
    retry.current = operation;
    const problem = asError(caught);
    if (problem.status === 401) setDialog("signedout");
    else if (problem.code === "stale_authority") { setSession(null); setOverview(null); props.onIdentity(null); go("/login", "Your account changed. Sign in again.", true); }
    else if (problem.code === "study_unavailable") { setSession(null); go("/collection", undefined, true); }
    else if (problem.code === "generation_changed") { forgetSession(); go("/study", "The collection changed. Choose what to study.", true); }
    else if (problem.code === "collection_busy") setDialog("busy");
    else if (problem.code === "preset_unsupported" || problem.code === "fsrs_policy_pending") setDialog("unsupported");
    else if (problem.code === "fsrs_prepare_failed") setDialog("prepare");
    else setError(errorMessage(problem));
  }
  async function load() {
    read.current?.abort(); const controller = new AbortController(); read.current = controller;
    try { const value = await studyApi("overview", { minutes_west: minutesWest() }, me.id, controller.signal);
      if (!controller.signal.aborted && alive.current) { setOverview(value); projectedAt.current = performance.now(); setError(""); retry.current = null; }
    } catch (caught) { if (!controller.signal.aborted && alive.current) fail(caught, load); }
  }
  useEffect(() => { if (path !== "/study/session" && path !== "/study/settings") void load(); }, [path, visit]);
  useEffect(() => {
    const expired = () => { if (activePath.current !== "/study/session") setDialog("signedout"); }; window.addEventListener("meguri-study-signout", expired);
    return () => { alive.current = false; read.current?.abort(); window.removeEventListener("meguri-study-signout", expired); };
  }, []);
  useEffect(() => {
    if (path !== "/study/session" || session) return;
    const controller = new AbortController();
    let metadata: ResumeMetadata | null = null;
    try {
      const stored = JSON.parse(sessionStorage.getItem(resumeKey) ?? "null") as ResumeMetadata | null;
      if (stored && typeof stored.session_id === "string" && typeof stored.generation === "string") metadata = stored;
    } catch { /* Discover the server's current session when metadata is unavailable. */ }
    const operation = async () => { retry.current = null; try { await recover(metadata, controller.signal); } catch (caught) { if (!controller.signal.aborted && alive.current) fail(caught, operation); } };
    void operation();
    return () => controller.abort();
  }, [path, session]);
  useEffect(() => {
    if (!overview || path === "/study/session" || path === "/study/settings") return;
    const deadline = Math.min(overview.next_day_at, overview.next_learning_at ?? Infinity);
    const delay = Math.max(1000, deadline - overview.server_now - (performance.now() - projectedAt.current));
    const timer = setTimeout(() => void load(), Math.min(delay, 2147483647));
    const visible = () => { if (document.visibilityState === "visible") void load(); };
    document.addEventListener("visibilitychange", visible);
    return () => { clearTimeout(timer); document.removeEventListener("visibilitychange", visible); };
  }, [overview, path]);
  async function transact(operation: () => Promise<void>) {
    if (writing.current) return; writing.current = true; setBusy(true); setError(""); setNotice(""); retry.current = null;
    try { await operation(); } catch (caught) { if (alive.current) fail(caught, () => transact(operation)); }
    finally { writing.current = false; if (alive.current) setBusy(false); }
  }
  useEffect(() => setNotice(""), [path]);
  function closeDialog() {
    setDialog(null);
    // Without a session there is no review to go back to.
    if (path === "/study/session" && !session) go("/study", undefined, true);
  }
  function start(scope: Scope) {
    if (!overview || !allowCustomNavigation()) return;
    const generation = overview.generation;
    const request = { generation, scope, minutes_west: minutesWest() };
    void transact(async () => {
      await studyApi("prepare", { generation }, me.id);
      if (!alive.current) return;
      const started = await studyApi("start", request, me.id);
      if (alive.current) { setDialog(null); beginSession(started); go("/study/session"); }
    });
  }
  function deckAction(deck: DeckNode, kind: DeckActionRequest["action"]["kind"]) {
    if (!overview || !allowCustomNavigation()) return;
    const generation = overview.generation;
    const previous = deckRequest.current;
    const request: DeckActionRequest = previous?.generation === generation && previous.action.deck_id === deck.deck_id && previous.action.kind === kind ? previous : { generation, action_id: requestId(), action: { deck_id: deck.deck_id, kind }, minutes_west: minutesWest() };
    deckRequest.current = request;
    void transact(async () => { await studyApi("deck-action", request, me.id); if (!alive.current) return; deckRequest.current = null; await load(); setNotice(kind === "unbury" ? "Cards unburied" : kind === "rebuild" ? "Deck rebuilt" : "Cards returned to their decks"); });
  }
  function custom() {
    if (writing.current) return;
    if (!customDeck || !overview || !customValid) return;
    const value: CustomStudy = customKind === "practice" ? { kind: "practice" } : customKind === "more_new" ? { kind: "more_new", count: Number(number) } : { kind: customKind, days: Number(number) };
    const request: CustomRequest = customRequest ?? { generation: overview.generation, action_id: requestId(), deck_id: customDeck, custom: value, minutes_west: minutesWest() };
    retainCustom(request);
    void transact(async () => {
      if (!customPrepared.current) {
        await studyApi("prepare", { generation: request.generation }, me.id); if (!alive.current) return;
        customPrepared.current = true;
      }
      const result = await studyApi("custom", request, me.id); if (!alive.current) return;
      retainCustom(null); customPrepared.current = false;
      if (result.result === "started") {
        setCustomDeck(null);
        const committed: Started | ReceiptStarted = result.started;
        if (committed.head) { beginSession({ ...committed, head: committed.head }); go("/study/session"); }
        else {
          setNotice("Custom study was saved.");
          // Retry recovery alone after this acknowledged receipt, never custom.
          const operation = () => recover({ session_id: committed.session_id, generation: committed.generation, recovery: committed.recovery ?? null });
          try { await operation(); } catch (caught) { if (alive.current) fail(caught, () => transact(operation)); }
        }
      }
      else setCustomMessage(request.custom.kind === "ahead" ? "No cards come up in that many days." : request.custom.kind === "forgotten" ? "You have not answered Again to any card today." : request.custom.kind === "practice" ? "There are no cards to practice." : "There are no more new cards in this deck.");
    });
  }
  function toggle(deck: DeckNode, open: boolean) {
    const next = { ...expanded, [deck.deck_id]: open }; setExpanded(next);
    try { localStorage.setItem(`meguri.study.decks.${me.id}`, JSON.stringify(next)); } catch { /* Expansion is optional browser state. */ }
  }
  const deckPath = (id: string) => `/study/deck?id=${encodeURIComponent(id)}`;
  const browse = (id: string, state?: string) => navigate(`/browse?study_deck_id=${encodeURIComponent(id)}${state ? `&state=${state}` : ""}`);
  function rows(decks: DeckNode[], level = 0): ReactNode {
    return decks.map(deck => {
      const open = expanded[deck.deck_id] ?? (allDecks.length <= 50 || level === 0), n = total(deck.counts);
      return <div key={deck.deck_id}><div className={`st-deck ${n === 0 ? "idle" : ""}`}>
        <div className="st-dname" style={{ paddingLeft: `${level * 1.25}rem` }}>{deck.children.length ? <button className="st-tri" aria-expanded={open} aria-label={`Subdecks of ${deck.name}`} onClick={() => toggle(deck, !open)}><StudyIcon name="chevron" /></button> : <span className="st-pad" />}
          <button className="st-open" onClick={() => navigate(deckPath(deck.deck_id))}>{deck.name.split("::").at(-1)}</button></div>
        {(["new", "learning", "review"] as const).map(kind => <div className="st-n" key={kind}><Count kind={kind} value={deck.counts[kind]} /></div>)}
        <StudyButton secondary disabled={busy || n === 0} onClick={() => start({ deck_id: deck.deck_id })} aria-label={`Study ${deck.name}`}>Study</StudyButton>
        <button className="st-one" aria-label={`Open ${deck.name}, ${n} ${n === 1 ? "card" : "cards"}`} onClick={() => navigate(deckPath(deck.deck_id))}><span>{n || ""}</span><span aria-hidden="true">›</span></button>
      </div>{open && rows(deck.children, level + 1)}</div>;
    });
  }
  const allDecks = flatten(overview?.decks ?? []), deckId = new URLSearchParams(location.search).get("id"), deck = allDecks.find(item => item.deck_id === deckId);
  const waiting = overview ? total(overview.waiting) : 0;
  const waitingDecks = overview?.decks.filter(item => total(item.counts) > 0).length ?? 0;
  function openCustom(id: string) {
    const request = pendingCustom.current;
    setCustomDeck(request?.deck_id ?? id); setCustomMessage(""); setAbandonCustom(false);
    if (request) {
      setCustomKind(request.custom.kind);
      if (request.custom.kind !== "practice") setNumber(String(request.custom.kind === "more_new" ? request.custom.count : request.custom.days));
    }
  }
  // Recovery may rotate the server ID while the current review stays alive.
  if (path === "/study/session" && session) return <StudyReview key={reviewKey} {...props} started={session} onSession={remember} onDone={() => { forgetSession(); go("/study"); }} onLost={message => { forgetSession(); go("/study", message, true); }} />;
  if (path === "/study/settings") return <StudySettings key={visit} account={me.id} go={go} fail={caught => {
    const problem = asError(caught);
    if (problem.status === 401 || problem.code === "stale_authority") { props.onIdentity(null); go("/login", "Sign in to continue.", true); }
    // Settings shows its other errors itself. A dialog would only open later.
    else if (problem.code === "generation_changed" || problem.code === "study_unavailable") fail(caught);
  }} />;
  return <div className="st-page st-stack" aria-busy={busy}>
    {path === "/study/deck" && <StudyButton plain className="st-crumb" onClick={() => navigate("/study")}><StudyIcon name="back" />Study</StudyButton>}
    <div className="st-head"><div className="st-title"><h1>{path === "/study/deck" ? deck?.name ?? "Deck" : "Study"}</h1>
      {path !== "/study/deck" && overview && waiting > 0 && <p className="muted">{waiting.toLocaleString()} {waiting === 1 ? "card" : "cards"} in {waitingDecks} {waitingDecks === 1 ? "deck" : "decks"} · about {Math.max(1, Math.round(overview.estimated_seconds / 60))} min</p>}</div>
      {path !== "/study/deck" && <div className="st-row"><StudyButton secondary className="st-iconbtn" aria-label="Study settings" title="Study settings" onClick={() => navigate("/study/settings")}><svg className="st-icon" viewBox="0 0 24 24" fill="none" stroke="currentColor" strokeWidth="1.5" strokeLinecap="round" strokeLinejoin="round" aria-hidden="true" focusable="false"><path d="M4 6h4m4 0h8M4 12h10m4 0h2M4 18h2m4 0h10" /><circle cx="10" cy="6" r="2" /><circle cx="16" cy="12" r="2" /><circle cx="8" cy="18" r="2" /></svg></StudyButton>
        {waiting > 0 && <StudyButton disabled={busy} onClick={() => start({ all: true })}>Study</StudyButton>}</div>}</div>
    {notice && <p role="status" className="outcome">{notice}</p>}
    {error && <p role="status" className="outcome">{error} <StudyButton plain disabled={busy} onClick={() => void (retry.current ?? load)()}>Try again</StudyButton></p>}
    {!overview ? <StudyLoading /> : path === "/study/deck" ? !deck ? <p>This deck is no longer available. <StudyButton plain onClick={() => navigate("/study")}>Back to Study</StudyButton></p> : <>
      <section className="st-card st-stack"><div className="st-tri3">{(["new", "learning", "review"] as const).map(kind => <div key={kind}><b><Count kind={kind} value={deck.counts[kind]} /></b><span className="muted">{kind === "new" ? "New" : kind === "learning" ? "Learning" : "To review"}</span></div>)}</div>
        {deck.filtered && <p className="muted">A temporary deck. Each card goes back to its own deck after you answer it.</p>}{deck.total_cards === 0 && <p>This deck has no cards.</p>}
        <div className="st-row"><StudyButton disabled={busy || total(deck.counts) === 0} onClick={() => start({ deck_id: deck.deck_id })}>Study</StudyButton>{deck.filtered ? <><StudyButton secondary disabled={busy} onClick={() => deckAction(deck, "rebuild")}>Rebuild</StudyButton><StudyButton plain disabled={busy} onClick={() => deckAction(deck, "return_cards")}>Return cards to their decks</StudyButton></> : <StudyButton secondary disabled={busy} onClick={() => openCustom(deck.deck_id)}>Custom study</StudyButton>}</div>
      </section><div className="st-two">{deck.children.length > 0 && <section className="st-card"><h2>Subdecks</h2>{deck.children.map(child => <button key={child.deck_id} className="st-linkrow" onClick={() => navigate(deckPath(child.deck_id))}><span>{child.name.split("::").at(-1)}</span><span>{total(child.counts)} ›</span></button>)}</section>}
        <section className="st-card"><h2>Cards</h2><button className="st-linkrow" onClick={() => browse(deck.deck_id)}><span>All cards</span><span>{deck.total_cards} ›</span></button><button className="st-linkrow" onClick={() => browse(deck.deck_id, "suspended")}><span>Suspended</span><span>{deck.suspended} ›</span></button><button className="st-linkrow" onClick={() => browse(deck.deck_id, "buried")}><span>Buried until tomorrow</span><span>{deck.buried} ›</span></button>{deck.buried > 0 && <StudyButton secondary disabled={busy} onClick={() => deckAction(deck, "unbury")}>Unbury</StudyButton>}</section>
      </div>
    </> : !allDecks.some(item => item.total_cards > 0) ? <section className="st-card st-empty"><h2>No cards yet</h2><p>Sync a device to bring your decks here, or add a note in Browse.</p><div className="st-row"><StudyButton onClick={() => navigate("/connection")}>Connect a device</StudyButton><StudyButton secondary onClick={() => navigate("/browse")}>Open Browse</StudyButton></div></section> : <>
      {waiting === 0 && <section className="st-card st-stack"><h2>Nothing to study right now</h2><p className="muted">{overview.next_learning_at ? `Next learning card at ${clockTime(overview.next_learning_at)}.` : `New cards and reviews arrive tomorrow at ${clockTime(overview.next_day_at)}.`}</p><div><StudyButton secondary disabled={busy} onClick={() => openCustom(overview.decks.find(item => !item.filtered)?.deck_id ?? overview.decks[0]!.deck_id)}>Custom study</StudyButton></div></section>}
      <section className="st-stack"><h2 className="sr-only">Decks</h2><div className="st-card st-decks"><div className="st-dhead"><span>Deck</span><span>New</span><span>Learning</span><span>To review</span><span /></div>{rows(overview.decks)}</div></section>
      <div className="st-two"><StudyActivity days={overview.activity} serverNow={overview.server_now} /><section className="st-card st-stack"><h2>Studied today</h2><div className="st-today-bar"><i style={{ width: `${100 * overview.studied_today.cards / Math.max(1, overview.studied_today.cards + total(overview.waiting))}%` }} /></div><p>{overview.studied_today.cards ? `${overview.studied_today.cards} ${overview.studied_today.cards === 1 ? "card" : "cards"} in ${duration(overview.studied_today.milliseconds)}` : "No cards yet today"}</p></section></div>
      <p className="muted st-small">Reviews from your other devices appear here after those devices sync.</p>
    </>}
    {busy && <StudyLoading />}
    {customDeck && <StudyDialog title="Custom study" close={() => { if (!busy) setCustomDeck(null); }} locked={busy}>
      <form className="st-stack" onSubmit={event => { event.preventDefault(); if (!abandonCustom) custom(); }}><label className="st-field">Deck<select disabled={busy || customRequest !== null || path === "/study/deck"} value={customDeck} onChange={event => { setCustomDeck(event.target.value); setCustomMessage(""); }}>{allDecks.filter(item => !item.filtered).map(item => <option key={item.deck_id} value={item.deck_id}>{item.name}</option>)}</select></label>
        {([["more_new", "Study more new cards today", "Raises today’s limit. Tomorrow goes back to normal."], ["ahead", "Review ahead", "Cards that come up in the next days."], ["forgotten", "Review forgotten cards", "Cards you answered Again."], ["practice", "Practice all cards", "Does not change when cards come back."]] as const).map(([kind, label, help]) => <label className="st-radio" key={kind}><input type="radio" name="custom-kind" checked={customKind === kind} disabled={busy || customRequest !== null} onChange={() => { setCustomKind(kind); setCustomMessage(""); }} /><span>{label}</span><span className="muted st-small">{help}</span></label>)}
        {customKind !== "practice" && <label className="st-field">{customKind === "more_new" ? "Number of cards" : "Days"}<input type="number" min={1} max={customMaximum} step={1} required value={number} disabled={busy || customRequest !== null} onChange={event => { setNumber(event.target.value); setCustomMessage(""); }} /></label>}
        {customRequest && !busy && <p role="status">This request is unresolved and may already have changed your collection. Try again to check the same request.</p>}
        {customMessage && <p role="status">{customMessage}</p>}{error && <p role="alert">{error}</p>}
        {abandonCustom ? <><p role="alert">Abandoning does not undo this request. Starting another request may increase today’s limit again.</p><div className="st-actions"><StudyButton secondary onClick={() => setAbandonCustom(false)}>Keep request</StudyButton><StudyButton onClick={() => { retainCustom(null); customPrepared.current = false; setAbandonCustom(false); setError(""); retry.current = null; }}>Confirm abandonment</StudyButton></div></> : <div className="st-actions"><StudyButton secondary disabled={busy} onClick={() => setCustomDeck(null)}>Cancel</StudyButton>{customRequest && <StudyButton plain disabled={busy} onClick={() => setAbandonCustom(true)}>Abandon request</StudyButton>}<StudyButton type="submit" disabled={busy || !customValid}>{customRequest && !busy ? "Try again" : "Study"}</StudyButton></div>}
      </form>
    </StudyDialog>}
    {dialog && <StudyDialog title={dialog === "busy" ? "The collection is busy" : dialog === "unsupported" ? "This deck can’t be studied here yet" : dialog === "prepare" ? "Could not prepare study" : "Sign in to continue"} close={closeDialog} locked={dialog === "signedout" || busy}>
      <p>{dialog === "busy" ? "A device is syncing. Wait for it to finish, then start again." : dialog === "unsupported" ? "Its preset uses a setting that this server does not support. You can study it in the Meguri app." : dialog === "prepare" ? "Study could not be prepared. Your collection has not changed. Browse is still available." : "Your session ended. Sign in to continue."}</p>
      {dialog === "signedout" ? <CredentialsForm mode="login" token="" clearToken={() => {}} onLogin={identity => { setSession(null); setOverview(null); props.onIdentity(identity); setDialog(null); if (identity.id === me.id) void load(); }} onSuccess={() => {}} support={props.support} link={(href, label) => <a href={href}>{label}</a>} /> : <div className="st-actions"><StudyButton secondary disabled={busy} onClick={closeDialog}>{dialog === "unsupported" ? "Close" : "Cancel"}</StudyButton>{dialog !== "unsupported" && <StudyButton disabled={busy} onClick={() => { setDialog(null); void (retry.current ?? load)(); }}>Try again</StudyButton>}</div>}
    </StudyDialog>}
  </div>;
}
