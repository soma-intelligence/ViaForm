import Foundation
import Observation

// MARK: - Value types

/// The state of one edge (one requirement checked against its provider).
enum CompatEdgeState: String, Sendable {
    case verified, compatible, broken, unknown

    var vfStatus: VFStatus {
        switch self {
        case .verified: .current
        case .compatible: .running
        case .broken: .failed
        case .unknown: .empty
        }
    }

    var title: String {
        switch self {
        case .verified: String(localized: "Verified")
        case .compatible: String(localized: "Compatible")
        case .broken: String(localized: "Broken")
        case .unknown: String(localized: "Unknown")
        }
    }
}

/// One check run on one version (interference, DRC, fea.stress, firmware tests) and how it ended.
struct CompatCheck: Hashable {
    let check: String
    let passed: Bool
    let date: Date

    init?(_ d: [String: Any]) {
        guard let check = d["check"] as? String else { return nil }
        self.check = check
        passed = (d["result"] as? String) == "pass"
        date = Date(timeIntervalSince1970: (d["date"] as? NSNumber)?.doubleValue ?? 0)
    }
}

struct CompatVersion: Identifiable, Hashable {
    let vref: String
    let label: String
    let number: Int
    let commit: String
    let date: Date
    let tags: [String]
    /// The message of the save that first held this version.
    let message: String
    let checks: [CompatCheck]
    var id: String { vref }

    init?(_ d: [String: Any]) {
        guard let vref = d["vref"] as? String else { return nil }
        self.vref = vref
        label = d["label"] as? String ?? ""
        number = (d["number"] as? NSNumber)?.intValue ?? 0
        commit = d["commit"] as? String ?? ""
        date = Date(timeIntervalSince1970: (d["date"] as? NSNumber)?.doubleValue ?? 0)
        tags = d["tags"] as? [String] ?? []
        message = d["message"] as? String ?? ""
        checks = (d["checks"] as? [[String: Any]] ?? []).compactMap(CompatCheck.init)
    }
}

struct CompatItem: Identifiable, Hashable {
    let id: String
    let kind: String
    let name: String
    let current: String?
    let label: String
    let number: Int
    let dirty: Bool
    let worst: CompatEdgeState
    /// The broken requirements Accept can fix, from the same edges `worst` rests on.
    let brokenRequirements: [String]
    let versions: [CompatVersion]

    init?(_ d: [String: Any]) {
        guard let id = d["id"] as? String else { return nil }
        self.id = id
        kind = d["kind"] as? String ?? "part"
        name = d["name"] as? String ?? id
        current = d["current"] as? String
        label = d["label"] as? String ?? ""
        number = (d["number"] as? NSNumber)?.intValue ?? 0
        dirty = d["dirty"] as? Bool ?? false
        worst = CompatEdgeState(rawValue: d["worst"] as? String ?? "") ?? .unknown
        brokenRequirements = d["broken_requirements"] as? [String] ?? []
        versions = (d["versions"] as? [[String: Any]] ?? []).compactMap(CompatVersion.init)
    }
}

struct CompatEdge: Identifiable, Hashable {
    /// Item ids (`requirer_item`, `provider_item`); the version refs are `requirerRef` and `providerRef`.
    let requirer: String
    let provider: String?
    let requirerRef: String
    let providerRef: String?
    let interface: String
    let state: CompatEdgeState
    let reason: String?
    /// Why a broken edge is broken: "contract", "evidence" (a check failed) or "missing".
    let cause: String?
    /// The engine can fix the edge with Accept (a part's or an assembly's accepted contract).
    let acceptable: Bool
    var id: String { "\(requirerRef)>\(providerRef ?? "-")#\(interface)" }

