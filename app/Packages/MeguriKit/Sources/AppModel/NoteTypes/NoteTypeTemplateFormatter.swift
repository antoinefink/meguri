import Foundation

/// The template editor's Format command: lays out a card template's HTML or
/// the note type's CSS with one item per line and two-space indentation.
/// It only adds or removes whitespace where whitespace does not change the
/// card, never reflows text, and gives the same result when run twice.
/// Pure: reads nothing. Used by the template editor's Format command.
public nonisolated enum NoteTypeTemplateFormatter {
    /// A card template (Front or Back): HTML with `{{…}}` template tags.
    ///
    /// Block elements and `{{#…}}`/`{{^…}}` sections that hold block content
    /// go on their own lines, their content one level in. Inline content
    /// stays on one line exactly as written, apart from the whitespace at its
    /// ends. `pre`, `textarea`, `script`, `style`, `svg` and comments keep
    /// their text byte for byte. A blank line between top-level blocks stays
    /// as one blank line. Text with an unterminated comment or raw element,
    /// or with nothing but whitespace, comes back unchanged.
    public static func html(_ text: String) -> String {
        let bytes = Array(text.utf8)
        guard bytes.contains(where: { !Bytes.isSpace($0) }),
              let tokens = HTMLScanner(bytes).tokens() else { return text }
        let writer = HTMLWriter(bytes)
        writer.layout(HTMLTree.build(tokens), depth: 0)
        return Bytes.finish(writer.lines, endingLike: bytes)
    }

    /// The note type's styling (CSS).
    ///
    /// One declaration per line as `property: value;`, rules as
    /// `selector {` … `}` with their content one level in and a blank line
    /// between rules. Whitespace in selectors and values collapses to one
    /// space, except inside strings, `url(…)` and comments. Text with
    /// unbalanced braces or an unterminated string or comment comes back
    /// unchanged.
    public static func css(_ text: String) -> String {
        let bytes = Array(text.utf8)
        guard bytes.contains(where: { !Bytes.isSpace($0) }), !CSSScan.needsVerbatim(bytes) else { return text }
        var parser = CSSParser(bytes)
        guard let items = parser.parseBlock(nested: false) else { return text }
        var lines: [[UInt8]] = []
        CSSWriter.write(items, depth: 0, into: &lines)
        return Bytes.finish(lines, endingLike: bytes)
    }
}

// MARK: - Bytes

/// UTF-8 helpers. Every character the formatters look at is ASCII, and no
/// byte of a multi-byte UTF-8 sequence is ASCII, so working on bytes keeps
/// all other text exactly as it was.
private nonisolated enum Bytes {
    static let space: UInt8 = 0x20, newline: UInt8 = 0x0A, ret: UInt8 = 0x0D

    /// HTML and CSS whitespace: ASCII only, so a no-break space is text.
    static func isSpace(_ b: UInt8) -> Bool { b == 0x20 || b == 0x09 || b == 0x0A || b == 0x0D || b == 0x0C }
    static func isLetter(_ b: UInt8) -> Bool { (b >= 0x41 && b <= 0x5A) || (b >= 0x61 && b <= 0x7A) }
    static func lower(_ b: UInt8) -> UInt8 { b >= 0x41 && b <= 0x5A ? b + 0x20 : b }

    /// `slice` holds `pattern`, ASCII letters compared without case.
    static func contains(_ slice: ArraySlice<UInt8>, _ pattern: [UInt8]) -> Bool {
        guard slice.count >= pattern.count else { return false }
        var i = slice.startIndex
        while i + pattern.count <= slice.endIndex {
            if slice[i..<(i + pattern.count)].map(lower).elementsEqual(pattern) { return true }
            i += 1
        }
        return false
    }

    /// `slice` without whitespace at either end, and the whitespace cut off.
    static func trim(_ slice: ArraySlice<UInt8>) -> (lead: ArraySlice<UInt8>, core: ArraySlice<UInt8>, trail: ArraySlice<UInt8>) {
        var start = slice.startIndex, end = slice.endIndex
        while start < end, isSpace(slice[start]) { start += 1 }
        while end > start, isSpace(slice[end - 1]) { end -= 1 }
        return (slice[slice.startIndex..<start], slice[start..<end], slice[end..<slice.endIndex])
    }

    /// Line breaks in a run of whitespace: `\r\n`, `\n` and a lone `\r`.
    static func lineBreaks(_ slice: ArraySlice<UInt8>) -> Int {
        var count = 0, previous: UInt8 = 0
        for b in slice {
            if b == newline, previous != ret { count += 1 } else if b == ret { count += 1 }
            previous = b
        }
        return count
    }

    static func indent(_ depth: Int) -> [UInt8] { [UInt8](repeating: space, count: depth * 2) }

    /// Joins the lines; ends with one line break only when the input did.
    static func finish(_ lines: [[UInt8]], endingLike input: [UInt8]) -> String {
        var out: [UInt8] = []
        for (at, line) in lines.enumerated() {
            if at > 0 { out.append(newline) }
            out.append(contentsOf: line)
        }
        if let last = input.last, last == newline || last == ret { out.append(newline) }
        return String(decoding: out, as: UTF8.self)
    }
}

