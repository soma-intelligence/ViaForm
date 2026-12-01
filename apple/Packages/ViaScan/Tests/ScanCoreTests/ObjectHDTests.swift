import Foundation
import simd
import Testing
@testable import ScanCore

/// Synthetic Object Capture: a 10 cm sphere with 2 mm relief and a printed pattern, photographed
/// from 24 known positions. The HD pipeline starts from a smooth coarse sphere (what Apple's
/// `.reduced` model gives) and must recover the relief and the pattern.
enum SyntheticObject {
    static let radius: Float = 0.1
    static let relief: Float = 0.002

    /// True surface radius in direction `d` (unit).
    static func surface(_ d: SIMD3<Float>) -> Float {
        radius + relief * sin(9 * atan2(d.z, d.x)) * sin(9 * acos(max(-1, min(1, d.y))))
    }

    /// Printed pattern: value noise at two scales, in 0...1.
    static func albedo(_ p: SIMD3<Float>) -> SIMD3<Float> {
        let a = noise(p * 180), b = noise(p * 60 + 7)
        let g = 0.15 + 0.7 * (0.6 * a + 0.4 * b)
        return SIMD3(g, g * 0.8 + 0.1, 1 - g * 0.9)
    }

    static func hash(_ x: Int32, _ y: Int32, _ z: Int32) -> Float {
        var h = UInt32(bitPattern: x &* 374761393 &+ y &* 668265263 &+ z &* 1274126177)
        h = (h ^ (h >> 13)) &* 1274126177
        return Float(h & 0xFFFF) / 65535
    }

    static func noise(_ p: SIMD3<Float>) -> Float {
        let f = p.rounded(.down), t = p - f
        let s = t * t * (3 - 2 * t)
        let i = SIMD3<Int32>(f)
        func h(_ dx: Int32, _ dy: Int32, _ dz: Int32) -> Float { hash(i.x + dx, i.y + dy, i.z + dz) }
        let x00 = h(0, 0, 0) + (h(1, 0, 0) - h(0, 0, 0)) * s.x, x10 = h(0, 1, 0) + (h(1, 1, 0) - h(0, 1, 0)) * s.x
        let x01 = h(0, 0, 1) + (h(1, 0, 1) - h(0, 0, 1)) * s.x, x11 = h(0, 1, 1) + (h(1, 1, 1) - h(0, 1, 1)) * s.x
        let y0 = x00 + (x10 - x00) * s.y, y1 = x01 + (x11 - x01) * s.y
        return y0 + (y1 - y0) * s.z
    }

    /// Camera to world looking at the origin from `eye`, -Z forward, +Y up.
    static func lookAt(_ eye: SIMD3<Float>) -> simd_float4x4 {
        let f = simd_normalize(-eye)
        let up: SIMD3<Float> = abs(f.y) > 0.95 ? SIMD3(0, 0, 1) : SIMD3(0, 1, 0)
        let r = simd_normalize(simd_cross(f, up)), u = simd_cross(r, f)
        return simd_float4x4(columns: (SIMD4(r, 0), SIMD4(u, 0), SIMD4(-f, 0), SIMD4(eye, 1)))
    }

    /// Renders the photos by sphere tracing the true surface, writes them and returns the calibrated set.
    static func photograph(into dir: URL, width: Int = 900, height: Int = 675, views: Int = 24) throws -> PhotoSet {
        try FileManager.default.createDirectory(at: dir, withIntermediateDirectories: true)
        let K = Intrinsics(fx: Float(width) * 0.9, fy: Float(width) * 0.9, cx: Float(width) / 2, cy: Float(height) / 2)
        var photos: [PhotoSet.Photo] = []
        for k in 0..<views {
            let ring = k % 3
            let angle = Float(k) / Float(views) * 2 * .pi
            let elevation: Float = [-0.35, 0.15, 0.7][ring]
            let dist: Float = 0.32
            let eye = SIMD3(cos(angle) * cos(elevation), sin(elevation), sin(angle) * cos(elevation)) * dist
            let pose = lookAt(eye)
            var rgba = [UInt8](repeating: 255, count: width * height * 4)
            rgba.withUnsafeMutableBufferPointer { P in
                let buf = P
                DispatchQueue.concurrentPerform(iterations: height) { y in
                    for x in 0..<width {
                        let dirCam = simd_normalize(SIMD3((Float(x) + 0.5 - K.cx) / K.fx, -(Float(y) + 0.5 - K.cy) / K.fy, -1))
                        let dir4 = pose * SIMD4(dirCam, 0)
                        let dir = SIMD3(dir4.x, dir4.y, dir4.z)
                        var t: Float = dist - radius - relief * 2
                        var hit = false
                        for _ in 0..<80 {
                            let p = eye + dir * t
                            let l = simd_length(p)
                            let d = l - surface(p / l)
                            if d < 1e-6 { hit = true; break }
                            t += d * 0.8
                            if t > dist + radius { break }
                        }
                        let o = (y * width + x) * 4
                        let c: SIMD3<Float> = hit ? albedo(eye + dir * t) : SIMD3(0.92, 0.92, 0.92)
                        buf[o] = UInt8(c.x * 255); buf[o + 1] = UInt8(c.y * 255); buf[o + 2] = UInt8(c.z * 255)
                    }
                }
            }
            let name = String(format: "IMG_%04d.jpg", k)
            try ImageDecoding.jpeg(rgba: rgba, width: width, height: height, quality: 0.95)!.write(to: dir.appendingPathComponent(name))
            photos.append(PhotoSet.Photo(file: name, cameraToWorld: pose, intrinsics: K, width: width, height: height, oriented: false))
        }
        return PhotoSet(photos: photos, convention: "synthetic")
    }

