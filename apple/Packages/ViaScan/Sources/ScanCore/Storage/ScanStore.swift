import Foundation
import Observation

/// File layout of one scan folder.
public struct ScanFolder: Sendable {
    public let url: URL

    public var metadata: URL { url.appendingPathComponent("scan.json") }
    public var raw: URL { url.appendingPathComponent("raw", isDirectory: true) }
    public var keyframes: URL { raw.appendingPathComponent("keyframes", isDirectory: true) }
    public var images: URL { raw.appendingPathComponent("images", isDirectory: true) }
    public var checkpoint: URL { raw.appendingPathComponent("checkpoint", isDirectory: true) }
    public var worldMap: URL { raw.appendingPathComponent("world.armap") }
    public var arkitMesh: URL { raw.appendingPathComponent("arkit_mesh.bin") }
    public var capturedRoom: URL { raw.appendingPathComponent("room.json") }
    public var pointCloud: URL { url.appendingPathComponent("points.ply") }
    public var usdz: URL { url.appendingPathComponent("model.usdz") }
    /// Calibrated Object Capture photos (`PhotoSet`) and Apple's point cloud, for the HD pipeline.
    public var photos: URL { raw.appendingPathComponent("photos.json") }
    public var photoPoints: URL { raw.appendingPathComponent("points.bin") }
    public var parametric: URL { url.appendingPathComponent("parametric.json") }
    public var floorPlan: URL { url.appendingPathComponent("floorplan.json") }
    public var thumbnail: URL { url.appendingPathComponent("thumbnail.jpg") }
    public var exports: URL { url.appendingPathComponent("exports", isDirectory: true) }

    public func mesh(version: Int) -> URL { url.appendingPathComponent("mesh_v\(version).bin") }
    public func texture(version: Int) -> URL { url.appendingPathComponent("texture_v\(version).jpg") }
}

/// All scans on disk. One folder per scan under `Documents/Scans`.
@MainActor
@Observable
public final class ScanStore {
    public private(set) var scans: [Scan] = []
    public let root: URL

    public init(root: URL? = nil) {
        let docs = FileManager.default.urls(for: .documentDirectory, in: .userDomainMask)[0]
        self.root = root ?? docs.appendingPathComponent("Scans", isDirectory: true)
        try? FileManager.default.createDirectory(at: self.root, withIntermediateDirectories: true)
        reload()
    }

    public func folder(_ scan: Scan) -> ScanFolder { folder(id: scan.id) }
    public nonisolated func folder(id: UUID) -> ScanFolder {
        ScanFolder(url: root.appendingPathComponent(id.uuidString, isDirectory: true))
    }

    public func reload() {
        let dirs = (try? FileManager.default.contentsOfDirectory(at: root, includingPropertiesForKeys: nil)) ?? []
        let decoder = JSONDecoder()
        decoder.dateDecodingStrategy = .iso8601
        scans = dirs.compactMap { dir in
            guard let data = try? Data(contentsOf: dir.appendingPathComponent("scan.json")) else { return nil }
            return try? decoder.decode(Scan.self, from: data)
        }
        .sorted { $0.createdAt > $1.createdAt }
    }

    /// Creates the folder and metadata for a new capture.
    public func create(mode: ScanMode, geoTag: GeoTag?) throws -> Scan {
        var scan = Scan(mode: mode)
        scan.geoTag = geoTag
        let f = folder(scan)
        for dir in [f.url, f.raw, f.exports] {
            try FileManager.default.createDirectory(at: dir, withIntermediateDirectories: true)
        }
        try save(scan)
        return scan
    }

    public func save(_ scan: Scan) throws {
        var scan = scan
        scan.updatedAt = Date()
        let encoder = JSONEncoder()
        encoder.dateEncodingStrategy = .iso8601
        encoder.outputFormatting = [.prettyPrinted, .sortedKeys]
        try encoder.encode(scan).write(to: folder(scan).metadata, options: .atomic)
        if let i = scans.firstIndex(where: { $0.id == scan.id }) {
            scans[i] = scan
        } else {
            scans.insert(scan, at: 0)
        }
    }

    public func scan(id: UUID) -> Scan? { scans.first { $0.id == id } }

    public func delete(_ scan: Scan) throws {
        try FileManager.default.removeItem(at: folder(scan).url)
        scans.removeAll { $0.id == scan.id }
    }

    public func rename(_ scan: Scan, to name: String) throws {
        var s = scan
        s.name = name
        try save(s)
    }

    // MARK: Results

