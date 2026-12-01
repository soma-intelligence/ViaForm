import Foundation
import simd

/// 3MF, the 3D printing consortium's format: one closed mesh in millimetres with vertex colours,
/// read by PrusaSlicer, Bambu Studio, Cura and Windows 3D Builder. A 3MF file is a ZIP package
/// of XML parts, written here without compression (any reader accepts stored entries).
public enum ThreeMF {
    public static func data(_ mesh: ScanMesh, name: String = "scan") -> Data {
        // Millimetres, Z up as slicers expect.
        let opts = ExportOptions(unit: .millimeters, zUp: true, includeColors: true)
        var x = "<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n"
        x += "<model unit=\"millimeter\" xml:lang=\"en-US\" xmlns=\"http://schemas.microsoft.com/3dmanufacturing/core/2015/02\""
        x += " xmlns:m=\"http://schemas.microsoft.com/3dmanufacturing/material/2015/02\">\n"
        x += "<metadata name=\"Application\">SomaScan</metadata>\n<metadata name=\"Title\">\(escape(name))</metadata>\n<resources>\n"
        let colored = mesh.hasColors
        if colored {
            // One colour per vertex, referenced per triangle corner.
            x += "<m:colorgroup id=\"2\">\n"
            for c in mesh.colors { x += "<m:color color=\"\(hex(c))\"/>\n" }
            x += "</m:colorgroup>\n"
        }
        x += "<object id=\"1\" type=\"model\" name=\"\(escape(name))\"\(colored ? " pid=\"2\" pindex=\"0\"" : "")>\n<mesh>\n<vertices>\n"
        x.reserveCapacity(mesh.vertexCount * 120 + mesh.triangleCount * 80)
        for p in mesh.positions {
            let q = opts.map(p)
            x += "<vertex x=\"\(f(q.x))\" y=\"\(f(q.y))\" z=\"\(f(q.z))\"/>\n"
        }
        x += "</vertices>\n<triangles>\n"
        for t in 0..<mesh.triangleCount {
            let a = mesh.indices[t * 3], b = mesh.indices[t * 3 + 1], c = mesh.indices[t * 3 + 2]
            if colored {
                x += "<triangle v1=\"\(a)\" v2=\"\(b)\" v3=\"\(c)\" p1=\"\(a)\" p2=\"\(b)\" p3=\"\(c)\"/>\n"
            } else {
                x += "<triangle v1=\"\(a)\" v2=\"\(b)\" v3=\"\(c)\"/>\n"
            }
        }
        x += "</triangles>\n</mesh>\n</object>\n</resources>\n<build>\n<item objectid=\"1\"/>\n</build>\n</model>\n"

        let types = """
        <?xml version="1.0" encoding="UTF-8"?>
        <Types xmlns="http://schemas.openxmlformats.org/package/2006/content-types">
        <Default Extension="rels" ContentType="application/vnd.openxmlformats-package.relationships+xml"/>
        <Default Extension="model" ContentType="application/vnd.ms-package.3dmanufacturing-3dmodel+xml"/>
        </Types>
        """
        let rels = """
        <?xml version="1.0" encoding="UTF-8"?>
        <Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships">
        <Relationship Target="/3D/3dmodel.model" Id="rel0" Type="http://schemas.microsoft.com/3dmanufacturing/2013/01/3dmodel"/>
        </Relationships>
        """
        return ZipWriter.stored([("[Content_Types].xml", Data(types.utf8)), ("_rels/.rels", Data(rels.utf8)), ("3D/3dmodel.model", Data(x.utf8))])
    }

    static func f(_ v: Float) -> String { String(format: "%.4f", v) }

    static func hex(_ c: SIMD3<Float>) -> String {
        let q = simd_clamp(c, .zero, .one) * 255
        return String(format: "#%02X%02X%02X", Int(q.x.rounded()), Int(q.y.rounded()), Int(q.z.rounded()))
    }

    static func escape(_ s: String) -> String {
        s.replacingOccurrences(of: "&", with: "&amp;").replacingOccurrences(of: "<", with: "&lt;")
            .replacingOccurrences(of: ">", with: "&gt;").replacingOccurrences(of: "\"", with: "&quot;")
    }
}