    /// Smooth sphere of about `triangles` faces (UV sphere), the stand-in for Apple's coarse model.
    static func coarseSphere(rings: Int = 24, segments: Int = 48) -> ScanMesh {
        var m = ScanMesh()
        for i in 0...rings {
            let v = Float(i) / Float(rings) * .pi
            for j in 0..<segments {
                let u = Float(j) / Float(segments) * 2 * .pi
                m.positions.append(SIMD3(sin(v) * cos(u), cos(v), sin(v) * sin(u)) * radius)
            }
        }
        for i in 0..<rings {
            for j in 0..<segments {
                let a = UInt32(i * segments + j), b = UInt32(i * segments + (j + 1) % segments)
                let c = a + UInt32(segments), d = b + UInt32(segments)
                m.indices += [a, b, c, b, d, c]
            }
        }
        m = m.welded()
        // Outward: a closed sphere has positive volume.
        if m.signedVolume < 0 { for t in 0..<m.triangleCount { m.indices.swapAt(t * 3 + 1, t * 3 + 2) }; m.computeNormals() }
        return m
    }

    /// RMS distance from the mesh vertices to the true surface, meters.
    static func surfaceError(_ m: ScanMesh) -> Float {
        var sum: Float = 0
        for p in m.positions {
            let l = simd_length(p)
            let e = l - surface(p / l)
            sum += e * e
        }
        return (sum / Float(max(1, m.vertexCount))).squareRoot()
    }
}

@Suite(.serialized) struct ObjectHDTests {
    static let folder: URL = FileManager.default.temporaryDirectory.appendingPathComponent("somascan-objecthd-test")
    nonisolated(unsafe) static var cached: PhotoSet?

    static func photos() throws -> PhotoSet {
        if let cached { return cached }
        let set = try SyntheticObject.photograph(into: folder)
        cached = set
        return set
    }

    @Test func calibrationFindsTheConventionUnderEachReading() throws {
        let set = try Self.photos()
        // Points on the true surface with their true colours.
        let coarse = SyntheticObject.coarseSphere()
        let pts = coarse.positions.map { p -> SIMD3<Float> in let d = simd_normalize(p); return d * SyntheticObject.surface(d) }
        let cols = pts.map { c -> SIMD3<UInt8> in let a = SyntheticObject.albedo(c) * 255; return SIMD3(UInt8(a.x), UInt8(a.y), UInt8(a.z)) }
        let points = ColoredPoints(positions: pts, colors: cols)
        func K(_ p: PhotoSet.Photo) -> simd_float3x3 {
            simd_float3x3(columns: (SIMD3(p.intrinsics.fx, 0, 0), SIMD3(0, p.intrinsics.fy, 0), SIMD3(p.intrinsics.cx, p.intrinsics.cy, 1)))
        }
        // As given (camera to world, -Z forward), then as OpenCV world to camera.
        let plain = set.photos.map { PhotoCalibration.RawPose(url: Self.folder.appendingPathComponent($0.file), transform: $0.cameraToWorld, intrinsics: K($0)) }
        let flip = simd_float4x4(diagonal: SIMD4(1, -1, -1, 1))
        let cv = set.photos.map { PhotoCalibration.RawPose(url: Self.folder.appendingPathComponent($0.file), transform: ($0.cameraToWorld * flip).inverse, intrinsics: K($0)) }
        let a = try PhotoCalibration.resolve(plain, points: points, mesh: coarse)
        print("calibration agreement \(a.agreement), coverage \(a.coverage)")
        #expect(a.set.convention == "camera-to-world, -Z forward, sensor image")
        #expect(a.agreement > 0.4)
        let b = try PhotoCalibration.resolve(cv, points: points, mesh: coarse)
        #expect(b.set.convention == "world-to-camera, +Z forward, sensor image")
        let e = simd_distance(b.set.photos[5].eye, set.photos[5].eye)
        #expect(e < 1e-4)
    }

