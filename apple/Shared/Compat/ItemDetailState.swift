import Foundation
import Observation

/// What the item sheet shows and does. The sheet and the self test both drive this.
@MainActor @Observable
final class ItemDetailState {
    enum Tab: String, CaseIterable, Identifiable {
        case versions, compatibility
        var id: String { rawValue }
        var title: String { self == .versions ? String(localized: "Versions") : String(localized: "Compatibility") }
    }

    let item: String
    let compat: CompatModel
    let project: URL
    var tab: Tab = .versions
    var verifying = false
    /// Edges accepted in this sheet; they take effect with the next save.
    private(set) var acceptedPending = 0

    init(item: String, compat: CompatModel, project: URL) {
        self.item = item; self.compat = compat; self.project = project
    }

    var current: CompatItem? { compat.items.first { $0.id == item } }

    func load() async { await compat.loadDetail(item: item, project: project) }

    func addTag(_ label: String, to version: CompatVersion?) async {
        await compat.tag(item: item, label: label, vref: version?.vref, project: project)
        guard compat.error == nil else { return }
        await compat.refresh(project: project)
        await load()
    }

    /// What the reasons list offers on an edge: Accept where the requirement is the accepted
    /// contract, else a hint for what to change.
    enum EdgeAction: Equatable {
        case accept
        case hint(String)
        case none
    }

    func action(for edge: CompatEdge) -> EdgeAction {
        guard edge.state == .broken, edge.provider != nil else { return .none }
        if compat.canAccept(requirer: edge.requirer) { return .accept }
        switch compat.items.first(where: { $0.id == edge.requirer })?.kind {
        case "firmware": return .hint(String(localized: "Change the firmware to match"))
        case "cable": return .hint(String(localized: "Edit the cable to match"))
        default: return .none
        }
    }

    /// Accepts what one broken requirement now points at, for its requirer only.
    func accept(_ edge: CompatEdge) async {
        await compat.accept(item: edge.requirer, use: edge.interface)
        guard compat.error == nil else { return }
        acceptedPending += 1
        await compat.loadBroken(project: project)
        await load()
    }

    func verify(design: DesignModel) async {
        verifying = true
        await compat.verify(project: project, design: design)
        verifying = false
        await load()
    }

    /// One row per edge of the graph: the requirer, what it needs and from whom.
    var reasons: [CompatEdge] { compat.edges }

    func label(of id: String?) -> String {
        guard let id else { return String(localized: "nothing") }
        return compat.graph?.nodes.first { $0.item == id }?.label ?? compat.items.first { $0.id == id }?.name ?? id
    }

    var latestGoodLine: String {
        guard let good = compat.latestGood, !good.isEmpty else { return String(localized: "No verified set yet.") }
        let parts = good.sorted { $0.key < $1.key }.map { id, vref -> String in
            let it = compat.items.first { $0.id == id }
            let label = it?.versions.first { $0.vref == vref }?.label ?? vref
            return "\(it?.name ?? id) \(label)"
        }
        return String(localized: "Latest good set: \(parts.joined(separator: ", "))")
    }
}
