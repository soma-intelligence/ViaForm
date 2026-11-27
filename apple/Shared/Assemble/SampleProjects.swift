import Foundation

/// The sample projects the apps ship (`Resources/Samples`, written by
/// `cargo run -p viaform-core --example asm_samples`): the desk arm and the HandKit hand as
/// ordinary `.viaform` files whose joints live in the design. A sample opens like any project,
/// then the window is made untitled so Save asks where (the bundle is never written).
enum SampleProjects {
    enum Name: String, CaseIterable {
        case arm, hand

        var product: String {
            switch self {
            case .arm: "Desk Arm"
            case .hand: "HandKit"
            }
        }
    }

    static func url(_ n: Name) -> URL? {
        Bundle.main.url(forResource: n.rawValue, withExtension: "viaform", subdirectory: "Samples")
    }

    /// Opens the sample through `ProjectFiles.open` (which reads its assembly once), then makes
    /// the window untitled: a pipeline of its own under the sample's name, the one the sample
    /// ships when it has a `flow.json`, and nothing edited yet.
    @MainActor static func open(_ n: Name, in c: ProjectFiles.Context) async -> Bool {
        guard let url = url(n), await ProjectFiles.open(url, in: c) else { return false }
        let shipped = await FlowFile.read(from: url, autosave: nil)
        c.flow.newDocument(product: n.product, graph: n.rawValue)
        if let shipped {
            c.flow.sendCommand(["op": "import", "doc": shipped])
            c.flow.sendCommand(["op": "set_product", "name": n.product])
        }
        ProjectFiles.markSaved(c)
        // Untitled now: the renders follow a new document, not the app bundle.
        ProjectFiles.pathChanged(c.design, from: url.path, to: nil, kind: "new")
        return true
    }
}
