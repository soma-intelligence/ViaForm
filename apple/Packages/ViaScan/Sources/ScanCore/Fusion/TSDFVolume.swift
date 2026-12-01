import Foundation
import simd

/// Sparse truncated signed distance volume (voxel hashing, 8³ blocks).
/// Positive distance = free space in front of the surface.
public final class TSDFVolume {
    public struct Voxel {
        public var sdf: Float = 1
        public var weight: Float = 0
        public var r: UInt8 = 0, g: UInt8 = 0, b: UInt8 = 0
    }

    public static let blockSide: Int32 = 8
    static let blockVoxels = 512

    public let voxelSize: Float
    public let truncation: Float
    public var maxWeight: Float = 64

    private(set) var blockIndex: [SIMD3<Int32>: Int] = [:]
    private(set) var blockKeys: [SIMD3<Int32>] = []
    private(set) var voxels: [Voxel] = []

    /// Hard cap on allocated blocks. Past it, new space is ignored instead of growing memory
    /// until iOS kills the app. ``isFull`` tells the caller to retry with larger voxels.
    public let maxBlocks: Int
    public private(set) var isFull = false

    /// Approximate bytes per allocated block: voxels plus the hash entry.
    public static var bytesPerBlock: Int { blockVoxels * MemoryLayout<Voxel>.stride + 64 }

    public init(voxelSize: Float, truncation: Float, maxBlocks: Int = .max) {
        self.voxelSize = voxelSize
        self.truncation = truncation
        self.maxBlocks = max(1, maxBlocks)
        if maxBlocks < 4_000_000 {
            // Reserve once: growing by doubling would briefly need twice the memory.
            voxels.reserveCapacity(self.maxBlocks * Self.blockVoxels)
            blockKeys.reserveCapacity(self.maxBlocks)
            blockIndex.reserveCapacity(self.maxBlocks)
        }
    }

    public var blockCount: Int { blockKeys.count }
    public var memoryBytes: Int { voxels.count * MemoryLayout<Voxel>.stride }

    @inline(__always)
    static func split(_ g: SIMD3<Int32>) -> (block: SIMD3<Int32>, local: Int) {
        let b = g &>> 3
        let l = g &- (b &<< 3)
        return (b, Int((l.z << 6) | (l.y << 3) | l.x))
    }

    @inline(__always)
    func voxelIndex(_ g: SIMD3<Int32>, allocate: Bool) -> Int? {
        let (b, l) = Self.split(g)
        if let bi = blockIndex[b] { return bi * Self.blockVoxels + l }
        guard allocate else { return nil }
        guard blockKeys.count < maxBlocks else { isFull = true; return nil }
        let bi = blockKeys.count
        blockIndex[b] = bi
        blockKeys.append(b)
        voxels.append(contentsOf: repeatElement(Voxel(), count: Self.blockVoxels))
        return bi * Self.blockVoxels + l
    }

    @inline(__always)
    public func voxel(at g: SIMD3<Int32>) -> Voxel? {
        guard let i = voxelIndex(g, allocate: false) else { return nil }
        return voxels[i]
    }

    @inline(__always)
    func gridCoord(_ p: SIMD3<Float>) -> SIMD3<Int32> {
        SIMD3<Int32>((p / voxelSize).rounded(.down))
    }

    /// World position of a voxel center.
    @inline(__always)
    public func position(of g: SIMD3<Int32>) -> SIMD3<Float> {
        (SIMD3<Float>(g) + 0.5) * voxelSize
    }

    public struct Filter: Sendable {
        public var minConfidence: UInt8 = 1
        public var minDepth: Float = 0.1
        public var maxDepth: Float = 5
        public var pixelStep: Int = 2
        /// Optional bounds in world space; samples outside are ignored.
        public var bounds: BoundingBox?

        public init(minConfidence: UInt8 = 1, minDepth: Float = 0.1, maxDepth: Float = 5, pixelStep: Int = 2, bounds: BoundingBox? = nil) {
            self.minConfidence = minConfidence
            self.minDepth = minDepth
            self.maxDepth = maxDepth
            self.pixelStep = pixelStep
            self.bounds = bounds
        }
    }

