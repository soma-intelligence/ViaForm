import Foundation
import simd

public enum ExportUnit: String, Codable, CaseIterable, Sendable, Identifiable {
    case meters
    case millimeters

    public var id: String { rawValue }
    public var scale: Float { self == .meters ? 1 : 1000 }
    public var title: String { self == .meters ? "Meters" : "Millimeters" }
}

public struct ExportOptions: Sendable {
    public var unit: ExportUnit
    /// CAD tools (Fusion, SolidWorks) expect Z up. Scans are Y up.
    public var zUp: Bool
    public var includeColors: Bool

    public init(unit: ExportUnit = .meters, zUp: Bool = false, includeColors: Bool = true) {
        self.unit = unit
        self.zUp = zUp
        self.includeColors = includeColors
    }

    public static let cad = ExportOptions(unit: .millimeters, zUp: true, includeColors: false)

    @inline(__always)
    func map(_ p: SIMD3<Float>) -> SIMD3<Float> {
        let q = zUp ? SIMD3(p.x, -p.z, p.y) : p
        return q * unit.scale
    }

    @inline(__always)
    func mapNormal(_ n: SIMD3<Float>) -> SIMD3<Float> { zUp ? SIMD3(n.x, -n.z, n.y) : n }
}

/// Text and binary mesh writers with no platform dependency.
public enum MeshExporters {
    // MARK: OBJ

    /// OBJ with per-vertex colors (`v x y z r g b`, read by Blender, MeshLab, Fusion).
    public static func obj(_ mesh: ScanMesh, options: ExportOptions = .init(), name: String = "scan", material: String? = nil) -> Data {
        var s = "# SomaScan export, unit: \(options.unit.rawValue)\n"
        s.reserveCapacity(mesh.vertexCount * 60 + mesh.triangleCount * 30)
        let textured = material != nil && mesh.hasTexture
        if textured { s += "mtllib \(name).mtl\n" }
        s += "o \(name)\n"
        let colors = options.includeColors && mesh.hasColors
        for i in 0..<mesh.vertexCount {
            let p = options.map(mesh.positions[i])
            if colors {
                let c = mesh.colors[i]
                s += "v \(f(p.x)) \(f(p.y)) \(f(p.z)) \(f(c.x)) \(f(c.y)) \(f(c.z))\n"
            } else {
                s += "v \(f(p.x)) \(f(p.y)) \(f(p.z))\n"
            }
        }
        let hasNormals = mesh.normals.count == mesh.vertexCount
        if hasNormals {
            for n in mesh.normals {
                let m = options.mapNormal(n)
                s += "vn \(f(m.x)) \(f(m.y)) \(f(m.z))\n"
            }
        }
        if textured {
            // OBJ puts the texture origin bottom left.
            for t in mesh.uvs { s += "vt \(f(t.x)) \(f(1 - t.y))\n" }
            s += "usemtl \(material!)\n"
        }
        for t in 0..<mesh.triangleCount {
            let a = mesh.indices[t * 3] + 1, b = mesh.indices[t * 3 + 1] + 1, c = mesh.indices[t * 3 + 2] + 1
            if textured {
                s += hasNormals ? "f \(a)/\(a)/\(a) \(b)/\(b)/\(b) \(c)/\(c)/\(c)\n" : "f \(a)/\(a) \(b)/\(b) \(c)/\(c)\n"
            } else {
                s += hasNormals ? "f \(a)//\(a) \(b)//\(b) \(c)//\(c)\n" : "f \(a) \(b) \(c)\n"
            }
        }
        return Data(s.utf8)
    }

    /// Material file for a textured OBJ (unlit photographic colour).
    public static func mtl(material: String, texture: String) -> Data {
        Data("newmtl \(material)\nKa 1 1 1\nKd 1 1 1\nKs 0 0 0\nillum 1\nmap_Kd \(texture)\n".utf8)
    }

    // MARK: STL