    public nonisolated func loadMesh(_ scan: Scan) throws -> ScanMesh {
        let f = folder(id: scan.id)
        var mesh = try ScanMesh(data: Data(contentsOf: f.mesh(version: scan.meshVersion)))
        if !mesh.uvs.isEmpty, let jpeg = try? Data(contentsOf: f.texture(version: scan.meshVersion)),
           let size = ImageDecoding.size(jpeg) {
            mesh.texture = TextureImage(jpeg: jpeg, width: size.x, height: size.y)
        }
        return mesh
    }

    /// Writes a new mesh version and updates stats. Older versions stay on disk for undo.
    public func storeMesh(_ mesh: ScanMesh, in scan: Scan, newVersion: Bool = true) throws -> Scan {
        var s = scan
        if newVersion { s.meshVersion += 1 }
        try mesh.encoded().write(to: folder(s).mesh(version: s.meshVersion), options: .atomic)
        if mesh.hasTexture, let tex = mesh.texture {
            try tex.jpeg.write(to: folder(s).texture(version: s.meshVersion), options: .atomic)
        }
        s.resultKind = .mesh
        s.status = .ready
        s.stats.vertexCount = mesh.vertexCount
        s.stats.triangleCount = mesh.triangleCount
        let b = mesh.bounds
        s.stats.boundsMin = b.min
        s.stats.boundsMax = b.max
        try save(s)
        return s
    }

    /// Stores a point cloud as a mesh file without triangles.
    public func storePoints(_ cloud: PointCloud, in scan: Scan) throws -> Scan {
        var s = scan
        s.meshVersion += 1
        let mesh = ScanMesh(positions: cloud.positions, normals: cloud.hasNormals ? cloud.normals : [], colors: cloud.colors)
        try mesh.encoded().write(to: folder(s).mesh(version: s.meshVersion), options: .atomic)
        s.resultKind = .pointCloud
        s.status = .ready
        s.stats.pointCount = cloud.count
        s.stats.vertexCount = 0
        s.stats.triangleCount = 0
        let b = cloud.bounds
        s.stats.boundsMin = b.min
        s.stats.boundsMax = b.max
        try save(s)
        return s
    }

    /// Steps back to the previous mesh version when it exists.
    public func undoMesh(_ scan: Scan) throws -> Scan? {
        guard scan.meshVersion > 1,
              FileManager.default.fileExists(atPath: folder(scan).mesh(version: scan.meshVersion - 1).path) else { return nil }
        var s = scan
        try? FileManager.default.removeItem(at: folder(scan).mesh(version: scan.meshVersion))
        s.meshVersion -= 1
        let mesh = try loadMesh(s)
        s.stats.vertexCount = mesh.vertexCount
        s.stats.triangleCount = mesh.triangleCount
        s.stats.boundsMin = mesh.bounds.min
        s.stats.boundsMax = mesh.bounds.max
        try save(s)
        return s
    }

    public func saveThumbnail(_ jpeg: Data, for scan: Scan) {
        try? jpeg.write(to: folder(scan).thumbnail, options: .atomic)
    }

    public func keyframeStore(_ scan: Scan) -> KeyframeStore {
        KeyframeStore(directory: folder(scan).keyframes)
    }

    public nonisolated func parametricModel(_ scan: Scan) -> ParametricModel? {
        guard let data = try? Data(contentsOf: folder(id: scan.id).parametric) else { return nil }
        let dec = JSONDecoder()
        dec.dateDecodingStrategy = .iso8601
        return try? dec.decode(ParametricModel.self, from: data)
    }

    public func storeParametric(_ model: ParametricModel, for scan: Scan) throws {
        try ParametricExporters.json(model).write(to: folder(scan).parametric, options: .atomic)
    }

    public func floorPlan(_ scan: Scan) -> FloorPlan? {
        guard let data = try? Data(contentsOf: folder(scan).floorPlan) else { return nil }
        return try? JSONDecoder().decode(FloorPlan.self, from: data)
    }

    public func storeFloorPlan(_ plan: FloorPlan, in scan: Scan) throws -> Scan {
        try JSONEncoder().encode(plan).write(to: folder(scan).floorPlan, options: .atomic)
        var s = scan
        s.hasFloorPlan = true
        try save(s)
        return s
    }

    public func diskSize(_ scan: Scan) -> Int64 {
        let e = FileManager.default.enumerator(at: folder(scan).url, includingPropertiesForKeys: [.fileSizeKey])
        var total: Int64 = 0
        while let u = e?.nextObject() as? URL {
            total += Int64((try? u.resourceValues(forKeys: [.fileSizeKey]).fileSize) ?? 0)
        }
        return total
    }
}
