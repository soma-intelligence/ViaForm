import Foundation

/// The drawings of a project file (`drawings/<id>.json` entries), written after the design and
/// read after it, so Save and Open carry them. A design with no drawing writes nothing.
@MainActor
enum DrawingFile {
    /// Writes every drawing of the design (the open one and the others the project held) into
    /// the project just written at `url`. nil when written (or nothing to write), else why not:
    /// the project was written without its drawings, so the caller fails the save.
    static func writeAll(into url: URL, design: DesignModel) async -> String? {
        if let refused = refusal(saving: url, design: design) { return refused }
        guard let m = DrawingModel.existing(design) else { return nil }
        let engines = m.documentEngines
        guard !engines.isEmpty else { return nil }
        let path = url.path
        let error: String? = await Task.detached(priority: .userInitiated) {
            do {
                for engine in engines { try engine.call("save", ["path": path], design: nil) }
                return nil
            } catch {
                return (error as? DrawingError)?.message ?? error.localizedDescription
            }
        }.value
        if let error {
            m.message = error
            m.messageIsError = true
            return String(localized: "The drawings could not be written: \(error)")
        }
        return nil
    }

    /// The project entries the drawings are (`drawings/<id>.json`).
    static let folder = "drawings/"

    /// The design's drawing model holds every drawing of its project (none when it holds
    /// none), so a save drops the project's other drawing entries rather than carry them. A
    /// model whose project drawings could not be read does not: they come along untouched.
    static func ownsEntries(of design: DesignModel) -> Bool {
        guard let m = DrawingModel.existing(design) else { return false }
        return m.unreadable == nil
    }

    /// Why the project may not be written at `url`, checked before anything is written: its
    /// drawings could not be read when it was opened, so writing over it would remove them.
    static func refusal(saving url: URL, design: DesignModel) -> String? {
        guard let unread = DrawingModel.existing(design)?.unreadable, unread.path == url.path else { return nil }
        return String(localized: "The drawings of \(url.lastPathComponent) could not be read (\(unread.reason)), so saving over it would remove them. Use Save As to keep them in the original file.")
    }

    /// Reads every drawing saved in the project at `url` into the design's drawing model (the
    /// first one shown). The model starts over first, so another project's drawing never stays
    /// on. nil when read (or none), else why the drawings could not be read: they are kept in
    /// the file and a save over it refuses to drop them.
    static func readAll(from url: URL, design: DesignModel) async -> String? {
        let path = url.path
        let listed: Result<[String], DrawingError> = await Task.detached(priority: .userInitiated) {
            let probe = DrawingEngine()
            do {
                let list = try probe.callAny("list", ["path": path], design: nil) as? [[String: Any]] ?? []
                return .success(list.compactMap { $0["id"] as? String })
            } catch {
                return .failure((error as? DrawingError) ?? DrawingError(message: error.localizedDescription, code: "io"))
            }
        }.value
        let existing = DrawingModel.existing(design)
        existing?.reset()
        switch listed {
        case let .failure(e):
            let m = existing ?? DrawingModel.of(design)
            m.unreadable = (path, e.message)
            m.say(e)
            return String(localized: "The drawings in \(url.lastPathComponent) could not be read: \(e.message)")
        case let .success(ids) where ids.isEmpty:
            return nil
        case let .success(ids):
            let m = existing ?? DrawingModel.of(design)
            // Each drawing's file is read and parsed off the main actor; the model takes them.
            let opened: Result<DrawingModel.Opened?, Error> = await Task.detached(priority: .userInitiated) {
                Result { try DrawingModel.openEngines(from: url, ids: ids) }
            }.value
            do {
                if let engines = try opened.get() { m.adopt(engines) }
                return nil
            } catch {
                m.reset()
                m.unreadable = (path, (error as? DrawingError)?.message ?? error.localizedDescription)
                m.say(error)
                return String(localized: "The drawings in \(url.lastPathComponent) could not be read: \(m.unreadable?.reason ?? "")")
            }
        }
    }
}
