#if os(macOS)
import AppKit
@_spi(MeguriTestHooks) import AppModel
import CoreBridge
import SwiftUI
@testable import NoteTypes

/// Made-up note types in memory, for the hosted section below. Texts are as
/// long as a large shared note type's, so the editor has real work to do.
@MainActor final class HostedNoteTypesBackend: NoteTypesBackend {
    var names = [NotetypeName(id: 1, name: "Basic"), NotetypeName(id: 2, name: "Glyphs"), NotetypeName(id: 3, name: "Vocabulary with a Long Name")]
    private static let fields = ["Word", "Reading", "Meaning", "Part of Speech", "Example", "Translation", "Word Audio", "Image", "Notes"]

    private(set) var renames: [String] = []

    func list() async throws -> [NotetypeName] { names }
    func rename(_ id: Int64, base: [UInt8], to name: String) async throws -> String {
        renames.append(name)
        names = names.map { $0.id == id ? NotetypeName(id: id, name: name) : $0 }
        return name
    }
    func noteCounts() async throws -> [Int64: UInt64] { [1: 10, 2: 200, 3: 3000] }
    func read(_ id: Int64) async throws -> NotetypeRecord {
        guard let name = names.first(where: { $0.id == id })?.name else { throw BridgeError.notFound(table: .notetypes, key: "\(id)") }
        let block = "<div class=\"example\">{{Example}}</div>\n{{#Reading}}<span lang=\"xx\">{{Reading}}</span>{{/Reading}}\n"
        let rule = ".example { font-size: 20px; color: #336699; margin: 4px 8px; }\n"
        return NotetypeRecord(
            id: id, name: name, kind: 0, sortField: 0, css: ".card { color: black; }\n" + String(repeating: rule, count: 120), base: Array(name.utf8),
            fields: Self.fields.enumerated().map { ord, field in
                NotetypeField(ord: UInt32(ord), id: nil, name: field, sticky: false, rtl: false, fontName: "Arial", fontSize: 20,
                              description: "", plainText: false, collapsed: false, excludeFromSearch: false)
            },
            templates: (0..<2).map { ord in
                NotetypeTemplate(ord: UInt32(ord), id: nil, name: "Card \(ord + 1)", front: "{{Word}}\n" + String(repeating: block, count: 40),
                                 back: "{{FrontSide}}\n<hr id=answer>\n{{Meaning}}", qFormatBrowser: "", aFormatBrowser: "", targetDeckId: 0,
                                 browserFontName: "", browserFontSize: 0)
            })
    }
    func typeCounts(_ id: Int64) async throws -> NotetypeRemovalCounts { .init(notes: 3000, cards: 6000) }
    func fieldContentCounts(_ id: Int64) async throws -> NotetypeFieldContentCounts { .init(notes: 3000, fields: Self.fields.map { _ in 2000 }) }
    func summary(_ draft: NotetypeStructureDraft) async throws -> NotetypeDraftSummary { .init(reasons: [], changes: [], losesContent: false) }
    func save(_ draft: NotetypeStructureDraft, progress: @escaping @MainActor (UInt64, UInt64?) -> Void) async throws {}
    func checkFieldName(_ typed: String, fields: [String], renaming: UInt32?) async throws -> NotetypeFieldNameCheck { .accepted(typed) }
    func fieldReferences(_ texts: [String]) async throws -> [[String]] { texts.map { _ in ["Word"] } }
    func templateCardCounts(_ id: Int64) async throws -> [UInt64] { [3000, 3000] }
    func templateIssues(_ draft: NotetypeStructureDraft) async throws -> [NotetypeTemplateIssue] { [] }
    func notesWithoutCard(_ draft: NotetypeStructureDraft) async throws -> [NotetypeBlankFront] { draft.templates.map { _ in .init(noteIds: [], field: nil) } }
    func replaceFieldReferences(_ text: String, from: String, to: String) async throws -> String { text }
    func syntax(_ text: String, styling: Bool) async throws -> [NotetypeSyntaxSpan] { [] }
    func cardText(css: String, rightToLeft: Bool) async throws -> CardTextRow? { nil }
    func editCardText(css: String, change: CardTextChange, rightToLeft: Bool) async throws -> CardTextEdited { throw BridgeError.unavailable(reason: "sample") }
}

/// The section in the shell's shape (sidebar, then the section), in a window
/// that is never ordered in, so nothing reaches this Mac's screen.
@MainActor final class HostedNoteTypes {
    let backend = HostedNoteTypesBackend()
    let model: NoteTypesModel
    let window: NSWindow

    init(size: CGSize = CGSize(width: 1290, height: 800)) {
        model = NoteTypesModel(backend: backend)
        model.preview.defaults = nil
        let model = model
        let controller = NSHostingController(rootView: NavigationSplitView {
            List { Text(verbatim: "Sidebar") }
        } detail: {
            NoteTypesView(model: model)
        })
        controller.sceneBridgingOptions = .all
        window = NSWindow(contentViewController: controller)
        window.isReleasedWhenClosed = false
        window.styleMask = [.titled, .resizable, .closable, .fullSizeContentView]
        window.setFrame(CGRect(origin: CGPoint(x: -30_000, y: -30_000), size: size), display: false)
    }

    func open(_ id: Int64 = 3) async throws {
        await model.prepareForTestHooks(select: id)
        try await settle()
    }

    func settle() async throws {
        for _ in 0..<30 {
            window.layoutIfNeeded()
            window.contentView?.superview?.displayIfNeeded()
            try await Task.sleep(for: .milliseconds(10))
        }
    }

    func views<V: NSView>(_ type: V.Type) -> [V] {
        func all(_ view: NSView) -> [V] { ((view as? V).map { [$0] } ?? []) + view.subviews.flatMap(all) }
        return (window.contentView?.superview).map(all) ?? []
    }

    func close() { window.close() }
}
#endif
