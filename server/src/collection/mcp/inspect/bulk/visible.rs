// SPDX-License-Identifier: MIT
//! Deliberately small, bounded inert tree and CSS visibility evaluator. Selectors
//! always see the original attributes and ancestry, before any text normalization.
use super::*;
const MAX_NODES: usize = 16_384;
const MAX_DEPTH: usize = 64;
const MAX_STEPS: usize = 1_000_000;

#[derive(Clone)]
struct Compound { tag: Option<String>, id: Option<String>, classes: Vec<String> }
#[derive(Clone)]
pub(super) struct Selector { parts: Vec<Compound> }
impl Selector {
    pub fn parse(text: &str) -> Result<Self> {
        if text.is_empty() || text.len() > 256 { return Err(invalid()); }
        let mut parts = vec![];
        for part in text.split_whitespace() {
            if parts.len() == 8 { return Err(invalid()); }
            let mut item = Compound { tag: None, id: None, classes: vec![] };
            let mut rest = part;
            let mut components = 0;
            while !rest.is_empty() {
                components += 1;
                if components > 8 { return Err(invalid()); }
                let kind = rest.as_bytes()[0];
                let token = if matches!(kind, b'.' | b'#') { &rest[1..] } else { rest };
                let n = token.find(|ch: char| !ch.is_alphanumeric() && !matches!(ch, '_' | '-')).unwrap_or(token.len());
                if n == 0 { return Err(invalid()); }
                let name = &token[..n];
                let mut initial = name.chars();
                let first = initial.next().ok_or_else(invalid)?;
                if !(first.is_alphabetic() || matches!(first,'_' | '-'))
                    || first == '-' && initial.next().is_none_or(|ch| ch.is_ascii_digit()) { return Err(invalid()); }
                match kind {
                    b'.' => item.classes.push(name.into()),
                    b'#' if item.id.is_none() => item.id = Some(name.into()),
                    b'#' => return Err(invalid()),
                    _ if item.tag.is_none() && components == 1 => item.tag = Some(name.to_ascii_lowercase()),
                    _ => return Err(invalid()),
                }
                rest = &token[n..];
                if !rest.is_empty() && !rest.starts_with(['.', '#']) { return Err(invalid()); }
            }
            parts.push(item);
        }
        if parts.is_empty() { return Err(invalid()); }
        Ok(Self { parts })
    }
    fn cost(&self) -> usize { 1 + self.parts.len().saturating_sub(1) * MAX_DEPTH }
    fn matches(&self, nodes: &[Node], index: usize) -> bool {
        let mut cursor = Some(index);
        for (i, part) in self.parts.iter().rev().enumerate() {
            if i == 0 {
                if !part.matches(&nodes[index]) { return false; }
                cursor = nodes[index].parent;
            } else {
                let mut found = false;
                while let Some(at) = cursor {
                    cursor = nodes[at].parent;
                    if part.matches(&nodes[at]) { found = true; break; }
                }
                if !found { return false; }
            }
        }
        true
    }
}
impl Compound {
    fn matches(&self, node: &Node) -> bool {
        !node.tag.is_empty() && self.tag.as_ref().is_none_or(|tag| *tag == node.tag)
            && self.id.as_ref().is_none_or(|id| node.attrs.get("id") == Some(id))
            && self.classes.iter().all(|class| node.attrs.get("class").is_some_and(|classes| classes.split_whitespace().any(|c| c == class)))
    }
}
struct Node {
    parent: Option<usize>, tag: String, attrs: BTreeMap<String, String>,
    text: String, hidden: bool, inert: bool, concealed_root: Option<usize>, media: bool,
}
#[derive(Clone, Copy, PartialEq)]
enum Visibility { Hidden, OtherHidden, Visible }
struct Rule { selector: Selector, declarations: Vec<(String, Visibility)> }

