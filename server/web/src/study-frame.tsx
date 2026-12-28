// SPDX-License-Identifier: MIT
import { useEffect, useLayoutEffect, useRef, useState } from "react";
import type { FromFrame, StudyCard, ToFrame } from "./study-types";
import { FrameMessageBudget, frameMediaTypes, frameMessage } from "./study-frame-protocol";
import { sideHTML, textOnly } from "./study-frame-content";
import { sideMedia } from "./study-frame-media";
import { studyMathComponents } from "./study-frame-math";
import "./study-frame.css";

export interface StudyFrameProps {
  card: StudyCard;
  showing: number;
  side: "question" | "answer";
  zoom: number;
  dark: boolean;
  media: (name: string) => Promise<Blob>;
  onMessage: (message: FromFrame) => void;
  onFailure: () => void;
  /** Whether the frame shows the card's text only, without its controls.
   * Reported again whenever the frame starts over. */
  onPlain: (plain: boolean) => void;
}
const route = "/study/card-frame";
/** Decoding a large image on a phone can take several hundred milliseconds.
 * This only detects a frame that stopped answering; the server owns the
 * rendering budget (W14.6). */
const showDeadline = 5000;

/** One element, a new document and private port for each showing. Nothing
 * from a previous document can reach the new port, including queued messages. */
