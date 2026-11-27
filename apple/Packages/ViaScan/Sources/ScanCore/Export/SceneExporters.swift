import Foundation
import simd

/// glTF 2.0, GLB, COLLADA and SVG floor plan writers.
public enum SceneExporters {
    // MARK: glTF / GLB

    /// Binary buffer plus JSON document for a single mesh (meters, Y up, as glTF requires).
    static func gltfParts(_ mesh: ScanMesh, uri: String?) -> (json: [String: Any], bin: Data) {
        var bin = Data()
        func align4() { while bin.count % 4 != 0 { bin.append(0) } }
        var views: [[String: Any]] = []
        var accessors: [[String: Any]] = []
        var attributes: [String: Int] = [:]

        func addVec3(_ values: [SIMD3<Float>], name: String, minMax: Bool) {
            align4()
            let offset = bin.count
            for v in values { MeshExporters.append(&bin, v.x); MeshExporters.append(&bin, v.y); MeshExporters.append(&bin, v.z) }
            views.append(["buffer": 0, "byteOffset": offset, "byteLength": values.count * 12, "target": 34962])
            var acc: [String: Any] = ["bufferView": views.count - 1, "componentType": 5126, "count": values.count, "type": "VEC3"]
            if minMax {
                let b = BoundingBox(points: values)
                acc["min"] = [b.min.x, b.min.y, b.min.z]
                acc["max"] = [b.max.x, b.max.y, b.max.z]
            }
            accessors.append(acc)
            attributes[name] = accessors.count - 1
        }

        addVec3(mesh.positions, name: "POSITION", minMax: true)
        if mesh.normals.count == mesh.vertexCount { addVec3(mesh.normals, name: "NORMAL", minMax: false) }
        let textured = mesh.hasTexture
        if textured {
            align4()
            let offset = bin.count
            for t in mesh.uvs { MeshExporters.append(&bin, t.x); MeshExporters.append(&bin, t.y) }
            views.append(["buffer": 0, "byteOffset": offset, "byteLength": mesh.uvs.count * 8, "target": 34962])
            accessors.append(["bufferView": views.count - 1, "componentType": 5126, "count": mesh.uvs.count, "type": "VEC2"])
            attributes["TEXCOORD_0"] = accessors.count - 1
        } else if mesh.hasColors {
            addVec3(mesh.colors, name: "COLOR_0", minMax: false)
        }

        align4()
        let indexOffset = bin.count
        mesh.indices.withUnsafeBytes { bin.append(contentsOf: $0) }
        views.append(["buffer": 0, "byteOffset": indexOffset, "byteLength": mesh.indices.count * 4, "target": 34963])
        accessors.append(["bufferView": views.count - 1, "componentType": 5125, "count": mesh.indices.count, "type": "SCALAR"])
        let indexAccessor = accessors.count - 1
        align4()
        var imageView: Int?
        if textured, let tex = mesh.texture {
            let offset = bin.count
            bin.append(tex.jpeg)
            views.append(["buffer": 0, "byteOffset": offset, "byteLength": tex.jpeg.count])
            imageView = views.count - 1
            align4()
        }

        var buffer: [String: Any] = ["byteLength": bin.count]
        if let uri { buffer["uri"] = uri }
        var material: [String: Any] = ["pbrMetallicRoughness": ["baseColorFactor": [1, 1, 1, 1], "metallicFactor": 0, "roughnessFactor": 1],
                                       "doubleSided": true]
        if imageView != nil {
            material["pbrMetallicRoughness"] = ["baseColorTexture": ["index": 0], "metallicFactor": 0, "roughnessFactor": 1]
            // Photographic colour already contains the lighting.
            material["extensions"] = ["KHR_materials_unlit": [String: Any]()]
        }
        var json: [String: Any] = [
            "asset": ["version": "2.0", "generator": "SomaScan"],
            "scene": 0,
            "scenes": [["nodes": [0]]],
            "nodes": [["mesh": 0, "name": "scan"]],
            "meshes": [["primitives": [["attributes": attributes, "indices": indexAccessor, "material": 0, "mode": 4]]]],
            "materials": [material],
            "buffers": [buffer],
            "bufferViews": views,
            "accessors": accessors,
        ]
        if let imageView {
            json["images"] = [["bufferView": imageView, "mimeType": "image/jpeg"]]
            json["samplers"] = [["magFilter": 9729, "minFilter": 9987, "wrapS": 33071, "wrapT": 33071]]
            json["textures"] = [["source": 0, "sampler": 0]]
            json["extensionsUsed"] = ["KHR_materials_unlit"]
        }
        return (json, bin)
    }

