import AVFoundation
import Foundation

/// Records a short tap test from the microphone into a 16-bit mono WAV.
/// Not actor isolated on purpose: the input tap runs on the audio thread.
enum RealTapRecorder {
    struct RecorderError: LocalizedError {
        let message: String
        var errorDescription: String? { message }
    }

    /// Asks for the microphone; true when granted.
    static func requestPermission() async -> Bool {
        await AVAudioApplication.requestRecordPermission()
    }

    /// Records `seconds` of audio and writes it to `url`. Returns the sample rate.
    static func record(seconds: Double, to url: URL) async throws -> Double {
        guard await requestPermission() else {
            throw RecorderError(message: "Microphone access is off. Turn it on in Settings to record a tap test.")
        }
        #if os(iOS)
        let audio = AVAudioSession.sharedInstance()
        try audio.setCategory(.record, mode: .measurement)
        try audio.setActive(true)
        defer { try? audio.setActive(false, options: .notifyOthersOnDeactivation) }
        #endif

        let sink = SampleSink()
        let (engine, rate) = try start(into: sink)
        try await Task.sleep(for: .seconds(seconds))
        engine.inputNode.removeTap(onBus: 0)
        engine.stop()

        let samples = sink.take()
        guard !samples.isEmpty else { throw RecorderError(message: "No audio was captured.") }
        try wav16(samples: samples, rate: Int(rate.rounded())).write(to: url, options: .atomic)
        return rate
    }

    private static func start(into sink: SampleSink) throws -> (AVAudioEngine, Double) {
        let engine = AVAudioEngine()
        let input = engine.inputNode
        let format = input.outputFormat(forBus: 0)
        guard format.sampleRate > 0, format.channelCount > 0 else {
            throw RecorderError(message: "No microphone input is available.")
        }
        input.installTap(onBus: 0, bufferSize: 4096, format: format) { buffer, _ in
            sink.append(buffer)
        }
        engine.prepare()
        try engine.start()
        return (engine, format.sampleRate)
    }

    /// RIFF/WAVE, PCM 16-bit, one channel.
    static func wav16(samples: [Float], rate: Int) -> Data {
        var d = Data()
        func u32(_ v: UInt32) { withUnsafeBytes(of: v.littleEndian) { d.append(contentsOf: $0) } }
        func u16(_ v: UInt16) { withUnsafeBytes(of: v.littleEndian) { d.append(contentsOf: $0) } }
        let bytes = UInt32(samples.count * 2)
        d.append(contentsOf: Array("RIFF".utf8)); u32(36 + bytes)
        d.append(contentsOf: Array("WAVE".utf8))
        d.append(contentsOf: Array("fmt ".utf8)); u32(16); u16(1); u16(1)
        u32(UInt32(rate)); u32(UInt32(rate * 2)); u16(2); u16(16)
        d.append(contentsOf: Array("data".utf8)); u32(bytes)
        d.reserveCapacity(d.count + Int(bytes))
        for s in samples {
            let v = Int16(max(-1, min(1, s)) * 32767)
            withUnsafeBytes(of: v.littleEndian) { d.append(contentsOf: $0) }
        }
        return d
    }
}

/// Collects mono samples from the audio thread.
private final class SampleSink: @unchecked Sendable {
    private let lock = NSLock()
    private var samples: [Float] = []

    func append(_ buffer: AVAudioPCMBuffer) {
        guard let data = buffer.floatChannelData else { return }
        let n = Int(buffer.frameLength)
        let channels = Int(buffer.format.channelCount)
        var mono = [Float](repeating: 0, count: n)
        for c in 0..<channels {
            let p = data[c]
            for i in 0..<n { mono[i] += p[i] }
        }
        if channels > 1 {
            let k = 1 / Float(channels)
            for i in 0..<n { mono[i] *= k }
        }
        lock.lock()
        samples.append(contentsOf: mono)
        lock.unlock()
    }

    func take() -> [Float] {
        lock.lock()
        defer { lock.unlock() }
        return samples
    }
}
