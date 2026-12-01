import CoreGraphics
import Foundation

/// The dimension kinds (`dim.add {kind}`).
enum DimKind: String, CaseIterable, Equatable, Sendable {
    case linear, aligned, angular, radius, diameter, ordinate, chain
}

/// The armed drawing tool. Select is the resting tool; every other one turns clicks on the
/// sheet into one command through `ToolMachine`.
enum DrawingTool: Equatable, Sendable {
    case select, baseView, projectedView, sectionView, detailView, partialView
    case dimension(DimKind)
    case centerMark, centerline, holeCallout, text, bomTable, balloon

    var title: String {
        switch self {
        case .select: String(localized: "Select")
        case .baseView: String(localized: "Base View")
        case .projectedView: String(localized: "Projected View")
        case .sectionView: String(localized: "Section View")
        case .detailView: String(localized: "Detail View")
        case .partialView: String(localized: "Partial View")
        case .dimension(.ordinate): String(localized: "Ordinate")
        case .dimension(.chain): String(localized: "Chain")
        case .dimension: String(localized: "Dimension")
        case .centerMark: String(localized: "Center Mark")
        case .centerline: String(localized: "Centerline")
        case .holeCallout: String(localized: "Hole Callout")
        case .text: String(localized: "Text")
        case .bomTable: String(localized: "Table")
        case .balloon: String(localized: "Balloon")
        }
    }

    var symbol: String {
        switch self {
        case .select: "cursorarrow"
        case .baseView: "square.dashed"
        case .projectedView: "square.on.square.dashed"
        case .sectionView: "rectangle.split.2x1"
        case .detailView: "plus.magnifyingglass"
        case .partialView: "crop"
        case .dimension(.ordinate): "ruler"
        case .dimension(.chain): "link"
        case .dimension: "arrow.left.and.right"
        case .centerMark: "plus.circle"
        case .centerline: "line.diagonal"
        case .holeCallout: "smallcircle.filled.circle"
        case .text: "textformat"
        case .bomTable: "tablecells"
        case .balloon: "1.circle"
        }
    }

    /// Every tool's engine commands ship (milestones M1 to M5).
    var available: Bool { true }

    /// Tools whose clicks pick edges of the views (`sheet.pick`) before they place anything.
    var picksEdges: Bool {
        switch self {
        case .dimension, .centerMark, .centerline, .holeCallout, .balloon: true
        default: false
        }
    }

    /// True for the tools that take a Pencil stroke on the iPad (section line, detail circle,
    /// partial boundary).
    var takesStroke: Bool { self == .sectionView || self == .detailView || self == .partialView }
}

/// The ISO 286 classes the tolerance pickers offer (the engine computes them, Task 21) and the
/// `tol` value a tolerance section gives.
enum DrawingFits {
    static let classes = ["H7", "H8", "H9", "H11", "JS7", "K7", "M7", "N7", "f7", "g6", "h6", "h7", "h9", "js6", "k6", "m6", "n6"]

    static func tolerance(kind: String, plus: Double, upper: Double, lower: Double, fit: String, show: String) -> [String: Any]? {
        switch kind {
        case "symmetric": ["kind": "symmetric", "value": abs(plus)]
        case "deviation": ["kind": "deviation", "upper": upper, "lower": lower]
        case "fit": ["kind": "fit", "class": fit, "show": show]
        default: nil
        }
    }
}

/// An edge of a view named by its persistent name (`sheet.pick` answers it).
struct EdgeRef: Equatable, Sendable {
    var body: String
    var edge: String
    var view: String
    var json: [String: Any] { ["body": body, "edge": edge] }
}

/// What the pointer is over when it clicks: a view, the scene item's owner and, for the tools
/// that pick edges, the edge with its shape on paper (`line` with `dir`, `circle`, `arc`).
struct PickHit: Equatable, Sendable {
    var view: String?
    var owner: String?
    var ref: EdgeRef?
    var shape: String?
    var dir: [Double]?

