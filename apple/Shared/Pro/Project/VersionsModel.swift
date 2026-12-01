import Foundation
import Observation

/// Local project history over the `history.*` engine commands. One repository in the app's
/// own folder (Documents/ViaForm History on iPad, Application Support/ViaForm/History on the
/// Mac), opened in the engine session `versions`.
@MainActor @Observable
final class VersionsModel {
    struct Revision: Identifiable, Hashable {
        let id: String
        let message: String
        let author: String
        let date: Date
        let parents: [String]
        var short: String { String(id.prefix(8)) }
        var title: String { message.split(separator: "\n").first.map(String.init) ?? message }
    }

    struct Branch: Identifiable, Hashable {
        let name: String
        let commit: String
        let current: Bool
        var id: String { name }
    }

    struct Change: Identifiable, Hashable {
        enum Kind: String { case added = "Added", removed = "Removed", modified = "Modified" }
        let path: String
        let kind: Kind
        var id: String { path }
    }

    /// One project file. Text travels as is; other files as base64 under `<name>.base64`.
    struct ProjectFile: Identifiable, Hashable {
        let path: String
        let content: String
        let binaryBytes: Int?
        var id: String { path }
        var isBase64: Bool { path.hasSuffix(Self.base64Suffix) }
        static let base64Suffix = ".base64"
    }

    static let session = "versions"

    private(set) var opened = false
    /// A read only project history that does not exist yet: nothing was saved, nothing to show.
    private(set) var hasNoHistory = false
    private(set) var created = false
    private(set) var headLabel = ""
    private(set) var headCommit: String?
    private(set) var revisions: [Revision] = []
    private(set) var branches: [Branch] = []
    /// Revision id to tag names.
    private(set) var tags: [String: [String]] = [:]
    /// The files of the next commit: HEAD's files plus what the user added.
    var working: [String: String] = [:]
    private(set) var headFiles: [String: String] = [:]
    var error: String?

    /// A project's own history (`<Name>.viaform-data/history`). When set the model reads it and
    /// nothing else: `history.commit` takes text only and would replace every binary entry of
    /// the project (design, zips) with an empty file, so commit, checkout, branch and tag are
    /// off. The history grows through Save.
    var projectHistory: URL?

    var isReadOnly: Bool { projectHistory != nil }

    var path: URL { projectHistory ?? Self.repositoryURL }

    static var repositoryURL: URL {
        let fm = FileManager.default
        #if os(macOS)
        let base = fm.urls(for: .applicationSupportDirectory, in: .userDomainMask).first!
        return base.appendingPathComponent("ViaForm", isDirectory: true)
            .appendingPathComponent("History", isDirectory: true)
        #else
        let base = fm.urls(for: .documentDirectory, in: .userDomainMask).first!
        return base.appendingPathComponent("ViaForm History", isDirectory: true)
        #endif
    }

    /// Paths changed in the working set since HEAD.
    var pendingChanges: [Change] {
        var out: [Change] = []
        for (p, c) in working {
            if let old = headFiles[p] {
                if old != c { out.append(Change(path: p, kind: .modified)) }
            } else {
                out.append(Change(path: p, kind: .added))
            }
        }
        for p in headFiles.keys where working[p] == nil { out.append(Change(path: p, kind: .removed)) }
        return out.sorted { $0.path < $1.path }
    }

    // MARK: Engine

    private func run(_ id: String, _ params: [String: Any] = [:]) async -> Any? {
        var p = params
        p["session"] = Self.session
        // Params cross to the engine as JSON text: plain dictionaries are not Sendable.
        guard let data = try? JSONSerialization.data(withJSONObject: p),
              let json = String(data: data, encoding: .utf8) else {
            error = "Bad params for \(id)."
            return nil
        }
        switch await ProEngine.callText(id, json) {
        case .success(let text):
            return try? JSONSerialization.jsonObject(with: Data(text.utf8), options: [.fragmentsAllowed])
        case .failure(let f):
            error = f.message.isEmpty ? f.code : f.message
            return nil
        }
    }

    func open() async {
        // A project history is read only: opening must not create one (a project never saved has none).
        if isReadOnly {
            guard FileManager.default.fileExists(atPath: path.path) else {
                opened = false; hasNoHistory = true
                return
            }
        }
        hasNoHistory = false
        do {
            try FileManager.default.createDirectory(at: path, withIntermediateDirectories: true)
        } catch {
            self.error = error.localizedDescription
            return
        }
        guard let r = await run("history.init", ["path": path.path]) as? [String: Any] else { return }
        created = r["created"] as? Bool ?? false
        opened = true
        await refresh(resetWorking: true)
    }

