// SPDX-License-Identifier: MIT
// Keep localName/mapCSSURLs identical to the fixed document's media helpers.
// The frame cannot import modules under its sandbox CSP; regression cases cover both.
export function localName(value: string): string | null {
  let path = value.trim();
  if (path.startsWith("//") || path.includes(":") || path.startsWith("#")) return null;
  path = path.split(/[?#]/, 1)[0]!;
  if (path.startsWith("./")) path = path.slice(2);
  if (path.startsWith("/")) path = path.slice(1);
  try {
    // Preserve literal malformed percent sequences, but reject invalid UTF-8.
    path = decodeURIComponent(path.replace(/%(?![0-9a-f]{2})/gi, "%25"));
  } catch { return null; }
  return !path || path === "." || path === ".." || /[/\\\u0000-\u001f\u007f-\u009f]/u.test(path) ? null : path;
}

export function mapCSSURLs(css: string, replace: (value: string) => string): string {
  let at = 0, copied = 0, output = "";
  const space = (ch: string) => /[\t\n\f\r ]/.test(ch);
  function character(): string {
    const ch = css[at++]!;
    if (ch !== "\\" || at === css.length) return ch === "\\" ? "" : ch;
    const hex = css.slice(at).match(/^[0-9a-f]{1,6}/i)?.[0];
    if (hex) {
      at += hex.length;
      if (space(css[at] ?? "")) { if (css[at++] === "\r" && css[at] === "\n") at++; }
      const scalar = Number.parseInt(hex, 16);
      return String.fromCodePoint(scalar === 0 || scalar > 0x10ffff || (scalar >= 0xd800 && scalar <= 0xdfff) ? 0xfffd : scalar);
    }
    const escaped = css[at++]!;
    if (escaped === "\r" && css[at] === "\n") at++;
    return /[\r\n\f]/.test(escaped) ? "" : escaped;
  }
  function string(quote: string): string {
    let value = "";
    while (at < css.length && css[at] !== quote) value += character();
    if (at < css.length) at++;
    return value;
  }
  while (at < css.length) {
    if (css.startsWith("/*", at)) {
      const end = css.indexOf("*/", at + 2); at = end < 0 ? css.length : end + 2; continue;
    }
    if (css[at] === '"' || css[at] === "'") { const quote = css[at++]!; string(quote); continue; }
    const start = at;
    if ((at > 0 && /[a-z0-9_-]/i.test(css[at - 1]!)) || css.slice(at, at + 3).toLowerCase() !== "url") { at++; continue; }
    at += 3;
    while (space(css[at] ?? "")) at++;
    if (css[at] !== "(") continue;
    at++;
    while (space(css[at] ?? "")) at++;
    let value = "";
    if (css[at] === '"' || css[at] === "'") {
      const quote = css[at++]!; value = string(quote);
      while (space(css[at] ?? "")) at++;
    } else {
      while (at < css.length && css[at] !== ")") value += character();
      value = value.trim();
    }
    if (css[at] !== ")") continue;
    at++;
    const url = replace(value).replace(/["\\\r\n\f]/g, ch => encodeURIComponent(ch));
    output += css.slice(copied, start) + 'url("' + url + '")'; copied = at;
  }
  return output + css.slice(copied);
}

/** Parse inert markup, then intersect this side's and reviewExtra's references with the
 * server inventory. Text, scripts and the opposite side cannot select files. */
export function sideMedia(html: string, css: string, allowed: readonly string[], reviewExtra = ""): string[] {
  const names = new Set<string>();
  const reference = (value: string) => {
    const name = localName(value);
    if (name !== null) names.add(name);
    return value;
  };
  const styles = (value: string) => { mapCSSURLs(value, reference); };
  for (const source of [html, reviewExtra]) {
    const fragment = document.createElement("template");
    fragment.innerHTML = source;
    for (const element of fragment.content.querySelectorAll("*")) {
      const tag = element.localName;
      if (["base", "meta", "iframe", "object", "embed"].includes(tag)) continue;
      if (element.hasAttribute("style")) styles(element.getAttribute("style")!);
      if (tag === "style") styles(element.textContent ?? "");
      if (tag === "script" || tag === "link") continue;
      for (const attribute of ["src", "poster", ...(tag === "image" ? ["href", "xlink:href"] : [])]) {
        if (element.hasAttribute(attribute)) reference(element.getAttribute(attribute)!);
      }
      const srcset = element.getAttribute("srcset");
      if (srcset && !srcset.trimStart().toLowerCase().startsWith("data:")) {
        for (const candidate of srcset.split(",")) {
          const url = candidate.trim().match(/^(\S+)/)?.[0];
          if (url) reference(url);
        }
      }
    }
  }
  styles(css);
  return [...new Set(allowed)].filter(name => names.has(name));
}