    init?(_ d: [String: Any]) {
        guard let r = d["requirer_item"] as? String ?? d["requirer"] as? String else { return nil }
        requirer = r
        provider = d["provider_item"] as? String
        requirerRef = d["requirer"] as? String ?? r
        providerRef = d["provider"] as? String
        interface = d["interface"] as? String ?? ""
        state = CompatEdgeState(rawValue: d["state"] as? String ?? "") ?? .unknown
        reason = d["reason"] as? String
        cause = d["cause"] as? String
        acceptable = d["acceptable"] as? Bool ?? false
    }
}

struct CompatBreak: Identifiable, Hashable {
    let requirer: String
    let provider: String
    let interface: String
    let reason: String
    var id: String { "\(requirer)>\(provider)#\(interface)" }

    init?(_ d: [String: Any]) {
        guard let r = d["requirer"] as? String else { return nil }
        requirer = r
        provider = d["provider"] as? String ?? ""
        interface = d["interface"] as? String ?? ""
        reason = d["reason"] as? String ?? ""
    }
}

/// One interface of another item that an item uses (a firmware's board pinout).
struct CompatUse: Hashable, Identifiable {
    let item: String
    let interface: String
    var id: String { "\(item)#\(interface)" }

    init(item: String, interface: String) { self.item = item; self.interface = interface }

    init?(_ d: [String: Any]) {
        guard let item = d["item"] as? String, let interface = d["interface"] as? String else { return nil }
        self.init(item: item, interface: interface)
    }
}

struct CompatGraph: Equatable {
    struct Node: Identifiable, Hashable {
        let id: String
        let item: String
        let kind: String
        let label: String
    }
    var nodes: [Node]
    var edges: [CompatEdge]
}

// MARK: - Model

/// What the Versions screen, the Data Panel and the item sheets show about compatibility.
/// Every action is an engine command run off the main actor; nothing here matches contracts.
@MainActor @Observable
final class CompatModel {
    private final class Slot {
        weak var design: DesignModel?
        let model: CompatModel
        init(_ d: DesignModel, _ m: CompatModel) { design = d; model = m }
    }
    private static var registry: [ObjectIdentifier: Slot] = [:]

    /// The compat model of `design` (one per window), made on first use.
    static func of(_ design: DesignModel) -> CompatModel {
        registry = registry.filter { $0.value.design != nil }
        if let s = registry[ObjectIdentifier(design)] { return s.model }
        let m = CompatModel()
        m.design = design
        registry[ObjectIdentifier(design)] = Slot(design, m)
        return m
    }

    /// `<path>-data/history`, next to the renders (`<Name>.viaform-data`).
    nonisolated static func historyURL(for project: URL) -> URL {
        URL(fileURLWithPath: project.path + "-data", isDirectory: true).appendingPathComponent("history", isDirectory: true)
    }

    /// The entries the compat stage rewrites in full.
    nonisolated static let ownedEntries = ["items/", "compat/interfaces/", "firmware/", "cables/"]

    /// The engine handle of the project the window shows; a new one when it opens another
    /// project or a new design (`reset`).
    private(set) var engine = CompatEngine()
    /// Counts the resets: a reply from before the last reset is dropped.
    private var epoch = 0

    /// The window's design. The items are read against it, so a part reads as changed only when
    /// its bodies changed (without the live design a part cannot be extracted at all).
    private(set) weak var design: DesignModel?

    /// The project file the items were last read from or saved to.
    private(set) var project: URL?
    private(set) var items: [CompatItem] = []
    var selected: String?
    private(set) var edges: [CompatEdge] = []
    private(set) var graph: CompatGraph?
    private(set) var latestGood: [String: String]?
    private(set) var timeline: [CompatVersion] = []
    private(set) var usedBy: [(item: String, interface: String, vrefs: [String])] = []
    var error: String?

    init() {}

    // MARK: Engine

