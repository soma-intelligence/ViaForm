import Foundation

/// One joint of the open design as the browser, the timeline and the inspectors list it
/// ("Rev1", "Slider2"), read from SolidCraft's `joint.inspect`.
struct DesignJointRow: Identifiable, Equatable {
    var id: Int
    var name: String
    /// The engine's type: rigid, revolute, slider, cylindrical, pin_slot, planar, ball or a relation.
    var type: String
    /// The occurrences it joins, side a then side b ("Base:1", "Arm:1").
    var occurrences: [String]
    /// Its first value (deg or mm); nil for a rigid joint.
    var value: Double?
    var unit: String
    var suppressed: Bool

    /// An SF Symbol for the joint's type (the same in the browser, the timeline and the iPad).
    var symbol: String { DesignJointList.symbol(type) }
    /// The type as a word ("Revolute", "Pin-Slot").
    var typeTitle: String { DesignJointList.title(type) }
}

enum DesignJointList {
    /// The design's joints, in the engine's order. Reads only: nothing changes.
    @MainActor static func load(_ model: DesignModel) -> [DesignJointRow] {
        guard let r = try? model.engine.execute("joint.inspect", [:]) as? [String: Any] else { return [] }
        return (r["joints"] as? [[String: Any]] ?? []).compactMap { j in
            guard let id = (j["id"] as? NSNumber)?.intValue, let name = j["name"] as? String else { return nil }
            let first = (j["values"] as? [[String: Any]])?.first
            let occ = ["a", "b"].compactMap { (j[$0] as? [String: Any])?["occurrence_name"] as? String }
            return DesignJointRow(id: id, name: name, type: j["type"] as? String ?? "", occurrences: occ,
                                  value: (first?["value"] as? NSNumber)?.doubleValue, unit: first?["unit"] as? String ?? "",
                                  suppressed: j["suppressed"] as? Bool ?? false)
        }
    }

    static func symbol(_ type: String) -> String {
        switch type {
        case "rigid": "lock"
        case "revolute": "arrow.triangle.2.circlepath"
        case "slider": "arrow.left.and.right"
        case "cylindrical": "cylinder"
        case "pin_slot": "capsule"
        case "planar": "square.on.square"
        case "ball": "circle.circle"
        default: "link"
        }
    }

    static func title(_ type: String) -> String {
        switch type {
        case "rigid": String(localized: "Rigid")
        case "revolute": String(localized: "Revolute")
        case "slider": String(localized: "Slider")
        case "cylindrical": String(localized: "Cylindrical")
        case "pin_slot": String(localized: "Pin-Slot")
        case "planar": String(localized: "Planar")
        case "ball": String(localized: "Ball")
        default: type.replacingOccurrences(of: "_", with: " ").capitalized
        }
    }
}