// MARK: - HTML

private nonisolated enum HTMLNames {
    /// Elements laid out on their own lines.
    static let block: Set<String> = [
        "div", "p", "section", "article", "header", "footer", "nav", "aside", "main", "ul", "ol", "li", "dl", "dt", "dd",
        "table", "thead", "tbody", "tfoot", "tr", "td", "th", "caption", "figure", "figcaption", "blockquote", "form",
        "fieldset", "details", "summary", "h1", "h2", "h3", "h4", "h5", "h6", "hr", "center", "audio", "video", "picture",
        "source", "script", "style", "pre", "textarea", "template", "svg",
    ]
    /// Elements whose content is kept byte for byte.
    static let raw: Set<String> = ["pre", "textarea", "script", "style", "svg"]
    /// Raw elements whose content is text only: their first close tag ends them.
    static let text: Set<String> = ["textarea", "script", "style"]
    /// Elements with no closing tag.
    static let void: Set<String> = ["hr", "img", "input", "br", "meta", "link", "source", "wbr", "area", "col", "embed", "param", "track"]
}

private nonisolated struct HTMLToken {
    enum Kind {
        /// Text, a comment, `<!…>`/`<?…>` or a `{{…}}` tag that opens or closes nothing.
        case inline
        /// A whole `pre`, `textarea`, `script`, `style` or `svg` element.
        case raw
        case open(String, selfClosing: Bool)
        case close(String)
        case sectionOpen(String)
        case sectionClose(String)
    }
    let kind: Kind
    let range: Range<Int>
}

