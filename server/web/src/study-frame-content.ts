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
export function sideHTML(card: StudyCard, side: "question" | "answer", typed: string, plain: boolean): string {
  const source = side === "question" ? card.question_html : card.answer_html;
  if (plain) return `<pre class="meguri-text-card">${escapeCardText(textOnly(source))}</pre>`;
  if (!card.typed_answer) return source;
  if (side === "question") return source.replace(marker, '<input type="text" id="typeans" aria-label="Type answer" maxlength="4096" autocapitalize="off" autocorrect="off" spellcheck="false">');
  const correct = (card as StudyCard & { typed_correct?: string }).typed_correct;
  const comparison = correct === undefined ? `<code id="typeans">${escapeCardText(typed)}</code>`
    : typedComparison(typed, correct, /\[\[type:(?:cloze:)?nc:/u.test(card.question_html));
  if (source.includes("<hr id=answer>")) {
    const withoutRule = source.replaceAll("<hr id=answer>", "");
    if (/\[\[type(?::[^\n]+?)?\]\]/u.test(withoutRule)) return withoutRule.replace(marker, () => "<hr id=answer>" + comparison);
  }
  return source.replace(marker, () => comparison);
}

