import SwiftUI
#if canImport(AppKit)
import AppKit
#elseif canImport(UIKit)
import UIKit
#endif

/// CAM over a rectangle profile: tool library, materials and feeds, one operation (face,
/// pocket, contour, drill) with its toolpath preview, simulation and G-code.
struct CamScreen: View {
    enum Operation: String, CaseIterable, Identifiable {
        case face, pocket, contour, drill
        var id: String { rawValue }
        var title: LocalizedStringKey {
            switch self {
            case .face: "Face"
            case .pocket: "Pocket"
            case .contour: "Contour"
            case .drill: "Drill"
            }
        }
    }

    @State private var tools: [[String: Any]] = []
    @State private var materials: [[String: Any]] = []
    @State private var toolIndex = 1
    @State private var material = "aluminium_6061"
    @State private var feeds: [String: Any]?

    @State private var width = 40.0
    @State private var height = 30.0
    @State private var depth = 3.0
    @State private var stepdown = 1.0
    @State private var stepover = 40.0
    @State private var operation: Operation = .pocket
    @State private var post = "grbl"

    @State private var toolpath: [String: Any]?
    @State private var simulation: [String: Any]?
    @State private var gcode = ""
    @State private var call = MechCall()

    private var tool: [String: Any]? { tools.indices.contains(toolIndex) ? tools[toolIndex] : nil }
    private var diameter: Double { tool?.num("diameter") ?? 6 }

    var body: some View {
        Form {
            Section("Tool and material") {
                Picker("Tool", selection: $toolIndex) {
                    ForEach(Array(tools.enumerated()), id: \.offset) { i, t in
                        Text(t.str("name") ?? "Tool \(i + 1)").tag(i)
                    }
                }
                Picker("Material", selection: $material) {
                    ForEach(Array(materials.enumerated()), id: \.offset) { _, m in
                        Text(m.str("name") ?? "").tag(m.str("id") ?? "")
                    }
                }
                ProRunButton("Compute feeds") { await computeFeeds() }
                if let f = feeds {
                    GMMetricRow {
                        GMMetric(label: "Spindle", value: GMFormat.n(f.num("rpm"), 0), unit: "rpm")
                        GMMetric(label: "Feed", value: GMFormat.n(f.num("feed"), 0), unit: "mm/min")
                        GMMetric(label: "Plunge", value: GMFormat.n(f.num("plunge"), 0), unit: "mm/min")
                        GMMetric(label: "Stepdown", value: GMFormat.n(f.num("stepdown"), 2), unit: "mm")
                    }
                    LabeledContent("Chip load", value: GMFormat.n(f.num("chip_load"), 3) + " mm/tooth")
                    LabeledContent("Cutting speed", value: GMFormat.n(f.num("cutting_speed"), 0) + " m/min")
                }
            }

            Section {
                ProNumberField(label: "Width", value: $width, unit: "mm")
                ProNumberField(label: "Height", value: $height, unit: "mm")
                ProNumberField(label: "Depth", value: $depth, unit: "mm")
                ProNumberField(label: "Stepdown", value: $stepdown, unit: "mm")
                if operation == .face || operation == .pocket {
                    ProNumberField(label: "Stepover", value: $stepover, unit: "% of Ø")
                }
                Picker("Operation", selection: $operation) {
                    ForEach(Operation.allCases) { Text($0.title).tag($0) }
                }
                .pickerStyle(.segmented)
                ProRunButton("Generate toolpath") { await generate() }
                    .disabled(tool == nil)
            } header: {
                Text("Rectangle profile")
            } footer: {
                Text(operation == .drill ? "Drill points at the four corners inset by 5 mm and the centre." : "Profile from (0, 0) to (width, height), top at Z 0.")
            }

            if let tp = toolpath {
                Section("Toolpath") {
                    ToolpathPreview(moves: GMJSON.dicts(tp["moves"]), width: width, height: height)
                        .frame(height: 260)
                    HStack(spacing: 16) {
                        Label("Rapid", systemImage: "line.diagonal").foregroundStyle(.orange)
                        Label("Feed", systemImage: "line.diagonal").foregroundStyle(Color.accentColor)
                        Spacer()
                        Text("\(GMJSON.dicts(tp["moves"]).count) moves").foregroundStyle(.secondary)
                    }
                    .font(.caption)
                    ForEach(GMJSON.strings(tp["warnings"]), id: \.self) { Text($0).font(.caption).foregroundStyle(.orange) }
                    Picker("Post processor", selection: $post) {
                        Text("GRBL").tag("grbl")
                        Text("Fanuc").tag("fanuc")
                    }
                    HStack {
                        ProRunButton("Simulate") { await simulate() }
                        Spacer()
                        Button("Post G-code") { Task { await postProcess() } }
                            .buttonStyle(.bordered)
                    }
                    .lineLimit(1)
                }
            }

            if let s = simulation { simulationView(s) }

            if !gcode.isEmpty {
                Section {
                    ScrollView([.vertical, .horizontal]) {
                        Text(gcode)
                            .font(.system(.caption, design: .monospaced))
                            .textSelection(.enabled)
                            .frame(maxWidth: .infinity, alignment: .leading)
                    }
                    .frame(height: 240)
                    HStack {
                        Button("Copy", systemImage: "doc.on.doc") { copy(gcode) }
                        ShareLink(item: gcode, subject: Text("G-code"), preview: SharePreview("G-code \(post)"))
                        Spacer()
                        Text("\(gcode.split(separator: "\n").count) lines").foregroundStyle(.secondary)
                    }
                    .buttonStyle(.bordered)
                    .labelStyle(.iconOnly)
                } header: {
                    Text("G-code (\(post))")
                }
            }

            GMError(failure: call.failure)
            GMRawJSON(value: call.raw)
        }
        .formStyle(.grouped)
        .task { await load() }
        .onChange(of: operation) {
            clearOutputs()
            matchTool()
        }
    }