    @Test func refinementRecoversTheRelief() throws {
        let set = try Self.photos()
        let coarse = SyntheticObject.coarseSphere()
        let before = SyntheticObject.surfaceError(coarse.subdivided().subdivided())
        var opts = MeshRefiner.Options()
        opts.maxTriangles = 300_000
        opts.imageSide = 900
        MeshRefiner.passHook = { pos, nrm, disp, conf in
            var agree: Float = 0, n: Float = 0, sxy: Float = 0, sxx: Float = 0, syy: Float = 0
            for v in 0..<pos.count where conf[v] > 0 {
                let d = simd_normalize(pos[v])
                let truth = (SyntheticObject.surface(d) - simd_length(pos[v])) / max(0.3, simd_dot(d, nrm[v]))
                sxy += truth * disp[v]; sxx += truth * truth; syy += disp[v] * disp[v]
                if (truth > 0) == (disp[v] > 0) { agree += 1 }
                n += 1
            }
            print("pass: confident \(Int(n)) of \(pos.count), same sign \(agree / max(1, n)), corr \(sxy / max(1e-12, (sxx * syy).squareRoot())), rms truth \((sxx / max(1, n)).squareRoot() * 1000) mm, rms disp \((syy / max(1, n)).squareRoot() * 1000) mm")
        }
        defer { MeshRefiner.passHook = nil }
        let (refined, report) = try MeshRefiner.refine(coarse, set: set, images: Self.folder, points: nil, options: opts)
        let after = SyntheticObject.surfaceError(refined)
        // Where the photos cover well (the lowest ring looks up from 20 degrees below the equator).
        let seen = { (m: ScanMesh) in ScanMesh(positions: m.positions.filter { $0.y > -0.05 }, normals: [], colors: []) }
        let seenBefore = SyntheticObject.surfaceError(seen(coarse.subdivided().subdivided()))
        let seenAfter = SyntheticObject.surfaceError(seen(refined))
        print("covered part: before \(seenBefore * 1000) mm, after \(seenAfter * 1000) mm")
        #expect(seenAfter < seenBefore * 0.4)
        print("relief error before \(before * 1000) mm, after \(after * 1000) mm, confident \(report.confident), shift \(report.meanShift * 1000) mm, edge \(report.edge * 1000) mm")
        #expect(report.confident > 0.5)
        #expect(after < before * 0.6)
    }

    @Test func textureReproducesThePattern() throws {
        let set = try Self.photos()
        var mesh = SyntheticObject.coarseSphere().subdivided()
        // On the true surface, so the test measures texturing alone.
        mesh.positions = mesh.positions.map { let d = simd_normalize($0); return d * SyntheticObject.surface(d) }
        mesh.computeNormals()
        var opts = TextureAtlas.Options()
        opts.atlasSide = 4096
        let views = PhotoViews.textureViews(set, images: Self.folder, mesh: mesh)
        let textured = try TextureAtlas.build(mesh, views: views, options: opts)
        let tex = try #require(textured.texture.flatMap { ImageDecoding.rgba(data: $0.jpeg) })
        // Colour error at triangle centres against the true pattern.
        var err: Float = 0
        var n = 0
        for t in Swift.stride(from: 0, to: textured.triangleCount, by: 7) {
            let i = (0..<3).map { Int(textured.indices[t * 3 + $0]) }
            let p = (textured.positions[i[0]] + textured.positions[i[1]] + textured.positions[i[2]]) / 3
            let uv = (textured.uvs[i[0]] + textured.uvs[i[1]] + textured.uvs[i[2]]) / 3
            let c = tex.pixels.withUnsafeBufferPointer { ViewColoring.bilinear($0, tex.width, tex.height, uv.x * Float(tex.width) - 0.5, uv.y * Float(tex.height) - 0.5) }
            let d = simd_normalize(p)
            err += simd_length(c - SyntheticObject.albedo(d * SyntheticObject.surface(d)))
            n += 1
        }
        let mean = err / Float(n)
        print("texture colour error \(mean), charts \(TextureAtlas.lastStats)")
        #expect(mean < 0.12)
        #expect(TextureAtlas.lastStats.scale > 0.5)
    }

    @Test func solidKeepsDetailAndPassesPrintCheck() throws {
        var mesh = SyntheticObject.coarseSphere().subdivided().subdivided()
        mesh.positions = mesh.positions.map { let d = simd_normalize($0); return d * SyntheticObject.surface(d) }
        // Cut a hole at the bottom, like the side an object rests on.
        let keep = mesh.positions.map { $0.y > -0.08 }
        mesh = mesh.filtered(keepVertex: keep)
        mesh.computeNormals()
        let (solid, report) = try DetailSolid.solidify(mesh)
        let check = PrintCheck.run(solid)
        print("solid: \(check), from scan \(report.fromScan)")
        #expect(check.watertight)
        #expect(check.pieces == 1)
        // The relief survives: error to the true surface well under the 2 mm relief, away from the hole.
        let top = ScanMesh(positions: solid.positions.filter { $0.y > -0.06 }, normals: [], colors: [])
        print("solid surface error \(SyntheticObject.surfaceError(top) * 1000) mm, input \(SyntheticObject.surfaceError(mesh) * 1000) mm, tris \(solid.triangleCount)")
        #expect(SyntheticObject.surfaceError(top) < 0.0006)
        let stl = MeshExporters.stl(solid)
        #expect(stl.count == 84 + solid.triangleCount * 50)
        let threeMF = ThreeMF.data(solid)
        #expect(threeMF.prefix(4) == Data([0x50, 0x4B, 0x03, 0x04]))
    }
}
