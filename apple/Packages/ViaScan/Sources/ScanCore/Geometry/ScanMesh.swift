import Foundation
import simd

/// Texture atlas image of a mesh, JPEG encoded.
public struct TextureImage: Sendable, Equatable {
    public var jpeg: Data
    public var width: Int
    public var height: Int
    public init(jpeg: Data, width: Int, height: Int) { self.jpeg = jpeg; self.width = width; self.height = height }
}

/// Indexed triangle mesh in meters, Y up. Colors are linear 0...1 per vertex (optional).
/// Textured meshes also carry per vertex UVs (origin top left, v down) into ``texture``.
public struct ScanMesh: Sendable {
    public var positions: [SIMD3<Float>]
    public var normals: [SIMD3<Float>]
    public var colors: [SIMD3<Float>]
    public var indices: [UInt32]
    public var uvs: [SIMD2<Float>] = []
    public var texture: TextureImage?

    public var hasTexture: Bool { texture != nil && uvs.count == positions.count && !uvs.isEmpty }

    public init(positions: [SIMD3<Float>] = [], normals: [SIMD3<Float>] = [], colors: [SIMD3<Float>] = [], indices: [UInt32] = []) {
        self.positions = positions
        self.normals = normals
        self.colors = colors
        self.indices = indices
    }

    public var vertexCount: Int { positions.count }
    public var triangleCount: Int { indices.count / 3 }
    public var hasColors: Bool { colors.count == positions.count && !colors.isEmpty }
    public var isEmpty: Bool { indices.isEmpty }
    public var bounds: BoundingBox { BoundingBox(points: positions) }

    @inline(__always)
    public func triangle(_ t: Int) -> (SIMD3<Float>, SIMD3<Float>, SIMD3<Float>) {
        (positions[Int(indices[t * 3])], positions[Int(indices[t * 3 + 1])], positions[Int(indices[t * 3 + 2])])
    }

    /// Area weighted vertex normals.
    public mutating func computeNormals() {
        var n = [SIMD3<Float>](repeating: .zero, count: positions.count)
        for t in 0..<triangleCount {
            let i0 = Int(indices[t * 3]), i1 = Int(indices[t * 3 + 1]), i2 = Int(indices[t * 3 + 2])
            let fn = simd_cross(positions[i1] - positions[i0], positions[i2] - positions[i0])
            n[i0] += fn; n[i1] += fn; n[i2] += fn
        }
        normals = n.map { simd_length_squared($0) > 0 ? simd_normalize($0) : SIMD3(0, 1, 0) }
    }

    public var surfaceArea: Float {
        var a: Float = 0
        for t in 0..<triangleCount {
            let (p0, p1, p2) = triangle(t)
            a += simd_length(simd_cross(p1 - p0, p2 - p0)) * 0.5
        }
        return a
    }

    /// Signed volume by the divergence theorem. Exact for closed, consistently oriented meshes.
    public var signedVolume: Float {
        var v: Float = 0
        for t in 0..<triangleCount {
            let (p0, p1, p2) = triangle(t)
            v += simd_dot(p0, simd_cross(p1, p2)) / 6
        }
        return v
    }

    /// Fraction of edges shared by exactly two triangles. 1 means watertight.
    public var closedness: Float {
        guard triangleCount > 0 else { return 0 }
        var edges: [UInt64: Int] = [:]
        edges.reserveCapacity(indices.count)
        for t in 0..<triangleCount {
            for k in 0..<3 {
                let a = indices[t * 3 + k], b = indices[t * 3 + (k + 1) % 3]
                let key = UInt64(min(a, b)) << 32 | UInt64(max(a, b))
                edges[key, default: 0] += 1
            }
        }
        let manifold = edges.values.filter { $0 == 2 }.count
        return Float(manifold) / Float(edges.count)
    }

    public func transformed(_ m: simd_float4x4) -> ScanMesh {
        var out = self
        let nm = simd_float3x3(SIMD3(m.columns.0.x, m.columns.0.y, m.columns.0.z),
                               SIMD3(m.columns.1.x, m.columns.1.y, m.columns.1.z),
                               SIMD3(m.columns.2.x, m.columns.2.y, m.columns.2.z)).inverse.transpose
        out.positions = positions.map { p in
            let r = m * SIMD4(p, 1)
            return SIMD3(r.x, r.y, r.z)
        }
        out.normals = normals.map { simd_normalize(nm * $0) }
        return out
    }

    /// Keeps only vertices listed in `keep` (old index -> keep?) and triangles whose 3 vertices are kept.
    public func filtered(keepVertex: [Bool]) -> ScanMesh {
        var remap = [Int32](repeating: -1, count: positions.count)
        var out = ScanMesh()
        out.positions.reserveCapacity(positions.count)
        for i in 0..<positions.count where keepVertex[i] {
            remap[i] = Int32(out.positions.count)
            out.positions.append(positions[i])
            if normals.count == positions.count { out.normals.append(normals[i]) }
            if hasColors { out.colors.append(colors[i]) }
            if hasTexture { out.uvs.append(uvs[i]) }
        }
        out.texture = hasTexture ? texture : nil
        for t in 0..<triangleCount {
            let a = remap[Int(indices[t * 3])], b = remap[Int(indices[t * 3 + 1])], c = remap[Int(indices[t * 3 + 2])]
            if a >= 0 && b >= 0 && c >= 0 {
                out.indices.append(contentsOf: [UInt32(a), UInt32(b), UInt32(c)])
            }
        }
        return out.withoutUnusedVertices()
    }