    /// Runs one op off the main actor; nil with `error` set when it fails.
    private func run(_ op: String, _ params: [String: Any] = [:], design: DesignModel? = nil, quiet: Bool = false, generation: Int? = nil) async -> Any? {
        let json = CompatEngine.encode(params)
        let engine = engine
        let cad = design?.engine
        let mine = epoch
        let reply = await Task.detached { engine.callText(op, json, design: cad) }.value
        // The window moved to another project while this ran: its answer belongs to the old one.
        guard mine == epoch else { return nil }
        do {
            return try CompatEngine.parse(reply)
        } catch {
            // A load that a newer one replaced stays quiet.
            if !quiet, generation == nil || generation == detailGeneration { self.error = error.localizedDescription }
            return nil
        }
    }

    private static func dicts(_ v: Any?) -> [[String: Any]] { v as? [[String: Any]] ?? [] }

    /// The window opened another project or a new design: nothing of the last one stays, not
    /// its items, its pending edits nor its last extraction (a fresh engine handle).
    func reset() {
        epoch += 1
        detailGeneration += 1
        engine = CompatEngine()
        project = nil; items = []; selected = nil; edges = []; graph = nil; latestGood = nil; timeline = []; usedBy = []
        brokenRequirements = [:]
        error = nil
    }

    // MARK: Items

    /// Reads the items, from the history and, with `project`, from the working copy.
    func refresh(project: URL?) async {
        guard let project else { items = []; return }
        self.project = project
        let history = Self.historyURL(for: project)
        var p: [String: Any] = ["history": history.path]
        if FileManager.default.fileExists(atPath: project.path) { p["project"] = project.path }
        guard let list = await run("compat.items", p, design: design) else { return }
        items = Self.dicts(list).compactMap(CompatItem.init)
        if let s = selected, !items.contains(where: { $0.id == s }) { selected = nil }
        // The Accept counts come with the items (a save refreshes them): no graph per item.
        setBroken(from: items)
    }

    /// Items found in the project and not yet added.
    func discover(project: URL) async -> [CompatItem] {
        guard let r = await run("compat.discover", ["project": project.path]) as? [String: Any] else { return [] }
        return Self.dicts(r["items"]).compactMap(CompatItem.init)
    }

    /// Adds every item `discover` found, then refreshes.
    func addSuggested(project: URL) async {
        error = nil
        guard let r = await run("compat.discover", ["project": project.path]) as? [String: Any] else { return }
        for item in Self.dicts(r["items"]) {
            guard await run("compat.item.add", ["item": item]) != nil else { return }
        }
        await refresh(project: project)
    }

    func add(_ item: [String: Any]) async {
        error = nil
        _ = await run("compat.item.add", ["item": item])
    }

    func remove(_ id: String) async {
        error = nil
        guard await run("compat.item.remove", ["id": id]) != nil else { return }
        items.removeAll { $0.id == id }
        if selected == id { selected = nil }
    }

    func importFirmware(item: String, folder: URL) async {
        error = nil
        let scoped = folder.startAccessingSecurityScopedResource()
        defer { if scoped { folder.stopAccessingSecurityScopedResource() } }
        _ = await run("compat.firmware.import", ["item": item, "folder": folder.path])
    }

    func cableFrom(connector: String, board: String, project: URL) async {
        error = nil
        let id = Self.slug("cable-\(board)-\(connector)")
        _ = await run("compat.cable.from_connector", ["id": id, "name": "\(connector) cable", "board": board, "connector": connector, "project": project.path])
        await refresh(project: project)
    }

    func accept(item: String, use: String) async {
        error = nil
        _ = await run("compat.accept", ["item": item, "use": use])
    }

    /// The broken requirements of `item`, per item, for the items whose worst edge is broken.
    /// The Data Panel's Accept Changes title counts them.
    private(set) var brokenRequirements: [String: [String]] = [:]
    /// How many times the counts were read (the self test watches that a refresh reads them).
    private(set) var brokenLoads = 0