    init(view: String?, owner: String? = nil, ref: EdgeRef? = nil, shape: String? = nil, dir: [Double]? = nil) {
        self.view = view
        self.owner = owner
        self.ref = ref
        self.shape = shape
        self.dir = dir
    }
}

/// What a click asks for.
enum ToolStep: Equatable {
    case needMore(String)
    case command(String, [String: Any])
    case cancel

    static func == (a: ToolStep, b: ToolStep) -> Bool {
        switch (a, b) {
        case (.needMore(let x), .needMore(let y)): x == y
        case (.cancel, .cancel): true
        case (.command(let o1, let p1), .command(let o2, let p2)): o1 == o2 && NSDictionary(dictionary: p1).isEqual(to: p2)
        default: false
        }
    }
}

/// The click grammar of the drawing tools, with no UI: points come in paper millimetres, each
/// click answers whether more is needed or which command to run.
struct ToolMachine {
    var tool: DrawingTool = .select
    /// The sheet the clicks land on.
    var sheet: String?
    /// The view a projected view grows from (the selected view when the tool is armed).
    var parent: String?
    /// Base View settings from its dialog: orientation, scale, style, bodies.
    var baseParams: [String: Any] = ["orientation": "front"]
    /// Section and Detail View settings from their dialog or card: label, scale (detail), flip,
    /// pitch_mm (section).
    var viewParams: [String: Any] = ["scale": "2:1"]
    /// Points clicked so far (paper mm): the section line, the detail centre, the boundary.
    var points: [[Double]] = []
    /// The section line or boundary is done; the next click places the view.
    var placing = false
    /// The detail radius once known (paper mm).
    var radius: Double?
    /// Edges picked so far (dimensions, centre lines, callouts, balloons).
    var picks: [PickHit] = []
    /// The kind chosen on the iPad card over the inferred one.
    var dimOverride: DimKind?
    /// The tolerance the next dimension gets (`tol` of `dim.add`), nil for none.
    var tolerance: [String: Any]?
    /// The note the Text tool places.
    var text = "NOTE"
    /// The parts list rows the Table tool places (`table.bom {rows}`), from the project BOM.
    var bomRows: [[String: Any]] = []

    init(tool: DrawingTool = .select, sheet: String? = nil, parent: String? = nil) {
        self.tool = tool
        self.sheet = sheet
        self.parent = parent
    }

    /// The hint shown when the tool is armed.
    var hint: String {
        switch tool {
        case .select: ""
        case .baseView: String(localized: "Click on the sheet to place the base view")
        case .projectedView: parent == nil ? String(localized: "Click a view to project from") : String(localized: "Click beside the view to place the projected view")
        case .sectionView:
            if parent == nil { String(localized: "Click a view to cut, or draw the section line on it") }
            else if placing { String(localized: "Click to place the section view") }
            else if points.count < 2 { String(localized: "Click the points of the section line") }
            else { String(localized: "Click more points, Return or double click to end the line") }
        case .detailView:
            if points.isEmpty { String(localized: "Click the centre of the detail, or circle the area") }
            else if radius == nil { String(localized: "Click to set the detail radius") }
            else { String(localized: "Click to place the detail view") }
        case .partialView:
            points.count < 3 ? String(localized: "Click the corners of the area to keep, or draw around it") : String(localized: "Click more corners, Return or double click to crop")
        case .dimension(.ordinate), .dimension(.chain):
            if placing { String(localized: "Click to place the dimension") }
            else if picks.count < 2 { String(localized: "Click the origin edge, then the edges to measure") }
            else { String(localized: "Click more edges, Return or double click to place") }
        case .dimension:
            if picks.isEmpty { String(localized: "Click an edge or a circle to dimension") }
            else if !dimensionComplete { String(localized: "Click a second edge, or click away to place") }
            else { String(localized: "Click to place the \((dimOverride ?? Self.inferKind(picks))?.rawValue ?? "linear") dimension") }
        case .centerMark: String(localized: "Click a hole or a circle")
        case .centerline: picks.isEmpty ? String(localized: "Click the first of two edges") : String(localized: "Click the second edge")
        case .holeCallout: picks.isEmpty ? String(localized: "Click a hole") : String(localized: "Click to place the callout")
        case .text: String(localized: "Click on the sheet to place the note")
        case .bomTable: String(localized: "Click on the sheet to place the parts list (on the title block: header at the bottom)")
        case .balloon: picks.isEmpty ? String(localized: "Click an edge of a part") : String(localized: "Click to place the balloon")
        }
    }

