import AVFoundation
@testable import CardRendering
import Foundation
import Testing

/// Synthetic PCM only. Construct players for metadata, never prepare or play.
@Suite struct PlaybackLoudnessTests {
    @Test(arguments: [0.03, 0.75]) func quietAndLoudFilesReachActiveTarget(amplitude: Double) throws {
        let samples = tone(amplitude: amplitude, frames: 8_003)
        let original = fixtureWAV(samples)
        try withFile(original) { url in
            let normalized = try PlaybackLoudness.normalizedWAV(at: url)
            let rendered = try #require(normalized)
            let before = decode(original), after = decode(rendered)
            let beforeDB = db(rms(before)), afterDB = db(rms(after))
            print("Playback loudness amplitude \(amplitude): \(beforeDB) dBFS -> \(afterDB) dBFS active RMS")
            #expect(abs(afterDB - -18) < 0.05)
            if amplitude < 0.1 { #expect(afterDB > beforeDB + 10) }
            else { #expect(afterDB < beforeDB - 10) }
            #expect(after.count == before.count)
            let stored = try Data(contentsOf: url)
            #expect(stored == original)
            let player = try PlaybackLoudness.makePlayer(at: url)
            #expect(abs(player.duration - Double(samples.count) / 8_000) < 0.001)
            let dataPlayer = try AVAudioPlayer(data: rendered)
            #expect(abs(dataPlayer.duration - player.duration) < 0.001)
        }
    }

    @Test func silencePaddingDoesNotChangeSpeechGainOrAddFrames() throws {
        let active = tone(amplitude: 0.03, frames: 8_000)
        let padded = [Float](repeating: 0, count: 16_000) + active + [Float](repeating: 0, count: 24_000)
        let plainWAV = try render(active)
        let paddedWAV = try render(padded)
        let plain = decode(try #require(plainWAV))
        let output = decode(try #require(paddedWAV))
        #expect(output.count == padded.count)
        #expect(output.prefix(16_000).allSatisfy { $0 == 0 })
        #expect(output.suffix(24_000).allSatisfy { $0 == 0 })
        #expect(Array(output[16_000..<24_000]) == plain)
        print("Padded speech: \(db(rms(active))) dBFS -> \(db(rms(Array(output[16_000..<24_000])))) dBFS active RMS")
    }

    @Test func gateIgnoresQuietBackgroundAndProtectsNearSilence() throws {
        let active = tone(amplitude: 0.03, frames: 8_000)
        let background = tone(amplitude: 0.000_1, frames: 16_000)
        let plainWAV = try render(active)
        let paddedWAV = try render(background + active + background)
        let plain = decode(try #require(plainWAV))
        let padded = decode(try #require(paddedWAV))
        #expect(Array(padded[16_000..<24_000]) == plain)
        let silenceWAV = try render([Float](repeating: 0, count: 8_000))
        #expect(silenceWAV == nil)
        let backgroundWAV = try render(background)
        #expect(backgroundWAV == nil)
        let emptyWAV = try render([])
        #expect(emptyWAV == nil)
    }

    @Test func boostIsCappedAndTransientPeakHasHeadroom() throws {
        let quiet = tone(amplitude: 0.005, frames: 8_000)
        let boostedWAV = try render(quiet)
        let boosted = decode(try #require(boostedWAV))
        #expect(abs(db(rms(boosted) / rms(quiet)) - 18) < 0.1)
        var transient = tone(amplitude: 0.03, frames: 8_000)
        transient[4_000] = 0.99
        let transientWAV = try render(transient)
        let output = decode(try #require(transientWAV))
        let peak = Double(output.map { abs($0) }.max() ?? 0)
        #expect(db(peak) <= -0.999)
        #expect(abs(db(peak) - -1) < 0.01)
        #expect(output.count == transient.count)
        print("Transient peak: \(db(0.99)) dBFS -> \(db(peak)) dBFS; boost cap: \(db(rms(boosted) / rms(quiet))) dB")
    }

    @Test func terminalImpulseDoesNotSetSpeechGate() throws {
        let active = tone(amplitude: 0.03, frames: 8_000)
        let samples = active + [Float(0.99)]
        let rendered = try render(samples)
        let wav = try #require(rendered)
        let output = decode(wav)
        #expect(output.count == samples.count)
        let peak = Double(output.last ?? 0)
        #expect(abs(db(peak) - -1) < 0.01)
        let speechGain = rms(Array(output.dropLast())) / rms(active)
        #expect(abs(db(speechGain) - db(pow(10, -1.0 / 20) / 0.99)) < 0.05)
    }

    @Test func stereoUsesOneGainAndKeepsChannelOrderAndPolarity() throws {
        let left = tone(amplitude: 0.04, frames: 8_000)
        let samples = left.flatMap { [$0, -$0 / 2] }
        let rendered = try render(samples, channels: 2)
        let wav = try #require(rendered)
        let output = decode(wav)
        #expect(output.count == samples.count)
        #expect(abs(db(rms(output)) - -18) < 0.05)
        for frame in stride(from: 1, to: left.count, by: 13) {
            #expect(abs(output[frame * 2 + 1] + output[frame * 2] / 2) < 0.000_05)
        }
        let player = try AVAudioPlayer(data: wav)
        #expect(abs(player.duration - 1) < 0.001)
    }

    @Test func frameEstimatesNeverTruncateTheDecodedTail() throws {
        let samples = tone(amplitude: 0.03, frames: 8_003)
        let rendered = try render(samples)
        let reference = try #require(rendered)
        let underestimated = try render(samples, estimatedFrames: 1)
        #expect(underestimated == reference)
        let overestimated = try render(samples, estimatedFrames: 12_000)
        #expect(overestimated == reference)
        #expect(decode(reference).count == 8_003)
        let player = try AVAudioPlayer(data: reference)
        #expect(abs(player.duration - 8_003.0 / 8_000) < 0.001)
    }

    @Test(arguments: [0, 3]) func eofErrorUsesNativeFallbackForNonemptyBuffers(finalFrames: Int) throws {
        let samples = tone(amplitude: 0.03, frames: 800 + finalFrames)
        let expectedWAV = try render(samples)
        let reference = try #require(expectedWAV)
        var reads = 0
        let rendered = try PlaybackLoudness.render(sampleRate: 8_000, channels: 1, estimatedFrames: 1) { buffer in
            reads += 1
            try #require(reads <= 2)
            #expect(buffer.frameLength == 0)
            let frames = reads == 1 ? 800 : finalFrames
            let start = reads == 1 ? 0 : 800
            let plane = try #require(buffer.floatChannelData)[0]
            for frame in 0..<frames { plane[frame] = samples[start + frame] }
            buffer.frameLength = AVAudioFrameCount(frames)
            if reads == 2 { throw NSError(domain: NSOSStatusErrorDomain, code: -39) }
        }
        if finalFrames == 0 {
            #expect(rendered == reference)
        } else {
            #expect(rendered == nil, "Ambiguous nonempty thrown EOF must use native playback")
        }
        #expect(reads == 2)
    }

    @Test func otherReaderErrorsArePropagated() throws {
        for expected in [NSError(domain: NSOSStatusErrorDomain, code: -50), NSError(domain: "test.reader", code: -39)] {
            do {
                let _ = try PlaybackLoudness.render(sampleRate: 8_000, channels: 1, estimatedFrames: 1) { _ in
                    throw expected
                }
                Issue.record("Expected reader error to propagate")
            } catch {
                #expect((error as NSError).domain == expected.domain)
                #expect((error as NSError).code == expected.code)
            }
        }
        #expect(throws: CancellationError.self) {
            try PlaybackLoudness.render(sampleRate: 8_000, channels: 1, estimatedFrames: 1) { _ in
                throw CancellationError()
            }
        }
    }

    @Test func invalidMetadataIsRejectedBeforeReading() throws {
        let cases: [(Double, Int, Int64)] = [
            (.nan, 1, 1), (.infinity, 1, 1), (0, 1, 1), (7_999, 1, 1), (96_001, 1, 1),
            (8_000.5, 1, 1), (8_000, 0, 1), (8_000, -1, 1), (8_000, Int.max, 1),
            (8_000, 3, 1), (8_000, 1, -1), (8_000, 1, Int64.max), (8_000, 1, 480_001),
            (96_000, 2, 2_000_001),
        ]
        for (rate, channels, frames) in cases {
            var read = false
            let result = try PlaybackLoudness.render(sampleRate: rate, channels: channels, estimatedFrames: frames) { _ in read = true }
            #expect(result == nil)
            #expect(!read)
        }
        for value in [Float.nan, Float.infinity, -Float.infinity] {
            let result = try render([value])
            #expect(result == nil)
        }
    }

    @Test func underestimatedStreamsRespectDurationAndSampleBudgets() throws {
        for (rate, channels, limit) in [(8_000.0, 1, 480_000), (96_000.0, 2, 2_000_000)] {
            var decoded = 0
            let result = try PlaybackLoudness.render(sampleRate: rate, channels: channels, estimatedFrames: 1) { buffer in
                let count = min(Int(buffer.frameCapacity), limit + 1 - decoded)
                let planes = try #require(buffer.floatChannelData)
                for channel in 0..<channels {
                    for frame in 0..<count { planes[channel][frame] = 0.03 }
                }
                buffer.frameLength = AVAudioFrameCount(count)
                decoded += count
            }
            #expect(result == nil)
            #expect(decoded == limit + 1)
        }
    }

    @Test func silentFilesUseNativeFallbackAndMalformedInputsStayUnchanged() throws {
        let original = fixtureWAV([Float](repeating: 0, count: 8_003))
        try withFile(original) { url in
            let normalized = try PlaybackLoudness.normalizedWAV(at: url)
            #expect(normalized == nil)
            let player = try PlaybackLoudness.makePlayer(at: url)
            #expect(abs(player.duration - 8_003.0 / 8_000) < 0.001)
            let stored = try Data(contentsOf: url)
            #expect(stored == original)
        }
        let malformed = Data("invalid synthetic audio".utf8)
        try withFile(malformed) { url in
            let normalized = try PlaybackLoudness.normalizedWAV(at: url)
            #expect(normalized == nil)
            do {
                let _ = try PlaybackLoudness.makePlayer(at: url)
                Issue.record("Expected malformed audio to throw")
            } catch {
                // Any error is expected for malformed audio.
            }
            let stored = try Data(contentsOf: url)
            #expect(stored == malformed)
        }
    }

    @Test func encodedSizeIsBoundedBeforeDecoderOpen() throws {
        try withFile(Data()) { url in
            let handle = try FileHandle(forWritingTo: url)
            defer { try? handle.close() }
            try handle.truncate(atOffset: 32 * 1_024 * 1_024 + 1)
            let normalized = try PlaybackLoudness.normalizedWAV(at: url)
            #expect(normalized == nil)
        }
    }

    @Test(arguments: [false, true]) func cancellationDuringDecodingIsPropagated(throwsEOF: Bool) async {
        let task = Task {
            try PlaybackLoudness.render(sampleRate: 8_000, channels: 1, estimatedFrames: 100) { _ in
                withUnsafeCurrentTask { $0?.cancel() }
                if throwsEOF { throw NSError(domain: NSOSStatusErrorDomain, code: -39) }
            }
        }
        do {
            let _ = try await task.value
            Issue.record("Expected decoding cancellation to throw CancellationError")
        } catch is CancellationError {
            // Cancellation must propagate without changing its error type.
        } catch {
            Issue.record(error)
        }
    }

    private func tone(amplitude: Double, frames: Int) -> [Float] {
        (0..<frames).map { Float(amplitude * sin(2 * .pi * 400 * Double($0) / 8_000)) }
    }

    private func rms(_ samples: [Float]) -> Double {
        sqrt(samples.reduce(0.0) { $0 + Double($1) * Double($1) } / Double(max(1, samples.count)))
    }

    private func db(_ amplitude: Double) -> Double { 20 * log10(amplitude) }

    private func render(_ samples: [Float], channels: Int = 1, estimatedFrames: Int64? = nil) throws -> Data? {
        var cursor = 0
        return try PlaybackLoudness.render(sampleRate: 8_000, channels: channels,
                                          estimatedFrames: estimatedFrames ?? Int64(samples.count / channels)) { buffer in
            let count = min(Int(buffer.frameCapacity), (samples.count - cursor) / channels)
            let planes = try #require(buffer.floatChannelData)
            for frame in 0..<count {
                for channel in 0..<channels { planes[channel][frame] = samples[cursor + frame * channels + channel] }
            }
            cursor += count * channels
            buffer.frameLength = AVAudioFrameCount(count)
        }
    }

    private func decode(_ wav: Data) -> [Float] {
        stride(from: 44, to: wav.count, by: 2).map {
            let bits = UInt16(wav[$0]) | UInt16(wav[$0 + 1]) << 8
            return Float(Int16(bitPattern: bits)) / 32_768
        }
    }

    private func fixtureWAV(_ samples: [Float]) -> Data {
        var data = Data()
        func number<T: FixedWidthInteger>(_ value: T) {
            var value = value.littleEndian
            withUnsafeBytes(of: &value) { data.append(contentsOf: $0) }
        }
        data.append(contentsOf: "RIFF".utf8); number(UInt32(36 + samples.count * 2))
        data.append(contentsOf: "WAVEfmt ".utf8); number(UInt32(16))
        number(UInt16(1)); number(UInt16(1)); number(UInt32(8_000)); number(UInt32(16_000))
        number(UInt16(2)); number(UInt16(16))
        data.append(contentsOf: "data".utf8); number(UInt32(samples.count * 2))
        let pcm = samples.map { Int16((Double($0) * 32_767).rounded()).littleEndian }
        pcm.withUnsafeBufferPointer { data.append(contentsOf: UnsafeRawBufferPointer($0)) }
        return data
    }

    private func withFile(_ data: Data, body: (URL) throws -> Void) throws {
        let directory = FileManager.default.temporaryDirectory.appending(path: "loudness-\(UUID().uuidString)")
        try FileManager.default.createDirectory(at: directory, withIntermediateDirectories: false)
        defer { try? FileManager.default.removeItem(at: directory) }
        let url = directory.appending(path: "synthetic.wav")
        try data.write(to: url)
        try body(url)
    }
}
