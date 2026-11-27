import SwiftUI
import UniformTypeIdentifiers

/// Scan to CAD: bring a mesh in (file, witness part, or LiDAR on iPhone and iPad), then walk the
/// scan flow: scale, align, segment, fit primitives, section sketch, deviation, solid, record.
struct RealScanScreen: View {
    private static let session = "pro-scan"

    private struct Step: Identifiable {
        let id: String
        let title: LocalizedStringKey
        let command: String
    }

    private let steps: [Step] = [
        Step(id: "insert", title: "Insert the scan", command: "scan.insert"),
        Step(id: "scale", title: "Scale to a known length", command: "scan.scale"),
        Step(id: "align", title: "Align", command: "scan.align"),
        Step(id: "segment", title: "Segment into regions", command: "scan.segment"),
        Step(id: "fit", title: "Fit primitives", command: "scan.fit"),
        Step(id: "section", title: "Section sketch", command: "scan.section_sketch"),
        Step(id: "deviation", title: "Deviation to the fit", command: "scan.deviation"),
        Step(id: "solid", title: "Rebuild as a solid", command: "scan.to_solid"),
        Step(id: "record", title: "Save the scan record", command: "scan.record"),
    ]

    @State private var flow = RealFlow()
    @State private var meshURL: URL?
    @State private var sourceNote: String?
    @State private var sourceFailure: String?
    @State private var importing = false
    @State private var preparing = false
    @State private var runningAll = false
    @State private var showCapture = false

    @State private var knownLengthMM = 100.0
    @State private var alignMode = "floor"
    @State private var sectionOffsetMM = 1.0
    @State private var solidStrategy = "primitives"

    var body: some View {
        Form {
            sourceSection
            if meshURL != nil {
                optionsSection
                stepsSection
                resultsSection
            }
        }
        .formStyle(.grouped)
        .fileImporter(isPresented: $importing, allowedContentTypes: Self.meshTypes) { result in
            Task { await importMesh(result) }
        }
        #if os(iOS)
        .sheet(isPresented: $showCapture) {
            RealLidarCaptureSheet { url in
                showCapture = false
                if let url { Task { await useSource(url, note: "LiDAR capture") } }
            }
        }
        #endif
    }

    static var meshTypes: [UTType] {
        ["obj", "ply", "stl", "glb"].compactMap { UTType(filenameExtension: $0) }
    }

    // MARK: Source

    private var sourceSection: some View {
        Section {
            Button {
                importing = true
            } label: {
                Label("Import mesh (OBJ, PLY, STL)", systemImage: "square.and.arrow.down")
            }
            Button {
                Task { await generateWitness() }
            } label: {
                Label("Generate a witness part", systemImage: "cube")
            }
            #if os(iOS)
            if RealLidarAvailability.isAvailable {
                Button {
                    showCapture = true
                } label: {
                    Label("Capture with LiDAR", systemImage: "camera.metering.matrix")
                }
            }
            #endif
            if preparing { ProgressView().controlSize(.small) }
            if let sourceNote, let meshURL {
                LabeledContent {
                    Text(meshURL.lastPathComponent).font(.callout.monospaced())
                } label: {
                    Label(sourceNote, systemImage: "checkmark.circle.fill").foregroundStyle(.green)
                }
            }
            if let sourceFailure {
                Label(sourceFailure, systemImage: "exclamationmark.triangle").foregroundStyle(.red)
            }
        } header: {
            Text("Source")
        } footer: {
            Text("Meshes are read in millimetres. The witness part is the 100 mm calibration plate of the inspection loop, handy to try the flow.")
        }
    }

    private func importMesh(_ result: Result<URL, Error>) async {
        sourceFailure = nil
        guard case .success(let picked) = result else {
            if case .failure(let e) = result { sourceFailure = e.localizedDescription }
            return
        }
        let scoped = picked.startAccessingSecurityScopedResource()
        defer { if scoped { picked.stopAccessingSecurityScopedResource() } }
        do {
            let ext = picked.pathExtension.lowercased()
            let base = picked.deletingPathExtension().lastPathComponent
            let dest: URL
            if ext == "stl" {
                dest = RealFiles.url("\(base).obj")
                try RealMeshFiles.stlToOBJ(Data(contentsOf: picked)).write(to: dest, options: .atomic)
            } else {
                dest = RealFiles.url("\(base).\(ext)")
                try? FileManager.default.removeItem(at: dest)
                try FileManager.default.copyItem(at: picked, to: dest)
            }
            await useSource(dest, note: ext == "stl" ? "Imported (STL read as OBJ)" : "Imported")
        } catch {
            sourceFailure = error.localizedDescription
        }
    }

    private func generateWitness() async {
        preparing = true
        defer { preparing = false }
        sourceFailure = nil
        let url = RealFiles.url("witness-scan.obj")
        let r = await RealEngine.run("inspect.compensate.artifact.generate",
                                     ["size": "m", "path": url.path, "session": Self.session])
        switch r {
        case .success: await useSource(url, note: "Witness part")
        case .failure(let f): sourceFailure = f.message
        }
    }

