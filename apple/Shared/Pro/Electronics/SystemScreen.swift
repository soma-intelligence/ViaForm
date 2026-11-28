import SwiftUI

/// Multi-board systems (system.*): a project of boards and links with its cross-board netlist,
/// check and wiring CSV; rigid-flex bend radius and fold check; assembly variants and their BOM.
struct ElecSystemScreen: View {
    enum Tab: String, CaseIterable, Identifiable {
        case project, flex, variants
        var id: String { rawValue }
        var title: LocalizedStringKey {
            switch self {
            case .project: "Project"
            case .flex: "Rigid-flex"
            case .variants: "Variants"
            }
        }
    }

    @State private var tab: Tab = .project

    var body: some View {
        VStack(spacing: 0) {
            Picker("View", selection: $tab) {
                ForEach(Tab.allCases) { Text($0.title).tag($0) }
            }
            .pickerStyle(.segmented)
            .labelsHidden()
            .padding(.horizontal)
            .padding(.vertical, 8)
            Group {
                switch tab {
                case .project: ElecProjectTab()
                case .flex: ElecFlexTab()
                case .variants: ElecVariantsTab()
                }
            }
            .frame(maxWidth: .infinity, maxHeight: .infinity)
        }
    }
}

// MARK: - Project

private struct ElecProjectTab: View {
    @State private var kind = "project"
    @State private var reversed = false
    @State private var project: [String: Any] = [:]
    @State private var netlist: ElecReply?
    @State private var check: ElecReply?
    @State private var export: ElecReply?
    @State private var csvURL: URL?

    private var boards: [[String: Any]] { project.elecObjs("boards") }
    private var links: [[String: Any]] { project.elecObjs("links") }

    var body: some View {
        Form {
            Section {
                Picker("Demo", selection: $kind) {
                    Text("Two boards").tag("project")
                    Text("Three boards").tag("project3")
                }
                .onChange(of: kind) { Task { await load() } }
                Toggle("Plug W1 reversed", isOn: $reversed)
                    .onChange(of: reversed) { Task { await analyse() } }
            } header: {
                Text(project.str("name") ?? "Project")
            } footer: {
                Text("Reversing the first link's far connector shows what the check catches.")
            }

            Section("Boards") {
                ForEach(Array(boards.enumerated()), id: \.offset) { _, b in
                    VStack(alignment: .leading, spacing: 4) {
                        HStack {
                            Image(systemName: "rectangle.on.rectangle")
                                .foregroundStyle(Color.accentColor)
                            Text(b.str("name") ?? "").font(.headline)
                            Spacer()
                            Text("^[\(b.elecObjs("connectors").count) connector](inflect: true), ^[\(b.elecObjs("nets").count) net](inflect: true)")
                                .font(.caption).foregroundStyle(.secondary)
                        }
                        Text(b.elecObjs("connectors").map { "\($0.str("refdes") ?? "") \($0.str("part") ?? "")" }.joined(separator: ", "))
                            .font(.caption.monospaced()).foregroundStyle(.secondary)
                    }
                }
                ForEach(Array(links.enumerated()), id: \.offset) { _, l in
                    let a = l.obj("a") ?? [:], b = l.obj("b") ?? [:]
                    HStack {
                        Image(systemName: "cable.connector.horizontal").foregroundStyle(.secondary)
                        Text(l.str("name") ?? "").font(.body.monospaced())
                        Text("\(a.str("board") ?? "").\(a.str("connector") ?? "") to \(b.str("board") ?? "").\(b.str("connector") ?? "")")
                        Spacer()
                        Text("\(l.str("kind") ?? ""), \(ElecFormat.num(l.num("length_mm"), 0)) mm")
                            .font(.caption).foregroundStyle(.secondary)
                    }
                }
            }

            if let c = check?.obj, check?.ok == true {
                Section("Check") {
                    ElecStatGrid {
                        ElecStat(title: "Errors", value: "\(Int(c.num("errors") ?? 0))", tint: (c.num("errors") ?? 0) > 0 ? .red : .green)
                        ElecStat(title: "Warnings", value: "\(Int(c.num("warnings") ?? 0))", tint: (c.num("warnings") ?? 0) > 0 ? .orange : .primary)
                    }
                    ForEach(Array(c.elecObjs("issues").enumerated()), id: \.offset) { _, i in ElecIssueRow(issue: i) }
                    ElecReplyFooter(reply: check)
                }
            }

            if let n = netlist?.obj, netlist?.ok == true {
                let nets = n.elecObjs("nets")
                Section("System netlist") {
                    ElecStatGrid {
                        ElecStat(title: "System nets", value: "\(nets.count)", tint: .accentColor)
                        ElecStat(title: "Renamed", value: "\((n["renames"] as? [String: Any])?.values.reduce(0) { $0 + (($1 as? [String: Any])?.count ?? 0) } ?? 0)")
                    }
                    Grid(alignment: .leading, horizontalSpacing: 14, verticalSpacing: 6) {
                        GridRow {
                            Text("Net"); Text("Kind"); Text("Boards"); Text("Pins")
                        }
                        .font(.caption.weight(.semibold)).foregroundStyle(.secondary)
                        ForEach(Array(nets.enumerated()), id: \.offset) { _, net in
                            GridRow {
                                Text(net.str("name") ?? "").font(.body.monospaced())
                                Text(net.str("kind") ?? "").foregroundStyle(.secondary)
                                Text(net.elecObjs("members").map { "\($0.str("board") ?? "").\($0.str("net") ?? "")" }.joined(separator: ", "))
                                    .font(.caption)
                                Text("\(net.elecObjs("pins").count)").monospacedDigit()
                            }
                        }
                    }
                    ElecReplyFooter(reply: netlist)
                }
            }

            Section("Wiring list") {
                if let csv = export?.obj.str("content") {
                    ScrollView(.horizontal) {
                        Text(csv.split(separator: "\n").prefix(12).joined(separator: "\n"))
                            .font(.caption.monospaced())
                            .textSelection(.enabled)
                    }
                    if let url = csvURL {
                        ShareLink(item: url) {
                            Label("Export wiring CSV", systemImage: "square.and.arrow.up")
                        }
                    }
                }
                ElecReplyFooter(reply: export.flatMap { $0.failure == nil ? nil : $0 })
            }
        }
        .formStyle(.grouped)
        .task { if project.isEmpty { await load() } }
    }