    /// Integrates one depth frame by marching each pixel ray through the truncation band.
    /// Returns the number of voxel updates.
    @discardableResult
    public func integrate(_ kf: Keyframe, filter: Filter, weights: [Float]? = nil, pose: simd_float4x4? = nil) -> Int {
        let info = kf.info
        let w = info.depthWidth, h = info.depthHeight
        let m = pose ?? info.cameraToWorld
        let pixelWeights = weights.flatMap { $0.count == w * h ? $0 : nil }
        let rot = simd_float3x3(SIMD3(m.columns.0.x, m.columns.0.y, m.columns.0.z),
                                SIMD3(m.columns.1.x, m.columns.1.y, m.columns.1.z),
                                SIMD3(m.columns.2.x, m.columns.2.y, m.columns.2.z))
        let origin = SIMD3(m.columns.3.x, m.columns.3.y, m.columns.3.z)
        let step = max(1, filter.pixelStep)
        let hasConf = kf.confidence.count == w * h
        let sampleStep = voxelSize * 0.75
        let samples = Int((2 * truncation / sampleStep).rounded(.up))
        var updates = 0

        var v = 0
        while v < h {
            var u = 0
            while u < w {
                defer { u += step }
                let i = v * w + u
                let d = kf.depth[i]
                guard d > filter.minDepth, d < filter.maxDepth else { continue }
                if hasConf && kf.confidence[i] < filter.minConfidence { continue }
                if let pixelWeights, pixelWeights[i] <= 0 { continue }
                let pc = info.intrinsics.unproject(u: Float(u) + 0.5, v: Float(v) + 0.5, depth: d)
                let surface = rot * pc + origin
                if let b = filter.bounds, !b.contains(surface) { continue }
                let dir = simd_normalize(surface - origin)
                let color = kf.color(atDepthPixel: u, v)
                // Weight: more trust for close, confident samples.
                let weight: Float
                if let pixelWeights {
                    weight = pixelWeights[i]
                } else {
                    let conf: Float = hasConf ? (kf.confidence[i] == 2 ? 1 : 0.5) : 1
                    weight = conf / max(0.25, d * d)
                }
                var lastIndex = -1
                for s in 0...samples {
                    let t = -truncation + Float(s) * sampleStep
                    let p = surface + dir * t
                    guard let vi = voxelIndex(gridCoord(p), allocate: true), vi != lastIndex else { continue }
                    lastIndex = vi
                    let sdf = max(-1, min(1, -t / truncation))
                    var vox = voxels[vi]
                    let nw = min(maxWeight, vox.weight + weight)
                    let a = weight / (vox.weight + weight)
                    vox.sdf = vox.sdf + (sdf - vox.sdf) * a
                    if abs(t) < truncation * 0.5 {
                        vox.r = Self.blend(vox.r, color.x, a)
                        vox.g = Self.blend(vox.g, color.y, a)
                        vox.b = Self.blend(vox.b, color.z, a)
                    }
                    vox.weight = nw
                    voxels[vi] = vox
                    updates += 1
                }
            }
            v += step
        }
        return updates
    }

    @inline(__always)
    static func blend(_ old: UInt8, _ target: Float, _ a: Float) -> UInt8 {
        let o = Float(old)
        let v: Float = o + (target * 255 - o) * a
        return UInt8(max(0, min(255, v)))
    }

    /// Trilinear signed distance in meters and its gradient at a world point.
    /// Nil outside the observed band (any corner unobserved or at the truncation limit).
    public func sample(at p: SIMD3<Float>, minWeight: Float = 0.5) -> (distance: Float, gradient: SIMD3<Float>)? {
        let g = p / voxelSize - 0.5
        let base = SIMD3<Int32>(g.rounded(.down))
        let f = g - SIMD3<Float>(base)
        var c = SIMD8<Float>()
        for k in 0..<8 {
            let o = SIMD3<Int32>(Int32(k & 1), Int32((k >> 1) & 1), Int32(k >> 2))
            guard let i = voxelIndex(base &+ o, allocate: false) else { return nil }
            let vox = voxels[i]
            guard vox.weight >= minWeight, abs(vox.sdf) < 0.999 else { return nil }
            c[k] = vox.sdf
        }
        // c[x + 2y + 4z]
        let x0 = 1 - f.x, y0 = 1 - f.y, z0 = 1 - f.z
        let c00 = c[0] * x0 + c[1] * f.x, c10 = c[2] * x0 + c[3] * f.x
        let c01 = c[4] * x0 + c[5] * f.x, c11 = c[6] * x0 + c[7] * f.x
        let c0 = c00 * y0 + c10 * f.y, c1 = c01 * y0 + c11 * f.y
        let value = c0 * z0 + c1 * f.z
        let dx = ((c[1] - c[0]) * y0 + (c[3] - c[2]) * f.y) * z0 + ((c[5] - c[4]) * y0 + (c[7] - c[6]) * f.y) * f.z
        let dy = (c10 - c00) * z0 + (c11 - c01) * f.z
        let dz = c1 - c0
        let scale = truncation / voxelSize
        return (value * truncation, SIMD3(dx, dy, dz) * scale)
    }

    /// Visits every allocated voxel with weight above `minWeight`.
    func forEachVoxel(minWeight: Float, _ body: (SIMD3<Int32>, Voxel) -> Void) {
        for (bi, key) in blockKeys.enumerated() {
            let base = key &<< 3
            for l in 0..<Self.blockVoxels {
                let vox = voxels[bi * Self.blockVoxels + l]
                guard vox.weight > minWeight else { continue }
                let g = base &+ SIMD3(Int32(l & 7), Int32((l >> 3) & 7), Int32(l >> 6))
                body(g, vox)
            }
        }
    }
}
