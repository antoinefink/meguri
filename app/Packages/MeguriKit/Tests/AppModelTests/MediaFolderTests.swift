@testable import AppModel
import Darwin
import Foundation
import Testing

@MainActor struct MediaFolderTests {
    @Test func onlyFilesInsideTheFolderResolveAndOnlyImagesOpen() throws {
        let base = FileManager.default.temporaryDirectory.appending(path: "media-folder-\(UUID().uuidString)")
        let folder = base.appending(path: "collection.media")
        let outside = base.appending(path: "outside.png")
        try FileManager.default.createDirectory(at: folder, withIntermediateDirectories: true)
        defer { try? FileManager.default.removeItem(at: base) }
        try Data().write(to: folder.appending(path: "picture.png"))
        try Data().write(to: folder.appending(path: "sound.mp3"))
        try Data().write(to: outside)
        try FileManager.default.createSymbolicLink(at: folder.appending(path: "link.png"), withDestinationURL: outside)
        let media = MediaFolder(directory: folder)

        #expect(media.file("picture.png") != nil)
        #expect(media.file("sound.mp3") != nil)
        #expect(media.file("missing.png") == nil)
        #expect(media.file("link.png") == nil)
        #expect(MediaFolder.file("link.png", in: folder) == nil)
        #expect(MediaFolder.file("picture.png", in: folder) != nil)
        #expect(media.image("picture.png") != nil)
        #expect(media.image("sound.mp3") == nil)
        #expect(MediaFolder(directory: nil).file("picture.png") == nil)
    }

    @Test func preparesCommonAudioWithoutPlayingAndRejectsUnsafeFiles() async throws {
        let temporary = try #require(realpath(FileManager.default.temporaryDirectory.path, nil))
        defer { free(temporary) }
        let base = URL(fileURLWithPath: String(cString: temporary)).appending(path: "media-prepare-\(UUID().uuidString)")
        let folder = base.appending(path: "collection.media")
        try FileManager.default.createDirectory(at: folder, withIntermediateDirectories: true)
        defer { try? FileManager.default.removeItem(at: base) }

        // One second of generated mono PCM silence; preparation never calls play.
        var wav = Data()
        func append<T: FixedWidthInteger>(_ value: T) {
            withUnsafeBytes(of: value.littleEndian) { wav.append(contentsOf: $0) }
        }
        wav.append(contentsOf: "RIFF".utf8); append(UInt32(16_036))
        wav.append(contentsOf: "WAVEfmt ".utf8); append(UInt32(16)); append(UInt16(1)); append(UInt16(1))
        append(UInt32(8_000)); append(UInt32(16_000)); append(UInt16(2)); append(UInt16(16))
        wav.append(contentsOf: "data".utf8); append(UInt32(16_000)); wav.append(Data(count: 16_000))
        try wav.write(to: folder.appending(path: "sound.WAV"))
        try wav.write(to: base.appending(path: "outside.wav"))
        try FileManager.default.createSymbolicLink(at: folder.appending(path: "link.wav"),
                                                  withDestinationURL: base.appending(path: "outside.wav"))
        try FileManager.default.createDirectory(at: folder.appending(path: "directory.wav"), withIntermediateDirectories: false)

        let clip = try await MediaFolder.prepare("sound.WAV", in: folder)
        #expect(clip.duration == 1)
        #expect(clip.seekable)
        await clip.stop()
        for name in ["../outside.wav", "nested/sound.WAV", "", ".", "..", "bad\\name.wav", "bad\0name.wav",
                     "link.wav", "directory.wav", "missing.wav"] {
            await #expect(throws: (any Error).self) { _ = try await MediaFolder.prepare(name, in: folder) }
        }
    }
}
