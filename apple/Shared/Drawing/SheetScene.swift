import CoreGraphics
import Foundation

/// The paper scene of one sheet, as `sheet.scene` answers it (field for field with the Rust
/// `scene::Scene`): paper millimetres, y up, arcs counter-clockwise in degrees.
struct SheetScene: Decodable, Equatable {
    var sizeMM: [Double]
    var items: [SceneItem]
    var views: [ViewBox]
    var orphans: [String]

    enum CodingKeys: String, CodingKey { case sizeMM = "size_mm", items, views, orphans }

    struct ViewBox: Decodable, Equatable {
        var id: String
        var bbox: [Double]
        var rect: CGRect { CGRect(x: bbox[0], y: bbox[1], width: bbox[2] - bbox[0], height: bbox[3] - bbox[1]) }
    }

    var size: CGSize { CGSize(width: sizeMM.first ?? 420, height: sizeMM.count > 1 ? sizeMM[1] : 297) }

    /// The owner of the dimension, annotation, balloon or table nearest `p` (paper mm) among
    /// those whose owner starts with one of `prefixes`, within `slop` mm.
    func owner(at p: CGPoint, prefixes: [String], slop: Double = 2) -> String? {
        func segDist(_ a: CGPoint, _ b: CGPoint) -> Double {
            let dx = b.x - a.x, dy = b.y - a.y
            let l2 = dx * dx + dy * dy
            let t = l2 < 1e-12 ? 0 : max(0, min(1, ((p.x - a.x) * dx + (p.y - a.y) * dy) / l2))
            return hypot(p.x - a.x - dx * t, p.y - a.y - dy * t)
        }
        var best: (Double, String)?
        for item in items where prefixes.contains(where: { item.owner.hasPrefix($0) }) {
            let d: Double
            switch item {
            case .path(_, let segs, _, _):
                d = segs.map { s -> Double in
                    switch s {
                    case .line(let a, let b): segDist(a, b)
                    case .arc(let c, let r, _, _): abs(hypot(p.x - c.x, p.y - c.y) - r)
                    case .cubic(let a, _, _, let e): segDist(a, e)
                    }
                }.min() ?? .infinity
            case .fill(_, let rings, _):
                d = rings.flatMap { $0 }.map { hypot(p.x - $0.x, p.y - $0.y) }.min() ?? .infinity
            case .text(_, let at, let h, _, _, let t, _):
                let box = CGRect(x: at.x - h, y: at.y - h, width: Double(t.count) * h * 0.6 + 2 * h, height: 3 * h)
                d = box.contains(p) ? 0 : .infinity
            }
            if d <= slop, d < (best?.0 ?? .infinity) { best = (d, item.owner) }
        }
        return best?.1
    }

    /// The view whose box holds `p` (paper mm), the smallest first.
    func view(at p: CGPoint, slop: Double = 2) -> String? {
        views.filter { $0.rect.insetBy(dx: -slop, dy: -slop).contains(p) }
            .min { $0.rect.width * $0.rect.height < $1.rect.width * $1.rect.height }?.id
    }
}

/// The twelve line types of a drawing (ISO 128): width, dash (mm) and colour.
enum DrawingLayer: String, Decodable, CaseIterable {
    case visible, tangent, hidden, center, hatch, dim, text, border, title, section, thread, orphan

    var widthMM: Double {
        switch self {
        case .visible: 0.5
        case .title: 0.35
        case .section, .border: 0.7
        default: 0.25
        }
    }

    var dashMM: [Double] {
        switch self {
        case .hidden: [3, 0.75]
        case .center: [6, 0.75, 0.125, 0.75]
        default: []
        }
    }

    /// Red for lines whose references are gone, black otherwise.
    var isOrphan: Bool { self == .orphan }
}

/// One segment of a path.
enum SceneSeg: Decodable, Equatable {
    case line(CGPoint, CGPoint)
    case arc(c: CGPoint, r: Double, a0: Double, a1: Double)
    case cubic(CGPoint, CGPoint, CGPoint, CGPoint)

    private struct Arc: Decodable { var c: [Double]; var r: Double; var a0: Double; var a1: Double }
    private enum K: String, CodingKey { case line, arc, cubic }

    init(from decoder: Decoder) throws {
        let c = try decoder.container(keyedBy: K.self)
        let pt = { (a: [Double]) in CGPoint(x: a[0], y: a[1]) }
        if let l = try c.decodeIfPresent([[Double]].self, forKey: .line), l.count == 2 {
            self = .line(pt(l[0]), pt(l[1]))
        } else if let a = try c.decodeIfPresent(Arc.self, forKey: .arc) {
            self = .arc(c: pt(a.c), r: a.r, a0: a.a0, a1: a.a1)
        } else if let q = try c.decodeIfPresent([[Double]].self, forKey: .cubic), q.count == 4 {
            self = .cubic(pt(q[0]), pt(q[1]), pt(q[2]), pt(q[3]))
        } else {
            throw DecodingError.dataCorrupted(.init(codingPath: decoder.codingPath, debugDescription: "unknown segment"))
        }
    }

    var start: CGPoint {
        switch self {
        case .line(let a, _), .cubic(let a, _, _, _): a
        case .arc(let c, let r, let a0, _): CGPoint(x: c.x + r * cos(a0 * .pi / 180), y: c.y + r * sin(a0 * .pi / 180))
        }
    }
}

/// One drawn thing: a path, a filled region or a line of text, with its layer and owner
/// (`sheet`, `view:v3`, `dim:d2`...).
enum SceneItem: Decodable, Equatable {
    case path(layer: DrawingLayer, segs: [SceneSeg], closed: Bool, owner: String)
    case fill(layer: DrawingLayer, rings: [[CGPoint]], owner: String)
    case text(layer: DrawingLayer, at: CGPoint, height: Double, angle: Double, anchor: String, text: String, owner: String)

    private enum K: String, CodingKey { case type, layer, segs, closed, owner, rings, at, height, angle_deg, anchor, text }

    init(from decoder: Decoder) throws {
        let c = try decoder.container(keyedBy: K.self)
        let layer = try c.decode(DrawingLayer.self, forKey: .layer)
        let owner = try c.decode(String.self, forKey: .owner)
        switch try c.decode(String.self, forKey: .type) {
        case "path":
            self = .path(layer: layer, segs: try c.decode([SceneSeg].self, forKey: .segs), closed: try c.decode(Bool.self, forKey: .closed), owner: owner)
        case "fill":
            let rings = try c.decode([[[Double]]].self, forKey: .rings).map { $0.map { CGPoint(x: $0[0], y: $0[1]) } }
            self = .fill(layer: layer, rings: rings, owner: owner)
        default:
            let at = try c.decode([Double].self, forKey: .at)
            self = .text(layer: layer, at: CGPoint(x: at[0], y: at[1]), height: try c.decode(Double.self, forKey: .height),
                         angle: try c.decode(Double.self, forKey: .angle_deg), anchor: try c.decode(String.self, forKey: .anchor),
                         text: try c.decode(String.self, forKey: .text), owner: owner)
        }
    }

    var owner: String {
        switch self {
        case .path(_, _, _, let o), .fill(_, _, let o), .text(_, _, _, _, _, _, let o): o
        }
    }

    var layer: DrawingLayer {
        switch self {
        case .path(let l, _, _, _), .fill(let l, _, _), .text(let l, _, _, _, _, _, _): l
        }
    }
}