    private func load() async {
        let r = await ElecReply.run("system.demo", ["kind": kind])
        project = r.obj
        await analyse()
    }

    private func analyse() async {
        var p = project
        if reversed, var ls = p["links"] as? [[String: Any]], !ls.isEmpty, var b = ls[0]["b"] as? [String: Any] {
            b["flipped"] = true
            ls[0]["b"] = b
            p["links"] = ls
        }
        netlist = await ElecReply.run("system.netlist", ["project": p])
        check = await ElecReply.run("system.check", ["project": p])
        export = await ElecReply.run("system.export", ["project": p, "format": "wiring_csv"])
        if let csv = export?.obj.str("content") {
            let url = FileManager.default.temporaryDirectory
                .appendingPathComponent("\(project.str("name") ?? "system")-wiring.csv")
            try? csv.write(to: url, atomically: true, encoding: .utf8)
            csvURL = url
        }
    }
}

// MARK: - Rigid-flex

private struct ElecFlexTab: View {
    // Bend radius calculator
    @State private var copperLayers = 2
    @State private var thickness = 0.1
    @State private var dynamic = true
    @State private var radius: ElecReply?

    // Fold check on the demo rigid-flex board
    @State private var board: [String: Any] = [:]
    @State private var bendRadius = 2.0
    @State private var bendAngle = 90.0
    @State private var bendDynamic = false
    @State private var check: ElecReply?
    @State private var fold: ElecReply?