/// Splits a template into tags, template tags, comments and text.
private nonisolated struct HTMLScanner {
    let b: [UInt8]
    init(_ bytes: [UInt8]) { b = bytes }

    /// The tokens, or nil when a comment or raw element never ends.
    func tokens() -> [HTMLToken]? {
        var tokens: [HTMLToken] = []
        var textStart: Int?
        func flushText(_ end: Int) {
            if let start = textStart, start < end { tokens.append(HTMLToken(kind: .inline, range: start..<end)) }
            textStart = nil
        }
        var i = 0
        let n = b.count
        while i < n {
            if let found = scan(at: i) {
                guard let token = found.token else { return nil }
                flushText(i)
                tokens.append(token)
                i = found.end
            } else {
                if textStart == nil { textStart = i }
                i += 1
            }
        }
        flushText(n)
        return tokens
    }

    /// The token starting at `i` and where it ends, `(nil, _)` for one that
    /// never ends, or nil when `i` is plain text.
    private func scan(at i: Int) -> (token: HTMLToken?, end: Int)? {
        let n = b.count
        if b[i] == 0x7B, i + 1 < n, b[i + 1] == 0x7B { // {{
            guard let close = find([0x7D, 0x7D], from: i + 2) else { return nil }
            let end = close + 2
            return (HTMLToken(kind: templateKind(b[(i + 2)..<close]), range: i..<end), end)
        }
        guard b[i] == 0x3C, i + 1 < n else { return nil } // <
        if starts([0x3C, 0x21, 0x2D, 0x2D], at: i) { // <!--
            guard let close = find([0x2D, 0x2D, 0x3E], from: i + 4) else { return (nil, n) }
            return (HTMLToken(kind: .inline, range: i..<(close + 3)), close + 3)
        }
        let next = b[i + 1]
        if next == 0x21 || next == 0x3F { // <! or <?
            guard let close = b[(i + 2)...].firstIndex(of: 0x3E) else { return nil }
            return (HTMLToken(kind: .inline, range: i..<(close + 1)), close + 1)
        }
        if next == 0x2F, i + 2 < n, Bytes.isLetter(b[i + 2]) { // </x
            guard let end = tagEnd(from: i + 2) else { return nil }
            return (HTMLToken(kind: .close(name(at: i + 2)), range: i..<end), end)
        }
        guard Bytes.isLetter(next), let end = tagEnd(from: i + 1) else { return nil }
        let tagName = name(at: i + 1)
        var last = end - 2 // the byte before `>`
        while last > i, Bytes.isSpace(b[last]) { last -= 1 }
        // `/>` closes the tag itself after the name, a space or a quoted value;
        // in `<a href=x/>` the slash belongs to the unquoted value.
        var selfClosing = false
        if b[last] == 0x2F {
            let before = b[last - 1]
            selfClosing = last == i + 1 + tagName.utf8.count || Bytes.isSpace(before) || before == 0x22 || before == 0x27
        }
        // Content whose whitespace shows is kept byte for byte: script, style and
        // textarea text, pre and svg, and any element whose style sets white-space.
        let keepsSpace = Bytes.contains(b[i..<end], Self.whiteSpace) && !HTMLNames.void.contains(tagName)
        if (HTMLNames.raw.contains(tagName) || keepsSpace), !selfClosing {
            let textOnly = HTMLNames.text.contains(tagName)
            guard let closeEnd = textOnly ? rawEnd(tagName, from: end) : elementEnd(tagName, from: end) else { return (nil, n) }
            return (HTMLToken(kind: .raw, range: i..<closeEnd), closeEnd)
        }
        return (HTMLToken(kind: .open(tagName, selfClosing: selfClosing), range: i..<end), end)
    }

    private func templateKind(_ inner: ArraySlice<UInt8>) -> HTMLToken.Kind {
        let body = Bytes.trim(inner).core
        guard let first = body.first else { return .inline }
        let name = String(decoding: Bytes.trim(body.dropFirst()).core, as: UTF8.self)
        switch first {
        case 0x23, 0x5E: return .sectionOpen(name) // # ^
        case 0x2F: return .sectionClose(name) // /
        default: return .inline
        }
    }

    /// The index after a tag's `>`, skipping quoted attribute values.
    private func tagEnd(from start: Int) -> Int? {
        var j = start
        let n = b.count
        while j < n {
            switch b[j] {
            case 0x3E: return j + 1
            case 0x3D: // =
                j += 1
                while j < n, Bytes.isSpace(b[j]) { j += 1 }
                if j < n, b[j] == 0x22 || b[j] == 0x27 {
                    guard let close = b[(j + 1)...].firstIndex(of: b[j]) else { return nil }
                    j = close + 1
                }
            default: j += 1
            }
        }
        return nil
    }

    /// The lowercased tag name at `start`.
    private func name(at start: Int) -> String {
        var j = start
        while j < b.count, Bytes.isLetter(b[j]) || (b[j] >= 0x30 && b[j] <= 0x39) || b[j] == 0x2D || b[j] == 0x3A || b[j] == 0x5F { j += 1 }
        return String(decoding: b[start..<j].map(Bytes.lower), as: UTF8.self)
    }

    private static let whiteSpace = Array("white-space".utf8)

    /// The index after the close tag matching an element opened before `start`:
    /// tags are read past their quoted values, comments skipped, and elements
    /// of the same name nest.
    private func elementEnd(_ tagName: String, from start: Int) -> Int? {
        var depth = 1, j = start
        let n = b.count
        while j < n {
            guard b[j] == 0x3C else { j += 1; continue }
            if starts([0x3C, 0x21, 0x2D, 0x2D], at: j) { // <!--
                guard let close = find([0x2D, 0x2D, 0x3E], from: j + 4) else { return nil }
                j = close + 3
            } else if j + 2 < n, b[j + 1] == 0x2F, Bytes.isLetter(b[j + 2]) { // </x
                guard let end = tagEnd(from: j + 2) else { return nil }
                if name(at: j + 2) == tagName {
                    depth -= 1
                    if depth == 0 { return end }
                }
                j = end
            } else if j + 1 < n, Bytes.isLetter(b[j + 1]) { // <x
                guard let end = tagEnd(from: j + 1) else { return nil }
                if name(at: j + 1) == tagName, b[end - 2] != 0x2F { depth += 1 }
                j = end
            } else {
                j += 1
            }
        }
        return nil
    }

    /// The index after the `</name…>` that ends a raw element.
    private func rawEnd(_ tagName: String, from start: Int) -> Int? {
        let wanted = Array(tagName.utf8)
        var j = start
        while let open = find([0x3C, 0x2F], from: j) {
            let after = open + 2 + wanted.count
            if after <= b.count, zip(b[(open + 2)..<after], wanted).allSatisfy({ Bytes.lower($0) == $1 }),
               after == b.count || Bytes.isSpace(b[after]) || b[after] == 0x3E || b[after] == 0x2F {
                return tagEnd(from: after)
            }
            j = open + 2
        }
        return nil
    }

    private func starts(_ pattern: [UInt8], at i: Int) -> Bool {
        i + pattern.count <= b.count && b[i..<(i + pattern.count)].elementsEqual(pattern)
    }

    private func find(_ pattern: [UInt8], from start: Int) -> Int? {
        var j = start
        while j + pattern.count <= b.count {
            if starts(pattern, at: j) { return j }
            j += 1
        }
        return nil
    }
}

