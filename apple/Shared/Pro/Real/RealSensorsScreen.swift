import Charts
import SwiftUI

/// Sensor kit: a simulated K1 hub over probe.* (connect, stream, read, summary) with a live
/// chart, plus a Bluetooth scan for real kits nearby.
struct RealSensorsScreen: View {
    private static let session = "pro-sensors"

    private struct Channel: Hashable, Identifiable {
        let port: Int
        let voie: Int
        let label: String
        let unit: String
        var id: String { "\(port):\(voie)" }
    }

    private struct Sample: Identifiable {
        let id: Int
        let t: Double
        let value: Double
    }

    @State private var connect: Result<Any, ProEngine.Failure>?
    @State private var summary: [String: Any]?
    @State private var failure: ProEngine.Failure?
    @State private var channel: Channel?
    @State private var samples: [Sample] = []
    @State private var latest: Double?
    @State private var live = false
    @State private var liveTask: Task<Void, Never>?
    @State private var lastRead: [String: Any]?

    @State private var scanner = RealKitScanner()
    @State private var showAllDevices = false

    var body: some View {
        Form {
            hubSection
            if connected != nil {
                streamSection
                summarySection
            }
            bluetoothSection
        }
        .formStyle(.grouped)
        .onDisappear {
            liveTask?.cancel()
            live = false
            scanner.stop()
        }
    }

    // MARK: Hub

    private var connected: [String: Any]? {
        if case .success(let v)? = connect { return v as? [String: Any] }
        return nil
    }

    private var channels: [Channel] {
        ((connected?.arr("probes")) ?? []).realObjects.flatMap { p -> [Channel] in
            let port = Int(p.num("port") ?? 0)
            return (p.arr("channels") ?? []).realObjects.map { c in
                Channel(port: port, voie: Int(c.num("voie") ?? 0), label: c.str("label") ?? "", unit: c.str("unit") ?? "")
            }
        }
    }

    private var hubSection: some View {
        Section {
            HStack {
                ProRunButton(connected == nil ? "Connect simulated hub" : "Reconnect") { await connectHub() }
                if connected != nil {
                    Button("Disconnect") { Task { await disconnect() } }.buttonStyle(.bordered)
                }
            }
            if case .failure(let f)? = connect { RealFailureLabel(failure: f) }
            if let hub = connected?.obj("hub") {
                LabeledContent("Hub", value: "\(hub.str("model") ?? "") (serial \(hub.str("serial") ?? ""))")
                LabeledContent("Firmware", value: hub.str("firmware") ?? "n/a")
                ForEach(Array((connected?.arr("probes") ?? []).realObjects.enumerated()), id: \.offset) { _, p in
                    VStack(alignment: .leading, spacing: 2) {
                        Text("Port \(Int(p.num("port") ?? 0)): \(p.str("model") ?? "")")
                            .font(.body.weight(.medium))
                        Text("\(p.str("chip") ?? ""), " + (p.arr("channels") ?? []).realObjects
                            .map { "\($0.str("label") ?? "") (\($0.str("unit") ?? ""))" }.joined(separator: ", "))
                            .font(.caption)
                            .foregroundStyle(.secondary)
                    }
                }
                RealRawReply(value: connected)
            }
        } header: {
            Text("Simulated K1 hub")
        } footer: {
            Text("The simulated hub has ambient sensors on port 0, a load cell and strain gauge bridge on port 1, two thermocouples on port 2 and power on port 3. The load cell plays a slow sine.")
        }
    }

    private func connectHub() async {
        stopLive()
        samples = []
        latest = nil
        summary = nil
        _ = await RealEngine.run("probe.reset", ["session": Self.session])
        connect = await RealEngine.run("probe.connect", [
            "session": Self.session,
            "signals": ["1:0": ["kind": "sine", "offset": 20, "amplitude": 15, "hz": 0.5]],
        ])
        if channel == nil || !channels.contains(where: { $0 == channel }) {
            channel = channels.first { $0.port == 1 && $0.voie == 0 } ?? channels.first
        }
    }

    private func disconnect() async {
        stopLive()
        _ = await RealEngine.run("probe.reset", ["session": Self.session])
        connect = nil
        summary = nil
        samples = []
        latest = nil
    }

    // MARK: Stream

    private var streamSection: some View {
        Section {
            Picker("Channel", selection: $channel) {
                ForEach(channels) { c in
                    Text("\(c.id)  \(c.label) (\(c.unit))").tag(Optional(c))
                }
            }
            .onChange(of: channel) { _, _ in samples = []; latest = nil }
            HStack {
                ProRunButton("Stream 2 s") { await streamOnce(seconds: 2) }
                Toggle("Live", isOn: $live)
                    .toggleStyle(.switch)
                    .onChange(of: live) { _, on in on ? startLive() : stopLive() }
            }
            if let failure { RealFailureLabel(failure: failure) }
            if let latest, let channel {
                RealStat(label: "Latest", value: RealFormat.sig(latest, 4), unit: channel.unit)
            }
            if !samples.isEmpty {
                Chart(samples) { s in
                    LineMark(x: .value("Time", s.t), y: .value("Value", s.value))
                        .interpolationMethod(.monotone)
                }
                .chartXAxisLabel("s")
                .chartYAxisLabel(channel?.unit ?? "")
                .frame(height: 200)
            }
            RealRawReply(value: lastRead, title: "Last probe.read")
        } header: {
            Text("Stream")
        } footer: {
            Text("The bridge channels stream at 80 Hz by default; slower channels give a reading per second.")
        }
    }

