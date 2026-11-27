import Foundation

/// How the Render workspace shows a result (`render.result.view`).
enum RenderViewMode: String {
    case model, image, fit, actual
}

enum RenderExportFormat: String {
    case png, exr
}

enum RenderResultError: Error, LocalizedError {
    case notRetained

    var errorDescription: String? {
        switch self {
        case .notRetained: String(localized: "This render is from an earlier session: use its saved file.")
        }
    }
}

/// Result actions: each one is one engine command; errors go to the caller's `InlineError`.
extension RenderQueueModel {
    /// The entry's job is still among the engine's retained results.
    func canEngineAct(_ id: UUID) -> Bool {
        guard let job = entry(id)?.job else { return false }
        return retained.contains(job)
    }

    private func retainedIndex(_ id: UUID) throws -> Int {
        guard let job = entry(id)?.job, let i = retained.firstIndex(of: job) else { throw RenderResultError.notRetained }
        return i
    }

    private func run(_ id: String, _ params: [String: Any] = [:]) throws -> Any {
        guard let d = design else { throw EngineError(message: "No design") }
        return try d.engine.execute(id, params)
    }

    /// Opens a result over the canvas. A record from an earlier session shows from its file.
    func show(_ id: UUID) throws {
        if let job = entry(id)?.job, retained.contains(job) {
            _ = try run("render.result.pin", ["job": job.json])
        }
        _ = try run("render.result.view", ["view": "image"])
        shown = id
        viewMode = .image
    }

    func setView(_ m: RenderViewMode) throws {
        _ = try run("render.result.view", ["view": m.rawValue])
        viewMode = m
        if m == .model { comparison = nil }
    }

    func closeResult() throws {
        _ = try run("render.result.close")
        viewMode = .model
        comparison = nil
    }

    /// Pins in the gallery (kept past the retain limit) and, when retained, selects it in the engine.
    func pin(_ id: UUID, _ on: Bool) throws {
        if entry(id)?.record != nil { try store.setPinned(id, on) }
        if let i = entries.firstIndex(where: { $0.id == id }), let r = store.record(id) { entries[i].record = r }
        if canEngineAct(id), let job = entry(id)?.job {
            _ = try run("render.result.pin", ["job": on ? job.json as Any : NSNull()])
        }
    }

    /// Drops the engine result, moves the files to the Trash and removes the row.
    func discard(_ id: UUID) throws {
        if let i = try? retainedIndex(id) {
            _ = try run("render.result.discard", ["index": i])
            retained.remove(at: i)
        }
        if entry(id)?.record != nil { try store.discard(id) }
        if comparison.map({ $0.left == id || $0.right == id }) == true { comparison = nil }
        if shown == id { shown = nil }
        entries.removeAll { $0.id == id }
    }

    func compare(_ left: UUID, _ right: UUID) throws {
        let l = try retainedIndex(left), r = try retainedIndex(right)
        _ = try run("render.compare", ["left": l, "right": r])
        comparison = (left, right)
    }

    func endCompare() throws {
        _ = try run("render.compare", ["off": true])
        comparison = nil
    }

    func moveDivider(to p: Double) throws {
        let reply = try run("render.compare.divider", ["position": p]) as? [String: Any]
        divider = (reply?["position"] as? Double) ?? min(max(p, 0.05), 0.95)
    }

    func export(_ id: UUID, to url: URL, format: RenderExportFormat, overwrite: Bool) throws {
        guard let job = entry(id)?.job, retained.contains(job) else { throw RenderResultError.notRetained }
        _ = try run("render.export", ["job": job.json, "path": url.path, "format": format.rawValue, "overwrite": overwrite])
    }

    /// Keeps at most `retainLimit` engine results: drops the oldest unpinned ones (the saved
    /// files stay).
    func trimRetained() {
        while retained.count > retainLimit {
            guard let i = retained.firstIndex(where: { job in
                !(entries.first { $0.job == job }?.record?.pinned ?? false)
            }) else { return }
            do {
                _ = try run("render.result.discard", ["index": i])
                retained.remove(at: i)
            } catch {
                lastError = error.localizedDescription
                return
            }
        }
    }
}
