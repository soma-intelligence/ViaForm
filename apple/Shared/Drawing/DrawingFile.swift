import Foundation

/// The drawings of a project file (`drawings/<id>.json` entries), written after the design and
/// read after it, so Save and Open carry them. A design with no drawing writes nothing.
@MainActor
enum DrawingFile {
    /// Writes the design's drawing into the project at `url`. Errors go to the drawing's message.
    static func writeAll(into url: URL, design: DesignModel) async {
        guard let m = DrawingModel.existing(design), m.hasDocument else { return }
        let engine = m.engine
        let path = url.path
        let error: String? = await Task.detached(priority: .userInitiated) {
            do { try engine.call("save", ["path": path], design: nil); return nil } catch { return (error as? DrawingError)?.message ?? error.localizedDescription }
        }.value
        if let error { m.message = error; m.messageIsError = true }
    }

    /// Reads the first drawing saved in the project at `url` into the design's drawing model.
    static func readAll(from url: URL, design: DesignModel) async {
        let path = url.path
        let has: Bool = await Task.detached(priority: .userInitiated) {
            let probe = DrawingEngine()
            let list = (try? probe.callAny("list", ["path": path], design: nil)) as? [Any]
            return !(list ?? []).isEmpty
        }.value
        guard has else {
            if let m = DrawingModel.existing(design) { m.close() }
            return
        }
        let m = DrawingModel.of(design)
        do { try m.open(from: url) } catch { m.say(error) }
    }
}
