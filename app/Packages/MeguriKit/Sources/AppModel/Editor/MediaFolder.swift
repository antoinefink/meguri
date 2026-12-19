import CardRendering
import Darwin
import Foundation
import UniformTypeIdentifiers

/// The collection's media folder as the field pages use it: their thumbnails
/// load from it by name, a sound chip plays one of its files, and a thumbnail
/// opens its file. Browse's inspector and Edit Note share it.
@MainActor
public final class MediaFolder {
    public let directory: URL?
    private var playbackTask: Task<Void, Never>?
    private var permit: CardAudioPlayPermit?
    private var clip: (any CardAudioClip)?

    public init(directory: URL?) { self.directory = directory }

    isolated deinit {
        permit?.revoke()
        playbackTask?.cancel()
        clip?.onEnd = nil
        let task = playbackTask, clip = clip
        Task { await task?.value; await clip?.stop() }
    }

    /// A sound chip was clicked: its file plays (once; a new click starts it again).
    public func play(_ name: String) {
        permit?.revoke()
        playbackTask?.cancel()
        let previous = playbackTask, oldClip = clip, directory = directory
        oldClip?.onEnd = nil
        clip = nil
        let permit = CardAudioPlayPermit()
        self.permit = permit
        playbackTask = Task { [weak self] in
            // Stop completes before another clip can submit output. The task
            // holds resources, never the folder, across preparation or playback.
            await previous?.value
            await oldClip?.stop()
            guard !Task.isCancelled, self != nil, let directory else { return }
            do {
                let clip = try await Self.prepare(name, in: directory)
                guard !Task.isCancelled, self?.attach(clip) != nil else { await clip.stop(); return }
                do { try await clip.play(permit: permit) }
                catch {
                    clip.onEnd = nil
                    await clip.stop()
                    if self?.clip === clip { self?.clip = nil }
                }
            } catch { /* Missing or unsupported sounds remain silent. */ }
        }
    }

    private func attach(_ clip: any CardAudioClip) {
        self.clip = clip
        clip.onEnd = { [weak self, weak clip] _ in
            guard let self, let clip, self.clip === clip else { return }
            self.clip = nil
            clip.onEnd = nil
            let previous = self.playbackTask
            self.playbackTask = Task { await previous?.value; await clip.stop() }
        }
    }

    /// Shared with the nonaudible preparation check. Resolution and native
    /// decoding use CardRendering's existing off-main work and file ownership.
    static func prepare(_ name: String, in directory: URL) async throws -> any CardAudioClip {
        guard MediaOrigin.filename(name) else { throw CocoaError(.fileReadNoPermission) }
        try Task.checkCancellation()
        let resolver = try await MediaPathResolver.open(root: directory, trackedNames: [])
        let file: MediaFile
        do { file = try await resolver.openAudioName(name) }
        catch { await resolver.close(); throw error }
        await resolver.close()
        return try await AVQueuePlayback().prepare(file)
    }

    /// The file a field names (the page host passes plain names only), when it
    /// exists inside the folder once links are resolved.
    public func file(_ name: String) -> URL? {
        directory.flatMap { Self.file(name, in: $0) }
    }

    /// `name` in `directory` when, once links are resolved, it exists directly
    /// inside it. Sound playback uses the descriptor-based
    /// resolver instead, so checking and opening cannot race a replaced link.
    public nonisolated static func file(_ name: String, in directory: URL) -> URL? {
        guard MediaOrigin.filename(name) else { return nil }
        let root = directory.resolvingSymlinksInPath().standardizedFileURL
        let url = directory.appending(path: name, directoryHint: .notDirectory)
            .resolvingSymlinksInPath().standardizedFileURL
        guard url.deletingLastPathComponent().path == root.path,
              FileManager.default.fileExists(atPath: url.path) else { return nil }
        return url
    }

    /// IO reads hold the directory descriptor and refuse links and non-files,
    /// so a name cannot escape the collection between checking and reading.
    public nonisolated static func read(_ name: String, in directory: URL) throws -> Data {
        guard MediaOrigin.filename(name) else {
            throw CocoaError(.fileReadNoPermission)
        }
        let root = directory.resolvingSymlinksInPath().standardizedFileURL
        let parent = open(root.path, O_RDONLY | O_DIRECTORY | O_NOFOLLOW | O_CLOEXEC)
        guard parent >= 0 else { throw CocoaError(.fileNoSuchFile) }
        defer { close(parent) }
        let descriptor = openat(parent, name, O_RDONLY | O_NOFOLLOW | O_NONBLOCK | O_CLOEXEC)
        guard descriptor >= 0 else { throw CocoaError(.fileNoSuchFile) }
        var info = stat()
        guard fstat(descriptor, &info) == 0, info.st_mode & mode_t(S_IFMT) == mode_t(S_IFREG) else {
            close(descriptor); throw CocoaError(.fileReadNoPermission)
        }
        let handle = FileHandle(fileDescriptor: descriptor, closeOnDealloc: true)
        return try handle.readToEnd() ?? Data()
    }

    /// A clicked thumbnail's file, when it is an image: only images go to the
    /// system's default app.
    public func image(_ name: String) -> URL? {
        guard let url = file(name), let type = UTType(filenameExtension: url.pathExtension),
              type.conforms(to: .image) else { return nil }
        return url
    }
}
