// SPDX-License-Identifier: MIT
import { unicode10Mark } from "./study-typed-marks.js";
// Spec: render/type-answer A6. Match longest blocks, then describe their gaps.
// This module never inserts card HTML into the account document.
export function escapeCardText(text: string): string {
  return text.replace(/[&<>"']/g, c => ({ "&": "&amp;", "<": "&lt;", ">": "&gt;", '"': "&quot;", "'": "&#x27;" })[c]!);
}
type Block = { t: number; x: number; size: number };
function blocks(typed: string[], expected: string[]): Block[] {
  const positions = new Map<string, number[]>();
  expected.forEach((c, i) => { const p = positions.get(c) ?? []; p.push(i); positions.set(c, p); });
  if (expected.length >= 200) {
    for (const [c, p] of positions) if (p.length <= Math.floor(expected.length / 100) + 1) positions.delete(c);
  }
  const ranges = [[0, typed.length, 0, expected.length]], found: Block[] = [];
  while (ranges.length) {
    const [ta, tb, xa, xb] = ranges.pop()! as [number, number, number, number];
    let best: Block = { t: ta, x: xa, size: 0 }, previous = new Map<number, number>();
    for (let t = ta; t < tb; t++) {
      const next = new Map<number, number>();
      for (const x of positions.get(typed[t]!) ?? []) {
        if (x < xa || x >= xb) continue;
        const size = (previous.get(x - 1) ?? 0) + 1;
        next.set(x, size);
        if (size > best.size) best = { t: t - size + 1, x: x - size + 1, size };
      }
      previous = next;
    }
    while (best.t > ta && best.x > xa && typed[best.t - 1] === expected[best.x - 1]) { best.t--; best.x--; best.size++; }
    while (best.t + best.size < tb && best.x + best.size < xb && typed[best.t + best.size] === expected[best.x + best.size]) best.size++;
    if (!best.size) continue;
    found.push(best);
    if (ta < best.t && xa < best.x) ranges.push([ta, best.t, xa, best.x]);
    if (best.t + best.size < tb && best.x + best.size < xb) ranges.push([best.t + best.size, tb, best.x + best.size, xb]);
  }
  found.sort((a, b) => a.t - b.t || a.x - b.x);
  const merged: Block[] = [];
  for (const b of found) {
    const last = merged.at(-1);
    if (last && last.t + last.size === b.t && last.x + last.size === b.x) last.size += b.size;
    else merged.push({ ...b });
  }
  merged.push({ t: typed.length, x: expected.length, size: 0 });
  return merged;
}
// Unicode /iu uses simple folding: equivalence classes contain single scalars,
// unlike lowercasing or full folding. Keep keys separate from displayed text.
function comparisonKeys(t: string[], x: string[]): [string[], string[]] {
  const alphabet = [...new Set([...t, ...x])].join(""), keys = new Map<string, string>();
  for (const c of alphabet) {
    if (keys.has(c)) continue;
    const equivalents = new RegExp(`\\u{${c.codePointAt(0)!.toString(16)}}`, "giu");
    for (const match of alphabet.matchAll(equivalents)) keys.set(match[0], c);
  }
  return [t.map(c => keys.get(c)!), x.map(c => keys.get(c)!)];
}
export function typedComparison(typed: string, correct: string, ignoreMarks = false, caseInsensitive = false, style = ""): string {
  typed = typed.slice(0, 4096);
  const wrap = (html: string) => `<code id=typeans${style}>${html}</code>`;
  const span = (cls: string, text: string) => `<span class=${cls}>${escapeCardText(text)}</span>`;
  if (!typed) return wrap(escapeCardText(correct));
  const t = Array.from(typed.normalize(ignoreMarks ? "NFKD" : "NFC")).filter(c => !ignoreMarks || !/\p{M}/u.test(c));
  const display: string[] = [];
  for (const c of correct.normalize(ignoreMarks ? "NFKD" : "NFC")) {
    if (ignoreMarks && /\p{M}/u.test(c)) { if (display.length) display[display.length - 1] = display[display.length - 1]! + c; }
    else display.push(c);
  }
  const x = display.map(c => Array.from(c)[0]!);
  if (t.join("") === x.join("")) return wrap(span("typeGood", ignoreMarks ? correct : correct.normalize("NFC")));
  // Avoid quadratic comparison of an oversized expected field; retain all text.
  if (x.length > 4096) return wrap(`${span("typeBad", typed)}<br><span id=typearrow>&darr;</span><br>${span("typeMissed", correct)}`);
  const [tf, xf] = caseInsensitive ? comparisonKeys(t, x) : [t, x];
  if (tf.join("") === xf.join("")) return wrap(span("typeGood", ignoreMarks ? correct : correct.normalize("NFC")));
  const token = (cls: string, value: string, expected = false) => span(cls,
    (!(expected && ignoreMarks) && unicode10Mark(value) ? "\u00a0" : "") + value);
  let ti = 0, xi = 0, top = "", bottom = "";
  for (const b of blocks(tf, xf)) {
    if (ti < b.t) top += token("typeBad", t.slice(ti, b.t).join(""));
    if (xi < b.x) {
      if (ti === b.t) top += span("typeMissed", "-".repeat(b.x - xi));
      bottom += token("typeMissed", display.slice(xi, b.x).join(""), true);
    }
    if (b.size) {
      top += token("typeGood", t.slice(b.t, b.t + b.size).join(""));
      bottom += token("typeGood", display.slice(b.x, b.x + b.size).join(""), true);
    }
    ti = b.t + b.size; xi = b.x + b.size;
  }
  return wrap(`${top}<br><span id=typearrow>&darr;</span><br>${bottom}`);
}
