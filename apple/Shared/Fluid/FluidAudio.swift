import AVFoundation
import Foundation

/// "Listen": the far-field pressure at an observer as sound. The engine's own signal (FW-H
/// pressure history) when the result kept it, resampled to 44.1 kHz and looped over two
/// seconds; else a synthesis from the blade-passing tones (amplitude and phase as computed)
/// plus noise shaped to the third-octave levels. Levels are normalised: this plays the timbre,
/// not the loudness (the panel shows dB(A) and sone for that).
@MainActor
final class FluidAudio {
    static let shared = FluidAudio()
    nonisolated static let rate = 44_100.0

    enum Source: Equatable {
        /// The engine's signal, its recorded length in seconds.
        case signal(seconds: Double)
        /// Tones plus band noise, from spectra only.
        case synthesis
    }

    private let engine = AVAudioEngine()
    private let player = AVAudioPlayerNode()
    private(set) var playing: String?

    private init() {
        engine.attach(player)
        engine.connect(player, to: engine.mainMixerNode, format: AVAudioFormat(standardFormatWithSampleRate: Self.rate, channels: 1))
    }

    /// The samples to play for `o`, at 44.1 kHz, peak 0.5, and where they came from.
    nonisolated static func samples(_ o: FluidResult.Observer, seconds: Double = 2) -> (samples: [Float], source: Source) {
        let n = Int(seconds * rate)
        if let dt = o.signalDt, dt > 0, o.signal.count >= 32 {
            let src = o.signal.map { $0.isFinite ? $0 : 0 }
            let mean = src.reduce(0, +) / Float(src.count)
            let x = src.map { $0 - mean }
            let len = Double(x.count) * dt
            var out = [Float](repeating: 0, count: n)
            // Linear resampling, looped; a short crossfade over the seam.
            let fade = min(Int(0.004 / dt), x.count / 4)
            for i in 0..<n {
                let t = (Double(i) / rate).truncatingRemainder(dividingBy: len)
                let k = t / dt
                let a = Int(k) % x.count, b = (a + 1) % x.count
                let f = Float(k - Double(Int(k)))
                var v = x[a] * (1 - f) + x[b] * f
                let fromEnd = x.count - 1 - a
                if fade > 1, fromEnd < fade {
                    let w = Float(fromEnd) / Float(fade)
                    v = v * w + x[min(fade - fromEnd, x.count - 1)] * (1 - w)
                }
                out[i] = v
            }
            return (normalised(out), .signal(seconds: len))
        }
        return (normalised(synthesis(o, count: n)), .synthesis)
    }

    /// Tones at their computed amplitude and phase plus random-phase partials filling each
    /// third-octave band to its level (Pa rms), so the broadband part keeps its spectral shape.
    nonisolated static func synthesis(_ o: FluidResult.Observer, count n: Int) -> [Float] {
        var out = [Double](repeating: 0, count: n)
        let w = 2 * Double.pi / rate
        for t in o.tones where t.fHz > 0 && t.fHz < rate / 2 && t.amplitudePa.isFinite {
            for i in 0..<n { out[i] += t.amplitudePa * cos(w * t.fHz * Double(i) + t.phase) }
        }
        var gen = SystemRandomNumberGenerator()
        let p0 = 2e-5
        for (fc, level) in zip(o.thirdHz, o.thirdDb) where fc > 20 && fc < 18_000 && level.isFinite {
            let prms = p0 * pow(10, level / 20)
            let partials = 12
            let amp = prms * (2.0 / Double(partials)).squareRoot()
            for _ in 0..<partials {
                let f = fc * pow(2, Double.random(in: -1.0 / 6...1.0 / 6, using: &gen))
                let ph = Double.random(in: 0..<(2 * .pi), using: &gen)
                for i in 0..<n { out[i] += amp * sin(w * f * Double(i) + ph) }
            }
        }
        return out.map(Float.init)
    }

    nonisolated static func normalised(_ x: [Float]) -> [Float] {
        let peak = x.reduce(0) { max($0, abs($1)) }
        guard peak > 0 else { return x }
        let g = 0.5 / peak
        // 10 ms fades at both ends: no click.
        let ramp = min(Int(0.01 * rate), x.count / 2)
        return x.enumerated().map { i, v in
            let e = ramp > 0 ? Float(min(1, Double(min(i, x.count - 1 - i)) / Double(ramp))) : 1
            return v * g * e
        }
    }

    /// Plays (or stops, when it is the one playing) the observer's sound.
    func toggle(_ o: FluidResult.Observer, key: String) -> Source? {
        if playing == key {
            stop()
            return nil
        }
        stop()
        let (s, source) = Self.samples(o)
        guard let format = AVAudioFormat(standardFormatWithSampleRate: Self.rate, channels: 1),
              let buf = AVAudioPCMBuffer(pcmFormat: format, frameCapacity: AVAudioFrameCount(s.count)) else { return nil }
        buf.frameLength = AVAudioFrameCount(s.count)
        s.withUnsafeBufferPointer { p in buf.floatChannelData?[0].update(from: p.baseAddress!, count: s.count) }
        #if os(iOS)
        try? AVAudioSession.sharedInstance().setCategory(.playback)
        try? AVAudioSession.sharedInstance().setActive(true)
        #endif
        do {
            if !engine.isRunning { try engine.start() }
        } catch {
            return nil
        }
        player.scheduleBuffer(buf, at: nil, options: []) { [weak self] in
            Task { @MainActor in if self?.playing == key { self?.playing = nil } }
        }
        player.play()
        playing = key
        return source
    }

    func stop() {
        player.stop()
        playing = nil
    }
}