    public static func stl(_ mesh: ScanMesh, options: ExportOptions = .cad) -> Data {
        var header = Array("SomaScan binary STL, unit \(options.unit.rawValue)".utf8.prefix(80))
        header += [UInt8](repeating: 0x20, count: 80 - header.count)
        var d = Data(header)
        append(&d, UInt32(mesh.triangleCount))
        for t in 0..<mesh.triangleCount {
            let (a, b, c) = mesh.triangle(t)
            let pa = options.map(a), pb = options.map(b), pc = options.map(c)
            var n = simd_cross(pb - pa, pc - pa)
            n = simd_length_squared(n) > 0 ? simd_normalize(n) : .zero
            for v in [n, pa, pb, pc] { append(&d, v.x); append(&d, v.y); append(&d, v.z) }
            append(&d, UInt16(0))
        }
        return d
    }

    // MARK: PLY

    public static func ply(_ mesh: ScanMesh, options: ExportOptions = .init()) -> Data {
        plyData(positions: mesh.positions, normals: mesh.normals.count == mesh.vertexCount ? mesh.normals : [],
                colors: options.includeColors && mesh.hasColors ? mesh.colors : [], indices: mesh.indices, options: options)
    }

    public static func ply(_ cloud: PointCloud, options: ExportOptions = .init()) -> Data {
        plyData(positions: cloud.positions, normals: cloud.hasNormals ? cloud.normals : [],
                colors: cloud.colors.count == cloud.count ? cloud.colors : [], indices: [], options: options)
    }

    static func plyData(positions: [SIMD3<Float>], normals: [SIMD3<Float>], colors: [SIMD3<Float>], indices: [UInt32], options: ExportOptions) -> Data {
        var h = "ply\nformat binary_little_endian 1.0\ncomment SomaScan unit \(options.unit.rawValue)\n"
        h += "element vertex \(positions.count)\nproperty float x\nproperty float y\nproperty float z\n"
        if !normals.isEmpty { h += "property float nx\nproperty float ny\nproperty float nz\n" }
        if !colors.isEmpty { h += "property uchar red\nproperty uchar green\nproperty uchar blue\n" }
        if !indices.isEmpty { h += "element face \(indices.count / 3)\nproperty list uchar uint vertex_indices\n" }
        h += "end_header\n"
        var d = Data(h.utf8)
        d.reserveCapacity(d.count + positions.count * 27 + indices.count / 3 * 13)
        for i in 0..<positions.count {
            let p = options.map(positions[i])
            append(&d, p.x); append(&d, p.y); append(&d, p.z)
            if !normals.isEmpty {
                let n = options.mapNormal(normals[i])
                append(&d, n.x); append(&d, n.y); append(&d, n.z)
            }
            if !colors.isEmpty {
                let c = simd_clamp(colors[i], SIMD3(repeating: 0), SIMD3(repeating: 1)) * 255
                d.append(UInt8(c.x)); d.append(UInt8(c.y)); d.append(UInt8(c.z))
            }
        }
        for t in 0..<(indices.count / 3) {
            d.append(3)
            append(&d, indices[t * 3]); append(&d, indices[t * 3 + 1]); append(&d, indices[t * 3 + 2])
        }
        return d
    }

    // MARK: XYZ

    public static func xyz(_ cloud: PointCloud, options: ExportOptions = .init()) -> Data {
        var s = ""
        s.reserveCapacity(cloud.count * 48)
        let colors = cloud.colors.count == cloud.count
        for i in 0..<cloud.count {
            let p = options.map(cloud.positions[i])
            if colors {
                let c = cloud.colors[i] * 255
                s += "\(f(p.x)) \(f(p.y)) \(f(p.z)) \(Int(c.x)) \(Int(c.y)) \(Int(c.z))\n"
            } else {
                s += "\(f(p.x)) \(f(p.y)) \(f(p.z))\n"
            }
        }
        return Data(s.utf8)
    }

    // MARK: Helpers

    @inline(__always)
    static func f(_ v: Float) -> String { String(format: "%.5f", v) }

    @inline(__always)
    static func append<T>(_ d: inout Data, _ v: T) {
        withUnsafeBytes(of: v) { d.append(contentsOf: $0) }
    }
}
