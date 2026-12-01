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

    func load() async {
        await compat.loadDetail(item: item, project: project)
        await loadUses()
    }

    // MARK: Uses (a firmware's board pinouts)

    /// The board pinouts this firmware item uses, and every one it could use.
    private(set) var uses: [CompatUse] = []
    private(set) var useChoices: [CompatUse] = []

    var isFirmware: Bool { current?.kind == "firmware" }

    func loadUses() async {
        guard isFirmware else { uses = []; useChoices = []; return }
        let r = await compat.uses(of: item)
        uses = r.uses
        // A pinout used before and gone from the board stays listed, so it can be turned off.
        useChoices = r.choices + r.uses.filter { !r.choices.contains($0) }
    }

    func uses(_ u: CompatUse) -> Bool { uses.contains(u) }

    /// Turns one pinout on or off; the firmware's requirement follows with the next save.
    func setUse(_ u: CompatUse, on: Bool) async {
        var next = uses.filter { $0 != u }
        if on { next.append(u) }
        await compat.setUses(next, of: item, project: project)
        guard compat.error == nil else { return }
        uses = next
    }

    /// The row title of a pinout: the board's name and the pinout.
    func title(of u: CompatUse) -> String { "\(label(of: u.item)) \(u.interface)" }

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

    /// Accept only where the engine says it fixes the edge (`acceptable`): a part's or an
    /// assembly's accepted contract that the provider changed. A failed check, a provider that is
    /// gone or a requirement measured on the item itself (a part to part joint) gets a hint.
    func action(for edge: CompatEdge) -> EdgeAction {
        guard edge.state == .broken else { return .none }
        if edge.acceptable { return .accept }
        switch edge.cause {
        case "evidence": return .hint(String(localized: "Fix it and run the check again"))
        case "missing": return .hint(String(localized: "Nothing provides this any more"))
        default: break
        }
        switch compat.items.first(where: { $0.id == edge.requirer })?.kind {
        case "firmware": return .hint(String(localized: "Change the firmware to match"))
        case "cable": return .hint(String(localized: "Edit the cable to match"))
        case "part", "assembly": return .hint(String(localized: "Change the part to match"))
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