/// A piece of the template: a single token, or an element or section with
/// its matching close.
private nonisolated struct HTMLNode {
    let range: Range<Int>
    /// Laid out on its own lines.
    let block: Bool
    /// For an element or section: its opening and closing tags and content.
    var open: Range<Int>?
    var close: Range<Int>?
    var children: [HTMLNode] = []
}

/// Matches opening and closing tags and sections into a tree. A close with
/// no open stays a single node; an open with no close leaves its content
/// to its parent. Either way, every token keeps its place.
private nonisolated enum HTMLTree {
    private struct Frame {
        let token: HTMLToken
        /// The element's name, or nil for a section.
        let element: String?
        let section: String?
        var children: [HTMLNode] = []
    }

    static func build(_ tokens: [HTMLToken]) -> [HTMLNode] {
        var stack = [Frame(token: HTMLToken(kind: .inline, range: 0..<0), element: nil, section: nil)]
        func leaf(_ token: HTMLToken, block: Bool) {
            stack[stack.count - 1].children.append(HTMLNode(range: token.range, block: block))
        }
        func popUnclosed() {
            let frame = stack.removeLast()
            leaf(frame.token, block: frame.element.map { HTMLNames.block.contains($0) } ?? false)
            stack[stack.count - 1].children.append(contentsOf: frame.children)
        }
        func close(_ index: Int, with token: HTMLToken) {
            while stack.count - 1 > index { popUnclosed() }
            let frame = stack.removeLast()
            let block = frame.element.map { HTMLNames.block.contains($0) } ?? frame.children.contains(where: \.block)
            var node = HTMLNode(range: frame.token.range.lowerBound..<token.range.upperBound, block: block)
            node.open = frame.token.range
            node.close = token.range
            node.children = frame.children
            stack[stack.count - 1].children.append(node)
        }
        for token in tokens {
            switch token.kind {
            case .inline: leaf(token, block: false)
            case .raw: leaf(token, block: true)
            case let .open(name, selfClosing):
                if selfClosing || HTMLNames.void.contains(name) {
                    leaf(token, block: HTMLNames.block.contains(name))
                } else {
                    stack.append(Frame(token: token, element: name, section: nil))
                }
            case let .close(name):
                if let at = stack.lastIndex(where: { $0.element == name }), at > 0 { close(at, with: token) } else {
                    leaf(token, block: HTMLNames.block.contains(name))
                }
            case let .sectionOpen(name): stack.append(Frame(token: token, element: nil, section: name))
            case let .sectionClose(name):
                if let at = stack.lastIndex(where: { $0.section == name }), at > 0 { close(at, with: token) } else {
                    leaf(token, block: false)
                }
            }
        }
        while stack.count > 1 { popUnclosed() }
        return stack[0].children
    }
}

