import Foundation
import simd

/// Naive surface nets mesher for a sparse TSDF volume.
/// One vertex per cell crossing the surface, one quad per voxel edge crossing it.
public enum SurfaceNets {
    static let cornerOffsets: [SIMD3<Int32>] = [
        SIMD3(0, 0, 0), SIMD3(1, 0, 0), SIMD3(0, 1, 0), SIMD3(1, 1, 0),
        SIMD3(0, 0, 1), SIMD3(1, 0, 1), SIMD3(0, 1, 1), SIMD3(1, 1, 1),
    ]
    static let cubeEdges: [(Int, Int)] = [
        (0, 1), (2, 3), (4, 5), (6, 7), // x
        (0, 2), (1, 3), (4, 6), (5, 7), // y
        (0, 4), (1, 5), (2, 6), (3, 7), // z
    ]

    public static func mesh(_ volume: TSDFVolume, minWeight: Float = 0.5, progress: ((Double) -> Void)? = nil) -> ScanMesh {
        var vertexOf: [SIMD3<Int32>: UInt32] = [:]
        var positions: [SIMD3<Float>] = []
        var colors: [SIMD3<Float>] = []

        // Pass 1: vertices.
        var visited = 0
        let total = max(1, volume.blockCount * TSDFVolume.blockVoxels)
        // Saturated voxels (at the truncation limit) never start a crossing cell. The stored
        // distance is measured along camera rays, so it can exceed the true distance: no
        // tighter cut is safe.
        let reach: Float = 0.99
        volume.forEachVoxel(minWeight: minWeight) { g, vox in
            visited += 1
            if visited % 200_000 == 0 { progress?(0.5 * Double(visited) / Double(total)) }
            guard abs(vox.sdf) < reach else { return }
            // Fixed size locals: no heap allocation per voxel.
            var values = SIMD8<Float>()
            var cr = SIMD8<Float>(), cg = SIMD8<Float>(), cb = SIMD8<Float>()
            var anyIn = false, anyOut = false
            for k in 0..<8 {
                guard let v = volume.voxel(at: g &+ cornerOffsets[k]), v.weight > minWeight else { return }
                values[k] = v.sdf
                cr[k] = Float(v.r); cg[k] = Float(v.g); cb[k] = Float(v.b)
                if v.sdf < 0 { anyIn = true } else { anyOut = true }
            }
            guard anyIn && anyOut else { return }
            var sum = SIMD3<Float>.zero
            var n: Float = 0
            for (a, b) in cubeEdges where (values[a] < 0) != (values[b] < 0) {
                let t = values[a] / (values[a] - values[b])
                let pa = SIMD3<Float>(cornerOffsets[a]), pb = SIMD3<Float>(cornerOffsets[b])
                sum += pa + (pb - pa) * t
                n += 1
            }
            let w = simd_max(SIMD8<Float>(repeating: 0.05), 1 - simd_abs(values))
            let cw = w.sum()
            let color = SIMD3<Float>((cr * w).sum(), (cg * w).sum(), (cb * w).sum()) / (cw * 255)
            vertexOf[g] = UInt32(positions.count)
            positions.append(volume.position(of: g) + (sum / n) * volume.voxelSize)
            colors.append(color)
        }

        // Pass 2: faces. Edge g -> g + e_k crossing the surface is shared by 4 cells.
        let axes: [SIMD3<Int32>] = [SIMD3(1, 0, 0), SIMD3(0, 1, 0), SIMD3(0, 0, 1)]
        var indices: [UInt32] = []
        visited = 0
        volume.forEachVoxel(minWeight: minWeight) { g, vox in
            visited += 1
            if visited % 200_000 == 0 { progress?(0.5 + 0.5 * Double(visited) / Double(total)) }
            for k in 0..<3 {
                guard let other = volume.voxel(at: g &+ axes[k]), other.weight > minWeight,
                      (vox.sdf < 0) != (other.sdf < 0) else { continue }
                let a = axes[(k + 1) % 3], b = axes[(k + 2) % 3]
                guard let v00 = vertexOf[g], let v10 = vertexOf[g &- a],
                      let v11 = vertexOf[g &- a &- b], let v01 = vertexOf[g &- b] else { continue }
                if vox.sdf < 0 {
                    // Inside at g, outside toward +k: quad faces +k.
                    indices.append(contentsOf: [v00, v10, v11, v00, v11, v01])
                } else {
                    indices.append(contentsOf: [v00, v11, v10, v00, v01, v11])
                }
            }
        }
        var mesh = ScanMesh(positions: positions, colors: colors, indices: indices)
        mesh.computeNormals()
        progress?(1)
        return mesh
    }
}