    /// The dimension kind its picks give (Fusion's one Dimension tool): one circle a diameter, an
    /// arc a radius, two parallel lines a linear one, two other lines an angle, else linear.
    static func inferKind(_ picks: [PickHit]) -> DimKind? {
        switch picks.count {
        case 0: return nil
        case 1:
            switch picks[0].shape {
            case "circle": return .diameter
            case "arc": return .radius
            default: return .linear
            }
        default:
            guard picks[0].shape == "line", picks[1].shape == "line", let a = picks[0].dir, let b = picks[1].dir, a.count == 2, b.count == 2 else { return .linear }
            return abs(a[0] * b[1] - a[1] * b[0]) < 1e-3 ? .linear : .angular
        }
    }

    /// The inferring Dimension tool has what it measures: two edges, or one circle or arc.
    var dimensionComplete: Bool {
        picks.count >= 2 || (picks.count == 1 && (picks[0].shape == "circle" || picks[0].shape == "arc"))
    }

    /// Clears the points of the tool in progress.
    mutating func reset() {
        points = []
        placing = false
        radius = nil
        picks = []
    }

    private func with(_ base: [String: Any], _ extra: [String: Any]) -> [String: Any] {
        base.merging(extra) { _, new in new }
    }

    private func sectionParams(at: [Double]) -> [String: Any] {
        var p: [String: Any] = ["parent": parent ?? "", "line": points, "at": at]
        if let l = viewParams["label"] as? String, !l.isEmpty { p["label"] = l }
        if let f = viewParams["flip"] as? Bool { p["flip"] = f }
        if let pitch = viewParams["pitch_mm"] as? Double { p["pitch_mm"] = pitch }
        return p
    }

    /// Return or a double click: ends the section line (then a click places the view) or crops
    /// to the boundary.
    mutating func finish() -> ToolStep {
        switch tool {
        case .sectionView where points.count >= 2 && !placing:
            placing = true
            return .needMore(hint)
        case .dimension(.ordinate), .dimension(.chain):
            if picks.count >= 2 { placing = true }
            return .needMore(hint)
        case .partialView where points.count >= 3:
            let step = ToolStep.command("view.partial", ["view": parent ?? "", "boundary": points])
            reset()
            return step
        default:
            return .needMore(hint)
        }
    }

    /// A Pencil stroke (paper mm) over the sheet with a stroke tool: a section line straightened
    /// at its corners, a detail circle fitted to a closed stroke, a partial boundary.
    mutating func stroke(_ pts: [CGPoint], hit: PickHit?) -> ToolStep {
        guard pts.count >= 2 else { return .needMore(hint) }
        if parent == nil { parent = hit?.view }
        guard parent != nil else { return .needMore(String(localized: "Start the stroke on a view")) }
        switch tool {
        case .sectionView:
            points = Self.straighten(pts)
            placing = points.count >= 2
            return .needMore(hint)
        case .detailView:
            guard let (c, r) = Self.fitCircle(pts) else { return .needMore(hint) }
            points = [[Double(c.x), Double(c.y)]]
            radius = r
            return .needMore(hint)
        case .partialView:
            let poly = Self.straighten(pts, corner: 15, closed: true)
            guard poly.count >= 3 else { return .needMore(hint) }
            points = Array(poly.prefix(64))
            return finish()
        default:
            return .needMore(hint)
        }
    }

