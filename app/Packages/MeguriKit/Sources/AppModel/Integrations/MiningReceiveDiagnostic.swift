#if os(macOS)
import Foundation
import Instrumentation
import OSLog

/// Only closed labels and a bounded item position can reach the unified log.
/// Never retain a request, response, error, source URL or attachment filename.
nonisolated struct MiningReceiveDiagnostic: Sendable, Equatable {
    enum Stage: String, Sendable { case admission, queue, parse, destination, mapping, media, commit }
    enum Reason: String, Sendable {
        case unavailable, saturated, settingsChanged, rejected, internalError
        case missingData, unsupportedInput, invalidDataURL, invalidMedia, unknownFormat, formatMismatch
    }
    enum Attachment: String, Sendable { case sentenceAudio, wordAudio, images }
    enum InputKind: String, Sendable {
        case http, https, blob, file, data, missing, other

        init(_ source: String?) {
            guard let source, !source.isEmpty else { self = .missing; return }
            // Prefix classification deliberately includes malformed data URLs.
            let prefix = source.prefix(6).lowercased()
            if prefix.hasPrefix("http:") { self = .http }
            else if prefix.hasPrefix("https:") { self = .https }
            else if prefix.hasPrefix("blob:") { self = .blob }
            else if prefix.hasPrefix("file:") { self = .file }
            else if prefix.hasPrefix("data:") { self = .data }
            else { self = .other }
        }
    }

    let stage: Stage
    let reason: Reason
    let attachment: Attachment?
    let position: Int?
    let inputKind: InputKind?

    init(stage: Stage, reason: Reason, attachment: Attachment? = nil, position: Int? = nil, inputKind: InputKind? = nil) {
        self.stage = stage
        self.reason = reason
        self.attachment = attachment
        self.position = attachment == nil ? nil : position.flatMap { (1...256).contains($0) ? $0 : nil }
        self.inputKind = attachment == nil ? nil : inputKind
    }

    /// This is the complete public log representation; all strings are enums.
    var fields: String {
        "stage=\(stage.rawValue) reason=\(reason.rawValue) attachment=\(attachment?.rawValue ?? "none") position=\(position ?? 0) input=\(inputKind?.rawValue ?? "none")"
    }

    private static let logger = Logger(subsystem: IntervalNames.subsystem, category: "Migaku")
    func log() {
        if reason == .internalError {
            Self.logger.error("Receive rejected: \(fields, privacy: .public)")
        } else {
            Self.logger.notice("Receive rejected: \(fields, privacy: .public)")
        }
    }
}
#endif
