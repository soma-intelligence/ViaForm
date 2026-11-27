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

    @MainActor static func open(_ n: Name, in c: ProjectFiles.Context) async -> Bool {
        guard let url = url(n), await ProjectFiles.open(url, in: c) else { return false }
        c.flow.newDocument(product: n.product, graph: n.rawValue)
        c.assemble?.openFrom(url)
        return true
    }
}