    /// A stroke as a polyline with a vertex at each corner sharper than `corner` degrees: the
    /// stroke is simplified (Douglas-Peucker, 2 percent of its length), then nearly straight
    /// joins are merged.
    static func straighten(_ pts: [CGPoint], corner: Double = 30, closed: Bool = false) -> [[Double]] {
        guard pts.count >= 2 else { return [] }
        let length = zip(pts, pts.dropFirst()).reduce(0.0) { $0 + hypot(Double($1.1.x - $1.0.x), Double($1.1.y - $1.0.y)) }
        let tol = max(0.5, length * 0.02)
        func dp(_ a: Int, _ b: Int, _ out: inout [Int]) {
            guard b > a + 1 else { return }
            let (p, q) = (pts[a], pts[b])
            let dx = Double(q.x - p.x), dy = Double(q.y - p.y)
            let l = max(hypot(dx, dy), 1e-9)
            var best = (0.0, a)
            for i in (a + 1)..<b {
                let d = abs(dy * Double(pts[i].x - p.x) - dx * Double(pts[i].y - p.y)) / l
                if d > best.0 { best = (d, i) }
            }
            if best.0 > tol {
                dp(a, best.1, &out)
                out.append(best.1)
                dp(best.1, b, &out)
            }
        }
        var idx = [0]
        dp(0, pts.count - 1, &idx)
        idx.append(pts.count - 1)
        var poly = idx.map { pts[$0] }
        var changed = true
        while changed && poly.count > 2 {
            changed = false
            for i in 1..<(poly.count - 1) {
                let (a, b, c) = (poly[i - 1], poly[i], poly[i + 1])
                let t1 = atan2(Double(b.y - a.y), Double(b.x - a.x)), t2 = atan2(Double(c.y - b.y), Double(c.x - b.x))
                var turn = abs(t2 - t1) * 180 / .pi
                if turn > 180 { turn = 360 - turn }
                if turn < corner {
                    poly.remove(at: i)
                    changed = true
                    break
                }
            }
        }
        if closed, poly.count > 3, hypot(Double(poly[0].x - poly[poly.count - 1].x), Double(poly[0].y - poly[poly.count - 1].y)) < tol * 3 {
            poly.removeLast()
        }
        return poly.map { [Double($0.x), Double($0.y)] }
    }

    /// The circle nearest a stroke (algebraic least squares), nil for a stroke too straight.
    static func fitCircle(_ pts: [CGPoint]) -> (CGPoint, Double)? {
        guard pts.count >= 3 else { return nil }
        let n = Double(pts.count)
        let mx = pts.reduce(0.0) { $0 + Double($1.x) } / n, my = pts.reduce(0.0) { $0 + Double($1.y) } / n
        var suu = 0.0, svv = 0.0, suv = 0.0, suuu = 0.0, svvv = 0.0, suvv = 0.0, svuu = 0.0
        for p in pts {
            let u = Double(p.x) - mx, v = Double(p.y) - my
            suu += u * u; svv += v * v; suv += u * v
            suuu += u * u * u; svvv += v * v * v; suvv += u * v * v; svuu += v * u * u
        }
        let det = suu * svv - suv * suv
        guard abs(det) > 1e-9 else { return nil }
        let a = 0.5 * (suuu + suvv), b = 0.5 * (svvv + svuu)
        let uc = (a * svv - b * suv) / det, vc = (b * suu - a * suv) / det
        let r = sqrt(uc * uc + vc * vc + (suu + svv) / n)
        return (CGPoint(x: uc + mx, y: vc + my), r)
    }

