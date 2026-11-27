import Foundation
import simd

/// A scan explained as simple geometric primitives with editable dimensions.
public struct ParametricModel: Codable, Sendable {
    public enum Kind: String, Codable, Sendable { case plane, cylinder, sphere }

    public struct Primitive: Codable, Sendable, Identifiable {
        public var id: Int
        public var kind: Kind
        /// Plane: centre of the outline. Cylinder: centre of the base cap. Sphere: centre.
        public var origin: SIMD3<Float>
        /// Plane: unit normal. Cylinder: unit axis from base to top. Sphere: unused (Y).
        public var axis: SIMD3<Float>
        /// In-plane X direction (plane) or a reference direction across the axis (cylinder).
        public var uAxis: SIMD3<Float>
        /// Cylinder and sphere radius.
        public var radius: Float = 0
        /// Cylinder length along the axis.
        public var height: Float = 0
        /// Plane outline in the (uAxis, axis × uAxis) basis around `origin`, counter clockwise.
        public var outline: [SIMD2<Float>] = []
        /// Plane: set when the outline is close to a rectangle (width along uAxis, height along v).
        public var rectangle: SIMD2<Float>?
        /// Points explained and their RMS distance to the primitive, in meters.
        public var support: Int
        public var rmsError: Float

        public var vAxis: SIMD3<Float> { simd_cross(axis, uAxis) }

        public var name: String {
            switch kind {
            case .plane: rectangle != nil ? "Rectangle \(id)" : "Face \(id)"
            case .cylinder: "Cylinder \(id)"
            case .sphere: "Sphere \(id)"
            }
        }

        /// Local to world frame: x = uAxis, y = v, z = axis, origin at `origin`.
        public var frame: simd_float4x4 {
            simd_float4x4(SIMD4(uAxis, 0), SIMD4(vAxis, 0), SIMD4(axis, 0), SIMD4(origin, 1))
        }

        public var area: Float {
            switch kind {
            case .plane: abs(Self.polygonArea(outline))
            case .cylinder: 2 * .pi * radius * height
            case .sphere: 4 * .pi * radius * radius
            }
        }

        static func polygonArea(_ p: [SIMD2<Float>]) -> Float {
            guard p.count > 2 else { return 0 }
            var a: Float = 0
            for i in 0..<p.count {
                let j = (i + 1) % p.count
                a += p[i].x * p[j].y - p[j].x * p[i].y
            }
            return a / 2
        }
    }

    public var primitives: [Primitive]
    /// Fraction of the sampled surface points explained by the primitives.
    public var coverage: Float
    /// Inlier distance used for fitting, in meters.
    public var tolerance: Float
    public var createdAt: Date

    public init(primitives: [Primitive], coverage: Float, tolerance: Float) {
        self.primitives = primitives
        self.coverage = coverage
        self.tolerance = tolerance
        self.createdAt = Date()
    }
}