/// Writes the tree as lines. Inline runs keep their text; only the first
/// line of a run or raw element is indented.
private nonisolated final class HTMLWriter {
    let b: [UInt8]
    var lines: [[UInt8]] = []
    init(_ bytes: [UInt8]) { b = bytes }

    func layout(_ nodes: [HTMLNode], depth: Int) {
        var run: [HTMLNode] = []
        var breaks = 0 // line breaks in the whitespace since the last item
        var emitted = false
        func emit(_ content: [UInt8]) {
            if depth == 0, emitted, breaks >= 2 { lines.append([]) }
            lines.append(Bytes.indent(depth) + content)
            emitted = true
            breaks = 0
        }
        func flushRun() {
            guard !run.isEmpty else { return }
            let text = ArraySlice(run.flatMap { b[$0.range] })
            run = []
            let (lead, core, trail) = Bytes.trim(text)
            breaks += Bytes.lineBreaks(lead)
            guard !core.isEmpty else { return }
            emit(Array(core))
            breaks = Bytes.lineBreaks(trail)
        }
        for node in nodes {
            guard node.block else { run.append(node); continue }
            flushRun()
            guard let open = node.open, let close = node.close else { emit(Array(b[node.range])); continue }
            // Block children lay out on their own lines; only inline content is joined (and copied).
            let hasBlock = node.children.contains(where: \.block)
            let inner = hasBlock ? [] : Bytes.trim(ArraySlice(node.children.flatMap { b[$0.range] })).core
            if hasBlock || inner.contains(Bytes.newline) || inner.contains(Bytes.ret) {
                emit(Array(b[open]))
                layout(node.children, depth: depth + 1)
                lines.append(Bytes.indent(depth) + b[close])
            } else {
                emit(Array(b[open]) + inner + b[close])
            }
        }
        flushRun()
    }
}

// MARK: - CSS

private nonisolated enum CSSItem {
    case comment([UInt8])
    case rule(prelude: [UInt8], items: [CSSItem])
    case declaration([UInt8])
    /// An at-rule statement or other text ended by `;`.
    case statement([UInt8])
    /// Top-level text at the end with no `;`.
    case trailing([UInt8])

    var isRule: Bool { if case .rule = self { true } else { false } }
    var isComment: Bool { if case .comment = self { true } else { false } }
}

/// Splits CSS into rules, declarations, statements and comments. Strings,
/// `url(…)`, comments and escapes are never read as structure.
private nonisolated struct CSSParser {
    let b: [UInt8]
    var i = 0
    init(_ bytes: [UInt8]) { b = bytes }

    /// The items up to the block's `}` (or the end, at the top level), or
    /// nil when the braces do not balance or a string or comment never ends.
    mutating func parseBlock(nested: Bool) -> [CSSItem]? {
        var items: [CSSItem] = []
        var buffer: [UInt8] = []
        func endStatement() {
            if !Bytes.trim(buffer[...]).core.isEmpty {
                items.append(!nested || buffer.first(where: { !Bytes.isSpace($0) }) == 0x40 ? .statement(buffer) : .declaration(buffer))
            }
            buffer = []
        }
        let n = b.count
        while i < n {
            let c = b[i]
            if c == 0x2F, i + 1 < n, b[i + 1] == 0x2A { // /*
                guard let end = CSSScan.commentEnd(b, i) else { return nil }
                if Bytes.trim(buffer[...]).core.isEmpty {
                    items.append(.comment(Array(b[i..<end])))
                    buffer = []
                } else {
                    buffer += b[i..<end]
                }
                i = end
            } else if let end = CSSScan.opaqueEnd(b, i) {
                guard end > i else { return nil }
                buffer += b[i..<end]
                i = end
            } else if c == 0x7B { // {
                let prelude = buffer
                buffer = []
                i += 1
                guard let inner = parseBlock(nested: true) else { return nil }
                items.append(.rule(prelude: prelude, items: inner))
            } else if c == 0x7D { // }
                guard nested else { return nil }
                i += 1
                endStatement()
                return items
            } else if c == 0x3B { // ;
                i += 1
                endStatement()
            } else {
                buffer.append(c)
                i += 1
            }
        }
        guard !nested else { return nil }
        if !Bytes.trim(buffer[...]).core.isEmpty { items.append(.trailing(buffer)) }
        return items
    }
}