export function StudyFrame(props: StudyFrameProps) {
  const iframe = useRef<HTMLIFrameElement>(null);
  const latest = useRef(props);
  const update = useRef<(() => void) | null>(null);
  const [plain, setPlain] = useState(false);
  const [unreadable, setUnreadable] = useState(false);
  const [remote, setRemote] = useState(false);
  useLayoutEffect(() => { latest.current = props; });

  useEffect(() => {
    const frame = iframe.current;
    if (!frame) return;
    let stopped = false, port: MessagePort | null = null, ready = false, expectingLoad = true;
    let key = "", side: "question" | "answer" = "question", shown = false, failures = 0, text = "", revision = 0;
    let appearance = "", rendering = false, notifyShown = false;
    let timer: ReturnType<typeof setTimeout> | undefined;
    const cache = new Map<string, Blob>();
    const bytes = new TextEncoder().encode(props.card.question_html + props.card.answer_html + props.card.css
      + (props.card.review_extra ?? "") + (props.card.typed_correct ?? "") + (props.card.typed_font ?? "")).length;
    let fallback = bytes > 1024 * 1024;
    setPlain(fallback); setUnreadable(false); setRemote(false); latest.current.onPlain(fallback);
    if (fallback) latest.current.onFailure();
    function current() { return !stopped && latest.current.showing === props.showing && latest.current.card.card_id === props.card.card_id && latest.current.card.render_key === props.card.render_key; }
    function clearTimer() { if (timer !== undefined) clearTimeout(timer); timer = undefined; }
    function discard() { revision++; clearTimer(); ready = false; shown = false; port?.close(); port = null; }
    function fail() {
      if (!current()) return;
      discard(); failures++;
      if (fallback) { setUnreadable(true); latest.current.onFailure(); return; }
      if (failures >= 2) { fallback = true; cache.clear(); setPlain(true); latest.current.onPlain(true); }
      navigate();
    }
    function navigate() {
      discard(); expectingLoad = true; appearance = "";
      // Reload the document without adding a joint browser history entry.
      frame!.contentWindow?.location.replace(new URL(route, location.href).href);
      timer = setTimeout(fail, 5000);
    }
    async function sendSide() {
      if (!current() || !ready || !port) return;
      const p = latest.current;
      const wanted = `${p.side}:${p.dark}:${p.zoom}`;
      if (appearance === wanted) return;
      const sameSide = appearance.startsWith(p.side + ":"), hadShown = shown;
      const appearanceOnly = sameSide && hadShown;
      appearance = wanted;
      const version = ++revision;
      side = p.side; shown = false; rendering = true; notifyShown = !sameSide || !hadShown;
      clearTimer();
      if (!key || !sameSide) key = crypto.randomUUID();
      const html = appearanceOnly ? "" : sideHTML(p.card, side, text, fallback), css = fallback || appearanceOnly ? "" : p.card.css;
      const review_extra = fallback || appearanceOnly ? "" : p.card.review_extra ?? "";
      const names = fallback || appearanceOnly ? [] : sideMedia(html, css, p.card.media, review_extra);
      const media: Extract<ToFrame, { m: "show" }>["media"] = [];
      // Keep at most this card's blobs. Revocation/account changes unmount this
      // component; late async completions are fenced before transfer.
      for (const name of names) {
        try {
          let blob = cache.get(name);
          if (!blob) { blob = await p.media(name); if (!stopped && version === revision) cache.set(name, blob); }
          if (!frameMediaTypes.has(blob.type) || blob.size > 8 * 1024 * 1024) continue;
          media.push({ name, type: blob.type, bytes: await blob.arrayBuffer() });
        } catch { /* Missing media is named inside the sandbox. Never log it. */ }
        if (!current() || version !== revision) return;
      }
      if (!current() || version !== revision || !port) return;
      const message: ToFrame = { m: "show", key, side, html, css, review_extra, body_class: fallback || appearanceOnly ? "" : p.card.body_class,
        zoom: Number.isFinite(p.zoom) ? Math.min(2, Math.max(0.8, p.zoom)) : 1, dark: p.dark, media };
      timer = setTimeout(fail, showDeadline);
      port.postMessage(message, media.map(item => item.bytes));
    }
    function loaded() {
      if (stopped) return;
      if (!expectingLoad) { fail(); return; }
      expectingLoad = false;
      const channel = new MessageChannel(), budget = new FrameMessageBudget();
      port?.close(); port = channel.port1;
      const ownPort = port;
      let mathDeadline = false;
      const componentMessage = studyMathComponents().channel(ownPort, () => key, () => current() && port === ownPort && ready, () => {
        // Only the first demand can wait for a cold, verified public asset.
        // Restore the render watchdog as soon as its first source is delivered.
        if (mathDeadline || !rendering) return;
        mathDeadline = true; clearTimer(); timer = setTimeout(fail, 30_000);
        const version = revision;
        return () => {
          if (current() && port === ownPort && revision === version && rendering) { clearTimer(); timer = setTimeout(fail, showDeadline); }
        };
      }, fail);
      port.onmessage = event => {
        if (!current() || port !== ownPort) return;
        if (componentMessage(event.data)) return;
        if (!budget.accept(performance.now())) { fail(); return; }
        const p = latest.current;
        const message = frameMessage(event.data, key, side, p.card, navigator.userActivation?.isActive === true);
        if (!message) return;
        if (message.m === "ready") {
          if (ready) return;
          clearTimer(); ready = true;
          p.onMessage(message);
          void sendSide().catch(fail);
          return;
        }
        if (!ready) return;
        if (message.m === "shown") {
          if (!rendering || shown) return;
          clearTimer(); shown = true; rendering = false;
          if (!notifyShown) return;
          if (p.side === "question" && p.card.typed_answer) frame!.focus();
        } else if (message.m === "typed") text = message.text;
        else if (message.m === "blocked_remote") setRemote(true);
        else if (!shown && message.m !== "script_error") return;
        // The parent owns rating/reveal gates, shortcuts and link confirmation.
        p.onMessage(message);
      };
      port.onmessageerror = fail;
      frame!.contentWindow?.postMessage({ m: "connect" }, "*", [channel.port2]);
    }
    frame.addEventListener("load", loaded);
    update.current = () => { void sendSide().catch(fail); };
    navigate();
    return () => {
      stopped = true; discard(); cache.clear();
      frame.removeEventListener("load", loaded); update.current = null;
    };
  }, [props.showing, props.card.card_id, props.card.render_key]);

  useEffect(() => { update.current?.(); }, [props.side, props.zoom, props.dark]);
  return <div className="study-frame-region">
    {plain && <p role="status">This card could not be displayed normally. Showing its text.</p>}
    {remote && <p role="status">This card uses content from the internet, which is not loaded here.</p>}
    {unreadable ? <pre className="study-frame-text">{textOnly(props.side === "question" ? props.card.question_html : props.card.answer_html)}</pre> : null}
    <iframe ref={iframe} src={route} className="study-card-frame" title={props.side === "question" ? "Question" : "Answer"}
      sandbox="allow-scripts" referrerPolicy="no-referrer" allow="" />
  </div>;
}
