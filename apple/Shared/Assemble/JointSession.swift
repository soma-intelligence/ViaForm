import Foundation
import Observation
import SwiftUI
#if os(macOS)
import AppKit
#else
import UIKit
#endif

/// The typed dialogs of the assemble commands (Joint, As-built Joint, Joint Origin, Rigid
/// Group, Drive Joints, Motion Link, joint limits, contact sets, New Component), the joint twin
/// of `FeatureSession`: one per design model, shared by the Mac dialog and the iPad option rows.
///
/// A session starts when `model.genericCommand` is one of its commands, so the existing command
/// routers start it just by setting the command. Each change previews the full engine command on
/// a checkpoint (the design shows the joint, its part jumps into place and, while Animate is on,
/// the joint swings through its range); OK runs the command once more on a fresh checkpoint so
/// the design keeps one undo step and no animation residue; Cancel restores the checkpoint.
@MainActor
@Observable
final class JointSession {
    @ObservationIgnored private(set) weak var model: DesignModel?

    enum Kind: String, CaseIterable {
        case newComponent = "component.create", joint = "joint.create", asBuilt = "joint.as_built", origin = "joint.origin",
             rigidGroup = "joint.rigid_group", drive = "joint.drive", motionLink = "joint.motion_link", limits = "joint.limits",
             contactSets = "contact.enable_sets"
    }

    enum JointType: String, CaseIterable, Identifiable {
        case rigid, revolute, slider, cylindrical, pinSlot = "pin_slot", planar, ball
        var id: String { rawValue }
        var title: String {
            switch self {
            case .rigid: String(localized: "Rigid")
            case .revolute: String(localized: "Revolute")
            case .slider: String(localized: "Slider")
            case .cylindrical: String(localized: "Cylindrical")
            case .pinSlot: String(localized: "Pin-Slot")
            case .planar: String(localized: "Planar")
            case .ball: String(localized: "Ball")
            }
        }
        var symbol: String { DesignJointList.symbol(rawValue) }
        /// It has a value the preview can swing and limits can bound.
        var moves: Bool { [.revolute, .slider, .cylindrical, .pinSlot].contains(self) }
        var angular: Bool { self != .slider }
    }

    enum Snap: String, CaseIterable, Identifiable {
        case auto, face, circle, edge, point
        var id: String { rawValue }
        var title: String {
            switch self {
            case .auto: String(localized: "Auto")
            case .face: String(localized: "Face Centre")
            case .circle: String(localized: "Circle Centre")
            case .edge: String(localized: "Edge Middle")
            case .point: String(localized: "Point")
            }
        }
    }

    struct Side: Equatable {
        var pick: Pick?
        var occurrence: String?
        var snap: Snap = .auto
    }

    enum Tab { case position, motion }

    // MARK: State

    /// The running command, from the model's `genericCommand`.
    var kind: Kind? { model?.genericCommand.flatMap { Kind(rawValue: $0.id) } }
    @ObservationIgnored private var startedKind: Kind?
    /// Set while `ensureStarted` resets the fields, so the resets preview nothing.
    @ObservationIgnored private var quiet = false

    var tab = Tab.position
    var type = JointType.revolute { didSet { if type != oldValue { typeChanged() } } }
    var sides = [Side(), Side()] { didSet { if sides != oldValue { changed() } } }
    var activeSide = 0
    var flip = false { didSet { if flip != oldValue { changed() } } }
    /// mm along the joint's z.
    var offset = 0.0 { didSet { if offset != oldValue { changed() } } }
    /// deg about the joint's z.
    var angle = 0.0 { didSet { if angle != oldValue { changed() } } }
    var minLimit: Double? { didSet { if minLimit != oldValue { changed() } } }
    var maxLimit: Double? { didSet { if maxLimit != oldValue { changed() } } }
    var animate = true { didSet { if animate != oldValue { animate ? startAnimation() : stopAnimation(restore: true) } } }
    /// The joint's name ("Rev1"): from the engine until the user types one.
    private(set) var name = ""
    @ObservationIgnored private var userNamed = false
    /// The joint Edit Joint changes (its name), nil while making one.
    private(set) var editing: String?
    /// As-built Joint and Rigid Group: the components picked.
    var occurrences: [String] = [] { didSet { if occurrences != oldValue { changed() } } }
    var driveJoint = "" { didSet { if driveJoint != oldValue { changed() } } }
    var driveValue = 0.0 { didSet { if driveValue != oldValue { changed() } } }
    var linkA = "" { didSet { if linkA != oldValue { changed() } } }
    var linkB = "" { didSet { if linkB != oldValue { changed() } } }
    /// b's units per a's.
    var ratio = 1.0 { didSet { if ratio != oldValue { changed() } } }
    var reverse = false { didSet { if reverse != oldValue { changed() } } }
    var contactsOn = true
    var componentName = ""
    var activate = true
    private(set) var error: String?
    /// The session's preview is on the design.
    private(set) var applied = false

