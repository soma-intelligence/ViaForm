import Foundation
import simd

/// High definition object pipeline on top of Apple's on-device photogrammetry:
/// calibrated photos, photometric refinement of the geometry, then an 8K photo texture.
public enum ObjectHD {
    public struct Result: Sendable {
        public var mesh: ScanMesh
        public var refine: MeshRefiner.Report
        public var textureSide: Int
    }

    /// Atlas side for the memory left: 8K when the device can hold it, else 4K.
    public static var atlasSide: Int { MemoryBudget.availableBytes > 1_600 << 20 ? 8192 : 4096 }

    /// Apple's model file and its point cloud should share one frame; the model may come back in
    /// centimetres through some loaders. Picks the power of ten scale that matches the cloud.
    public static func matchScale(_ mesh: ScanMesh, to points: ColoredPoints) -> ScanMesh {
        guard points.positions.count > 100, mesh.vertexCount > 0 else { return mesh }
        let m = mesh.bounds, c = BoundingBox(points: points.positions)
        let me = simd_length(m.max - m.min), ce = simd_length(c.max - c.min)
        guard me > 0, ce > 0 else { return mesh }
        let s = [Float(0.01), 1, 100].min { abs(log($0 * me / ce)) < abs(log($1 * me / ce)) }!
        return s == 1 ? mesh : mesh.transformed(simd_float4x4(diagonal: SIMD4(s, s, s, 1)))
    }

    /// Makes the triangles wind outward. Apple's model can come back wound the other way, which
    /// turns every normal inward and blinds the visibility tests. A vertex that a photo actually
    /// sees (it matches the photo's depth) must face that camera: the majority decides.
    public static func orientedTowardCameras(_ input: ScanMesh, set: PhotoSet) -> ScanMesh {
        var mesh = input
        if mesh.normals.count != mesh.vertexCount { mesh.computeNormals() }
        var toward = 0, away = 0
        for p in Swift.stride(from: 0, to: set.photos.count, by: max(1, set.photos.count / 6)).map({ set.photos[$0] }) {
            let s = Float(320) / Float(max(p.width, p.height))
            let w = Int(Float(p.width) * s), h = Int(Float(p.height) * s)
            let K = p.intrinsics.scaled(from: SIMD2(Float(p.width), Float(p.height)), to: SIMD2(Float(w), Float(h)))
            let depth = DepthRaster.render(mesh, cameraToWorld: p.cameraToWorld, intrinsics: K, width: w, height: h)
            let toCam = p.cameraToWorld.inverse
            for (i, x) in mesh.positions.enumerated() {
                let q = toCam * SIMD4(x, 1)
                guard let uv = K.project(SIMD3(q.x, q.y, q.z)), uv.x >= 0, uv.y >= 0, uv.x < Float(w), uv.y < Float(h) else { continue }
                let d0 = depth[Int(uv.y) * w + Int(uv.x)]
                guard d0 > 0, abs(-q.z - d0) < 0.01 * d0 else { continue }
                if simd_dot(mesh.normals[i], p.eye - x) > 0 { toward += 1 } else { away += 1 }
            }
        }
        guard away > toward else { return mesh }
        for t in 0..<mesh.triangleCount { mesh.indices.swapAt(t * 3 + 1, t * 3 + 2) }
        mesh.computeNormals()
        return mesh
    }

    public static func process(_ apple: ScanMesh, set: PhotoSet, images: URL, points: ColoredPoints?,
                               progress: (String, Double) -> Void) throws -> Result {
        let scaled = points.map { matchScale(apple, to: $0) } ?? apple
        let mesh = orientedTowardCameras(scaled.welded(), set: set)
        let (refined, report) = try MeshRefiner.refine(mesh, set: set, images: images, points: points) { progress("Sharpening geometry", $0) }
        try Task.checkCancellation()
        var opts = TextureAtlas.Options()
        opts.atlasSide = atlasSide
        opts.maxViews = 400
        let views = PhotoViews.textureViews(set, images: images, mesh: refined)
        let textured = try TextureAtlas.build(refined, views: views, options: opts) { progress("Texturing in 8K", $0) }
        return Result(mesh: textured, refine: report, textureSide: textured.texture?.width ?? 0)
    }
}
