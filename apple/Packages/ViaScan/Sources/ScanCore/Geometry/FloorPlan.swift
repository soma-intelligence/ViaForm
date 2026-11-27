import Foundation
import simd

/// 2D floor plan in meters, X right, Y = scene -Z (north up when the scan is aligned).
public struct FloorPlan: Codable, Sendable {
    public enum Kind: String, Codable, Sendable {
        case wall, door, window, opening, outline
    }

    public struct Segment: Codable, Sendable {
        public var a: SIMD2<Float>
        public var b: SIMD2<Float>
        public var kind: Kind
        public var thickness: Float

        public init(a: SIMD2<Float>, b: SIMD2<Float>, kind: Kind, thickness: Float = 0.1) {
            self.a = a; self.b = b; self.kind = kind; self.thickness = thickness
        }

        public var length: Float { simd_distance(a, b) }
    }

    /// Furniture and fixtures (RoomPlan objects), oriented rectangles.
    public struct Item: Codable, Sendable {
        public var label: String
        public var center: SIMD2<Float>
        public var size: SIMD2<Float>
        public var angle: Float

        public init(label: String, center: SIMD2<Float>, size: SIMD2<Float>, angle: Float) {
            self.label = label; self.center = center; self.size = size; self.angle = angle
        }
    }

    public var segments: [Segment]
    public var items: [Item]
    /// Floor outlines (polygons), used for the area.
    public var floors: [[SIMD2<Float>]]
    public var source: String

    public init(segments: [Segment] = [], items: [Item] = [], floors: [[SIMD2<Float>]] = [], source: String) {
        self.segments = segments
        self.items = items
        self.floors = floors
        self.source = source
    }

    public var bounds: (min: SIMD2<Float>, max: SIMD2<Float>) {
        var lo = SIMD2<Float>(repeating: .greatestFiniteMagnitude), hi = -lo
        for s in segments { lo = simd_min(lo, simd_min(s.a, s.b)); hi = simd_max(hi, simd_max(s.a, s.b)) }
        for f in floors { for p in f { lo = simd_min(lo, p); hi = simd_max(hi, p) } }
        for i in items { lo = simd_min(lo, i.center - i.size); hi = simd_max(hi, i.center + i.size) }
        if lo.x > hi.x { return (.zero, .zero) }
        return (lo, hi)
    }

    /// Total floor area from the polygons (shoelace formula).
    public var floorArea: Float {
        floors.reduce(0) { total, poly in
            guard poly.count > 2 else { return total }
            var a: Float = 0
            for i in 0..<poly.count {
                let p = poly[i], q = poly[(i + 1) % poly.count]
                a += p.x * q.y - q.x * p.y
            }
            return total + abs(a) * 0.5
        }
    }

    public var wallLength: Float {
        segments.filter { $0.kind == .wall }.reduce(0) { $0 + $1.length }
    }

    /// Floor plan from a point cloud: points in a 10 cm band 1 m above the floor, drawn as short marks.
    public static func fromPoints(_ cloud: PointCloud, sliceHeight: Float = 1.0) -> FloorPlan {
        let b = cloud.bounds
        let h = min(b.max.y - 0.05, b.min.y + sliceHeight)
        var segs: [Segment] = []
        var seen = Set<SIMD2<Int32>>()
        for p in cloud.positions where abs(p.y - h) < 0.05 {
            let q = SIMD2(p.x, -p.z)
            guard seen.insert(SIMD2<Int32>((q / 0.01).rounded(.down))).inserted else { continue }
            segs.append(Segment(a: q, b: q + SIMD2(0.008, 0), kind: .outline, thickness: 0.01))
        }
        return FloorPlan(segments: segs, source: "point slice at \(String(format: "%.2f", h - b.min.y)) m")
    }

    /// Floor plan from any mesh: horizontal slice 1 m above the lowest point (below most furniture tops).
    public static func fromMesh(_ mesh: ScanMesh, sliceHeight: Float = 1.0) -> FloorPlan {
        let b = mesh.bounds
        let h = min(b.max.y - 0.05, b.min.y + sliceHeight)
        let snap: Float = 0.01
        var seen = Set<SIMD4<Int32>>()
        var segs: [Segment] = []
        for (p, q) in mesh.slice(atHeight: h) {
            let a = SIMD2(p.x, -p.y), c = SIMD2(q.x, -q.y)
            guard simd_distance(a, c) > snap * 0.5 else { continue }
            let key = SIMD4<Int32>(Int32((a.x / snap).rounded()), Int32((a.y / snap).rounded()),
                                   Int32((c.x / snap).rounded()), Int32((c.y / snap).rounded()))
            if seen.insert(key).inserted { segs.append(Segment(a: a, b: c, kind: .outline, thickness: 0.02)) }
        }
        // Footprint: bounding rectangle of the slice, a rough area for non RoomPlan scans.
        return FloorPlan(segments: segs, source: "mesh slice at \(String(format: "%.2f", h - b.min.y)) m")
    }
}