    func refresh(resetWorking: Bool = false) async {
        if let b = await run("history.branch") as? [String: Any] {
            let list = b["branches"] as? [[String: Any]] ?? []
            branches = list.compactMap { d in
                guard let n = d["name"] as? String else { return nil }
                return Branch(name: n, commit: d["commit"] as? String ?? "", current: d["current"] as? Bool ?? false)
            }.sorted { $0.name < $1.name }
        }
        if let t = await run("history.tag") as? [String: Any], let map = t["tags"] as? [String: String] {
            var byRev: [String: [String]] = [:]
            for (name, rev) in map { byRev[rev, default: []].append(name) }
            tags = byRev.mapValues { $0.sorted() }
        }
        let current = branches.first { $0.current }
        headLabel = current?.name ?? "detached"
        // An empty history has no HEAD commit: the log fails, which is not an error to show.
        let saved = error
        if let log = await run("history.log", ["limit": 200]) as? [[String: Any]] {
            revisions = log.compactMap(Self.revision)
        } else {
            revisions = []
            error = saved
        }
        headCommit = revisions.first?.id
        if current == nil, let head = headCommit { headLabel = "detached at \(head.prefix(8))" }
        // A new history has HEAD on main but no commit yet, so no branch is listed.
        if current == nil, headCommit == nil, branches.isEmpty { headLabel = "main" }
        headFiles = headCommit == nil ? [:] : await files(at: "HEAD").reduce(into: [:]) { $0[$1.path] = $1.content }
        if resetWorking { working = headFiles }
    }

    private static func revision(_ d: [String: Any]) -> Revision? {
        guard let id = d["id"] as? String, let c = d["commit"] as? [String: Any] else { return nil }
        let author = c["author"] as? [String: Any] ?? [:]
        let time = (author["time"] as? NSNumber)?.doubleValue ?? 0
        return Revision(
            id: id,
            message: c["message"] as? String ?? "",
            author: author["name"] as? String ?? "",
            date: Date(timeIntervalSince1970: time),
            parents: c["parents"] as? [String] ?? [])
    }

    func files(at rev: String) async -> [ProjectFile] {
        guard let r = await run("history.files", ["rev": rev]) as? [String: Any],
              let map = r["files"] as? [String: Any] else { return [] }
        return map.map { k, v in
            if let s = v as? String { return ProjectFile(path: k, content: s, binaryBytes: nil) }
            let n = (v as? [String: Any])?["binary_bytes"] as? Int
            return ProjectFile(path: k, content: "", binaryBytes: n)
        }.sorted { $0.path < $1.path }
    }

    func commit(message: String) async -> Bool {
        guard !isReadOnly else { return false }
        let msg = message.trimmingCharacters(in: .whitespacesAndNewlines)
        guard !msg.isEmpty else { error = "Write a message for the commit."; return false }
        guard await run("history.commit", ["message": msg, "files": working]) != nil else { return false }
        await refresh(resetWorking: true)
        return true
    }

    func createBranch(_ name: String, at rev: String?) async {
        guard !isReadOnly else { return }
        var p: [String: Any] = ["name": name]
        if let rev { p["at"] = rev }
        guard await run("history.branch", p) != nil else { return }
        await refresh()
    }

    func deleteBranch(_ name: String) async {
        guard !isReadOnly else { return }
        guard await run("history.branch", ["name": name, "delete": true]) != nil else { return }
        await refresh()
    }

    func checkout(_ target: String) async {
        guard !isReadOnly else { return }
        guard await run("history.checkout", ["target": target]) != nil else { return }
        await refresh(resetWorking: true)
    }

    func tag(_ name: String, rev: String) async {
        guard !isReadOnly else { return }
        guard await run("history.tag", ["name": name, "rev": rev]) != nil else { return }
        await refresh()
    }

    func diff(old: String, new: String) async -> [Change]? {
        guard let r = await run("history.diff", ["old": old, "new": new]) as? [String: Any] else { return nil }
        let list = r["changes"] as? [[String: Any]] ?? []
        return list.compactMap { d in
            guard let p = d["path"] as? String, let k = Change.Kind(rawValue: d["kind"] as? String ?? "") else { return nil }
            return Change(path: p, kind: k)
        }.sorted { $0.path < $1.path }
    }

    // MARK: Working set

    /// Adds picked files to the next commit. Returns how many were read.
    @discardableResult
    func add(urls: [URL]) -> Int {
        var n = 0
        for url in urls {
            let scoped = url.startAccessingSecurityScopedResource()
            defer { if scoped { url.stopAccessingSecurityScopedResource() } }
            guard let data = try? Data(contentsOf: url) else {
                error = "Could not read \(url.lastPathComponent)."
                continue
            }
            let name = url.lastPathComponent
            if let text = String(data: data, encoding: .utf8) {
                working[name] = text
                working.removeValue(forKey: name + ProjectFile.base64Suffix)
            } else {
                working[name + ProjectFile.base64Suffix] = data.base64EncodedString()
                working.removeValue(forKey: name)
            }
            n += 1
        }
        return n
    }

    func addNote(title: String, body: String) {
        var t = title.trimmingCharacters(in: .whitespacesAndNewlines)
        if t.isEmpty { t = "Note" }
        let safe = t.replacingOccurrences(of: "/", with: "-")
        working["notes/\(safe).md"] = body
    }

    func remove(_ path: String) { working.removeValue(forKey: path) }
    func discardChanges() { working = headFiles }
}