    private func setBroken(from items: [CompatItem]) {
        brokenLoads += 1
        brokenRequirements = Dictionary(uniqueKeysWithValues: items.filter { !$0.brokenRequirements.isEmpty }.map { ($0.id, $0.brokenRequirements) })
    }

    /// Reads the broken requirement names Accept can fix, per item, from the last extraction (one
    /// light call, no extraction). Used after an Accept, which changes them without a refresh.
    func loadBroken(project: URL) async {
        let history = Self.historyURL(for: project).path
        guard let r = await run("compat.broken", ["history": history], quiet: true) as? [String: [String]] else { return }
        brokenLoads += 1
        brokenRequirements = r.filter { !$0.value.isEmpty }
    }

    /// The same counts the way they were read before (one depth-1 graph per broken item), for the
    /// self test that compares the two.
    func brokenByGraphs(project: URL) async -> [String: [String]] {
        var found: [String: [String]] = [:]
        for item in items where item.worst == .broken && canAccept(requirer: item.id) {
            if let names = await brokenNames(of: item.id, project: project, quiet: true), !names.isEmpty { found[item.id] = names }
        }
        return found
    }

    /// Accept only helps where the requirement IS the accepted contract: a part's board outline and
    /// holes, an assembly's envelopes. A cable's pins come from its own ends and a firmware's from
    /// its source, so those edges stay broken until the cable or firmware changes.
    func canAccept(requirer id: String) -> Bool {
        guard let kind = items.first(where: { $0.id == id })?.kind else { return false }
        return kind == "part" || kind == "assembly"
    }

    private func brokenNames(of item: String, project: URL, quiet: Bool) async -> [String]? {
        guard canAccept(requirer: item) else { return [] }
        let history = Self.historyURL(for: project).path
        guard let g = await run("compat.graph", ["history": history, "root": item, "depth": 1], quiet: quiet) as? [String: Any] else { return nil }
        return Self.dicts(g["edges"]).compactMap(CompatEdge.init)
            .filter { $0.requirer == item && $0.state == .broken && $0.acceptable }.map(\.interface)
    }

    /// Accepts what every broken requirement of `item` now points at (the Data Panel's Accept
    /// N Changes). The change reaches the history with the next save.
    func acceptBroken(item: String, project: URL) async {
        error = nil
        guard let names = await brokenNames(of: item, project: project, quiet: false) else { return }
        for name in names {
            await accept(item: item, use: name)
            if error != nil { return }
        }
        await refresh(project: project)
    }

    /// Names a version of `item`: `vref` or, without one, its current version.
    func tag(item: String, label: String, vref: String?, project: URL) async {
        error = nil
        var p: [String: Any] = ["item": item, "label": label, "history": Self.historyURL(for: project).path]
        if let vref { p["vref"] = vref }
        _ = await run("compat.tag", p)
    }

    /// Each `loadDetail` takes a number; a load that finds a newer one started drops what it read.
    private var detailGeneration = 0