/// Minimal ZIP writer (stored entries, no compression), enough for 3MF and other package formats.
public enum ZipWriter {
    public static func stored(_ entries: [(String, Data)]) -> Data {
        var out = Data()
        var central = Data()
        for (name, body) in entries {
            let nameData = Data(name.utf8)
            let crc = crc32(body)
            let offset = UInt32(out.count)
            // Local file header.
            out.append(le32(0x04034b50)); out.append(le16(20)); out.append(le16(0)); out.append(le16(0))
            out.append(le16(0)); out.append(le16(0x21))
            out.append(le32(crc)); out.append(le32(UInt32(body.count))); out.append(le32(UInt32(body.count)))
            out.append(le16(UInt16(nameData.count))); out.append(le16(0))
            out.append(nameData); out.append(body)
            // Central directory entry.
            central.append(le32(0x02014b50)); central.append(le16(20)); central.append(le16(20)); central.append(le16(0)); central.append(le16(0))
            central.append(le16(0)); central.append(le16(0x21))
            central.append(le32(crc)); central.append(le32(UInt32(body.count))); central.append(le32(UInt32(body.count)))
            central.append(le16(UInt16(nameData.count))); central.append(le16(0)); central.append(le16(0))
            central.append(le16(0)); central.append(le16(0)); central.append(le32(0)); central.append(le32(offset))
            central.append(nameData)
        }
        let centralOffset = UInt32(out.count)
        out.append(central)
        out.append(le32(0x06054b50)); out.append(le16(0)); out.append(le16(0))
        out.append(le16(UInt16(entries.count))); out.append(le16(UInt16(entries.count)))
        out.append(le32(UInt32(central.count))); out.append(le32(centralOffset)); out.append(le16(0))
        return out
    }

    static let table: [UInt32] = (0..<256).map { i -> UInt32 in
        var c = UInt32(i)
        for _ in 0..<8 { c = c & 1 != 0 ? 0xEDB88320 ^ (c >> 1) : c >> 1 }
        return c
    }

    public static func crc32(_ data: Data) -> UInt32 {
        var c: UInt32 = 0xFFFFFFFF
        data.withUnsafeBytes { raw in
            for b in raw { c = table[Int((c ^ UInt32(b)) & 0xFF)] ^ (c >> 8) }
        }
        return c ^ 0xFFFFFFFF
    }

    static func le16(_ v: UInt16) -> Data { withUnsafeBytes(of: v.littleEndian) { Data($0) } }
    static func le32(_ v: UInt32) -> Data { withUnsafeBytes(of: v.littleEndian) { Data($0) } }
}

/// Reads files out of a ZIP package with stored entries, such as a USDZ (whose spec forbids compression).
public enum ZipReader {
    /// Data of the first entry whose path ends with `suffix`, nil when absent or compressed.
    public static func entry(in archive: Data, matching match: (String) -> Bool) -> Data? {
        var o = 0
        while o + 30 <= archive.count {
            let sig = archive.withUnsafeBytes { $0.loadUnaligned(fromByteOffset: o, as: UInt32.self) }
            guard sig == 0x04034b50 else { break }
            func u16(_ at: Int) -> Int { Int(archive.withUnsafeBytes { $0.loadUnaligned(fromByteOffset: o + at, as: UInt16.self) }) }
            func u32(_ at: Int) -> Int { Int(archive.withUnsafeBytes { $0.loadUnaligned(fromByteOffset: o + at, as: UInt32.self) }) }
            let method = u16(8), size = u32(18), nameLen = u16(26), extraLen = u16(28)
            let nameStart = o + 30
            guard nameStart + nameLen <= archive.count else { break }
            let name = String(decoding: archive[archive.startIndex + nameStart ..< archive.startIndex + nameStart + nameLen], as: UTF8.self)
            let body = nameStart + nameLen + extraLen
            guard body + size <= archive.count else { break }
            if method == 0, match(name) { return archive.subdata(in: archive.startIndex + body ..< archive.startIndex + body + size) }
            o = body + size
        }
        return nil
    }
}
