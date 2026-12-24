// SPDX-License-Identifier: MIT
import type { StudyCard } from "./study-types.js";
import { escapeCardText, typedComparison } from "./study-typed.js";

const marker = /\[\[type(?::[^\n]+?)?\]\]/g;
export function textOnly(html: string): string {
  const inert = document.createElement("template");
  inert.innerHTML = html;
  inert.content.querySelectorAll("script,style,template,noscript").forEach(element => element.remove());
  inert.content.querySelectorAll("br,hr,div,p,li").forEach(element => element.append(document.createTextNode("\n")));
  return inert.content.textContent ?? "";
}
function typedStyle(card: StudyCard): string {
  if (card.typed_font === undefined || card.typed_size === undefined) return "";
  if (!Number.isInteger(card.typed_size) || card.typed_size < 0 || card.typed_size > 0xffffffff) return "";
  // A stored font is one CSS string, never a declaration or HTML. Hex escapes
  // also prevent quotes, controls and style end tags from changing context.
  const font = Array.from(card.typed_font, c => /^[a-z0-9 _-]$/i.test(c) ? c : `\\${c.codePointAt(0)!.toString(16)} `).join("");
  return ` style="font-family: '${font}'; font-size: ${card.typed_size}px"`;
}
export function sideHTML(card: StudyCard, side: "question" | "answer", typed: string, plain: boolean): string {
  const source = side === "question" ? card.question_html : card.answer_html;
  if (plain) return `<pre class="meguri-text-card">${escapeCardText(textOnly(source))}</pre>`;
  if (!card.typed_answer) return source;
  const style = typedStyle(card);
  if (side === "question") return source.replace(marker, () => `<input type="text" id="typeans" aria-label="Type answer" maxlength="4096" autocapitalize="off" autocorrect="off" spellcheck="false"${style}>`);
  const correct = card.typed_correct;
  const comparison = correct === undefined ? `<code id="typeans"${style}>${escapeCardText(typed)}</code>`
    : typedComparison(typed, correct, card.typed_mode === "nc", card.typed_case_insensitive, style);
  if (source.includes("<hr id=answer>")) {
    const withoutRule = source.replaceAll("<hr id=answer>", "");
    if (/\[\[type(?::[^\n]+?)?\]\]/u.test(withoutRule)) return withoutRule.replace(marker, () => "<hr id=answer>" + comparison);
  }
  return source.replace(marker, () => comparison);
}