    /// Timeline, where used, graph (depth 2) and edges of one item.
    func loadDetail(item: String, project: URL) async {
        // A failure must not leave the previous item's timeline or graph on screen.
        error = nil
        timeline = []; usedBy = []; graph = nil; edges = []; latestGood = nil
        detailGeneration += 1
        let mine = detailGeneration
        let history = Self.historyURL(for: project).path
        var versions: [CompatVersion] = [], used: [(item: String, interface: String, vrefs: [String])] = []
        var newGraph: CompatGraph?, good: [String: String]?
        if let t = await run("compat.timeline", ["history": history, "item": item], generation: mine) as? [String: Any] {
            versions = Self.dicts(t["versions"]).compactMap(CompatVersion.init)
        }
        guard mine == detailGeneration else { return }
        if let cur = items.first(where: { $0.id == item })?.current,
           let w = await run("compat.where_used", ["history": history, "item": item, "vref": cur], generation: mine) as? [String: Any] {
            used = Self.dicts(w["used_by"]).map { ($0["item"] as? String ?? "", $0["interface"] as? String ?? "", $0["vrefs"] as? [String] ?? []) }
        }
        guard mine == detailGeneration else { return }
        if let g = await run("compat.graph", ["history": history, "root": item, "depth": 2], generation: mine) as? [String: Any] {
            let nodes = Self.dicts(g["nodes"]).compactMap { d -> CompatGraph.Node? in
                guard let id = d["id"] as? String, let it = d["item"] as? String else { return nil }
                return CompatGraph.Node(id: id, item: it, kind: d["kind"] as? String ?? "part", label: d["label"] as? String ?? it)
            }
            newGraph = CompatGraph(nodes: nodes, edges: Self.dicts(g["edges"]).compactMap(CompatEdge.init))
        }
        guard mine == detailGeneration else { return }
        let reply = await run("compat.latest_good", ["history": history, "root": item], generation: mine)
        good = (reply as? [String: Any])?["versions"] as? [String: String]
        guard mine == detailGeneration else { return }
        // One assignment at the end: the screen never shows half of one item and half of another.
        timeline = versions; usedBy = used; graph = newGraph; edges = newGraph?.edges ?? []; latestGood = good
    }

    /// Records assembly interference as evidence between the items' components.
    func verify(project: URL, design: DesignModel) async {
        error = nil
        let history = Self.historyURL(for: project).path
        guard let r = await run("compat.verify", ["project": project.path, "history": history], design: design) as? [String: Any] else { return }
        edges = Self.dicts(r["edges"]).compactMap(CompatEdge.init)
        await refresh(project: project)
    }

    /// What a check ran on, for its evidence: the live design (a check of the open design, read
    /// again now so the evidence names that version) or the saved file (Make checks the file).
    enum Tested { case live, file }

    /// Adds evidence for the next record, pinned to the versions the check ran on: the window's
    /// project read with the live design (`.live`) or as saved (`.file`). `quiet` (the check
    /// hooks) keeps a refusal out of `error`: evidence for an item that has no version yet
    /// (nothing saved so far), or a window that has not read a project yet, is simply dropped.
    func addEvidence(_ list: [[String: Any]], quiet: Bool = false, tested: Tested = .live) async {
        guard !list.isEmpty, let design, let project else { return }
        var p: [String: Any] = ["evidence": list, "project": project.path]
        if tested == .file { p["versions"] = "file" }
        if let r = await run("compat.evidence.add", p, design: tested == .live ? design : nil, quiet: quiet) as? [String: Any] {
            evidenceAdded += (r["added"] as? NSNumber)?.intValue ?? 0
        }
    }

    /// Evidence entries the engine accepted since this model was made (the self test watches it).
    private(set) var evidenceAdded = 0

    /// Self test only: makes the next stages fail, as a project the engine cannot read would.
    nonisolated(unsafe) static var failStageForTests = false

    /// The part items (a body, a component) named `name`.
    func partItem(named name: String) -> String? {
        items.first { $0.kind == "part" && $0.name == name }?.id
    }

    /// The first item of `kind` ("board", "assembly", "part").
    func firstItem(kind: String) -> String? { items.first { $0.kind == kind }?.id }

    // MARK: Save hooks

    /// Before a save finishes: writes the compat entries into the staging file. The breaks the
    /// save causes, or nil when the stage failed (`error` set; the save carries the old entries).
    /// `source` is the project the save came from (nil for a new or plain design): the stage
    /// starts from its compat entries.
    func stage(staging: URL, project: URL, source: URL? = nil, design: DesignModel) async -> [CompatBreak]? {
        let history = Self.historyURL(for: project).path
        if Self.failStageForTests { error = "compat.stage failed (self test)"; return nil }
        var p: [String: Any] = ["staging": staging.path, "history": history]
        if let source { p["source"] = source.path }
        guard let r = await run("compat.stage", p, design: design) as? [String: Any] else { return nil }
        return Self.dicts(r["breaks"]).compactMap(CompatBreak.init)
    }

