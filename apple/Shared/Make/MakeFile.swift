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

    /// The project path a window's previous document key stands for (nil for a design file or
    /// an untitled document).
    private static func project(_ key: String?) -> String? {
        guard let key, ProjectFiles.isProject(URL(fileURLWithPath: key)) else { return nil }
        return key
    }

    /// The Make model of `design`'s window when it holds the settings of the project a save
    /// from `previous` to `url` writes (read from either, or a new document's).
    private static func model(for design: DesignModel, previous: String?, url: URL) -> MakeModel? {
        guard let m = model(for: design), m.loadedFrom == project(previous) || m.loadedFrom == url.path else { return nil }
        return m
    }

    /// The settings a save of `design` to `url` writes: the window's Make model's when they are
    /// this project's. nil writes none, so the project's own `make.json` comes along untouched:
    /// no Make model of this project (another project's settings never go in), or a `make.json`
    /// that could not be read (a newer ViaForm's, a broken one), never replaced by defaults.
    static func settings(before url: URL, previous: String?, design: DesignModel) -> MakeSettings? {
        guard let m = model(for: design, previous: previous, url: url), m.readError == nil else { return nil }
        return m.settings
    }

    /// Writes `settings` into the project being built at `url`, off the main actor. nil when
    /// written or when there was nothing to write, else why not.
    static func write(_ settings: MakeSettings?, into url: URL) async -> String? {
        guard let settings else { return nil }
        return await Task.detached { MakeEngine.writeSettings(settings, into: url) }.value
    }

    /// The save of `settings` (nil: the file's own kept) moved the project to `url`.
    static func saved(_ settings: MakeSettings?, to url: URL, previous: String?, design: DesignModel) {
        guard let m = model(for: design, previous: previous, url: url) else { return }
        if let settings, m.settings == settings { m.settingsSaved(to: url.path) } else { m.moved(to: url.path) }
    }
}
