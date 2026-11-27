import Foundation

/// One saved rendering in the project's renders folder. File names are relative to it.
struct RenderRecord: Codable, Identifiable, Equatable {
    let id: UUID
    var name: String
    let png: String
    var exr: String?
    let width: Int
    let height: Int
    let samples: Int
    let method: String
    let seconds: Double
    let sceneGeneration: Int
    let designRevision: String?
    let created: Date
    var pinned: Bool
}

enum RenderStoreError: Error, LocalizedError {
    case newerIndex(Int)

    var errorDescription: String? {
        switch self {
        case .newerIndex(let v): String(localized: "The renders index was written by a newer ViaForm (version \(v)); it is left as it is.")
        }
    }
}

/// The renders kept beside the project: `Name.viaform-data/renders/`, with `index.json`
/// listing each image's size, samples, time and design revision. An unsaved project keeps
/// them in a temporary folder until it gets a path (`adopt(projectPath:)`).
@MainActor
final class RenderStore {
    private(set) var folder: URL
    private(set) var records: [RenderRecord] = []
    /// The index on disk came from a newer app: read nothing, write nothing.
    private(set) var foreignVersion: Int?

    static let indexVersion = 1
    private static let indexName = "index.json"

    private struct Index: Codable {
        var version: Int
        var renders: [RenderRecord]
    }

    init(projectPath: String?) {
        folder = Self.folder(projectPath: projectPath)
        load()
    }

    /// For tests: a store on a given folder.
    init(folder: URL) {
        self.folder = folder
        load()
    }

    /// `/a/b/Foo.viaform` keeps its renders in `/a/b/Foo.viaform-data/renders`; an unsaved
    /// project in a fresh temporary folder.
    static func folder(projectPath: String?) -> URL {
        if let projectPath {
            return URL(fileURLWithPath: projectPath + "-data", isDirectory: true).appendingPathComponent("renders", isDirectory: true)
        }
        return FileManager.default.temporaryDirectory.appendingPathComponent("ViaForm Renders", isDirectory: true)
            .appendingPathComponent(UUID().uuidString, isDirectory: true).appendingPathComponent("renders", isDirectory: true)
    }

    var isTemporary: Bool { folder.path.hasPrefix(FileManager.default.temporaryDirectory.path) }

    func url(of file: String) -> URL { folder.appendingPathComponent(file) }

    private var indexURL: URL { folder.appendingPathComponent(Self.indexName) }

    private static func decoder() -> JSONDecoder {
        let d = JSONDecoder()
        d.dateDecodingStrategy = .iso8601
        return d
    }

    private static func encoder() -> JSONEncoder {
        let e = JSONEncoder()
        e.dateEncodingStrategy = .iso8601
        e.outputFormatting = [.prettyPrinted, .sortedKeys]
        return e
    }

    private static func read(_ url: URL) -> (records: [RenderRecord], foreign: Int?) {
        guard let data = try? Data(contentsOf: url) else { return ([], nil) }
        if let head = try? JSONSerialization.jsonObject(with: data) as? [String: Any], let v = head["version"] as? Int, v > indexVersion {
            return ([], v)
        }
        return ((try? decoder().decode(Index.self, from: data))?.renders ?? [], nil)
    }

    private func load() {
        (records, foreignVersion) = Self.read(indexURL)
    }

    private func ensureFolder() throws {
        try FileManager.default.createDirectory(at: folder, withIntermediateDirectories: true)
    }

    private func save() throws {
        if let v = foreignVersion { throw RenderStoreError.newerIndex(v) }
        try ensureFolder()
        let data = try Self.encoder().encode(Index(version: Self.indexVersion, renders: records))
        try data.write(to: indexURL, options: .atomic)
    }

