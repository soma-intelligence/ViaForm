import CoreGraphics
import Foundation

/// The dimension kinds (`dim.add {kind}`).
enum DimKind: String, CaseIterable, Equatable, Sendable {
    case linear, aligned, angular, radius, diameter, ordinate, chain
}

/// The armed drawing tool. Select is the resting tool; every other one turns clicks on the
/// sheet into one command through `ToolMachine`.
enum DrawingTool: Equatable, Sendable {
    case select, baseView, projectedView, sectionView, detailView, partialView
    case dimension(DimKind)
    case centerMark, centerline, holeCallout, text, bomTable, balloon

    var title: String {
        switch self {
        case .select: String(localized: "Select")
        case .baseView: String(localized: "Base View")
        case .projectedView: String(localized: "Projected View")
        case .sectionView: String(localized: "Section View")
        case .detailView: String(localized: "Detail View")
        case .partialView: String(localized: "Partial View")
        case .dimension(.ordinate): String(localized: "Ordinate")
        case .dimension(.chain): String(localized: "Chain")
        case .dimension: String(localized: "Dimension")
        case .centerMark: String(localized: "Center Mark")
        case .centerline: String(localized: "Centerline")
        case .holeCallout: String(localized: "Hole Callout")
        case .text: String(localized: "Text")
        case .bomTable: String(localized: "Table")
        case .balloon: String(localized: "Balloon")
        }
    }

    var symbol: String {
        switch self {
        case .select: "cursorarrow"
        case .baseView: "square.dashed"
        case .projectedView: "square.on.square.dashed"
        case .sectionView: "rectangle.split.2x1"
        case .detailView: "plus.magnifyingglass"
        case .partialView: "crop"
        case .dimension(.ordinate): "ruler"
        case .dimension(.chain): "link"
        case .dimension: "arrow.left.and.right"
        case .centerMark: "plus.circle"
        case .centerline: "line.diagonal"
        case .holeCallout: "smallcircle.filled.circle"
        case .text: "textformat"
        case .bomTable: "tablecells"
        case .balloon: "1.circle"
        }
    }

    /// Tools whose engine commands ship with milestone M1.
    var availableInM1: Bool { self == .select || self == .baseView || self == .projectedView }
}

/// What the pointer is over when it clicks: a view, and the scene item's owner.
struct PickHit: Equatable, Sendable {
    var view: String?
    var owner: String?
}

/// What a click asks for.
enum ToolStep: Equatable {
    case needMore(String)
    case command(String, [String: Any])
    case cancel

    static func == (a: ToolStep, b: ToolStep) -> Bool {
        switch (a, b) {
        case (.needMore(let x), .needMore(let y)): x == y
        case (.cancel, .cancel): true
        case (.command(let o1, let p1), .command(let o2, let p2)): o1 == o2 && NSDictionary(dictionary: p1).isEqual(to: p2)
        default: false
        }
    }
}

/// The click grammar of the drawing tools, with no UI: points come in paper millimetres, each
/// click answers whether more is needed or which command to run.
struct ToolMachine {
    var tool: DrawingTool = .select
    /// The sheet the clicks land on.
    var sheet: String?
    /// The view a projected view grows from (the selected view when the tool is armed).
    var parent: String?
    /// Base View settings from its dialog: orientation, scale, style, bodies.
    var baseParams: [String: Any] = ["orientation": "front"]

    init(tool: DrawingTool = .select, sheet: String? = nil, parent: String? = nil) {
        self.tool = tool
        self.sheet = sheet
        self.parent = parent
    }

    /// The hint shown when the tool is armed.
    var hint: String {
        switch tool {
        case .select: ""
        case .baseView: String(localized: "Click on the sheet to place the base view")
        case .projectedView: parent == nil ? String(localized: "Click a view to project from") : String(localized: "Click beside the view to place the projected view")
        default: String(localized: "\(tool.title) is not available yet")
        }
    }

    mutating func click(at p: CGPoint, hit: PickHit?) -> ToolStep {
        let at = [Double(p.x), Double(p.y)]
        switch tool {
        case .select:
            return .cancel
        case .baseView:
            guard let sheet else { return .needMore(String(localized: "Add a sheet first")) }
            var params = baseParams
            params["sheet"] = sheet
            params["at"] = at
            return .command("view.base", params)
        case .projectedView:
            guard let parent else {
                if let v = hit?.view {
                    parent = v
                    return .needMore(hint)
                }
                return .needMore(hint)
            }
            if let v = hit?.view, v == parent { return .needMore(hint) }
            return .command("view.projected", ["parent": parent, "at": at])
        default:
            return .needMore(hint)
        }
    }
}
