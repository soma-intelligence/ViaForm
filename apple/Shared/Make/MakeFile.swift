import Foundation

/// `make.json` in the project file. The BOM engine rewrites the project without the entries it
/// does not own, so a save takes the settings before it writes (`settings(before:previous:design:)`,
/// from the window's Make model, else from the file being replaced) and writes them back after
/// (`write(_:into:)`), off the main actor.
@MainActor
enum MakeFile {
    private final class Slot {
        weak var design: DesignModel?
        let model: MakeModel
        init(_ d: DesignModel, _ m: MakeModel) { design = d; model = m }
    }
    private static var registry: [ObjectIdentifier: Slot] = [:]

    /// The window of `design` keeps `m` as its Make model.
    static func register(_ m: MakeModel, design: DesignModel) {
        registry = registry.filter { $0.value.design != nil }
        registry[ObjectIdentifier(design)] = Slot(design, m)
    }

    static func model(for design: DesignModel) -> MakeModel? { registry[ObjectIdentifier(design)]?.model }

    /// The settings a save of `design` to `url` writes back: the Make model's, else the ones
    /// in the project being replaced (`url`, or the window's previous project path). nil when
    /// there is no model and no earlier project had any settings but the defaults.
    static func settings(before url: URL, previous: String?, design: DesignModel) async -> MakeSettings? {
        if let m = model(for: design) { return m.settings }
        var sources = [url]
        if let previous, previous != url.path, ProjectFiles.isProject(URL(fileURLWithPath: previous)) {
            sources.append(URL(fileURLWithPath: previous))
        }
        let found = await Task.detached { () -> MakeSettings? in
            for s in sources where FileManager.default.fileExists(atPath: s.path) {
                let read = MakeEngine.readSettings(s)
                if read != MakeSettings() { return read }
            }
            return nil
        }.value
        return found
    }

    /// Writes `settings` into the project at `url`, off the main actor. nil when written or
    /// when there was nothing to write, else why not.
    static func write(_ settings: MakeSettings?, into url: URL, design: DesignModel) async -> String? {
        guard let settings else { return nil }
        let e = await Task.detached { MakeEngine.writeSettings(settings, into: url) }.value
        if e == nil, let m = model(for: design), m.settings == settings { m.settingsSaved(to: url.path) }
        return e
    }

    /// The plan's one-call form: the window's settings (or the defaults) into `url`.
    static func write(into url: URL, design: DesignModel) async -> String? {
        await write(model(for: design)?.settings ?? MakeSettings(), into: url, design: design)
    }
}
