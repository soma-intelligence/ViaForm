import Foundation

/// What the item lists do, on every platform (the Mac Data Panel and the iPad library): the rows,
/// the kind symbols, the project of a window and the firmware import. No file picker here: each
/// platform has its own.
@MainActor
enum CompatItemActions {
    struct Row: Identifiable, Equatable {
        let id: String
        let name: String
        let kind: String
        let symbol: String
        let badge: String
        let dirty: Bool
        let status: VFStatus
        let reason: String
    }

    /// One row per item: kind symbol, name, version badge (its label), worst edge state.
    static func rows(_ items: [CompatItem]) -> [Row] {
        items.map { i in
            Row(id: i.id, name: i.name, kind: i.kind, symbol: symbol(for: i.kind), badge: i.label, dirty: i.dirty,
                status: i.worst.vfStatus, reason: i.worst.title)
        }
    }

    static func symbol(for kind: String) -> String {
        switch kind {
        case "board": "cpu"
        case "firmware": "memorychip"
        case "cable": "cable.connector"
        case "assembly": "square.stack.3d.up"
        case "bought": "shippingbox"
        default: "cube"
        }
    }

    /// The project file the window works on, nil for a plain design.
    static func project(for design: DesignModel) -> URL? {
        guard let c = ProjectFiles.context(for: design), c.flow.isProjectFile, let key = c.flow.documentKey else { return nil }
        return URL(fileURLWithPath: key)
    }

    /// Imports a firmware folder into the firmware item `item` (the selected one), else into a new
    /// item named after the folder. Folders only: the picker is `pickFirmwareFolder`.
    static func importFirmware(folder: URL, into item: String?, compat: CompatModel, project: URL) async {
        compat.error = nil
        var id = item
        if id == nil {
            let name = folder.lastPathComponent
            let new = CompatModel.slug("fw-\(name)")
            // A folder imported before goes into its item again (the files are replaced), not into a second one.
            if compat.items.contains(where: { $0.id == new }) { id = new }
        }
        if id == nil {
            let name = folder.lastPathComponent
            let new = CompatModel.slug("fw-\(name)")
            await compat.add(["id": new, "name": name, "kind": "firmware", "sources": [], "uses": []])
            guard compat.error == nil else { return }
            id = new
        }
        if let id { await compat.importFirmware(item: id, folder: folder) }
        if compat.error == nil { await compat.refresh(project: project) }
    }
}