pub(super) struct Css { rules: Vec<Rule>, warnings: BTreeSet<String> }
impl Css {
    pub fn new(css: &str) -> Result<Self> {
        let mut out = Self { rules: vec![], warnings: BTreeSet::new() };
        out.extend(css)?;
        Ok(out)
    }
    pub fn work_bytes(&self) -> usize {
        self.rules.iter().map(|rule| 128 + rule.declarations.len() * 64 + rule.selector.parts.iter().map(|part|
            128 + part.tag.as_ref().map_or(0, String::len) + part.id.as_ref().map_or(0, String::len)
                + part.classes.iter().map(|class| 32 + class.len()).sum::<usize>()).sum::<usize>()).sum()
    }
    fn extend(&mut self, css: &str) -> Result<()> {
        if css.len() > 1024 * 1024 { return Err(too_large()); }
        let css = comments(css, &mut self.warnings);
        let tokens = css_delimiters(&css, &['{', '}', ';']);
        let last_open = tokens.iter().rposition(|(_, ch)| *ch == '{');
        let mut cursor = 0;
        let mut start = 0;
        while start < css.len() {
            if last_open.is_none_or(|last| cursor > last) {
                if relevant(&css[start..]) { self.warnings.insert("unsupported_hiding_css".into()); }
                break;
            }
            // Every token is visited once, including stylesheets with many
            // empty rules or statements and no visibility declarations.
            let (open, ch) = tokens[cursor];
            cursor += 1;
            if ch == '}' { continue; }
            if ch == ';' {
                if css[start..=open].to_ascii_lowercase().contains("@import") { self.warnings.insert("unsupported_hiding_css".into()); }
                start = open + 1;
                continue;
            }
            let body_start = cursor;
            let mut depth = 1usize;
            let mut end = None;
            while cursor < tokens.len() {
                let (at, ch) = tokens[cursor];
                cursor += 1;
                if ch == '{' { depth += 1; }
                if ch == '}' { depth -= 1; }
                if depth > 16 { return Err(too_large()); }
                if depth == 0 { end = Some(at); break; }
            }
            let Some(end) = end else {
                if relevant(&css[start..]) { self.warnings.insert("unsupported_hiding_css".into()); }
                break;
            };
            let head = css[start..open].trim();
            let body = &css[open + 1..end];
            if head.starts_with('@') || tokens[body_start..cursor - 1].iter().any(|(_, ch)| matches!(ch, '{' | '}')) {
                if relevant(body) { self.warnings.insert("unsupported_hiding_css".into()); }
            } else {
                let declarations = declarations(body, &mut self.warnings);
                if !declarations.is_empty() {
                    for raw in head.split(',') {
                        if self.rules.len() == 256 { return Err(too_large()); }
                        match Selector::parse(raw.trim()) {
                            Ok(selector) => self.rules.push(Rule { selector, declarations: declarations.clone() }),
                            Err(_) => { self.warnings.insert("unsupported_hiding_css".into()); }
                        }
                    }
                }
            }
            start = end + 1;
        }
        Ok(())
    }
}
// Delimiters in quoted strings (including escaped quotes) are data.
fn css_delimiters(text: &str, delimiters: &[char]) -> Vec<(usize, char)> {
    let mut quote = None;
    let mut escaped = false;
    let mut out = vec![];
    for (at, ch) in text.char_indices() {
        if escaped { escaped = false; continue; }
        if ch == '\\' { escaped = true; continue; }
        if let Some(q) = quote { if ch == q { quote = None; } }
        else if matches!(ch, '\'' | '"') { quote = Some(ch); }
        else if delimiters.contains(&ch) { out.push((at, ch)); }
    }
    out
}
fn comments(text: &str, warnings: &mut BTreeSet<String>) -> String {
    let mut out = String::with_capacity(text.len());
    let mut chars = text.chars().peekable();
    let mut quote = None;
    while let Some(ch) = chars.next() {
        if ch == '\\' {
            out.push(ch);
            if let Some(next) = chars.next() { out.push(next); }
            continue;
        }
        if let Some(q) = quote {
            out.push(ch);
            if ch == q { quote = None; }
        } else if matches!(ch, '\'' | '"') {
            quote = Some(ch); out.push(ch);
        } else if ch == '/' && chars.peek() == Some(&'*') {
            chars.next();
            let mut closed = false;
            while let Some(ch) = chars.next() {
                if ch == '*' && chars.peek() == Some(&'/') { chars.next(); closed = true; break; }
            }
            if !closed { warnings.insert("malformed_css".into()); break; }
            out.push(' ');
        } else { out.push(ch); }
    }
    if quote.is_some() { warnings.insert("malformed_css".into()); }
    out
}
fn relevant(text: &str) -> bool {
    let text = text.to_ascii_lowercase();
    ["display", "visibility", "opacity", "content-visibility", "@import"].iter().any(|s| text.contains(s))
}
fn declarations(text: &str, warnings: &mut BTreeSet<String>) -> Vec<(String, Visibility)> {
    let mut out = vec![];
    let text = comments(text, warnings);
    let mut start = 0;
    for end in css_delimiters(&text, &[';']).into_iter().map(|(at, _)| at).chain(std::iter::once(text.len())) {
        let entry = &text[start..end];
        start = end + 1;
        let Some((key, raw)) = entry.split_once(':') else {
            if relevant(entry) { warnings.insert("unsupported_hiding_css".into()); }
            continue;
        };
        let key = key.trim().to_ascii_lowercase();
        let raw = raw.trim().to_ascii_lowercase();
        let value = raw.strip_suffix("!important").unwrap_or(&raw).trim();
        if key.contains('\\') || matches!(key.as_str(), "clip" | "clip-path" | "mask" | "mask-image" | "filter") && value != "none"
            || key == "color" && value == "transparent" {
            warnings.insert("unsupported_hiding_css".into());
        }
        let visibility = match (key.as_str(), value) {
            ("display", "none") | ("visibility", "hidden") | ("content-visibility", "hidden") => Some(Visibility::Hidden),
            ("visibility", "collapse") => Some(Visibility::OtherHidden),
            ("display", "block" | "inline" | "inline-block" | "flex" | "inline-flex" | "grid" | "inline-grid" | "table" | "table-row" | "table-cell" | "list-item" | "contents" | "flow-root")
                | ("visibility", "visible") | ("content-visibility", "visible" | "auto") => Some(Visibility::Visible),
            ("opacity", v) => match v.parse::<f64>() { Ok(n) if n.is_finite() && n >= 0.0 => Some(if n == 0.0 { Visibility::Hidden } else { Visibility::Visible }), _ => None },
            _ => None,
        };
        if let Some(visibility) = visibility { out.push((key, visibility)); }
        else if matches!(key.as_str(), "display" | "visibility" | "opacity" | "content-visibility" | "all") {
            warnings.insert("unsupported_hiding_css".into());
        }
    }
    out
}