    /// Self contained .gltf (buffer embedded as base64).
    public static func gltf(_ mesh: ScanMesh) throws -> Data {
        let probe = gltfParts(mesh, uri: nil)
        let uri = "data:application/octet-stream;base64," + probe.bin.base64EncodedString()
        let parts = gltfParts(mesh, uri: uri)
        return try JSONSerialization.data(withJSONObject: parts.json, options: [.prettyPrinted, .sortedKeys])
    }

    public static func glb(_ mesh: ScanMesh) throws -> Data {
        let parts = gltfParts(mesh, uri: nil)
        var json = try JSONSerialization.data(withJSONObject: parts.json, options: [.sortedKeys])
        while json.count % 4 != 0 { json.append(0x20) }
        var bin = parts.bin
        while bin.count % 4 != 0 { bin.append(0) }
        var d = Data()
        let total = 12 + 8 + json.count + 8 + bin.count
        MeshExporters.append(&d, UInt32(0x4654_6C67)) // "glTF"
        MeshExporters.append(&d, UInt32(2))
        MeshExporters.append(&d, UInt32(total))
        MeshExporters.append(&d, UInt32(json.count))
        MeshExporters.append(&d, UInt32(0x4E4F_534A)) // "JSON"
        d.append(json)
        MeshExporters.append(&d, UInt32(bin.count))
        MeshExporters.append(&d, UInt32(0x004E_4942)) // "BIN\0"
        d.append(bin)
        return d
    }

    // MARK: COLLADA

    public static func dae(_ mesh: ScanMesh, options: ExportOptions = .init()) -> Data {
        let n = mesh.vertexCount
        let pos = mesh.positions.map { options.map($0) }
        let hasNormals = mesh.normals.count == n
        let colors = options.includeColors && mesh.hasColors
        func floats(_ v: [SIMD3<Float>]) -> String {
            v.map { "\(MeshExporters.f($0.x)) \(MeshExporters.f($0.y)) \(MeshExporters.f($0.z))" }.joined(separator: " ")
        }
        let date = ISO8601DateFormatter().string(from: Date())
        let unitMeter = options.unit == .meters ? "1" : "0.001"
        var s = """
        <?xml version="1.0" encoding="utf-8"?>
        <COLLADA xmlns="http://www.collada.org/2005/11/COLLADASchema" version="1.4.1">
          <asset><contributor><authoring_tool>SomaScan</authoring_tool></contributor><created>\(date)</created><modified>\(date)</modified>
            <unit name="\(options.unit.rawValue)" meter="\(unitMeter)"/><up_axis>\(options.zUp ? "Z_UP" : "Y_UP")</up_axis></asset>
          <library_geometries><geometry id="scan-mesh" name="scan"><mesh>
            <source id="scan-pos"><float_array id="scan-pos-array" count="\(n * 3)">\(floats(pos))</float_array>
              <technique_common><accessor source="#scan-pos-array" count="\(n)" stride="3"><param name="X" type="float"/><param name="Y" type="float"/><param name="Z" type="float"/></accessor></technique_common></source>

        """
        if hasNormals {
            s += """
                <source id="scan-nrm"><float_array id="scan-nrm-array" count="\(n * 3)">\(floats(mesh.normals.map { options.mapNormal($0) }))</float_array>
                  <technique_common><accessor source="#scan-nrm-array" count="\(n)" stride="3"><param name="X" type="float"/><param name="Y" type="float"/><param name="Z" type="float"/></accessor></technique_common></source>

            """
        }
        if colors {
            s += """
                <source id="scan-col"><float_array id="scan-col-array" count="\(n * 3)">\(floats(mesh.colors))</float_array>
                  <technique_common><accessor source="#scan-col-array" count="\(n)" stride="3"><param name="R" type="float"/><param name="G" type="float"/><param name="B" type="float"/></accessor></technique_common></source>

            """
        }
        s += "      <vertices id=\"scan-vtx\"><input semantic=\"POSITION\" source=\"#scan-pos\"/>"
        if hasNormals { s += "<input semantic=\"NORMAL\" source=\"#scan-nrm\"/>" }
        if colors { s += "<input semantic=\"COLOR\" source=\"#scan-col\"/>" }
        s += "</vertices>\n"
        s += "      <triangles count=\"\(mesh.triangleCount)\"><input semantic=\"VERTEX\" source=\"#scan-vtx\" offset=\"0\"/><p>"
        s += mesh.indices.map(String.init).joined(separator: " ")
        s += """
        </p></triangles>
            </mesh></geometry></library_geometries>
          <library_visual_scenes><visual_scene id="scene"><node id="scan" name="scan"><instance_geometry url="#scan-mesh"/></node></visual_scene></library_visual_scenes>
          <scene><instance_visual_scene url="#scene"/></scene>
        </COLLADA>

        """
        return Data(s.utf8)
    }

