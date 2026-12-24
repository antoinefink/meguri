// SPDX-License-Identifier: MIT
import { useEffect, useId, useLayoutEffect, useRef, useState } from "react";
import type { ComponentProps, ReactNode } from "react";
import type { Counts } from "./study-types";
export function StudyButton({ plain = false, secondary = false, danger = false, className = "", type = "button", ...props }: ComponentProps<"button"> & { plain?: boolean; secondary?: boolean; danger?: boolean }) {
  return <button type={type} className={`st-btn ${plain ? "plain" : secondary ? "outline" : danger ? "danger" : ""} ${className}`} {...props} />;
}
export function StudyIcon({ name }: { name: string }) {
  return <svg aria-hidden="true" viewBox="0 0 24 24" className="st-icon" fill="none" stroke="currentColor" strokeWidth="1.5" strokeLinecap="round" strokeLinejoin="round">
    {name === "back" ? <path d="m14 5-7 7 7 7" /> : name === "undo" ? <path d="M8 4 3 9l5 5M3 9h11a6 6 0 0 1 0 12" />
      : name === "more" ? <><circle cx="5" cy="12" r="1" /><circle cx="12" cy="12" r="1" /><circle cx="19" cy="12" r="1" /></>
      : name === "settings" ? <><path d="M4 7h16M4 17h16" /><circle cx="9" cy="7" r="3" /><circle cx="15" cy="17" r="3" /></>
      : name === "flag" ? <path d="M5 22V3h14l-3 5 3 5H5" /> : name === "mark" ? <path d="m12 2 3 6 7 1-5 5 1 7-6-3-6 3 1-7-5-5 7-1z" />
      : name === "leech" ? <><path d="M12 3 2 21h20L12 3zM12 9v5" /><path d="M12 17v.1" /></>
      : name === "play" ? <path d="m8 4 13 8-13 8z" /> : <path d="m9 5 7 7-7 7" />}
  </svg>;
}
export function StudyLoading() {
  const [visible, show] = useState(false);
  useEffect(() => { const timer = setTimeout(() => show(true), 500); return () => clearTimeout(timer); }, []);
  return <div className="st-loading">{visible && <span className="st-spin" role="status" aria-label="Loading" />}</div>;
}
export function StudyDialog({ title, children, close, locked = false, wide = false }: { title: string; children: ReactNode; close: () => void; locked?: boolean; wide?: boolean }) {
  const ref = useRef<HTMLDialogElement>(null), id = useId(), closeRef = useRef(close);
  closeRef.current = close;
  useLayoutEffect(() => {
    const previous = document.activeElement as HTMLElement | null, dialog = ref.current!;
    dialog.showModal(); (dialog.querySelector<HTMLElement>("button, input, select, textarea") ?? dialog).focus();
    return () => { dialog.close(); if (previous?.isConnected) previous.focus(); };
  }, []);
  return <dialog ref={ref} className={`st-dialog ${wide ? "wide" : ""}`} aria-labelledby={id} onCancel={event => { event.preventDefault(); if (!locked) closeRef.current(); }}>
    <div className="st-stack"><h2 id={id}>{title}</h2>{children}</div>
  </dialog>;
}
export const total = (counts: Counts) => counts.new + counts.learning + counts.review;
export const duration = (milliseconds: number) => milliseconds >= 60000 ? `${Math.floor(milliseconds / 60000)} ${milliseconds < 120000 ? "minute" : "minutes"}` : `${Math.floor(milliseconds / 1000)} ${Math.floor(milliseconds / 1000) === 1 ? "second" : "seconds"}`;
export const clockTime = (at: number) => new Date(at).toLocaleTimeString([], { hour: "numeric", minute: "2-digit" });
export function Count({ kind, value }: { kind: keyof Counts; value: number }) { return <span className={`st-count ${value === 0 ? "zero" : `c${kind}`}`}>{value}</span>; }
export function CountSplit({ counts }: { counts: Counts }) { return <p className="st-small"><Count kind="new" value={counts.new} /> new · <Count kind="learning" value={counts.learning} /> learning · <Count kind="review" value={counts.review} /> to review</p>; }
export function Shortcuts({ singleKeys, close }: { singleKeys: boolean; close: () => void }) {
  const groups = [{ title: "Answer", entries: [["Show answer, then Good", "Space / Enter"], ["Again, Hard, Good, Easy", "1 2 3 4"], ["Undo / Redo", "U / Shift U"], ["Undo / Redo", "Ctrl or ⌘ Z / Shift Z"]] },
    { title: "Card and note", entries: [["Edit note", "E"], ["Save changes", "Ctrl or ⌘ Enter"], ["Flag, then choose", "F, 0–7"], ["Mark note", "*"], ["Bury card / note", "- / ="], ["Suspend card / note", "@ / !"], ["Set due date / Forget", "D / G"]] },
    { title: "Audio", entries: [["Replay", "R"], ["Pause", "5"], ["Back / Forward 5 seconds", "6 / 7"]] },
    { title: "More", entries: [["Card / Previous card info", "I / P"], ["More menu", "M"], ["Keyboard shortcuts", "?"], ["Close top layer, then leave", "Esc"]] }];
  return <StudyDialog title="Keyboard shortcuts" wide close={close}>{!singleKeys && <p>Single-key shortcuts are off. Space, Enter, Esc, Tab, Ctrl or ⌘ Z, and Ctrl or ⌘ Enter still work.</p>}
    <div className="st-keys">{groups.map(group => <section key={group.title}><h3>{group.title}</h3><dl>{group.entries.map(([label, key]) => <div key={`${label}-${key}`}><dt>{label}</dt><dd><kbd>{key}</kbd></dd></div>)}</dl></section>)}</div>
    <p className="muted">In a typed-answer field, letters and digits type. Enter shows the answer. Esc leaves the field.</p><div className="st-actions"><StudyButton secondary onClick={close}>Close</StudyButton></div>
  </StudyDialog>;
}