pub(super) struct Document { nodes: Vec<Node>, embedded: Css, pub warnings: BTreeSet<String>, steps: std::cell::Cell<usize> }
impl Document {
    pub fn new(html: &str, css: &Css) -> Result<Self> {
        Self::parse(html, css, None)
    }
    // answer_only omits FrontSide's content, but its styles still participate
    // in the back. Borrow that complete parsed sheet once, after cached CSS.
    pub fn with_back_styles(html: &str, css: &Css, back: &Self) -> Result<Self> {
        Self::parse(html, css, Some(&back.embedded))
    }
    fn parse(html: &str, css: &Css, back_styles: Option<&Css>) -> Result<Self> {
        if html.len() > 1024 * 1024 { return Err(too_large()); }
        let mut out = Self { nodes: vec![Node { parent: None, tag: "body".into(),
            attrs: BTreeMap::from([("class".into(), "card".into())]), text: String::new(), hidden: false, inert: false, concealed_root: None, media: false }],
            embedded: Css { rules: vec![], warnings: BTreeSet::new() }, warnings: css.warnings.clone(), steps: std::cell::Cell::new(0) };
        let mut stack = vec![0];
        let mut at = 0;
        let mut embedded = Css { rules: vec![], warnings: BTreeSet::new() };
        while at < html.len() {
            if out.nodes.len() >= MAX_NODES || stack.len() > MAX_DEPTH { return Err(too_large()); }
            let tail = &html[at..];
            if tail.starts_with("<!--") {
                if let Some(end) = tail.find("-->") { at += end + 3; continue; }
                out.warnings.insert("malformed_html".into()); break;
            }
            if !tail.starts_with('<') || !tail.as_bytes().get(1).is_some_and(|b| b.is_ascii_alphabetic() || matches!(b, b'/' | b'!')) {
                let first = tail.chars().next().expect("nonempty text").len_utf8();
                let n = tail[first..].find('<').map_or(tail.len(), |n| n + first);
                // The first scalar can be multibyte; search byte slices only
                // after a complete scalar, never at an arbitrary UTF-8 byte.
                out.nodes.push(Node { parent: stack.last().copied(), tag: String::new(), attrs: BTreeMap::new(), text: tail[..n].into(), hidden: false, inert: false, concealed_root: None, media: tail[..n].contains("[sound:") });
                at += n; continue;
            }
            let Some(end) = tag_end(tail) else { out.warnings.insert("malformed_html".into()); break; };
            let raw = &tail[1..end];
            at += end + 1;
            if raw.starts_with('!') { continue; }
            let closing = raw.starts_with('/');
            let body = raw.trim_start_matches('/').trim();
            let name_end = body.find(|ch: char| !ch.is_ascii_alphanumeric() && !matches!(ch, '-' | ':')).unwrap_or(body.len());
            if name_end == 0 { out.warnings.insert("malformed_html".into()); continue; }
            let tag = body[..name_end].to_ascii_lowercase();
            if closing {
                if let Some(pos) = stack.iter().rposition(|i| out.nodes[*i].tag == tag) {
                    if stack[pos + 1..].iter().any(|i| !optional_end(&out.nodes[*i].tag)) { out.warnings.insert("malformed_html".into()); }
                    let closed = stack[pos];
                    if pos > 0 { stack.truncate(pos); }
                    if block(&tag) { out.nodes.push(Node { parent: Some(closed), tag: String::new(), attrs: BTreeMap::new(), text: " ".into(), hidden: false, inert: false, concealed_root: None, media: false }); }
                } else if !void(&tag) { out.warnings.insert("malformed_html".into()); }
                continue;
            }
            // Common HTML optional end tags are deterministic for these simple
            // fragments. Complex browser repair is deliberately not emulated.
            let (targets, boundaries): (&[&str], &[&str]) = match tag.as_str() {
                "li" => (&["li"], &["ul", "ol", "menu", "template"]),
                "dt" | "dd" => (&["dt", "dd"], &["dl", "template"]),
                "td" | "th" => (&["td", "th"], &["table", "tbody", "thead", "tfoot", "template"]),
                "tr" => (&["tr"], &["table", "tbody", "thead", "tfoot", "template"]),
                "option" => (&["option"], &["select", "optgroup", "template"]),
                _ if closes_paragraph(&tag) => (&["p"], &["table", "td", "th", "caption", "li", "dt", "dd", "details", "template", "svg", "math"]),
                _ => (&[], &[]),
            };
            if let Some(pos) = stack.iter().enumerate().rev()
                .take_while(|(_, i)| !boundaries.contains(&out.nodes[**i].tag.as_str()))
                .find_map(|(pos, i)| targets.contains(&out.nodes[*i].tag.as_str()).then_some(pos)) {
                if stack[pos + 1..].iter().any(|i| !optional_end(&out.nodes[*i].tag)) { out.warnings.insert("malformed_html".into()); }
                stack.truncate(pos);
            }
            let attrs = attributes(&body[name_end..], &mut out.warnings);
            let index = out.nodes.len();
            let inert = stack.iter().any(|i| matches!(out.nodes[*i].tag.as_str(),"template" | "noscript"));
            if !inert && (matches!(tag.as_str(), "script" | "iframe" | "object" | "canvas") || attrs.keys().any(|key| key.starts_with("on"))) {
                out.warnings.insert("dynamic_or_visual_visibility".into());
            }
            if !inert && tag == "link" && attrs.get("rel").is_some_and(|rel| rel.split_whitespace().any(|r| r.eq_ignore_ascii_case("stylesheet"))) {
                out.warnings.insert("external_stylesheet_not_loaded".into());
            }
            out.nodes.push(Node { parent: stack.last().copied(), hidden: matches!(tag.as_str(), "head" | "title" | "script" | "style" | "template" | "noscript") || attrs.contains_key("hidden"),
                inert: matches!(tag.as_str(), "head" | "title" | "script" | "style" | "template" | "noscript"),
                concealed_root: None, media: media_tag(&tag), tag: tag.clone(), attrs, text: String::new() });
            if matches!(tag.as_str(), "script" | "style" | "textarea" | "title") {
                let rest = &html[at..];
                // A single linear raw-text scan; script '<' and quotes cannot
                // manufacture elements or affect the surrounding tree.
                let close = raw_close(rest, &tag);
                if let Some(close) = close {
                    if tag == "style" && !inert && back_styles.is_none() {
                        if out.nodes[index].attrs.get("media").is_some_and(|media| !matches!(media.trim(),"" | "all" | "screen")) {
                            if relevant(&rest[..close]) { embedded.warnings.insert("unsupported_hiding_css".into()); }
                        } else { embedded.extend(&rest[..close])?; }
                    }
                    if tag == "textarea" { out.nodes.push(Node { parent: Some(index), tag: String::new(), attrs: BTreeMap::new(),
                        text: rest[..close].into(), hidden: false, inert: false, concealed_root: None, media: false }); }
                    if let Some(end) = rest[close..].find('>') { at += close + end + 1; }
                    else { out.warnings.insert("malformed_html".into()); break; }
                } else { out.warnings.insert("malformed_html".into()); break; }
            } else if !void(&tag) {
                // '/>' only closes foreign/void content in standard HTML.
                let foreign = matches!(tag.as_str(), "svg" | "math") || stack.iter().any(|i| matches!(out.nodes[*i].tag.as_str(), "svg" | "math"));
                if body.ends_with('/') && foreign { continue; }
                if body.ends_with('/') { out.warnings.insert("malformed_html".into()); }
                stack.push(index);
            }
        }
        if stack.iter().skip(1).any(|i| !optional_end(&out.nodes[*i].tag) && !matches!(out.nodes[*i].tag.as_str(), "html" | "body")) {
            out.warnings.insert("malformed_html".into());
        }
        let effective = back_styles.unwrap_or(&embedded);
        out.warnings.extend(effective.warnings.iter().cloned());
        let rules = css.rules.iter().chain(&effective.rules).collect::<Vec<_>>();
        let cost = out.nodes.len().checked_mul(rules.iter().map(|r| r.selector.cost()).sum::<usize>().max(1)).ok_or_else(too_large)?;
        out.charge_steps(cost)?;
        let mut detail_summaries = BTreeSet::new();
        for index in 0..out.nodes.len() {
            let mut declarations_by_property = BTreeMap::new();
            if !out.nodes[index].tag.is_empty() {
                for rule in &rules {
                    if rule.selector.matches(&out.nodes, index) {
                        for (property, value) in &rule.declarations {
                            if declarations_by_property.insert(property.clone(), *value).is_some_and(|old| old != *value) {
                                out.warnings.insert("visibility_cascade_conflict".into());
                            }
                        }
                    }
                }
                if let Some(style) = out.nodes[index].attrs.get("style") {
                    for (property, value) in declarations(style, &mut out.warnings) {
                        if declarations_by_property.insert(property, value).is_some_and(|old| old != value) { out.warnings.insert("visibility_cascade_conflict".into()); }
                    }
                }
            }
            let inherited = out.nodes[index].parent.is_some_and(|p| out.nodes[p].hidden);
            let closed_details = out.nodes[index].parent.is_some_and(|p| {
                if out.nodes[p].tag != "details" || out.nodes[p].attrs.contains_key("open") { return false; }
                !(out.nodes[index].tag == "summary" && detail_summaries.insert(p))
            });
            // These overrides need the full CSS cascade/inheritance model.
            // Exclude them explicitly instead of certifying hidden text.
            if inherited && declarations_by_property.get("visibility") == Some(&Visibility::Visible)
                || out.nodes[index].attrs.contains_key("hidden") && declarations_by_property.get("display") == Some(&Visibility::Visible) {
                out.warnings.insert("visibility_cascade_conflict".into());
            }
            let parent = out.nodes[index].parent;
            let inert = parent.is_some_and(|p| out.nodes[p].inert);
            out.nodes[index].inert |= inert;
            out.nodes[index].hidden |= inherited || closed_details || declarations_by_property.values().any(|value| matches!(value, Visibility::Hidden | Visibility::OtherHidden));
            // Keep the outer concealed ancestor distinct from the selector
            // root. All supported static hiding shares the same hidden state.
            if out.nodes[index].hidden && !out.nodes[index].inert {
                out.nodes[index].concealed_root = parent.and_then(|p| out.nodes[p].concealed_root)
                    .or_else(|| if closed_details { parent } else { Some(index) });
            }
        }
        out.embedded = embedded;
        Ok(out)
    }
    pub fn work_bytes(&self) -> usize {
        self.embedded.work_bytes() + self.nodes.iter().map(|node| std::mem::size_of::<Node>() + node.tag.len() + node.text.len()
            + node.attrs.iter().map(|(key,value)| 64 + key.len() + value.len()).sum::<usize>()).sum::<usize>()
    }
    fn charge_steps(&self, steps: usize) -> Result<()> {
        let total = self.steps.get().checked_add(steps).ok_or_else(too_large)?;
        if total > MAX_STEPS { return Err(too_large()); }
        self.steps.set(total);
        Ok(())
    }
    pub fn text(&self, selector: Option<&Selector>, options: matching::Matching) -> Result<String> {
        self.text_at(selector, None, options)
    }
    fn text_at(&self, selector: Option<&Selector>, root: Option<usize>, options: matching::Matching) -> Result<String> {
        self.charge_steps(self.nodes.len().checked_mul(selector.map_or(1, Selector::cost)).ok_or_else(too_large)?)?;
        let mut raw = String::new();
        let mut selected = vec![None; self.nodes.len()];
        let mut last_root = None;
        for (index, node) in self.nodes.iter().enumerate() {
            selected[index] = if let Some(root) = root {
                if index == root { Some(root) } else { node.parent.and_then(|p| selected[p]) }
            } else if selector.is_none() { Some(0) } else {
                node.parent.and_then(|p| selected[p]).or_else(|| selector.filter(|s| s.matches(&self.nodes, index)).map(|_| index))
            };
            if node.hidden || selected[index].is_none() { continue; }
            if node.tag.is_empty() {
                if last_root.is_some() && last_root != selected[index] { raw.push(' '); }
                // The tree has already recognized markup. Protect literal '<'
                // during the shared entity/audio normalization pass.
                raw.push_str(&node.text.replace('<', "&lt;"));
                last_root = selected[index];
            } else if block(&node.tag) { raw.push(' '); }
        }
        Ok(options.field(&raw))
    }
    // Explicit selectors require a single element, even if other selected
    // elements are empty/hidden. Inference considers only nonempty elements.
    pub fn answer_selection(&self, selector: &Selector, nonempty_only: bool, options: matching::Matching) -> Result<(usize, String)> {
        self.charge_steps(self.nodes.len().checked_mul(selector.cost() + 1).ok_or_else(too_large)?)?;
        let mut candidates = self.nodes.iter().enumerate().filter_map(|(index, _)|
            selector.matches(&self.nodes, index).then_some(index)).collect::<Vec<_>>();
        if nonempty_only && candidates.len() > 1 {
            let mut nonempty = vec![false; self.nodes.len()];
            for (index, node) in self.nodes.iter().enumerate().rev() {
                nonempty[index] |= !node.hidden && node.tag.is_empty()
                    && !options.field(&node.text.replace('<', "&lt;")).is_empty();
                if nonempty[index] && let Some(parent) = node.parent { nonempty[parent] = true; }
            }
            candidates.retain(|index| nonempty[*index]);
        }
        if candidates.len() != 1 { return Ok((candidates.len(), String::new())); }
        let text = self.text_at(None, Some(candidates[0]), options)?;
        Ok((if nonempty_only && text.is_empty() { 0 } else { 1 }, text))
    }
    // Keep distinct runs: removing visible/unselected content must never
    // manufacture an answer across that gap. Inline descendants still join.
    pub fn hidden_text(&self, selector: Option<&Selector>, options: matching::Matching) -> Result<Vec<String>> {
        self.charge_steps(self.nodes.len().checked_mul(selector.map_or(1, Selector::cost)).ok_or_else(too_large)?)?;
        let mut selected = vec![None; self.nodes.len()];
        let mut runs = vec![];
        let mut raw = String::new();
        let mut last_root = None;
        for (index, node) in self.nodes.iter().enumerate() {
            selected[index] = if selector.is_none() { Some(0) } else {
                node.parent.and_then(|p| selected[p]).or_else(|| selector.filter(|s| s.matches(&self.nodes, index)).map(|_| index))
            };
            let eligible = node.hidden && !node.inert && selected[index].is_some();
            let root = (selected[index], node.concealed_root);
            if !eligible || last_root.is_some() && last_root != Some(root) {
                if !raw.is_empty() {
                    let text = options.field(&raw);
                    if !text.is_empty() { runs.push(text); }
                    raw.clear();
                }
                last_root = None;
            }
            if !eligible { continue; }
            if node.tag.is_empty() { raw.push_str(&node.text.replace('<', "&lt;")); }
            else if block(&node.tag) { raw.push(' '); }
            last_root = Some(root);
        }
        if !raw.is_empty() {
            let text = options.field(&raw);
            if !text.is_empty() { runs.push(text); }
        }
        Ok(runs)
    }
    pub fn media(&self) -> bool { self.nodes.iter().any(|n| !n.hidden && n.media) }
}
fn tag_end(text: &str) -> Option<usize> {
    let mut quote = None;
    for (i, ch) in text.char_indices().skip(1) {
        match (quote, ch) { (None, '\'' | '"') => quote = Some(ch), (Some(q), ch) if q == ch => quote = None,
            (None, '>') => return Some(i), _ => () }
    }
    None
}
fn raw_close(text: &str, tag: &str) -> Option<usize> {
    let marker = format!("</{tag}");
    text.as_bytes().windows(marker.len()).enumerate().find_map(|(at, bytes)|
        (bytes.eq_ignore_ascii_case(marker.as_bytes()) && text.as_bytes().get(at + marker.len())
            .is_some_and(|b| b.is_ascii_whitespace() || matches!(b,b'>' | b'/'))).then_some(at))
}
fn attributes(mut text: &str, warnings: &mut BTreeSet<String>) -> BTreeMap<String, String> {
    let mut out = BTreeMap::new();
    while !text.trim().trim_end_matches('/').is_empty() {
        text = text.trim_start();
        let end = text.find(|ch: char| ch.is_whitespace() || matches!(ch, '=' | '/' | '>' | '\'' | '"')).unwrap_or(text.len());
        if end == 0 { warnings.insert("malformed_html".into()); break; }
        let key = text[..end].to_ascii_lowercase();
        text = text[end..].trim_start();
        let mut value = String::new();
        if let Some(rest) = text.strip_prefix('=') {
            text = rest.trim_start();
            if let Some(quote) = text.chars().next().filter(|ch| matches!(ch, '\'' | '"')) {
                text = &text[1..];
                let Some(end) = text.find(quote) else { warnings.insert("malformed_html".into()); break; };
                value = text[..end].into(); text = &text[end + 1..];
            } else {
                let end = text.find(char::is_whitespace).unwrap_or(text.len());
                value = text[..end].into(); text = &text[end..];
            }
        }
        static ENTITY: std::sync::LazyLock<regex::Regex> = std::sync::LazyLock::new(||
            regex::Regex::new(r"&(?:#[xX][0-9a-fA-F]+|#[0-9]+|[a-zA-Z]+);").expect("attribute entities"));
        let value = if value.contains('&') { ENTITY.replace_all(&value, |capture: &regex::Captures<'_>| {
            if &capture[0] == "&apos;" { "'".into() }
            else { htmlescape::decode_html(&capture[0]).unwrap_or_else(|_| capture[0].to_owned()) }
        }).into_owned() } else { value };
        if out.insert(key, value).is_some() { warnings.insert("malformed_html".into()); }
        if out.len() > 64 { warnings.insert("malformed_html".into()); break; }
    }
    out
}
fn media_tag(tag: &str) -> bool { matches!(tag, "img" | "audio" | "video" | "svg" | "canvas") }