/// Spans of CSS copied as they are: strings, `url(…)`, escapes, comments.
private nonisolated enum CSSScan {
    /// Styling Format leaves exactly as it is: a backslash escape outside
    /// strings and comments (an escaped space or `!` is part of a name, and a
    /// hex escape ends at the space after it), or a custom property whose
    /// value is in braces (`--x: {…}`), which reads like a nested rule.
    static func needsVerbatim(_ b: [UInt8]) -> Bool {
        var j = 0, segment = 0
        while j < b.count {
            switch b[j] {
            case 0x22, 0x27: // a string
                guard let end = stringEnd(b, j) else { return false }
                j = end
                continue
            case 0x2F where j + 1 < b.count && b[j + 1] == 0x2A: // a comment
                guard let end = commentEnd(b, j) else { return false }
                j = end
                segment = j
                continue
            case 0x5C: return true // \
            case 0x7B: // {
                let prelude = Bytes.trim(b[segment..<j]).core
                if prelude.starts(with: [0x2D, 0x2D]) { return true }
                segment = j + 1
            case 0x7D, 0x3B: segment = j + 1 // } ;
            default: break
            }
            j += 1
        }
        return false
    }

    /// The index after the comment at `i`, or nil when it never ends.
    static func commentEnd(_ b: [UInt8], _ i: Int) -> Int? {
        var j = i + 2
        while j + 1 < b.count {
            if b[j] == 0x2A, b[j + 1] == 0x2F { return j + 2 }
            j += 1
        }
        return nil
    }

    /// For a string, `url(…)` or escape at `i`: the index after it, or `i`
    /// when it never ends. Nil when `i` starts none of them.
    static func opaqueEnd(_ b: [UInt8], _ i: Int) -> Int? {
        let c = b[i]
        if c == 0x5C { return min(i + 2, b.count) } // \
        if c == 0x22 || c == 0x27 { return stringEnd(b, i) ?? i }
        if isURL(b, i) {
            var j = i + 4
            while j < b.count {
                if b[j] == 0x29 { return j + 1 }
                if b[j] == 0x22 || b[j] == 0x27 {
                    guard let end = stringEnd(b, j) else { return i }
                    j = end
                } else if b[j] == 0x5C { j += 2 } else { j += 1 }
            }
            return i
        }
        return nil
    }

    private static func stringEnd(_ b: [UInt8], _ i: Int) -> Int? {
        let quote = b[i]
        var j = i + 1
        while j < b.count {
            switch b[j] {
            // An escaped line break continues the string: `\` then CRLF is one escape.
            case 0x5C: j += (j + 2 < b.count && b[j + 1] == 0x0D && b[j + 2] == 0x0A) ? 3 : 2
            case quote: return j + 1
            case 0x0A, 0x0D, 0x0C: return nil
            default: j += 1
            }
        }
        return nil
    }

    private static func isURL(_ b: [UInt8], _ i: Int) -> Bool {
        guard i + 4 <= b.count, b[i..<(i + 4)].map(Bytes.lower).elementsEqual([0x75, 0x72, 0x6C, 0x28]) else { return false } // url(
        guard i > 0 else { return true }
        let p = b[i - 1]
        return !(Bytes.isLetter(p) || (p >= 0x30 && p <= 0x39) || p == 0x2D || p == 0x5F || p >= 0x80)
    }

    /// `text` trimmed, each run of whitespace outside strings, `url(…)` and
    /// comments made one space. With `commas`, a comma outside brackets is
    /// followed by exactly one space and preceded by none.
    static func collapse(_ text: ArraySlice<UInt8>, commas: Bool = false) -> [UInt8] {
        let b = Array(Bytes.trim(text).core)
        var out: [UInt8] = []
        var i = 0, depth = 0
        while i < b.count {
            let c = b[i]
            if c == 0x2F, i + 1 < b.count, b[i + 1] == 0x2A {
                let end = commentEnd(b, i) ?? b.count
                out += b[i..<end]
                i = end
            } else if let end = opaqueEnd(b, i) {
                let stop = end > i ? end : b.count
                out += b[i..<stop]
                i = stop
            } else if Bytes.isSpace(c) {
                while i < b.count, Bytes.isSpace(b[i]) { i += 1 }
                out.append(Bytes.space)
            } else if commas, depth == 0, c == 0x2C {
                if out.last == Bytes.space { out.removeLast() }
                out.append(c)
                i += 1
                while i < b.count, Bytes.isSpace(b[i]) { i += 1 }
                if i < b.count { out.append(Bytes.space) }
            } else {
                if c == 0x28 || c == 0x5B { depth += 1 } else if c == 0x29 || c == 0x5D { depth = max(0, depth - 1) }
                out.append(c)
                i += 1
            }
        }
        return out
    }

    /// The first `:` outside strings, `url(…)` and comments.
    static func colon(_ b: [UInt8]) -> Int? {
        var i = 0
        while i < b.count {
            if b[i] == 0x2F, i + 1 < b.count, b[i + 1] == 0x2A {
                i = commentEnd(b, i) ?? b.count
            } else if let end = opaqueEnd(b, i) {
                i = end > i ? end : b.count
            } else if b[i] == 0x3A {
                return i
            } else {
                i += 1
            }
        }
        return nil
    }
}