    @ObservationIgnored private var checkpoint: Int?
    @ObservationIgnored private var timer: Timer?
    /// A preview checkpoint or the 30 Hz motion timer is live: undo, redo, new and open cancel
    /// the dialog first (`DesignModel.abandonPreviews`).
    var holdsPreview: Bool { checkpoint != nil || timer != nil }
    /// The 30 Hz motion preview is running.
    var isAnimating: Bool { timer != nil }
    @ObservationIgnored private var started = Date()
    @ObservationIgnored private let names = AssembleEngine()

    private init(model: DesignModel) { self.model = model }

    private static var sessions: [ObjectIdentifier: JointSession] = [:]

    /// The session of `model`, made on first use.
    static func of(_ model: DesignModel) -> JointSession {
        let key = ObjectIdentifier(model)
        if let s = sessions[key], s.model === model { return s }
        let s = JointSession(model: model)
        sessions[key] = s
        sessions = sessions.filter { $0.value.model != nil }
        return s
    }

    /// The command ids a session runs (not the generic form).
    static func handles(_ commandID: String) -> Bool { Kind(rawValue: commandID) != nil }

    /// Starts from the defaults when the command changed (views call it on appear and change).
    func ensureStarted() {
        guard kind != startedKind else { return }
        stopAnimation(restore: false)
        restoreOwn()
        startedKind = kind
        quiet = true
        defer { quiet = false }
        tab = .position
        type = .revolute
        sides = [Side(), Side()]
        activeSide = 0
        flip = false
        offset = 0
        angle = 0
        minLimit = nil
        maxLimit = nil
        animate = !Self.reduceMotion
        editing = nil
        userNamed = false
        occurrences = []
        driveJoint = ""
        driveValue = 0
        linkA = ""
        linkB = ""
        ratio = 1
        reverse = false
        contactsOn = true
        componentName = ""
        activate = true
        error = nil
        name = ""
        if kind == .joint || kind == .asBuilt { refreshName() }
    }

    /// Reduce Motion: the joint does not swing in the preview.
    static var reduceMotion: Bool {
        #if os(macOS)
        NSWorkspace.shared.accessibilityDisplayShouldReduceMotion
        #else
        UIAccessibility.isReduceMotionEnabled
        #endif
    }

    /// The name the user typed; previews again.
    func setName(_ n: String) {
        name = n
        userNamed = !n.isEmpty
        if !userNamed { refreshName() }
        changed()
    }

    // MARK: Picks

    /// A pick on the canvas fills the active side with its part, then moves to the next side.
    /// A body in no component is refused (a joint joins components).
    func take(_ pick: Pick) {
        guard let m = model else { return }
        let body = pick.mesh < m.scene.meshes.count ? m.scene.meshes[pick.mesh].body : ""
        guard let part = m.assembly.first(where: { $0.bodies.contains(body) }), let occ = part.occurrence else {
            error = String(localized: "Pick a face on a component: this body belongs to no component")
            return
        }
        error = nil
        let side = min(max(activeSide, 0), 1)
        var s = sides
        s[side].pick = pick
        s[side].occurrence = occ
        if kind == .asBuilt || kind == .rigidGroup {
            if !occurrences.contains(occ) { occurrences.append(occ) }
        }
        activeSide = min(side + 1, 1)
        sides = s
    }

    /// Clears one side (the selection row's clear button).
    func clear(side: Int) {
        guard sides.indices.contains(side) else { return }
        var s = sides
        s[side] = Side(snap: s[side].snap)
        activeSide = side
        sides = s
    }