    /// A free file for a new image: `<stem>-r<generation>-<yyyyMMdd-HHmmss>.<ext>`, then `-2`,
    /// `-3`... Creates the folder when it is missing (it may have been deleted).
    func newFileURL(stem: String, sceneGeneration: Int, ext: String) -> URL {
        try? ensureFolder()
        let f = DateFormatter()
        f.locale = Locale(identifier: "en_US_POSIX")
        f.dateFormat = "yyyyMMdd-HHmmss"
        let safe = Self.safeStem(stem)
        let base = "\(safe)-r\(sceneGeneration)-\(f.string(from: Date()))"
        var name = "\(base).\(ext)"
        var n = 2
        while FileManager.default.fileExists(atPath: url(of: name).path) {
            name = "\(base)-\(n).\(ext)"
            n += 1
        }
        return url(of: name)
    }

    static func safeStem(_ s: String) -> String {
        let bad = CharacterSet(charactersIn: "/\\:?*\"<>|").union(.controlCharacters)
        let cleaned = s.unicodeScalars.map { bad.contains($0) ? "-" : String($0) }.joined().trimmingCharacters(in: .whitespaces)
        return cleaned.isEmpty ? "Render" : String(cleaned.prefix(80))
    }

    func append(_ r: RenderRecord) throws {
        if let v = foreignVersion { throw RenderStoreError.newerIndex(v) }
        records.append(r)
        do { try save() } catch { records.removeLast(); throw error }
    }

    func setPinned(_ id: UUID, _ on: Bool) throws {
        guard let i = records.firstIndex(where: { $0.id == id }) else { return }
        records[i].pinned = on
        try save()
    }

    func record(_ id: UUID) -> RenderRecord? { records.first { $0.id == id } }

    /// Moves the record's files to the Trash (or removes them where there is none, as in the
    /// iPad app's container) and forgets the record.
    func discard(_ id: UUID) throws {
        guard let i = records.firstIndex(where: { $0.id == id }) else { return }
        let r = records[i]
        for file in [r.png, r.exr].compactMap({ $0 }) {
            let u = url(of: file)
            guard FileManager.default.fileExists(atPath: u.path) else { continue }
            #if os(macOS)
            do { try FileManager.default.trashItem(at: u, resultingItemURL: nil) } catch { try FileManager.default.removeItem(at: u) }
            #else
            try FileManager.default.removeItem(at: u)
            #endif
        }
        records.remove(at: i)
        try save()
    }

    /// The project got a path: move every file and the index into its renders folder, merging
    /// with an index already there and renaming files whose names clash.
    func adopt(projectPath: String) throws {
        let target = Self.folder(projectPath: projectPath)
        guard target.standardizedFileURL != folder.standardizedFileURL else { return }
        let fm = FileManager.default
        try fm.createDirectory(at: target, withIntermediateDirectories: true)
        let existing = Self.read(target.appendingPathComponent(Self.indexName))
        if let v = existing.foreign { throw RenderStoreError.newerIndex(v) }
        var merged = existing.records
        for var r in records {
            var png = r.png
            var exr = r.exr
            png = try Self.move(url(of: r.png), into: target)
            if let e = r.exr { exr = try Self.move(url(of: e), into: target) }
            r = RenderRecord(id: r.id, name: r.name, png: png, exr: exr, width: r.width, height: r.height, samples: r.samples, method: r.method,
                             seconds: r.seconds, sceneGeneration: r.sceneGeneration, designRevision: r.designRevision, created: r.created, pinned: r.pinned)
            if !merged.contains(where: { $0.id == r.id }) { merged.append(r) }
        }
        let old = folder
        folder = target
        records = merged
        foreignVersion = nil
        try save()
        try? fm.removeItem(at: old.appendingPathComponent(Self.indexName))
    }

    /// Moves `file` into `folder`, renaming it with `-2`, `-3`... on a clash; answers its new name.
    private static func move(_ file: URL, into folder: URL) throws -> String {
        let fm = FileManager.default
        let ext = file.pathExtension
        let stem = file.deletingPathExtension().lastPathComponent
        var name = file.lastPathComponent
        var n = 2
        while fm.fileExists(atPath: folder.appendingPathComponent(name).path) {
            name = "\(stem)-\(n).\(ext)"
            n += 1
        }
        if fm.fileExists(atPath: file.path) { try fm.moveItem(at: file, to: folder.appendingPathComponent(name)) }
        return name
    }
}