    var body: some View {
        Form {
            Section {
                Stepper("Copper layers: \(copperLayers)", value: $copperLayers, in: 1...8)
                ProNumberField(label: "Flex thickness", value: $thickness, unit: "mm")
                Picker("Use", selection: $dynamic) {
                    Text("Static").tag(false)
                    Text("Dynamic").tag(true)
                }
                .pickerStyle(.segmented)
                ProRunButton("Compute") { await computeRadius() }
                if let r = radius?.obj, radius?.ok == true {
                    ElecStatGrid {
                        ElecStat(title: "Minimum bend radius", value: ElecFormat.num(r.num("min_radius_mm"), 2), unit: "mm", tint: .accentColor)
                        ElecStat(title: "Ratio", value: ElecFormat.num(r.num("ratio"), 0), unit: ": 1")
                    }
                }
                ElecReplyFooter(reply: radius)
            } header: {
                Text("Minimum bend radius")
            } footer: {
                Text("IPC-2223, from copper layer count and flex thickness.")
            }

            Section("Fold check") {
                ProNumberField(label: "Bend radius", value: $bendRadius, unit: "mm")
                ProNumberField(label: "Bend angle", value: $bendAngle, unit: "°")
                Picker("Use", selection: $bendDynamic) {
                    Text("Static").tag(false)
                    Text("Dynamic").tag(true)
                }
                .pickerStyle(.segmented)
                ProRunButton("Check and fold") { await runFold() }

                if !board.isEmpty {
                    ElecFlexCanvas(board: board)
                        .frame(height: 170)
                }
                if let c = check?.obj, check?.ok == true {
                    ElecStatGrid {
                        VStack(alignment: .leading, spacing: 4) {
                            Text("Rules").font(.caption).foregroundStyle(.secondary)
                            ElecPassBadge(pass: (c.num("errors") ?? 0) == 0)
                        }
                        ElecStat(title: "Errors", value: "\(Int(c.num("errors") ?? 0))", tint: (c.num("errors") ?? 0) > 0 ? .red : .primary)
                        ElecStat(title: "Warnings", value: "\(Int(c.num("warnings") ?? 0))")
                    }
                    ForEach(Array(c.elecObjs("issues").enumerated()), id: \.offset) { _, i in ElecIssueRow(issue: i) }
                }
                if let f = fold?.obj, fold?.ok == true {
                    ForEach(Array(f.elecObjs("rigid").enumerated()), id: \.offset) { _, z in
                        LabeledContent("Zone \(z.str("zone") ?? "")") {
                            Text("\(ElecFormat.num(z.num("angle_deg"), 1))°").font(.title3.weight(.semibold)).monospacedDigit()
                        }
                    }
                    ForEach(Array(f.elecObjs("bends").enumerated()), id: \.offset) { _, b in
                        LabeledContent("Bend \(b.str("bend") ?? "") arc", value: "\(ElecFormat.num(b.num("arc_length_mm"), 2)) mm")
                    }
                }
                ElecReplyFooter(reply: check, title: "Raw JSON (check)")
                ElecReplyFooter(reply: fold, title: "Raw JSON (fold)")
            }
        }
        .formStyle(.grouped)
        .task {
            if radius == nil { await computeRadius() }
            if board.isEmpty {
                board = await ElecReply.run("system.demo", ["kind": "rigid_flex"]).obj
                if let b = board.elecObjs("bends").first {
                    bendRadius = b.num("radius_mm") ?? bendRadius
                    bendAngle = b.num("angle_deg") ?? bendAngle
                    bendDynamic = b.str("use") == "dynamic"
                }
                await runFold()
            }
        }
    }

    private func computeRadius() async {
        radius = await ElecReply.run("system.flex.min_bend_radius", [
            "copper_layers": copperLayers, "thickness_mm": thickness, "use": dynamic ? "dynamic" : "static",
        ])
    }

    private func runFold() async {
        if var bends = board["bends"] as? [[String: Any]], !bends.isEmpty {
            bends[0]["radius_mm"] = bendRadius
            bends[0]["angle_deg"] = bendAngle
            bends[0]["use"] = bendDynamic ? "dynamic" : "static"
            board["bends"] = bends
        }
        check = await ElecReply.run("system.flex.check", ["board": board])
        fold = await ElecReply.run("system.flex.fold", ["board": board])
    }
}