    /// A side as `joint.create` takes it, by its snap (Auto: a face's centre, an edge's circle).
    static func origin(_ side: Side, edgeAsEdge: Bool = false) -> [String: Any]? {
        guard let pick = side.pick, let occ = side.occurrence else { return nil }
        let p = [pick.point.x, pick.point.y, pick.point.z]
        let key: String = switch side.snap {
        case .auto: pick.isFace ? "face" : (edgeAsEdge ? "edge" : "circle")
        case .face: "face"
        case .circle: "circle"
        case .edge: "edge"
        case .point: "point"
        }
        return ["occurrence": occ, key: p]
    }

    // MARK: The command

    /// What OK still waits for, or nil when it can run.
    func missingInput() -> String? {
        switch kind {
        case .joint where editing == nil:
            if sides[0].pick == nil { return String(localized: "Select the first part's face") }
            if sides[1].pick == nil { return String(localized: "Select the second part's face") }
            return nil
        case .origin:
            return sides[0].pick == nil ? String(localized: "Select the first part's face") : nil
        case .asBuilt, .rigidGroup:
            return occurrences.count < 2 ? String(localized: "Select two components") : nil
        case .drive, .limits:
            return driveJoint.isEmpty ? String(localized: "Select a joint") : nil
        case .motionLink:
            return linkA.isEmpty || linkB.isEmpty ? String(localized: "Select a joint") : nil
        default:
            return nil
        }
    }

    private var limitsParam: [[Double]]? {
        guard type.moves, minLimit != nil || maxLimit != nil else { return nil }
        let span = type.angular ? 360.0 : 1000.0
        return [[minLimit ?? -span, maxLimit ?? span]]
    }

    /// The full engine command of the running dialog. Pure: reads the fields only.
    func command(edgeAsEdge: Bool = false) -> (String, [String: Any])? {
        switch kind {
        case .joint:
            var p: [String: Any] = ["type": type.rawValue, "flip": flip, "offset": offset, "angle": angle]
            if !name.isEmpty { p["name"] = name }
            if let editing {
                p["joint"] = editing
                if let a = Self.origin(sides[0], edgeAsEdge: edgeAsEdge) { p["a"] = a }
                if let b = Self.origin(sides[1], edgeAsEdge: edgeAsEdge) { p["b"] = b }
                return ("joint.edit", p)
            }
            if let a = Self.origin(sides[0], edgeAsEdge: edgeAsEdge) { p["a"] = a }
            if let b = Self.origin(sides[1], edgeAsEdge: edgeAsEdge) { p["b"] = b }
            if let l = limitsParam { p["limits"] = l }
            return ("joint.create", p)
        case .asBuilt:
            var p: [String: Any] = ["type": type.rawValue, "a": occurrences.first ?? "", "b": occurrences.dropFirst().first ?? ""]
            if !name.isEmpty { p["name"] = name }
            if let l = limitsParam { p["limits"] = l }
            return ("joint.as_built", p)
        case .origin:
            var p = Self.origin(sides[0], edgeAsEdge: edgeAsEdge) ?? [:]
            if !name.isEmpty { p["name"] = name }
            return ("joint.origin", p)
        case .rigidGroup:
            return ("joint.rigid_group", ["occurrences": occurrences])
        case .drive:
            return ("joint.drive", ["joint": driveJoint, "value": driveValue])
        case .motionLink:
            return ("joint.motion_link", ["a": linkA, "b": linkB, "ratio": reverse ? -ratio : ratio])
        case .limits:
            var p: [String: Any] = ["joint": driveJoint]
            if let minLimit { p["min"] = minLimit }
            if let maxLimit { p["max"] = maxLimit }
            return ("joint.limits", p)
        case .contactSets:
            return ("contact.enable_sets", ["enabled": contactsOn])
        case .newComponent:
            var p: [String: Any] = ["activate": activate]
            if !componentName.isEmpty { p["name"] = componentName }
            return ("component.create", p)
        case nil:
            return nil
        }
    }