    mutating func click(at p: CGPoint, hit: PickHit?) -> ToolStep {
        let at = [Double(p.x), Double(p.y)]
        switch tool {
        case .select:
            return .cancel
        case .baseView:
            guard let sheet else { return .needMore(String(localized: "Add a sheet first")) }
            var params = baseParams
            params["sheet"] = sheet
            params["at"] = at
            return .command("view.base", params)
        case .projectedView:
            guard let parent else {
                if let v = hit?.view {
                    parent = v
                    return .needMore(hint)
                }
                return .needMore(hint)
            }
            if let v = hit?.view, v == parent { return .needMore(hint) }
            return .command("view.projected", ["parent": parent, "at": at])
        case .sectionView:
            if parent == nil {
                guard let v = hit?.view else { return .needMore(hint) }
                parent = v
            }
            if placing {
                let step = ToolStep.command("view.section", sectionParams(at: at))
                reset()
                return step
            }
            points.append(at)
            return .needMore(hint)
        case .detailView:
            if points.isEmpty {
                guard let v = hit?.view else { return .needMore(hint) }
                parent = v
                points = [at]
                return .needMore(hint)
            }
            guard let r = radius else {
                radius = max(1, hypot(at[0] - points[0][0], at[1] - points[0][1]))
                return .needMore(hint)
            }
            var p: [String: Any] = ["parent": parent ?? "", "centre": points[0], "radius_mm": r, "at": at, "scale": viewParams["scale"] as? String ?? "2:1"]
            if let l = viewParams["label"] as? String, !l.isEmpty { p["label"] = l }
            reset()
            return .command("view.detail", p)
        case .partialView:
            if parent == nil {
                guard let v = hit?.view else { return .needMore(hint) }
                parent = v
            }
            points.append(at)
            return .needMore(hint)
        case .dimension(let k) where k == .ordinate || k == .chain:
            if placing, let v = picks.first?.ref?.view {
                let p: [String: Any] = ["kind": k.rawValue, "view": v, "refs": picks.compactMap { $0.ref?.json }, "at": at]
                reset()
                return .command("dim.add", p)
            }
            if let h = hit, h.ref != nil, h.ref?.view == picks.first?.ref?.view || picks.isEmpty { picks.append(h) }
            return .needMore(hint)
        case .dimension:
            if let h = hit, let r = h.ref, !dimensionComplete, picks.isEmpty || picks[0].ref?.view == r.view {
                picks.append(h)
                return .needMore(hint)
            }
            guard let v = picks.first?.ref?.view, let kind = dimOverride ?? Self.inferKind(picks) else { return .needMore(hint) }
            var p: [String: Any] = ["kind": kind.rawValue, "view": v, "refs": picks.compactMap { $0.ref?.json }, "at": at]
            if let tolerance { p["tol"] = tolerance }
            reset()
            return .command("dim.add", p)
        case .centerMark:
            guard let r = hit?.ref, hit?.shape == "circle" || hit?.shape == "arc" else { return .needMore(hint) }
            return .command("annot.center_mark", ["view": r.view, "refs": [r.json]])
        case .centerline:
            guard let h = hit, let r = h.ref else { return .needMore(hint) }
            if let first = picks.first?.ref, first.view == r.view {
                reset()
                return .command("annot.centerline", ["view": r.view, "refs": [first.json, r.json]])
            }
            picks = [h]
            return .needMore(hint)
        case .holeCallout, .balloon:
            if let first = picks.first?.ref {
                let op = tool == .balloon ? "balloon.add" : "annot.hole_callout"
                reset()
                return .command(op, ["view": first.view, "ref": first.json, "at": at])
            }
            guard let h = hit, h.ref != nil else { return .needMore(hint) }
            if tool == .holeCallout, h.shape != "circle", h.shape != "arc" { return .needMore(String(localized: "Click a hole: an edge that shows round")) }
            picks = [h]
            return .needMore(hint)
        case .text:
            guard let sheet else { return .needMore(String(localized: "Add a sheet first")) }
            let t = text.trimmingCharacters(in: .whitespacesAndNewlines)
            return .command("annot.text", ["sheet": sheet, "at": at, "text": t.isEmpty ? "NOTE" : t])
        case .bomTable:
            guard let sheet else { return .needMore(String(localized: "Add a sheet first")) }
            guard !bomRows.isEmpty else { return .needMore(String(localized: "The project BOM has no rows to list")) }
            return .command("table.bom", ["sheet": sheet, "at": at, "rows": bomRows])
        }
    }
}