    @ViewBuilder
    private func simulationView(_ s: [String: Any]) -> some View {
        let r = s.obj("report") ?? [:]
        let time = r.obj("time") ?? [:]
        let collisions = GMJSON.dicts(r["collisions"])
        Section("Simulation") {
            GMMetricRow {
                GMMetric(label: "Removed", value: GMFormat.n((r.num("removed_volume") ?? 0) / 1000, 2), unit: "cm³")
                GMMetric(label: "Cycle time", value: GMFormat.duration(time.num("total_seconds")))
                GMMetric(label: "Feed length", value: GMFormat.n(time.num("feed_length"), 0), unit: "mm")
            }
            LabeledContent("Stock", value: GMFormat.n((r.num("stock_volume") ?? 0) / 1000, 2) + " cm³")
            LabeledContent("Remaining", value: GMFormat.n((r.num("remaining_volume") ?? 0) / 1000, 2) + " cm³")
            LabeledContent("Lowest point", value: "Z " + GMFormat.n(r.num("min_height"), 2))
            Label(collisions.isEmpty ? "No collisions" : "\(collisions.count) collisions",
                  systemImage: collisions.isEmpty ? "checkmark.shield.fill" : "exclamationmark.octagon.fill")
                .foregroundStyle(collisions.isEmpty ? .green : .red)
            ForEach(GMJSON.strings(r["notes"]), id: \.self) { Text($0).font(.caption).foregroundStyle(.secondary) }
        }
    }

    // MARK: Engine

    private var rect: [String: Any] { ["outer": [[0, 0], [width, 0], [width, height], [0, height]]] }

    private var cut: [String: Any] {
        let rpm = feeds?.num("rpm") ?? 12000
        let feed = feeds?.num("feed") ?? 1000
        let plunge = feeds?.num("plunge") ?? 300
        return ["tool": tool ?? [:], "rpm": rpm, "feed": feed, "plunge": plunge, "top": 0, "bottom": -abs(depth),
                "stepdown": max(stepdown, 0.05), "safe_z": 5]
    }

    private var program: [String: Any] {
        ["name": operation.rawValue, "safe_z": 5, "toolpaths": [toolpath ?? [:]]]
    }

    private func load() async {
        if case .success(let v) = await GMEngine.call("cam.tools") { tools = GMJSON.dicts(v) }
        if case .success(let v) = await GMEngine.call("cam.materials") { materials = GMJSON.dicts(v) }
        if !tools.indices.contains(toolIndex) { toolIndex = 0 }
    }

    /// Drill operations take a drill, the others a flat end mill.
    private func matchTool() {
        let isDrill = tool?.obj("kind")?.str("type") == "drill"
        let wantDrill = operation == .drill
        guard isDrill != wantDrill else { return }
        let want = wantDrill ? "drill" : "flat"
        if let i = tools.firstIndex(where: { $0.obj("kind")?.str("type") == want && ($0.num("diameter") ?? 0) >= 5 })
            ?? tools.firstIndex(where: { $0.obj("kind")?.str("type") == want }) {
            toolIndex = i
            feeds = nil
        }
    }