    private func streamOnce(seconds: Double) async {
        guard let channel else { return }
        var p: [String: Any] = ["session": Self.session, "seconds": seconds]
        if channel.port != 1 {
            // Default rates cover the bridge only: ask for the chosen channel too.
            p["rates"] = [["port": 1, "voie": 0, "rate_hz": 80], ["port": channel.port, "voie": channel.voie, "rate_hz": channel.port == 0 ? 1 : 10]]
        }
        switch await RealEngine.run("probe.stream", p) {
        case .failure(let f):
            failure = f
            return
        case .success(let v):
            failure = nil
            summary = v as? [String: Any]
        }
        let read = await RealEngine.run("probe.read", [
            "session": Self.session, "port": channel.port, "voie": channel.voie, "max": 400,
        ])
        switch read {
        case .failure(let f):
            failure = f
        case .success(let v):
            let r = v as? [String: Any] ?? [:]
            lastRead = r
            let t = (r.arr("t_s") ?? []).realDoubles
            let values = (r.arr("values") ?? []).realDoubles
            let n = min(t.count, values.count)
            samples = (0..<n).map { Sample(id: $0, t: t[$0], value: values[$0]) }
            latest = values.last
        }
    }

    private func startLive() {
        liveTask?.cancel()
        liveTask = Task {
            while !Task.isCancelled {
                await streamOnce(seconds: 0.5)
                if failure != nil { break }
                try? await Task.sleep(for: .milliseconds(400))
            }
            live = false
        }
    }

    private func stopLive() {
        liveTask?.cancel()
        liveTask = nil
        live = false
    }

    // MARK: Summary

    @ViewBuilder private var summarySection: some View {
        if let s = summary {
            let counts = (s.obj("samples") ?? [:]).values.compactMap { ($0 as? NSNumber)?.intValue }
            Section("Link") {
                RealStats {
                    RealStat(label: "Hub time", value: RealFormat.fixed(s.num("t_s"), 1), unit: "s")
                    RealStat(label: "Frames", value: "\(Int(s.num("frames") ?? 0))")
                    RealStat(label: "Samples", value: "\(counts.reduce(0, +))")
                }
                RealStats {
                    RealStat(label: "Missing", value: "\(Int(s.num("missing") ?? 0))")
                    RealStat(label: "Lost", value: "\(Int(s.num("lost") ?? 0))")
                    RealStat(label: "Duplicates", value: "\(Int(s.num("duplicates") ?? 0))")
                }
                ProRunButton("Refresh summary") {
                    if case .success(let v) = await RealEngine.run("probe.summary", ["session": Self.session]) {
                        summary = v as? [String: Any]
                    }
                }
            }
        }
    }

    // MARK: Bluetooth

    private var bluetoothSection: some View {
        Section {
            HStack {
                Button(scanner.isScanning ? "Stop scan" : "Scan for kits") {
                    scanner.isScanning ? scanner.stop() : scanner.start()
                }
                .buttonStyle(.bordered)
                if scanner.isScanning { ProgressView().controlSize(.small) }
                Spacer()
                Text(scanner.stateText).font(.caption).foregroundStyle(.secondary)
            }
            Toggle("Show every device", isOn: $showAllDevices)
            let found = scanner.list(showAll: showAllDevices)
            if found.isEmpty {
                Text(scanner.isScanning ? "Looking for ViaForm kits..." : "No kit found yet.")
                    .foregroundStyle(.secondary)
            }
            ForEach(found) { p in
                HStack {
                    Image(systemName: p.isKit ? "sensor.fill" : "dot.radiowaves.left.and.right")
                        .foregroundStyle(p.isKit ? Color.accentColor : .secondary)
                    VStack(alignment: .leading, spacing: 2) {
                        Text(p.name.isEmpty ? String(localized: "Unnamed device") : p.name)
                        Text(p.id.uuidString.prefix(8)).font(.caption.monospaced()).foregroundStyle(.secondary)
                    }
                    Spacer()
                    Text("\(p.rssi) dBm").font(.callout.monospacedDigit()).foregroundStyle(.secondary)
                }
            }
        } header: {
            Text("Real kits nearby")
        } footer: {
            Text("Scans for Bluetooth devices named ViaForm or K1. Connecting to a real kit comes with its firmware.")
        }
    }
}
