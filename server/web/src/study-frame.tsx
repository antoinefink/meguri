// SPDX-License-Identifier: MIT
import { useEffect, useLayoutEffect, useRef, useState } from "react";
import type { FromFrame, StudyCard, ToFrame } from "./study-types";
import { FrameMessageBudget, frameMediaTypes, frameMessage } from "./study-frame-protocol";
import { escapeCardText, typedComparison } from "./study-typed";
import "./study-frame.css";

export interface StudyFrameProps {
  card: StudyCard;
  side: "question" | "answer";
  zoom: number;
  dark: boolean;
  media: (name: string) => Promise<Blob>;
  onMessage: (message: FromFrame) => void;
  onFailure: () => void;
}
const route = "/study/card-frame";
const marker = /\[\[type(?::[^\n]+?)?\]\]/g;
function textOnly(html: string, lines = true): string {
  const inert = document.createElement("template");
  inert.innerHTML = html;
  inert.content.querySelectorAll("script,style,template,noscript").forEach(element => element.remove());
  if (lines) inert.content.querySelectorAll("br,hr,div,p,li").forEach(element => element.append(document.createTextNode("\n")));
  return inert.content.textContent ?? "";
}
function correctText(html: string): string {
  return textOnly(html.replace(/\[sound:[^\]]+\]/g, "").replace(/\[anki:tts(?:\s[^\]]*)?\][\s\S]*?\[\/anki:tts\]/g, "")
    .replace(/(?:\n|<br\s?\/?>|<\/?div>)+/gi, " "), false).replaceAll("\u00a0", " ").trim();
}
function sideHTML(card: StudyCard, side: "question" | "answer", typed: string, plain: boolean): string {
  const source = side === "question" ? card.question_html : card.answer_html;
  if (plain) return `<pre class="meguri-text-card">${escapeCardText(textOnly(source))}</pre>`;
  if (!card.typed_answer) return source;
  if (side === "question") return source.replace(marker, '<input type="text" id="typeans" aria-label="Type answer" maxlength="4096" autocapitalize="off" autocorrect="off" spellcheck="false">');
  const correct = (card as StudyCard & { typed_correct?: string }).typed_correct;
  const comparison = correct === undefined ? `<code id="typeans">${escapeCardText(typed)}</code>`
    : typedComparison(typed, correctText(correct), /\[\[type:(?:cloze:)?nc:/u.test(card.question_html));
  if (source.includes("<hr id=answer>")) {
    const withoutRule = source.replaceAll("<hr id=answer>", "");
    if (/\[\[type(?::[^\n]+?)?\]\]/u.test(withoutRule)) return withoutRule.replace(marker, () => "<hr id=answer>" + comparison);
  }
  return source.replace(marker, () => comparison);
}

/** One element, a new document and private port for each render identity. Nothing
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
    const bytes = new TextEncoder().encode(props.card.question_html + props.card.answer_html + props.card.css).length;
    let fallback = bytes > 1024 * 1024;
    setPlain(fallback); setUnreadable(false); setRemote(false);
    if (fallback) latest.current.onFailure();
    function current() { return !stopped && latest.current.card.card_id === props.card.card_id && latest.current.card.render_key === props.card.render_key; }
    function clearTimer() { if (timer !== undefined) clearTimeout(timer); timer = undefined; }
    function discard() { revision++; clearTimer(); ready = false; shown = false; port?.close(); port = null; }
    function fail() {
      if (!current()) return;
      discard(); failures++;
      latest.current.onFailure();
      if (fallback) { setUnreadable(true); return; }
      if (failures >= 2) { fallback = true; cache.clear(); setPlain(true); }
      navigate();
    }
    function navigate() {
      discard(); expectingLoad = true; appearance = "";
      // Setting the same src starts a new document without replacing the element.
      frame!.src = route;
      timer = setTimeout(fail, 5000);
    }
    async function sendSide() {
      if (!current() || !ready || !port) return;
      const p = latest.current;
      const wanted = `${p.side}:${p.dark}:${p.zoom}`;
      if (appearance === wanted) return;
      const sameSide = appearance.startsWith(p.side + ":"), hadShown = shown;
      appearance = wanted;
      const version = ++revision;
      side = p.side; shown = false; rendering = true; notifyShown = !sameSide || !hadShown;
      clearTimer();
      if (!key || !sameSide) key = crypto.randomUUID();
      const html = sideHTML(p.card, side, text, fallback), css = fallback ? "" : p.card.css;
      const source = html + css;
      const names = fallback ? [] : [...new Set(p.card.media)].filter(name =>
        source.includes(name) || source.includes(encodeURIComponent(name)) || source.includes(encodeURI(name)));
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
      const message: ToFrame = { m: "show", key, side, html, css, body_class: fallback ? "" : p.card.body_class,
        zoom: Number.isFinite(p.zoom) ? Math.min(2, Math.max(0.8, p.zoom)) : 1, dark: p.dark, media };
      timer = setTimeout(fail, 250);
      port.postMessage(message, media.map(item => item.bytes));
    }
    function loaded() {
      if (stopped) return;
      if (!expectingLoad) { fail(); return; }
      expectingLoad = false;
      const channel = new MessageChannel(), budget = new FrameMessageBudget();
      port?.close(); port = channel.port1;
      const ownPort = port;
      port.onmessage = event => {
        if (!current() || port !== ownPort) return;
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
          frame!.focus();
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
  }, [props.card.card_id, props.card.render_key]);

  useEffect(() => { update.current?.(); }, [props.side, props.zoom, props.dark]);
  return <div className="study-frame-region">
    {plain && <p role="status">This card could not be displayed normally. Showing its text.</p>}
    {remote && <p role="status">This card uses content from the internet, which is not loaded here.</p>}
    {unreadable ? <pre className="study-frame-text">{textOnly(props.side === "question" ? props.card.question_html : props.card.answer_html)}</pre> : null}
    <iframe ref={iframe} src={route} className="study-card-frame" title={props.side === "question" ? "Question" : "Answer"}
      sandbox="allow-scripts" referrerPolicy="no-referrer" allow="" />
  </div>;
}