    /// Edit Joint limits after `joint.edit` (which keeps a joint's limits as they are).
    private var editLimits: [String: Any]? {
        guard kind == .joint, let editing, type.moves else { return nil }
        var p: [String: Any] = ["joint": name.isEmpty ? editing : name]
        if let minLimit { p["min"] = minLimit }
        if let maxLimit { p["max"] = maxLimit }
        return p
    }

    // MARK: Preview

    private func typeChanged() {
        guard !quiet else { return }
        if !userNamed {
            // The name counts the design's joints without this preview's.
            stopAnimation(restore: false)
            restoreOwn()
            refreshName()
        }
        changed()
    }

    private func changed() {
        guard !quiet, kind != nil else { return }
        preview()
    }

    /// The next free name for the type ("Rev1", "Slider2"), from the design's joint names.
    private func refreshName() {
        guard let m = model, !userNamed, editing == nil else { return }
        let r = try? names.call("next_joint_name", ["type": type.rawValue], design: m.engine)
        name = r?["name"] as? String ?? name
    }

    /// Runs the dialog's command on a fresh checkpoint in place of the last preview. A refusal
    /// goes to `error` and the design is left as it was before the preview.
    func preview() {
        guard let m = model else { return }
        stopAnimation(restore: false)
        restoreOwn()
        guard missingInput() == nil, kind != .newComponent, kind != .contactSets, let cmd = command() else {
            m.refresh()
            return
        }
        do {
            let r = try m.engine.execute("edit.checkpoint") as? [String: Any]
            checkpoint = r?["checkpoint"] as? Int
            try run(cmd, m)
            applied = true
            error = nil
        } catch {
            self.error = error.localizedDescription
            restoreOwn()
        }
        m.refresh()
        startAnimation()
    }

    /// Runs the command, an Auto edge pick tried again as an edge when it is no circle, then the
    /// edited joint's limits.
    private func run(_ cmd: (String, [String: Any]), _ m: DesignModel) throws {
        do {
            try m.engine.execute(cmd.0, cmd.1)
        } catch {
            let autoEdge = sides.contains { $0.snap == .auto && $0.pick?.isEdge == true }
            guard autoEdge, let again = command(edgeAsEdge: true) else { throw error }
            try m.engine.execute(again.0, again.1)
        }
        if let l = editLimits { try m.engine.execute("joint.limits", l) }
    }

    /// OK's run: `run`'s retries, each through `DesignModel.run`. nil when kept, else the reason.
    private func commitRun(_ cmd: (String, [String: Any]), _ m: DesignModel) -> String? {
        if m.run(cmd.0, cmd.1, quiet: true) == nil {
            let first = m.message
            let autoEdge = sides.contains { $0.snap == .auto && $0.pick?.isEdge == true }
            guard autoEdge, let again = command(edgeAsEdge: true), m.run(again.0, again.1) != nil else {
                return first ?? m.message ?? String(localized: "The joint could not be made")
            }
        }
        if let l = editLimits, m.run("joint.limits", l, quiet: true) == nil {
            return m.message ?? String(localized: "The limits could not be set")
        }
        m.flash(nil)
        return nil
    }

    private func restoreOwn() {
        guard let m = model, let cp = checkpoint else { applied = false; return }
        _ = try? m.engine.execute("edit.restore_checkpoint", ["checkpoint": cp])
        checkpoint = nil
        applied = false
    }

    // MARK: Animated motion

    /// While the preview made a joint that moves, it swings through its limits (or 45 degrees,
    /// 10 mm each way) at 30 Hz, so the user sees the motion before OK.
    private func startAnimation() {
        guard animate, applied, kind == .joint, type.moves, timer == nil, model != nil else { return }
        let joint = name.isEmpty ? (editing ?? "") : name
        guard !joint.isEmpty else { return }
        let lo = minLimit ?? (type.angular ? -45 : -10), hi = maxLimit ?? (type.angular ? 45 : 10)
        started = Date()
        let me = SessionRef(self)
        timer = Timer.scheduledTimer(withTimeInterval: 1.0 / 30, repeats: true) { _ in
            MainActor.assumeIsolated {
                guard let s = me.value, let m = s.model, s.applied else { return }
                let t = Date().timeIntervalSince(s.started)
                let v = (lo + hi) / 2 + (hi - lo) / 2 * sin(t * 2)
                _ = try? m.engine.execute("joint.drive", ["joint": joint, "value": v, "quiet": true, "continuous": true])
                m.refresh()
            }
        }
    }