/// Top view of a rigid-flex board: rigid and flex zones, stiffeners and bend lines.
struct ElecFlexCanvas: View {
    let board: [String: Any]

    private static func pts(_ v: Any?) -> [CGPoint] {
        (v as? [[Any]] ?? []).compactMap { a in
            guard a.count >= 2, let x = (a[0] as? NSNumber)?.doubleValue, let y = (a[1] as? NSNumber)?.doubleValue else { return nil }
            return CGPoint(x: x, y: y)
        }
    }

    var body: some View {
        Canvas { ctx, size in
            let zones = board.elecObjs("zones")
            let all = zones.flatMap { Self.pts($0["outline"]) }
            guard let minX = all.map(\.x).min(), let maxX = all.map(\.x).max(),
                  let minY = all.map(\.y).min(), let maxY = all.map(\.y).max() else { return }
            let pad: CGFloat = 20
            let s = min((size.width - 2 * pad) / max(maxX - minX, 1), (size.height - 2 * pad) / max(maxY - minY, 1))
            let ox = (size.width - (maxX - minX) * s) / 2, oy = (size.height - (maxY - minY) * s) / 2
            func v(_ p: CGPoint) -> CGPoint { CGPoint(x: ox + (p.x - minX) * s, y: oy + (p.y - minY) * s) }
            func poly(_ p: [CGPoint]) -> Path {
                var path = Path()
                path.addLines(p.map(v))
                path.closeSubpath()
                return path
            }
            for z in zones {
                let outline = Self.pts(z["outline"])
                guard outline.count > 2 else { continue }
                let flex = z.str("kind") == "flex"
                let path = poly(outline)
                ctx.fill(path, with: .color(flex ? Color(red: 0.85, green: 0.62, blue: 0.20).opacity(0.75)
                                                 : Color(red: 0.16, green: 0.42, blue: 0.28)))
                ctx.stroke(path, with: .color(.primary.opacity(0.4)), lineWidth: 1)
                for st in z.elecObjs("stiffeners") {
                    ctx.stroke(poly(Self.pts(st["outline"])), with: .color(.secondary),
                               style: StrokeStyle(lineWidth: 1, dash: [3, 2]))
                }
                let c = CGPoint(x: outline.map(\.x).reduce(0, +) / CGFloat(outline.count),
                                y: outline.map(\.y).reduce(0, +) / CGFloat(outline.count))
                ctx.draw(Text("\(z.str("name") ?? "") \(flex ? "flex" : "rigid")").font(.caption.weight(.semibold)).foregroundStyle(.white),
                         at: v(c))
            }
            for b in board.elecObjs("bends") {
                let from = Self.pts([b["from"] as Any]), to = Self.pts([b["to"] as Any])
                guard let a = from.first, let e = to.first else { continue }
                var p = Path()
                p.move(to: v(a))
                p.addLine(to: v(e))
                ctx.stroke(p, with: .color(.red), style: StrokeStyle(lineWidth: 2, dash: [6, 3]))
                ctx.draw(Text("\(b.str("name") ?? "bend") \(ElecFormat.num(b.num("angle_deg"), 0))°").font(.caption2).foregroundStyle(.red),
                         at: CGPoint(x: v(a).x, y: v(a).y - 8), anchor: .bottom)
            }
        }
        .accessibilityLabel("Rigid-flex zones")
    }
}

// MARK: - Variants

private struct ElecVariantsTab: View {
    @State private var assembly: [String: Any] = [:]
    @State private var list: ElecReply?
    @State private var variant = "full"
    @State private var bom: ElecReply?
    @State private var checks: ElecReply?
    @State private var csvURL: URL?

    private var variants: [[String: Any]] { list?.obj.elecObjs("variants") ?? [] }