    private func computeFeeds() async {
        guard let tool else { return }
        feeds = await call.run("cam.feeds", ["tool": tool, "material": material])
    }

    private func clearOutputs() {
        toolpath = nil
        simulation = nil
        gcode = ""
    }

    private func generate() async {
        clearOutputs()
        let over = max(diameter * stepover / 100, 0.1)
        switch operation {
        case .face:
            toolpath = await call.run("cam.face", ["min": [0, 0], "max": [width, height], "cut": cut, "stepover": over])
        case .pocket:
            toolpath = await call.run("cam.pocket", ["profile": rect, "cut": cut, "stepover": over])
        case .contour:
            toolpath = await call.run("cam.contour", ["profile": rect, "cut": cut, "side": "outside"])
        case .drill:
            let pts: [[Double]] = [[5, 5], [width - 5, 5], [width - 5, height - 5], [5, height - 5], [width / 2, height / 2]]
            toolpath = await call.run("cam.drill", ["points": pts, "tool": tool ?? [:], "rpm": cut["rpm"] ?? 3000,
                                                    "feed": (feeds?.num("plunge") ?? 200), "top": 0, "bottom": -abs(depth), "safe_z": 5])
        }
    }

    private func simulate() async {
        simulation = await call.run("cam.simulate", ["program": program,
                                                     "stock": ["min": [0, 0, -max(abs(depth) * 2, 5)], "max": [width, height, 0]]])
    }

    private func postProcess() async {
        if let r = await call.run("cam.post", ["program": program, "post": post]) {
            gcode = r.str("gcode") ?? ""
        }
    }

    private func copy(_ text: String) {
        #if canImport(AppKit)
        NSPasteboard.general.clearContents()
        NSPasteboard.general.setString(text, forType: .string)
        #elseif canImport(UIKit)
        UIPasteboard.general.string = text
        #endif
    }
}

/// Top view of a toolpath: rapids dashed orange, feeds in the accent colour, the profile in grey.
private struct ToolpathPreview: View {
    let moves: [[String: Any]]
    let width: Double
    let height: Double

    var body: some View {
        Canvas { ctx, size in
            let pts = moves.map { GMJSON.doubles($0["to"]) }.filter { $0.count >= 2 }
            let xs = pts.map { $0[0] } + [0, width]
            let ys = pts.map { $0[1] } + [0, height]
            guard let minX = xs.min(), let maxX = xs.max(), let minY = ys.min(), let maxY = ys.max() else { return }
            let pad: CGFloat = 12
            let sx = (size.width - 2 * pad) / CGFloat(max(maxX - minX, 1e-6))
            let sy = (size.height - 2 * pad) / CGFloat(max(maxY - minY, 1e-6))
            let s = min(sx, sy)
            let ox = (size.width - CGFloat(maxX - minX) * s) / 2
            let oy = (size.height - CGFloat(maxY - minY) * s) / 2
            func p(_ x: Double, _ y: Double) -> CGPoint {
                CGPoint(x: ox + CGFloat(x - minX) * s, y: size.height - (oy + CGFloat(y - minY) * s))
            }
            var outline = Path()
            outline.addLines([p(0, 0), p(width, 0), p(width, height), p(0, height), p(0, 0)])
            ctx.fill(outline, with: .color(.secondary.opacity(0.08)))
            ctx.stroke(outline, with: .color(.secondary), lineWidth: 1)

            var rapid = Path()
            var feed = Path()
            var last: CGPoint?
            for (m, q) in zip(moves, moves.map { GMJSON.doubles($0["to"]) }) where q.count >= 2 {
                let pt = p(q[0], q[1])
                if let l = last {
                    if m.str("kind") == "rapid" {
                        rapid.move(to: l)
                        rapid.addLine(to: pt)
                    } else {
                        feed.move(to: l)
                        feed.addLine(to: pt)
                    }
                }
                last = pt
            }
            ctx.stroke(rapid, with: .color(.orange.opacity(0.7)), style: StrokeStyle(lineWidth: 1, dash: [4, 3]))
            ctx.stroke(feed, with: .color(.accentColor), lineWidth: 1.5)
            // Few moves: a drill cycle, mark the holes.
            for q in pts where moves.count < 60 && q.count >= 3 && q[2] < 0 {
                ctx.fill(Path(ellipseIn: CGRect(origin: p(q[0], q[1]), size: .zero).insetBy(dx: -3, dy: -3)), with: .color(.accentColor))
            }
        }
        .background(.background.secondary, in: RoundedRectangle(cornerRadius: 8))
    }
}