    // MARK: Floor plan SVG

    /// SVG in millimeters (1 user unit = 1 mm) with a scale bar and dimensions.
    public static func svg(_ plan: FloorPlan) -> Data {
        let (lo, hi) = plan.bounds
        let margin: Float = 0.5
        let w = (hi.x - lo.x + 2 * margin) * 1000, h = (hi.y - lo.y + 2 * margin) * 1000
        func X(_ p: SIMD2<Float>) -> String { String(format: "%.1f", (p.x - lo.x + margin) * 1000) }
        func Y(_ p: SIMD2<Float>) -> String { String(format: "%.1f", (p.y - lo.y + margin) * 1000) }
        var s = """
        <?xml version="1.0" encoding="UTF-8"?>
        <svg xmlns="http://www.w3.org/2000/svg" width="\(Int(w / 10))mm" height="\(Int(h / 10))mm" viewBox="0 0 \(Int(w)) \(Int(h))">
        <title>SomaScan floor plan (1:10)</title>
        <rect width="100%" height="100%" fill="white"/>

        """
        for poly in plan.floors where poly.count > 2 {
            s += "<polygon fill=\"#f1efe8\" stroke=\"none\" points=\"" + poly.map { "\(X($0)),\(Y($0))" }.joined(separator: " ") + "\"/>\n"
        }
        for item in plan.items {
            let c = item.center
            s += String(format: "<rect x=\"%@\" y=\"%@\" width=\"%.1f\" height=\"%.1f\" fill=\"none\" stroke=\"#888\" stroke-width=\"15\" transform=\"rotate(%.2f %@ %@) translate(%.1f %.1f)\"/>\n",
                        X(c), Y(c), item.size.x * 1000, item.size.y * 1000, item.angle * 180 / .pi, X(c), Y(c),
                        -item.size.x * 500, -item.size.y * 500)
        }
        for seg in plan.segments {
            let (color, width): (String, Float) = switch seg.kind {
            case .wall: ("#222", max(60, seg.thickness * 1000))
            case .door: ("#c0392b", 40)
            case .window: ("#2e86de", 40)
            case .opening: ("#999", 20)
            case .outline: ("#222", 12)
            }
            s += "<line x1=\"\(X(seg.a))\" y1=\"\(Y(seg.a))\" x2=\"\(X(seg.b))\" y2=\"\(Y(seg.b))\" stroke=\"\(color)\" stroke-width=\"\(Int(width))\" stroke-linecap=\"square\"/>\n"
            if seg.kind == .wall && seg.length > 0.5 {
                let mid = (seg.a + seg.b) / 2
                s += "<text x=\"\(X(mid))\" y=\"\(Y(mid))\" font-family=\"Helvetica\" font-size=\"120\" fill=\"#555\" text-anchor=\"middle\" dy=\"-80\">\(MetricFormat.length(seg.length))</text>\n"
            }
        }
        // 1 m scale bar.
        let bx = 200, by = Int(h) - 200
        s += "<line x1=\"\(bx)\" y1=\"\(by)\" x2=\"\(bx + 1000)\" y2=\"\(by)\" stroke=\"#000\" stroke-width=\"30\"/>\n"
        s += "<text x=\"\(bx)\" y=\"\(by - 60)\" font-family=\"Helvetica\" font-size=\"120\">1 m</text>\n"
        if plan.floorArea > 0 {
            s += "<text x=\"\(bx + 1400)\" y=\"\(by)\" font-family=\"Helvetica\" font-size=\"140\">Floor area \(MetricFormat.area(plan.floorArea))</text>\n"
        }
        s += "</svg>\n"
        return Data(s.utf8)
    }
}