    public func withoutUnusedVertices() -> ScanMesh {
        var used = [Bool](repeating: false, count: positions.count)
        for i in indices { used[Int(i)] = true }
        if !used.contains(false) { return self }
        var remap = [UInt32](repeating: 0, count: positions.count)
        var out = ScanMesh()
        for i in 0..<positions.count where used[i] {
            remap[i] = UInt32(out.positions.count)
            out.positions.append(positions[i])
            if normals.count == positions.count { out.normals.append(normals[i]) }
            if hasColors { out.colors.append(colors[i]) }
            if hasTexture { out.uvs.append(uvs[i]) }
        }
        out.texture = hasTexture ? texture : nil
        out.indices = indices.map { remap[Int($0)] }
        return out
    }
}

// MARK: - Binary storage

extension ScanMesh {
    private static let magic: UInt32 = 0x534D_5348 // "SMSH"

    public func encoded() -> Data {
        var d = Data()
        func put<T>(_ v: T) { withUnsafeBytes(of: v) { d.append(contentsOf: $0) } }
        func putArray<T>(_ a: [T]) { a.withUnsafeBytes { d.append(contentsOf: $0) } }
        let uv = hasTexture ? uvs : []
        put(Self.magic)
        put(UInt32(2))
        put(UInt32(positions.count))
        put(UInt32(normals.count))
        put(UInt32(colors.count))
        put(UInt32(indices.count))
        put(UInt32(uv.count))
        putArray(positions.map { [$0.x, $0.y, $0.z] }.flatMap { $0 })
        putArray(normals.map { [$0.x, $0.y, $0.z] }.flatMap { $0 })
        putArray(colors.map { [$0.x, $0.y, $0.z] }.flatMap { $0 })
        putArray(indices)
        putArray(uv.map { [$0.x, $0.y] }.flatMap { $0 })
        return d
    }

    public init(data: Data) throws {
        var offset = 0
        func read<T>(_: T.Type) throws -> T {
            let size = MemoryLayout<T>.size
            guard offset + size <= data.count else { throw ScanError.corruptFile("mesh") }
            let v = data.subdata(in: offset..<offset + size).withUnsafeBytes { $0.loadUnaligned(as: T.self) }
            offset += size
            return v
        }
        func readVec3(_ n: Int) throws -> [SIMD3<Float>] {
            let bytes = n * 12
            guard offset + bytes <= data.count else { throw ScanError.corruptFile("mesh") }
            var out = [SIMD3<Float>]()
            out.reserveCapacity(n)
            data.subdata(in: offset..<offset + bytes).withUnsafeBytes { raw in
                let f = raw.bindMemory(to: Float.self)
                for i in 0..<n { out.append(SIMD3(f[i * 3], f[i * 3 + 1], f[i * 3 + 2])) }
            }
            offset += bytes
            return out
        }
        guard try read(UInt32.self) == Self.magic else { throw ScanError.corruptFile("mesh") }
        let version = try read(UInt32.self)
        let np = Int(try read(UInt32.self)), nn = Int(try read(UInt32.self))
        let nc = Int(try read(UInt32.self)), ni = Int(try read(UInt32.self))
        let nuv = version >= 2 ? Int(try read(UInt32.self)) : 0
        let p = try readVec3(np), n = try readVec3(nn), c = try readVec3(nc)
        guard offset + ni * 4 <= data.count else { throw ScanError.corruptFile("mesh") }
        let idx = data.subdata(in: offset..<offset + ni * 4).withUnsafeBytes { Array($0.bindMemory(to: UInt32.self)) }
        offset += ni * 4
        self.init(positions: p, normals: n, colors: c, indices: idx)
        if nuv > 0 {
            guard offset + nuv * 8 <= data.count else { throw ScanError.corruptFile("mesh") }
            data.subdata(in: offset..<offset + nuv * 8).withUnsafeBytes { raw in
                let f = raw.bindMemory(to: Float.self)
                uvs = (0..<nuv).map { SIMD2(f[$0 * 2], f[$0 * 2 + 1]) }
            }
        }
    }
}

public enum ScanError: LocalizedError, Sendable {
    case corruptFile(String)
    case noData(String)
    case unsupported(String)
    case cancelled

    public var errorDescription: String? {
        switch self {
        case .corruptFile(let s): "Corrupt file: \(s)"
        case .noData(let s): "No data: \(s)"
        case .unsupported(let s): "Not supported: \(s)"
        case .cancelled: "Cancelled"
        }
    }
}