    private func stopAnimation(restore: Bool) {
        guard timer != nil else { return }
        timer?.invalidate()
        timer = nil
        if restore, applied { preview() }
    }

    // MARK: OK, Cancel, Edit

    /// Keeps the dialog's command as one undo step; a refusal keeps the dialog open on `error`.
    func commit() {
        guard let m = model else { return }
        if let missing = missingInput() {
            error = missing
            return
        }
        stopAnimation(restore: false)
        restoreOwn()
        guard let cmd = command() else { return }
        do {
            let r = try m.engine.execute("edit.checkpoint") as? [String: Any]
            checkpoint = r?["checkpoint"] as? Int
        } catch {
            self.error = error.localizedDescription
            return
        }
        // Through the model's `run`, so its run serial moves: Assemble's Undo target and the
        // pipeline follow the new joint like any design command.
        if let refusal = commitRun(cmd, m) {
            self.error = refusal
            restoreOwn()
            m.flash(nil)
            m.refresh()
            return
        }
        if let cp = checkpoint { _ = try? m.engine.execute("edit.restore_checkpoint", ["checkpoint": cp, "forget": true]) }
        checkpoint = nil
        applied = false
        error = nil
        startedKind = nil
        m.genericCommand = nil
        m.refresh()
    }

    /// Takes the preview back and closes the dialog.
    func cancel() {
        guard let m = model else { return }
        stopAnimation(restore: false)
        restoreOwn()
        error = nil
        startedKind = nil
        m.genericCommand = nil
        m.refresh()
    }

    /// Opens Edit Joint on a design joint: the Joint dialog filled from `joint.inspect`. The
    /// sides stay empty; a side left empty keeps its place.
    func beginEdit(joint jointName: String) {
        guard let m = model, let info = m.commands.first(where: { $0.id == Kind.joint.rawValue }) else { return }
        m.genericCommand = info
        ensureStarted()
        guard let r = try? m.engine.execute("joint.inspect", ["joint": jointName]) as? [String: Any],
              let j = (r["joints"] as? [[String: Any]])?.first else { return }
        quiet = true
        defer { quiet = false }
        editing = jointName
        userNamed = true
        name = j["name"] as? String ?? jointName
        type = JointType(rawValue: j["type"] as? String ?? "") ?? .revolute
        flip = j["flip"] as? Bool ?? false
        offset = (j["offset"] as? NSNumber)?.doubleValue ?? 0
        angle = (j["angle"] as? NSNumber)?.doubleValue ?? 0
        let limits = ((j["values"] as? [[String: Any]])?.first?["limits"] as? [NSNumber])?.map(\.doubleValue)
        minLimit = limits?.first
        maxLimit = limits?.last
        animate = false
        tab = .motion
    }

    // MARK: Keys

    @discardableResult
    func handleReturn() -> Bool {
        guard kind != nil else { return false }
        commit()
        return true
    }

    @discardableResult
    func handleEscape() -> Bool {
        guard kind != nil else { return false }
        cancel()
        return true
    }
}

/// The session as the animation timer holds it: weak, and sendable for the timer's closure (the
/// timer runs on the main run loop).
private final class SessionRef: @unchecked Sendable {
    weak var value: JointSession?
    init(_ value: JointSession) { self.value = value }
}

/// Hands canvas picks to the running joint dialog: a face or edge the user clicks or taps while
/// a joint command runs fills the dialog's active side instead of staying selected. Shared by the
/// Mac dialog and the iPad option rows.
struct JointPickSync: ViewModifier {
    let model: DesignModel

    func body(content: Content) -> some View {
        content
            .onAppear { JointSession.of(model).ensureStarted() }
            .onChange(of: model.genericCommand?.id) { _, _ in JointSession.of(model).ensureStarted() }
            .onChange(of: model.selection) { _, picks in
                let s = JointSession.of(model)
                guard s.kind != nil, let pick = picks.last else { return }
                model.selection = []
                s.take(pick)
            }
    }
}