    private func useSource(_ url: URL, note: String) async {
        _ = await RealEngine.run("scan.reset", ["session": Self.session])
        flow.clear()
        meshURL = url
        sourceNote = note
        await run("insert")
    }

    // MARK: Options

    private var optionsSection: some View {
        Section("Settings") {
            ProNumberField(label: "Known length along X", value: $knownLengthMM, unit: "mm")
            Picker("Alignment", selection: $alignMode) {
                Text("Resting face to Z = 0").tag("floor")
                Text("Principal axes").tag("principal")
            }
            ProNumberField(label: "Section height (XY)", value: $sectionOffsetMM, unit: "mm")
            Picker("Solid", selection: $solidStrategy) {
                Text("From primitives").tag("primitives")
                Text("Prismatic (constant section)").tag("prismatic")
            }
        }
    }

    // MARK: Steps

    private var stepsSection: some View {
        Section {
            ForEach(Array(steps.enumerated()), id: \.element.id) { i, step in
                RealStepRow(index: i + 1, title: step.title, command: step.command,
                            summary: flow.value(step.id).map { summary(step.id, $0) },
                            failure: flow.failure(step.id),
                            isDone: flow.done(step.id),
                            isRunning: flow.running == step.id,
                            isEnabled: i == 0 || flow.done("insert")) {
                    await run(step.id)
                }
            }
        } header: {
            HStack {
                Text("Flow")
                Spacer()
                Button(runningAll ? "Running..." : "Run all") { Task { await runAll() } }
                    .disabled(runningAll || flow.running != nil)
                    .textCase(nil)
            }
        }
    }

    private func runAll() async {
        runningAll = true
        defer { runningAll = false }
        for step in steps where !flow.done(step.id) {
            await run(step.id)
            if flow.failure(step.id) != nil { break }
        }
    }

    private func run(_ key: String) async {
        guard let step = steps.first(where: { $0.id == key }), var p = params(key) else { return }
        p["session"] = Self.session
        let v = await flow.run(key, step.command, p)
        if key == "insert", let v, let size = (v.arr("bbox_mm") ?? []).realDoubles.first {
            knownLengthMM = (size * 100).rounded() / 100
        }
    }

    private var scanID: String { flow.value("insert")?.str("scan") ?? "scan1" }

    private func params(_ key: String) -> [String: Any]? {
        switch key {
        case "insert":
            guard let meshURL else { return nil }
            return ["path": meshURL.path, "units": "mm", "name": meshURL.deletingPathExtension().lastPathComponent]
        case "scale":
            let ins = flow.value("insert") ?? [:]
            let lo = (ins.arr("bbox_min") ?? []).realDoubles
            let size = (ins.arr("bbox_mm") ?? []).realDoubles
            guard lo.count == 3, size.count == 3 else { return ["scan": scanID] }
            return ["scan": scanID, "a": lo, "b": [lo[0] + size[0], lo[1], lo[2]], "measured": knownLengthMM]
        case "align": return ["scan": scanID, "mode": alignMode]
        case "segment", "fit", "deviation": return ["scan": scanID]
        case "section": return ["scan": scanID, "plane": "XY", "offset": sectionOffsetMM]
        case "solid": return ["scan": scanID, "strategy": solidStrategy]
        case "record":
            let name = meshURL?.deletingPathExtension().lastPathComponent ?? "scan"
            return ["scan": scanID, "share": false, "path": RealFiles.url("\(name).vfscan").path]
        default: return nil
        }
    }

    private func summary(_ key: String, _ v: [String: Any]) -> String {
        switch key {
        case "insert":
            let n = Int(v.num("vertices") ?? 0), t = Int(v.num("triangles") ?? 0)
            return "\(n) vertices, \(t) triangles, \(RealFormat.vector(v.arr("bbox_mm"))) mm"
        case "scale":
            return "Factor \(RealFormat.fixed(v.num("total_factor") ?? v.num("factor"), 5)), +/- \(RealFormat.sig(v.num("u_per_100mm"), 2)) mm per 100 mm"
        case "align":
            return "RMS \(RealFormat.fixed(v.num("rms_mm"), 3)) mm"
        case "segment":
            let regions = (v.arr("regions") ?? []).realObjects
            return "\(regions.count) regions, coverage \(RealFormat.percent(v.num("coverage")))"
        case "fit":
            let prims = (v.arr("primitives") ?? []).realObjects
            let kinds = Dictionary(grouping: prims, by: { $0.str("kind") ?? "other" })
                .map { "\($0.value.count) \($0.key)" }.sorted().joined(separator: ", ")
            return kinds.isEmpty ? "No primitive" : kinds
        case "section":
            let profiles = (v.arr("profiles") ?? []).realObjects
            let curves = profiles.reduce(0) { $0 + ($1.arr("curves")?.count ?? 0) }
            return "\(profiles.count) profile(s), \(curves) curves, \((v["closed"] as? Bool) == true ? "closed" : "open"), max \(RealFormat.fixed(v.num("max_mm"), 3)) mm"
        case "deviation":
            return "Mean \(RealFormat.fixed(v.num("mean_mm"), 3)), p95 \(RealFormat.fixed(v.num("p95_mm"), 3)), max \(RealFormat.fixed(v.num("max_mm"), 3)) mm"
        case "solid":
            if let refused = v.str("refused") { return refused }
            let features = (v.arr("features") ?? []).count
            let dev = v.obj("deviation") ?? [:]
            return "\(features) feature(s), RMS \(RealFormat.fixed(dev.num("rms_mm"), 3)) mm, \(RealFormat.percent(dev.num("within_tolerance"))) within tolerance"
        case "record":
            return "Saved \(URL(fileURLWithPath: v.str("path") ?? "").lastPathComponent), fingerprint \(RealFormat.shortHash(v.str("fingerprint")))"
        default:
            return ""
        }
    }