    /// After the file is in place: with `staged`, the pending edits are in it and go; without
    /// (the stage failed), they wait for the next save. The state follows the file (Save As).
    func saved(project: URL, staged: Bool) async {
        self.project = project
        _ = await run("compat.saved", ["project": project.path, "staged": staged], quiet: true)
    }

    /// The board pinouts a firmware item can use, and the ones it uses now.
    func uses(of item: String) async -> (uses: [CompatUse], choices: [CompatUse]) {
        guard let r = await run("compat.uses", ["item": item]) as? [String: Any] else { return ([], []) }
        return (Self.dicts(r["uses"]).compactMap(CompatUse.init), Self.dicts(r["choices"]).compactMap(CompatUse.init))
    }

    /// Sets what `item` uses; it takes effect with the next save.
    func setUses(_ uses: [CompatUse], of item: String, project: URL) async {
        error = nil
        guard await run("compat.uses.set", ["item": item, "uses": uses.map { ["item": $0.item, "interface": $0.interface] }]) != nil else { return }
        await refresh(project: project)
    }

    /// After a save: one history commit of the saved project, none when nothing changed.
    func record(project: URL, message: String) async {
        let history = Self.historyURL(for: project)
        try? FileManager.default.createDirectory(at: history.deletingLastPathComponent(), withIntermediateDirectories: true)
        _ = await run("compat.record", ["project": project.path, "history": history.path, "message": message])
    }

    // MARK: History on Save As

    /// What Save As did with the destination's history (`compat.history.adopt`).
    struct HistoryAdoption {
        var copied = false
        var backup: String?
        var error: String?
    }

    /// Save As from `source` to `dest`: the source's history comes along when the destination has
    /// none; with one, `replace` false keeps it and true moves it aside and copies the source's
    /// (`settleHistory` deletes the old one once the save is in place, or puts it back).
    func adoptHistory(from source: URL?, to dest: URL, replace: Bool) async -> HistoryAdoption {
        guard let source, source.path != dest.path else { return HistoryAdoption() }
        let (reply, failure) = await historyCall("compat.history.adopt", ["from": source.path, "to": dest.path, "replace": replace])
        guard let r = reply as? [String: Any] else { return HistoryAdoption(error: failure) }
        return HistoryAdoption(copied: r["copied"] as? Bool ?? false, backup: r["backup"] as? String, error: nil)
    }

    func settleHistory(_ a: HistoryAdoption, to dest: URL, ok: Bool) async {
        guard a.copied || a.backup != nil else { return }
        var p: [String: Any] = ["to": dest.path, "copied": a.copied, "ok": ok]
        if let b = a.backup { p["backup"] = b }
        _ = await historyCall("compat.history.settle", p)
    }

    /// An engine call that keeps its error text for the caller and is never dropped by a reset
    /// (a save finishes what it started).
    private func historyCall(_ op: String, _ params: [String: Any]) async -> (Any?, String?) {
        let json = CompatEngine.encode(params)
        let engine = engine
        let reply = await Task.detached { engine.callText(op, json, design: nil) }.value
        do { return (try CompatEngine.parse(reply), nil) } catch { return (nil, error.localizedDescription) }
    }

    // MARK: Helpers

    /// A ref safe id: lowercase letters, digits, `.`, `-`, `_`.
    nonisolated static func slug(_ s: String) -> String {
        var out = ""
        for ch in s.lowercased() {
            if ch.isASCII, ch.isLetter || ch.isNumber || ch == "." || ch == "_" { out.append(ch) }
            else if !out.hasSuffix("-") { out.append("-") }
        }
        let t = out.trimmingCharacters(in: CharacterSet(charactersIn: "-"))
        // The engine's slug gives "part" for an empty name too.
        return String((t.isEmpty ? "part" : t).prefix(80))
    }
}
