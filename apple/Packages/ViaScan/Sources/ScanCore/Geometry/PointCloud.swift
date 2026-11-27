import Foundation
import simd

/// Colored point cloud in meters.
public struct PointCloud: Sendable {
    public var positions: [SIMD3<Float>]
    public var colors: [SIMD3<Float>]
    /// Unit normals, empty when unknown.
    public var normals: [SIMD3<Float>]

    public init(positions: [SIMD3<Float>] = [], colors: [SIMD3<Float>] = [], normals: [SIMD3<Float>] = []) {
        self.positions = positions
        self.colors = colors
        self.normals = normals
    }

    public var hasNormals: Bool { normals.count == positions.count && !positions.isEmpty }

    public var count: Int { positions.count }
    public var bounds: BoundingBox { BoundingBox(points: positions) }

    public func cropped(to box: BoundingBox) -> PointCloud {
        var out = PointCloud()
        for i in 0..<positions.count where box.contains(positions[i]) {
            out.positions.append(positions[i])
            if colors.count == positions.count { out.colors.append(colors[i]) }
            if hasNormals { out.normals.append(normals[i]) }
        }
        return out
    }

    public init(mesh: ScanMesh) {
        self.init(positions: mesh.positions, colors: mesh.hasColors ? mesh.colors : [],
                  normals: mesh.normals.count == mesh.positions.count ? mesh.normals : [])
    }
}

/// Voxel grid accumulator: one averaged point per cell. Used for live capture and downsampling.
public struct VoxelPointAccumulator: Sendable {
    public let voxelSize: Float
    private var cells: [SIMD3<Int32>: Int] = [:]
    private var sums: [SIMD3<Float>] = []
    private var colorSums: [SIMD3<Float>] = []
    private var counts: [Float] = []

    /// New cells past this count are dropped; existing cells keep averaging.
    public var maxPoints: Int

    public init(voxelSize: Float, maxPoints: Int = .max) {
        self.voxelSize = voxelSize
        self.maxPoints = maxPoints
    }

    public var count: Int { sums.count }
    public var isFull: Bool { sums.count >= maxPoints }

    public mutating func add(_ p: SIMD3<Float>, color: SIMD3<Float>) {
        let key = SIMD3<Int32>(floor(p / voxelSize))
        if let i = cells[key] {
            sums[i] += p
            colorSums[i] += color
            counts[i] += 1
        } else {
            guard sums.count < maxPoints else { return }
            cells[key] = sums.count
            sums.append(p)
            colorSums.append(color)
            counts.append(1)
        }
    }

    public func cloud() -> PointCloud {
        PointCloud(positions: zip(sums, counts).map { $0 / $1 }, colors: zip(colorSums, counts).map { $0 / $1 })
    }

    /// Points added since index `from`, for incremental live rendering.
    public func points(from: Int) -> PointCloud {
        guard from < sums.count else { return PointCloud() }
        return PointCloud(positions: (from..<sums.count).map { sums[$0] / counts[$0] },
                          colors: (from..<sums.count).map { colorSums[$0] / counts[$0] })
    }
}

extension PointCloud {
    public func downsampled(voxelSize: Float) -> PointCloud {
        var acc = VoxelPointAccumulator(voxelSize: voxelSize)
        let hasColors = colors.count == positions.count
        for i in 0..<positions.count { acc.add(positions[i], color: hasColors ? colors[i] : SIMD3(repeating: 0.8)) }
        return acc.cloud()
    }
}

extension PointCloud {
    /// Keeps the points whose indices are listed, with their colours and normals.
    public func subset(_ keep: [Int]) -> PointCloud {
        PointCloud(positions: keep.map { positions[$0] },
                   colors: colors.count == count ? keep.map { colors[$0] } : [],
                   normals: hasNormals ? keep.map { normals[$0] } : [])
    }

    /// Statistical outlier removal (Rusu et al., "Towards 3D Point Cloud Based Object Maps for
    /// Household Environments", RAS 2008, as in PCL): a point whose mean distance to its `k`
    /// nearest neighbours exceeds the global mean by `stdRatio` standard deviations is noise.
    /// Neighbours come from a hash grid, searched in the 27 cells around each point.
    public func removingStatisticalOutliers(k: Int = 8, stdRatio: Float = 2, cellSize: Float? = nil) -> PointCloud {
        let n = count
        guard n > k + 1 else { return self }
        let cell = cellSize ?? max(0.002, estimatedSpacing() * 3)
        var grid: [SIMD3<Int32>: [Int32]] = [:]
        grid.reserveCapacity(n / 4)
        for i in 0..<n { grid[SIMD3<Int32>((positions[i] / cell).rounded(.down)), default: []].append(Int32(i)) }
        var meanDist = [Float](repeating: .infinity, count: n)
        let chunks = max(1, min(64, n / 4096))
        let size = (n + chunks - 1) / chunks
        meanDist.withUnsafeMutableBufferPointer { out in
            let o = out
            DispatchQueue.concurrentPerform(iterations: chunks) { c in
                var best = [Float](repeating: .infinity, count: k)
                for i in (c * size)..<min(n, (c + 1) * size) {
                    let p = positions[i]
                    let g = SIMD3<Int32>((p / cell).rounded(.down))
                    for j in 0..<k { best[j] = .infinity }
                    for dz in -1...1 { for dy in -1...1 { for dx in -1...1 {
                        guard let list = grid[g &+ SIMD3(Int32(dx), Int32(dy), Int32(dz))] else { continue }
                        for jj in list where Int(jj) != i {
                            let d = simd_distance_squared(p, positions[Int(jj)])
                            if d < best[k - 1] {
                                var m = k - 1
                                while m > 0 && best[m - 1] > d { best[m] = best[m - 1]; m -= 1 }
                                best[m] = d
                            }
                        }
                    } } }
                    // Fewer than k neighbours within reach: isolated, keep the distance infinite.
                    guard best[k - 1].isFinite else { continue }
                    var s: Float = 0
                    for j in 0..<k { s += best[j].squareRoot() }
                    o[i] = s / Float(k)
                }
            }
        }
        let finite = meanDist.filter(\.isFinite)
        guard !finite.isEmpty else { return self }
        let mean = finite.reduce(0, +) / Float(finite.count)
        let variance = finite.reduce(0) { $0 + ($1 - mean) * ($1 - mean) } / Float(finite.count)
        // On regular, dense surfaces the spread is tiny and plain SOR would also cut every border
        // point (half its neighbours missing). A floor at twice the median spacing keeps borders.
        let median = finite.sorted()[finite.count / 2]
        let limit = max(mean + stdRatio * variance.squareRoot(), 2 * median)
        return subset((0..<n).filter { meanDist[$0] <= limit })
    }

    /// Typical distance between neighbouring points, from a sample.
    public func estimatedSpacing() -> Float {
        guard count > 1 else { return 0.01 }
        let b = bounds
        let extent = simd_reduce_max(b.size)
        // Points on surfaces: spacing ≈ sqrt(area / n), with area ≈ extent² as an upper scale.
        return max(0.001, extent / Float(count).squareRoot())
    }
}