private nonisolated enum CSSWriter {
    static func write(_ items: [CSSItem], depth: Int, into lines: inout [[UInt8]]) {
        let indent = Bytes.indent(depth)
        for (at, item) in items.enumerated() {
            // A blank line after each rule, and before a rule that follows a
            // declaration or statement (a comment stays with what follows).
            if at > 0, items[at - 1].isRule || (item.isRule && !items[at - 1].isComment) { lines.append([]) }
            switch item {
            case let .comment(text): lines.append(indent + text)
            case let .rule(prelude, inner):
                let selector = CSSScan.collapse(prelude[...], commas: prelude.first(where: { !Bytes.isSpace($0) }) != 0x40)
                let open: [UInt8] = selector.isEmpty ? [0x7B] : selector + [Bytes.space, 0x7B]
                lines.append(indent + open)
                write(inner, depth: depth + 1, into: &lines)
                lines.append(indent + [0x7D])
            case let .declaration(text): lines.append(indent + declaration(text) + [0x3B])
            case let .statement(text): lines.append(indent + CSSScan.collapse(text[...]) + [0x3B])
            case let .trailing(text): lines.append(indent + CSSScan.collapse(text[...]))
            }
        }
    }

    /// `property: value`, with `!important` written ` !important`.
    private static func declaration(_ text: [UInt8]) -> [UInt8] {
        guard let colon = CSSScan.colon(text) else { return CSSScan.collapse(text[...]) }
        let property = CSSScan.collapse(text[..<colon])
        var value = CSSScan.collapse(text[(colon + 1)...])
        let important = Array("important".utf8)
        if value.count >= important.count, value.suffix(important.count).map(Bytes.lower).elementsEqual(important) {
            var markAt = value.count - important.count - 1
            while markAt >= 0, value[markAt] == Bytes.space { markAt -= 1 }
            if markAt >= 0, value[markAt] == 0x21 {
                let head = Array(Bytes.trim(value[..<markAt]).core)
                let tail: [UInt8] = [0x21] + value.suffix(important.count)
                value = head.isEmpty ? tail : head + [Bytes.space] + tail
            }
        }
        return property + [0x3A] + (value.isEmpty ? [] : [Bytes.space] + value)
    }
}
