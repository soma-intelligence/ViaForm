import Foundation
import Observation
import simd

/// One library material: a measured surface (`SURF-*`) or a Selene appearance (`SELENE-AP-*`).
struct RenderMaterial: Identifiable, Hashable {
    let id: String
    let name: String
    let family: String?
    let kind: Kind

    enum Kind: String {
        case surfaces
        case seleneAppearances = "selene_appearances"
    }
}

/// The render library browser: lists usable materials, gives each a swatch colour and applies
/// one to bodies (`render.library.*`), in one undo step through the design.
@MainActor
@Observable
final class RenderLibraryModel {
    var query = ""
    private(set) var items: [RenderMaterial] = []
    private(set) var nextOffset: Int?
    private(set) var error: String?

    @ObservationIgnored private weak var design: DesignModel?
    @ObservationIgnored private var offsets: [RenderMaterial.Kind: Int] = [:]
    @ObservationIgnored private var swatches: [String: SIMD3<Float>?] = [:]

    static let pageSize = 48

    init(design: DesignModel) {
        self.design = design
    }

    /// Lists both kinds again from the start, surfaces first.
    func reload() {
        items = []
        offsets = [.surfaces: 0, .seleneAppearances: 0]
        error = nil
        loadMore()
    }

    /// Follows each kind's `next_offset`.
    func loadMore() {
        guard let d = design else { return }
        for kind in [RenderMaterial.Kind.surfaces, .seleneAppearances] {
            guard let offset = offsets[kind] else { continue }
            do {
                let reply = try d.engine.execute("render.library.list", ["kind": kind.rawValue, "query": query, "availability": "usable",
                                                                       "offset": offset, "limit": Self.pageSize]) as? [String: Any]
                for item in reply?["items"] as? [[String: Any]] ?? [] {
                    guard let id = item["id"] as? String else { continue }
                    items.append(RenderMaterial(id: id, name: (item["name"] as? String) ?? id, family: item["family"] as? String, kind: kind))
                }
                offsets[kind] = reply?["next_offset"] as? Int
            } catch {
                self.error = error.localizedDescription
                offsets[kind] = nil
            }
        }
        nextOffset = offsets.values.compactMap { $0 }.min()
    }

    /// The material's display colour (sRGB, 0...1), read once per id.
    func swatch(_ m: RenderMaterial) -> SIMD3<Float>? {
        if let cached = swatches[m.id] { return cached }
        var color: SIMD3<Float>?
        if let d = design, let reply = try? d.engine.execute("render.library.describe", ["kind": m.kind.rawValue, "id": m.id]) as? [String: Any],
           let resource = reply["resource"] as? [String: Any] {
            color = Self.color(of: resource)
        }
        swatches[m.id] = color
        return color
    }

    static func color(of resource: [String: Any]) -> SIMD3<Float>? {
        if let lo = triple(resource["base_linear_low"]), let hi = triple(resource["base_linear_high"]) {
            let linear = (lo + hi) * 0.5
            return SIMD3(encode(linear.x), encode(linear.y), encode(linear.z))
        }
        let params = ((resource["baseline_projection"] as? [String: Any])?["runtime_parameters"] as? [String: Any])?["color"]
        if let hex = params as? String { return Self.hex(hex) }
        if let c = triple(params) { return c.max() ?? 0 > 1 ? c / 255 : c }
        return nil
    }

    private static func triple(_ v: Any?) -> SIMD3<Float>? {
        guard let a = v as? [NSNumber], a.count >= 3 else { return nil }
        return SIMD3(a[0].floatValue, a[1].floatValue, a[2].floatValue)
    }

    private static func hex(_ s: String) -> SIMD3<Float>? {
        let t = s.hasPrefix("#") ? String(s.dropFirst()) : s
        guard t.count == 6, let v = UInt32(t, radix: 16) else { return nil }
        return SIMD3(Float((v >> 16) & 0xff), Float((v >> 8) & 0xff), Float(v & 0xff)) / 255
    }

    /// Linear to sRGB, for display only.
    private static func encode(_ x: Float) -> Float {
        let c = min(max(x, 0), 1)
        return c <= 0.0031308 ? c * 12.92 : 1.055 * pow(c, 1 / 2.4) - 0.055
    }

    /// The bodies a material goes on: the selection, or with "Apply to all bodies" every body
    /// that is shown (hidden ones keep their look).
    static func targets(_ design: DesignModel, allBodies: Bool) -> [String] {
        allBodies ? design.snapshot.bodies.filter { $0.visible ?? true }.map(\.name) : Array(design.selectedBodies)
    }

    /// Applies the material to `bodies` as one undo step; false (with the reason in `error`)
    /// when nothing is selected or the engine refuses.
    @discardableResult
    func apply(_ m: RenderMaterial, to bodies: [String]) -> Bool {
        guard !bodies.isEmpty else {
            error = String(localized: "Select one or more bodies first.")
            return false
        }
        guard let d = design else { return false }
        let ok = d.run("render.library.appearance.apply", ["id": m.id, "variant": "uniform_opaque", "bodies": bodies.sorted()], quiet: true) != nil
        error = ok ? nil : (d.message ?? String(localized: "The material could not be applied."))
        return ok
    }
}