// Raw field presence is independent of card visibility. Only requested empty
// missing_fields operands need this scan; comparisons keep text-only values.
pub(super) fn field_has_media(html: &str) -> Result<bool> {
    if html.len() > 1024 * 1024 { return Err(too_large()); }
    let mut at = 0;
    let mut tokens = 0;
    let mut inert = Vec::<String>::new();
    while at < html.len() {
        tokens += 1;
        if tokens > MAX_NODES { return Err(too_large()); }
        let tail = &html[at..];
        if tail.starts_with("<!--") {
            let Some(end) = tail.find("-->") else { break; };
            at += end + 3; continue;
        }
        if !tail.starts_with('<') || !tail.as_bytes().get(1).is_some_and(|b| b.is_ascii_alphabetic() || matches!(b,b'/' | b'!')) {
            let first = tail.chars().next().expect("nonempty text").len_utf8();
            let end = tail[first..].find('<').map_or(tail.len(), |n| n + first);
            if inert.last().is_some_and(|tag| tag == "head")
                && tail[..end].chars().any(|ch| !matches!(ch, ' ' | '\t' | '\n' | '\r' | '\u{c}')) {
                inert.pop();
            }
            if inert.is_empty() && tail[..end].split("[sound:").skip(1)
                .any(|sound| sound.find(']').is_some_and(|end| end > 0)) { return Ok(true); }
            at += end; continue;
        }
        // Consume a complete token, including quoted attribute values, before
        // looking for media. Attribute text can never manufacture evidence.
        let Some(end) = tag_end(tail) else { break; };
        let raw = &tail[1..end];
        at += end + 1;
        if raw.starts_with('!') { continue; }
        let closing = raw.starts_with('/');
        let body = raw.trim_start_matches('/').trim();
        let name_end = body.find(|ch: char| !ch.is_ascii_alphanumeric() && !matches!(ch,'-' | ':')).unwrap_or(body.len());
        if body[name_end..].chars().next().is_some_and(|ch| !ch.is_ascii_whitespace() && ch != '/') { continue; }
        let tag = body[..name_end].to_ascii_lowercase();
        if closing {
            if let Some(pos) = inert.iter().rposition(|name| name == &tag) { inert.truncate(pos); }
            continue;
        }
        // Nonmetadata content implicitly ends an omitted </head>. A nested
        // template or noscript remains inert until its own closing tag.
        if inert.last().is_some_and(|tag| tag == "head")
            && !matches!(tag.as_str(), "html" | "head" | "base" | "basefont" | "bgsound" | "link" | "meta"
                | "title" | "script" | "style" | "template" | "noscript" | "noframes") {
            inert.pop();
        }
        if inert.is_empty() && media_tag(&tag) { return Ok(true); }
        if tag == "plaintext" { break; }
        if matches!(tag.as_str(),"script" | "style" | "textarea" | "title" | "xmp" | "iframe" | "noembed" | "noframes") {
            let rest = &html[at..];
            let Some(close) = raw_close(rest, &tag) else { break; };
            let Some(end) = tag_end(&rest[close..]) else { break; };
            at += close + end + 1;
        } else if matches!(tag.as_str(),"head" | "template" | "noscript") {
            if inert.len() == MAX_DEPTH { return Err(too_large()); }
            inert.push(tag);
        }
    }
    Ok(false)
}
fn void(tag: &str) -> bool { matches!(tag, "area" | "base" | "br" | "col" | "embed" | "hr" | "img" | "input" | "link" | "meta" | "param" | "source" | "track" | "wbr") }
fn block(tag: &str) -> bool { matches!(tag, "address" | "article" | "aside" | "blockquote" | "br" | "div" | "dl" | "dt" | "dd" | "fieldset" | "figcaption" | "figure" | "footer" | "form" | "h1" | "h2" | "h3" | "h4" | "h5" | "h6" | "header" | "hr" | "li" | "main" | "nav" | "ol" | "p" | "pre" | "section" | "summary" | "table" | "td" | "th" | "tr" | "ul") }

fn optional_end(tag: &str) -> bool { matches!(tag,"p" | "li" | "dt" | "dd" | "option" | "thead" | "tbody" | "tfoot" | "tr" | "td" | "th" | "colgroup") }
fn closes_paragraph(tag: &str) -> bool { matches!(tag,"address" | "article" | "aside" | "blockquote" | "div" | "dl" | "fieldset" | "footer" | "form" | "h1" | "h2" | "h3" | "h4" | "h5" | "h6" | "header" | "hgroup" | "hr" | "main" | "nav" | "ol" | "p" | "pre" | "section" | "table" | "ul") }