    var body: some View {
        Form {
            Section {
                Picker("Variant", selection: $variant) {
                    Text("Base").tag("base")
                    ForEach(variants.compactMap { $0.str("name") }, id: \.self) { Text($0.capitalized).tag($0) }
                }
                .pickerStyle(.segmented)
                .onChange(of: variant) { Task { await loadBOM() } }
                if let v = variants.first(where: { $0.str("name") == variant }) {
                    if let d = v.str("description") { Text(d).foregroundStyle(.secondary) }
                    change("Not fitted", v.arr("dnp"))
                    change("Fitted", v.arr("fit"))
                    change("Replaced", v.arr("replace"))
                }
            } header: {
                Text(assembly.str("name") ?? "Assembly")
            }

            if let results = checks?.obj.obj("results") {
                Section("Variant checks") {
                    ForEach(results.keys.sorted(), id: \.self) { name in
                        let r = results.obj(name) ?? [:]
                        let errors = Int(r.num("errors") ?? 0), warnings = Int(r.num("warnings") ?? 0)
                        HStack {
                            Image(systemName: errors > 0 ? "xmark.octagon.fill" : warnings > 0 ? "exclamationmark.triangle.fill" : "checkmark.circle.fill")
                                .foregroundStyle(errors > 0 ? .red : warnings > 0 ? .orange : .green)
                            Text(name.capitalized)
                            Spacer()
                            Text("\(errors) errors, \(warnings) warnings").font(.caption).foregroundStyle(.secondary)
                        }
                        ForEach(Array(r.elecObjs("issues").enumerated()), id: \.offset) { _, i in ElecIssueRow(issue: i) }
                    }
                }
            }

            if let lines = bom?.obj.arr("content") as? [[String: Any]] {
                Section("BOM") {
                    ElecStatGrid {
                        ElecStat(title: "Lines", value: "\(lines.count)")
                        ElecStat(title: "Parts", value: "\(lines.reduce(0) { $0 + Int($1.num("qty") ?? 0) })", tint: .accentColor)
                    }
                    Grid(alignment: .leading, horizontalSpacing: 14, verticalSpacing: 6) {
                        GridRow {
                            Text("Qty"); Text("Refs"); Text("Value"); Text("Footprint"); Text("MPN")
                        }
                        .font(.caption.weight(.semibold)).foregroundStyle(.secondary)
                        ForEach(Array(lines.enumerated()), id: \.offset) { _, l in
                            GridRow {
                                Text("\(Int(l.num("qty") ?? 0))").monospacedDigit()
                                Text(((l.arr("refdes") as? [String]) ?? []).joined(separator: ", ")).font(.caption.monospaced())
                                Text(l.str("value") ?? "")
                                Text(l.str("footprint") ?? "").font(.caption).foregroundStyle(.secondary)
                                Text(l.str("mpn") ?? "").font(.caption.monospaced()).foregroundStyle(.secondary)
                            }
                        }
                    }
                    if let url = csvURL {
                        ShareLink(item: url) { Label("Export BOM CSV", systemImage: "square.and.arrow.up") }
                    }
                    ElecReplyFooter(reply: bom)
                }
            } else {
                Section { ElecReplyFooter(reply: bom) }
            }
        }
        .formStyle(.grouped)
        .task {
            if assembly.isEmpty {
                assembly = await ElecReply.run("system.demo", ["kind": "assembly"]).obj
                list = await ElecReply.run("system.variant.list", ["assembly": assembly])
                checks = await ElecReply.run("system.variant.check", ["assembly": assembly])
                await loadBOM()
            }
        }
    }

    @ViewBuilder
    private func change(_ title: LocalizedStringKey, _ refs: [Any]?) -> some View {
        let r = (refs as? [String]) ?? []
        if !r.isEmpty {
            LabeledContent(title) { Text(r.joined(separator: ", ")).font(.body.monospaced()) }
        }
    }

    private func loadBOM() async {
        var p: [String: Any] = ["assembly": assembly, "format": "json"]
        if variant != "base" { p["variant"] = variant }
        bom = await ElecReply.run("system.variant.bom", p)
        p["format"] = "csv"
        if let csv = await ElecReply.run("system.variant.bom", p).obj.str("content") {
            let url = FileManager.default.temporaryDirectory.appendingPathComponent("bom-\(variant).csv")
            try? csv.write(to: url, atomically: true, encoding: .utf8)
            csvURL = url
        } else {
            csvURL = nil
        }
    }
}
