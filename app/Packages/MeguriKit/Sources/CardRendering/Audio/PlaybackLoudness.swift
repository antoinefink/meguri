import AVFoundation
import Foundation

/// Playback-only leveling. Never changes media bytes or activates an audio session.
/// Call on a worker with an admitted URL whose access stays alive through playback.
nonisolated enum PlaybackLoudness {
    // At most 16 MB of decoded samples and 8 MB of rendered PCM, plus decoder
    // buffers and bounded array growth. Long clips retain ordinary native playback.
    static let maximumSamples = 4_000_000
    static let maximumDuration = 60.0
    static let blockFrames: AVAudioFrameCount = 4_096

    static func makePlayer(at url: URL) throws -> sending AVAudioPlayer {
        if let data = try normalizedWAV(at: url) {
            try Task.checkCancellation()
            if let player = try? AVAudioPlayer(data: data, fileTypeHint: AVFileType.wav.rawValue) {
                try Task.checkCancellation()
                return player
            }
        }
        try Task.checkCancellation()
        let player = try AVAudioPlayer(contentsOf: url)
        try Task.checkCancellation()
        return player
    }

    static func normalizedWAV(at url: URL) throws -> Data? {
        try Task.checkCancellation()
        do {
            // Bound encoded input too, before asking the platform decoder to open it.
            let size = try url.resourceValues(forKeys: [.fileSizeKey]).fileSize
            guard let size, size > 0, size <= 32 * 1_024 * 1_024 else { return nil }
            let file = try AVAudioFile(forReading: url, commonFormat: .pcmFormatFloat32, interleaved: false)
            return try render(sampleRate: file.processingFormat.sampleRate,
                              channels: Int(file.processingFormat.channelCount), estimatedFrames: file.length,
                              sourceFormat: file.processingFormat) {
                try file.read(into: $0)
            }
        } catch is CancellationError {
            throw CancellationError()
        } catch {
            try Task.checkCancellation()
            return nil
        }
    }

    private nonisolated struct Window {
        let energy: Double
        let count: Int
        var power: Double { energy / Double(count) }
    }

    /// The reader seam also exercises inaccurate VBR frame estimates: only EOF
    /// ends decoding. Exceeding either budget discards the entire rendering.
    static func render(sampleRate: Double, channels: Int, estimatedFrames: Int64,
                       sourceFormat: AVAudioFormat? = nil,
                       read: (AVAudioPCMBuffer) throws -> Void) throws -> Data? {
        try Task.checkCancellation()
        guard sampleRate.isFinite, (8_000...96_000).contains(sampleRate),
              sampleRate == sampleRate.rounded(), (1...2).contains(channels) else { return nil }
        let maximumFrames = min(Int(sampleRate * maximumDuration), maximumSamples / channels)
        guard estimatedFrames >= 0, estimatedFrames <= Int64(maximumFrames),
              let format = sourceFormat ?? AVAudioFormat(commonFormat: .pcmFormatFloat32, sampleRate: sampleRate,
                                                         channels: AVAudioChannelCount(channels), interleaved: false),
              format.commonFormat == .pcmFormatFloat32, !format.isInterleaved,
              format.sampleRate == sampleRate, Int(format.channelCount) == channels,
              let buffer = AVAudioPCMBuffer(pcmFormat: format, frameCapacity: blockFrames) else { return nil }
        var samples = [Float]()
        samples.reserveCapacity(min(262_144, Int(estimatedFrames) * channels))
        var windows = [Window]()
        let windowSamples = Int(sampleRate * 0.02) * channels
        var energy = 0.0, count = 0, peak = 0.0
        while true {
            try Task.checkCancellation()
            buffer.frameLength = 0
            do {
                try read(buffer)
            } catch let error as NSError where error.domain == NSOSStatusErrorDomain && error.code == -39 {
                try Task.checkCancellation()
                // Nonempty buffers on a throwing read may contain stale or truncated PCM.
                guard buffer.frameLength == 0 else { return nil }
                break
            }
            try Task.checkCancellation()
            let frames = Int(buffer.frameLength)
            guard frames <= Int(blockFrames) else { return nil }
            if frames == 0 { break }
            guard frames <= (maximumSamples - samples.count) / channels,
                  samples.count / channels <= maximumFrames - frames,
                  let planes = buffer.floatChannelData else { return nil }
            for frame in 0..<frames {
                for channel in 0..<channels {
                    let sample = planes[channel][frame]
                    guard sample.isFinite else { return nil }
                    let value = Double(sample)
                    peak = max(peak, abs(value))
                    energy += value * value
                    count += 1
                    samples.append(sample)
                }
                if count == windowSamples {
                    windows.append(Window(energy: energy, count: count))
                    energy = 0; count = 0
                }
            }
        }
        if count > 0 {
            // A tiny terminal fragment must not let one frame dictate the gate.
            if count * 2 < windowSamples, let previous = windows.popLast() {
                windows.append(Window(energy: previous.energy + energy, count: previous.count + count))
            } else {
                windows.append(Window(energy: energy, count: count))
            }
        }
        // Protect silence and near-silent noise from amplification. Gate 20 ms
        // windows below -60 dBFS or 20 dB below the strongest window, then use
        // their weighted RMS. Padding does not dictate the gain of speech.
        guard let strongest = windows.map(\.power).max(), strongest >= 0.000_01, peak > 0 else { return nil }
        let gate = max(0.000_001, strongest * 0.01)
        var activeEnergy = 0.0, activeCount = 0
        for window in windows where window.power >= gate {
            activeEnergy += window.energy; activeCount += window.count
        }
        guard activeCount > 0 else { return nil }
        let rms = sqrt(activeEnergy / Double(activeCount))
        // -18 dBFS active RMS, at most +18 dB gain, and -1 dBFS sample peak.
        let gain = min(pow(10, -18.0 / 20) / rms, pow(10, 18.0 / 20), pow(10, -1.0 / 20) / peak)
        if abs(gain - 1) < 0.001 { return nil }
        return try wav(samples: samples, sampleRate: UInt32(sampleRate), channels: channels, gain: gain)
    }

    private static func wav(samples: [Float], sampleRate: UInt32, channels: Int, gain: Double) throws -> Data {
        // PCM16 interleaved WAV is understood by AVAudioPlayer on every target.
        // Allocate once; byte stores avoid alignment assumptions and Data appends.
        let payloadSize = samples.count * 2
        var data = Data(count: 44 + payloadSize)
        try data.withUnsafeMutableBytes { (bytes: UnsafeMutableRawBufferPointer) in
            func integer(_ value: UInt32, at offset: Int, width: Int = 4) {
                for byte in 0..<width { bytes[offset + byte] = UInt8(truncatingIfNeeded: value >> (byte * 8)) }
            }
            for (offset, text) in [(0, "RIFF"), (8, "WAVE"), (12, "fmt "), (36, "data")] {
                for (index, byte) in text.utf8.enumerated() { bytes[offset + index] = byte }
            }
            integer(UInt32(36 + payloadSize), at: 4)
            integer(16, at: 16)
            integer(1, at: 20, width: 2)
            integer(UInt32(channels), at: 22, width: 2)
            integer(sampleRate, at: 24)
            integer(sampleRate * UInt32(channels * 2), at: 28)
            integer(UInt32(channels * 2), at: 32, width: 2)
            integer(16, at: 34, width: 2)
            integer(UInt32(payloadSize), at: 40)
            for start in stride(from: 0, to: samples.count, by: Int(blockFrames)) {
                try Task.checkCancellation()
                for index in start..<min(samples.count, start + Int(blockFrames)) {
                    let scaled = (Double(samples[index]) * gain * 32_767).rounded()
                    let value = UInt16(bitPattern: Int16(max(-32_767, min(32_767, scaled))))
                    bytes[44 + index * 2] = UInt8(truncatingIfNeeded: value)
                    bytes[45 + index * 2] = UInt8(truncatingIfNeeded: value >> 8)
                }
            }
        }
        try Task.checkCancellation()
        return data
    }
}
