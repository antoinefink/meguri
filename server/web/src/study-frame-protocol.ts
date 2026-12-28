// SPDX-License-Identifier: MIT
import type { FromFrame, StudyCard } from "./study-types.js";

const actions = new Set([" ", "Enter", "1", "2", "3", "4", "u", "U", "f", "F", "*", "-", "=", "@", "!", "d", "D", "g", "G", "i", "I", "p", "P", "r", "R", "5", "6", "7", "m", "M", "?", "0"]);
const interactive = new Set(["tap", "key", "play", "link"]);
const fields: Record<string, string[]> = {
  ready: ["m"], shown: ["m", "key", "side"], tap: ["m", "key", "x"],
  key: ["m", "key", "typed", "code", "shift", "alt", "ctrl", "meta"],
  typed: ["m", "key", "text"], play: ["m", "key", "side", "index"],
  link: ["m", "key", "href"], blocked_remote: ["m", "key"], script_error: ["m", "key"],
};
export function cardLink(value: unknown): string | null {
  if (typeof value !== "string" || value.length > 8192 || /[\u0000-\u0020\u007f]/u.test(value)) return null;
  try { const url = new URL(value); return ["http:", "https:"].includes(url.protocol) ? url.href : null; }
  catch { return null; }
}
/** The port is created for this iframe window only, and discarded on navigation.
 * Activation is read in the account page; a payload cannot assert it. */
export function frameMessage(value: unknown, key: string, side: "question" | "answer", card: StudyCard, active: boolean): FromFrame | null {
  if (!value || typeof value !== "object" || Array.isArray(value)) return null;
  const v = value as Record<string, unknown>;
  if (typeof v.m !== "string" || !Object.hasOwn(fields, v.m)) return null;
  const expected = fields[v.m]!;
  if (Object.keys(v).length !== expected.length || expected.some(name => !Object.hasOwn(v, name))) return null;
  if (v.m === "ready") return { m: "ready" };
  if (v.key !== key || (interactive.has(v.m) && !active)) return null;
  switch (v.m) {
    case "shown": if (v.side !== side) return null; break;
    case "tap": if (typeof v.x !== "number" || !Number.isFinite(v.x) || v.x < 0 || v.x > 1) return null; break;
    case "typed": if (typeof v.text !== "string" || v.text.length > 4096) return null; break;
    case "key": {
      if (typeof v.typed !== "string" || v.typed.length > 32 || typeof v.code !== "string" || v.code.length > 32 ||
          [v.shift, v.alt, v.ctrl, v.meta].some(flag => typeof flag !== "boolean")) return null;
      const undo = (v.ctrl || v.meta) && !v.alt && ["z", "Z"].includes(v.typed);
      // Text wins over a digit's physical position (including AltGr/Option).
      if (!undo && (!actions.has(v.typed) && !/^Digit[1-4]$/.test(v.code))) return null;
      if (!undo && (v.meta || (v.ctrl && !v.alt))) return null;
      // E and Escape never reach account editing or navigation from a card.
      if (["e", "E", "Escape"].includes(v.typed)) return null;
      break;
    }
    case "play":
      if ((v.side !== "question" && v.side !== "answer") || (side === "question" && v.side === "answer") ||
          typeof v.index !== "number" || !Number.isSafeInteger(v.index) ||
          !card.audio[v.side].some(item => item.index === v.index && item.media_name !== null)) return null;
      break;
    case "link": {
      const href = cardLink(v.href);
      return href ? { m: "link", key, href } : null;
    }
  }
  return value as FromFrame;
}

/** A rolling window, including invalid traffic, rather than a resettable bucket. */
export class FrameMessageBudget {
  private times: number[] = [];
  accept(now: number): boolean {
    this.times = this.times.filter(at => now - at < 1000);
    this.times.push(now);
    return this.times.length <= 30;
  }
}

export const frameMediaTypes = new Set([
  "image/png", "image/jpeg", "image/gif", "image/webp", "image/avif", "image/svg+xml", "image/bmp", "image/x-icon",
  "audio/mpeg", "audio/mp4", "audio/ogg", "audio/wav", "audio/x-wav", "audio/webm", "audio/flac", "audio/aac",
  "video/mp4", "video/webm", "video/ogg", "font/woff", "font/woff2", "font/ttf", "font/otf", "application/vnd.ms-fontobject",
]);