    // MARK: Results

    @ViewBuilder private var resultsSection: some View {
        if let dev = flow.value("deviation") {
            Section("Deviation") {
                RealStats {
                    RealStat(label: "Mean", value: RealFormat.fixed(dev.num("mean_mm"), 3), unit: "mm")
                    RealStat(label: "p95", value: RealFormat.fixed(dev.num("p95_mm"), 3), unit: "mm")
                    RealStat(label: "Max", value: RealFormat.fixed(dev.num("max_mm"), 3), unit: "mm")
                }
                LabeledContent("Points compared", value: "\(Int(dev.num("count") ?? 0))")
            }
        }
        if let solid = flow.value("solid"), solid.str("refused") == nil {
            let dev = solid.obj("deviation") ?? [:]
            Section("Solid") {
                RealStats {
                    RealStat(label: "Features", value: "\((solid.arr("features") ?? []).count)")
                    RealStat(label: "RMS to scan", value: RealFormat.fixed(dev.num("rms_mm"), 3), unit: "mm")
                    RealStat(label: "In tolerance", value: RealFormat.percent(dev.num("within_tolerance")))
                }
            }
        }
        let replies = steps.compactMap { s in flow.value(s.id).map { (s.command, $0) } }
        if !replies.isEmpty {
            Section {
                DisclosureGroup("Raw replies") {
                    ForEach(replies, id: \.0) { command, value in
                        RealRawReply(value: value, title: LocalizedStringKey(command))
                    }
                }
            }
        }
    }
}

/// Mesh file helpers.
enum RealMeshFiles {
    struct MeshError: LocalizedError {
        let message: String
        var errorDescription: String? { message }
    }

    /// STL (binary or ASCII) to OBJ text, one vertex per triangle corner.
    static func stlToOBJ(_ data: Data) throws -> Data {
        var triangles: [[Float]] = []
        let bytes = [UInt8](data)
        let isBinary: Bool = {
            guard bytes.count >= 84 else { return false }
            let n = Int(UInt32(bytes[80]) | UInt32(bytes[81]) << 8 | UInt32(bytes[82]) << 16 | UInt32(bytes[83]) << 24)
            return 84 + n * 50 == bytes.count
        }()
        if isBinary {
            let n = (bytes.count - 84) / 50
            triangles.reserveCapacity(n)
            func f32(_ at: Int) -> Float {
                Float(bitPattern: UInt32(bytes[at]) | UInt32(bytes[at + 1]) << 8 | UInt32(bytes[at + 2]) << 16 | UInt32(bytes[at + 3]) << 24)
            }
            for t in 0..<n {
                let base = 84 + t * 50 + 12
                triangles.append((0..<9).map { f32(base + $0 * 4) })
            }
        } else {
            guard let text = String(data: data, encoding: .utf8) ?? String(data: data, encoding: .ascii) else {
                throw MeshError(message: "The STL file could not be read.")
            }
            var current: [Float] = []
            for line in text.split(whereSeparator: \.isNewline) {
                let parts = line.split(separator: " ", omittingEmptySubsequences: true)
                guard parts.first == "vertex", parts.count >= 4 else { continue }
                current += parts[1...3].compactMap { Float($0) }
                if current.count == 9 {
                    triangles.append(current)
                    current = []
                }
            }
        }
        guard !triangles.isEmpty else { throw MeshError(message: "The STL file holds no triangle.") }
        var out = "# ViaForm, from STL\n"
        out.reserveCapacity(triangles.count * 120)
        for t in triangles {
            out += "v \(t[0]) \(t[1]) \(t[2])\nv \(t[3]) \(t[4]) \(t[5])\nv \(t[6]) \(t[7]) \(t[8])\n"
        }
        for i in 0..<triangles.count {
            let a = i * 3 + 1
            out += "f \(a) \(a + 1) \(a + 2)\n"
        }
        return Data(out.utf8)
    }
}
