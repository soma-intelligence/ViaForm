import Foundation
import simd

/// Turns depth keyframes into a colored mesh: TSDF fusion, surface nets, cleanup.
public enum ScanProcessor {
    public struct Progress: Sendable {
        public var stage: String
        public var fraction: Double
        public var remainingSeconds: Double?
    }

    /// Default cost of one voxel update in seconds, refined by measurement on device.
    static let defaultUpdateCost: Double = 18e-9
    static let costKey = "ScanKit.fusionUpdateCost"

    static var updateCost: Double {
        let v = UserDefaults.standard.double(forKey: costKey)
        return v > 0 ? v : defaultUpdateCost
    }

    /// Effective fusion parameters for a mode, preset and optional LiDAR settings.
    public static func filter(mode: ScanMode, preset: ProcessingPreset, settings: LidarSettings?) -> (voxel: Float, filter: TSDFVolume.Filter) {
        var voxel = preset.voxelSize
        var f = TSDFVolume.Filter(pixelStep: preset.pixelStep)
        if mode == .trueDepth {
            f.minDepth = 0.1
            f.maxDepth = 0.8
            f.minConfidence = 0
            // Head space box (ARFaceAnchor origin sits near the center of the head).
            f.bounds = BoundingBox(min: SIMD3(-0.13, -0.22, -0.16), max: SIMD3(0.13, 0.17, 0.16))
        } else {
            let s = settings ?? .automatic
            f.minConfidence = UInt8(s.minConfidence.rawValue)
            f.minDepth = max(LidarSettings.hardwareRange.lowerBound, s.minRange)
            f.maxDepth = min(LidarSettings.hardwareRange.upperBound, s.maxRange)
            if preset.quality != .custom, let o = s.voxelOverride { voxel = o }
        }
        return (voxel, f)
    }

    /// Estimated total processing time in seconds.
    public static func estimateSeconds(infos: [KeyframeInfo], mode: ScanMode, preset: ProcessingPreset, settings: LidarSettings?) -> Double {
        guard let first = infos.first else { return 0 }
        let (voxel, f) = filter(mode: mode, preset: preset, settings: settings)
        let pixels = Double(first.depthWidth * first.depthHeight) / Double(f.pixelStep * f.pixelStep)
        let samplesPerRay = Double(2 * truncation(voxel: voxel, preset: preset, mode: mode) / voxel / 0.75) + 1
        let updates = Double(infos.count) * pixels * samplesPerRay * 0.7 // about 70 % valid pixels
        let fusion = updates * updateCost
        // Meshing cost grows with the number of surface voxels, roughly 1 / voxel².
        let meshing = Double(infos.count) * pixels * 0.02 * (0.01 / Double(voxel)) * 2e-6
        let post = Double(preset.smoothingIterations) * 0.5 + 1
        return fusion + meshing + post + Double(infos.count) * 0.01 // decode cost
    }

    /// Research grade fusion for one scan:
    /// 1. depth preprocessing with a sensor noise model (``DepthPreprocessor``),
    /// 2. drift correction by direct SDF alignment of each frame (``PoseRefiner``, Bylow et al. 2013),
    /// 3. weighted TSDF fusion and surface nets meshing,
    /// 4. cleanup, then colours from the best views (``ViewColoring``, after Waechter et al. 2014).
    /// The Fast preset skips steps 2 and 4.
    public static func process(store: KeyframeStore, mode: ScanMode, preset: ProcessingPreset, settings: LidarSettings?,
                               textured: Bool = true,
                               progress: @escaping @Sendable (Progress) -> Void) throws -> ScanMesh {
        let infos = store.allInfos
        guard !infos.isEmpty else { throw ScanError.noData("no keyframes") }
        let (requested, filter) = filter(mode: mode, preset: preset, settings: settings)
        let maxBlocks = MemoryBudget.fusionBlocks()
        // Finest voxel whose volume fits in memory. A room at 5 mm needs several GB, so the
        // size grows with the scanned surface instead of crashing the app.
        progress(Progress(stage: "Measuring the scene", fraction: 0, remainingSeconds: nil))
        var voxel = try chooseVoxel(store: store, infos: infos, filter: filter, requested: requested,
                                    truncation: { truncation(voxel: $0, preset: preset, mode: mode) }, maxBlocks: maxBlocks)
        var attempt = 0
        while true {
            let fused = try fuse(store: store, infos: infos, mode: mode, preset: preset, filter: filter,
                                 voxel: voxel, maxBlocks: maxBlocks, progress: progress)
            if let fused {
                var mesh = fused.mesh
                guard !mesh.isEmpty else { throw ScanError.noData("no surface found, scan longer or lower the confidence") }
                try Task.checkCancellation()
                progress(Progress(stage: "Cleaning", fraction: 0.82, remainingSeconds: nil))
                mesh = postProcess(mesh, preset: preset)
                mesh = capped(mesh)
                if preset.quality != .fast {
                    try ViewColoring.colorize(&mesh, store: store, infos: infos, poses: fused.poses) { f in
                        progress(Progress(stage: "Coloring from best views", fraction: 0.84 + f * 0.04, remainingSeconds: nil))
                    }
                    if textured {
                        var o = TextureAtlas.Options()
                        let big = preset.quality != .medium && MemoryBudget.availableBytes > 700 << 20
                        o.atlasSide = big ? 4096 : 2048
                        mesh = try TextureAtlas.build(mesh, store: store, infos: infos, poses: fused.poses, options: o) { f in
                            progress(Progress(stage: "Texturing", fraction: 0.88 + f * 0.11, remainingSeconds: nil))
                        }
                    }
                }
                progress(Progress(stage: "Done", fraction: 1, remainingSeconds: 0))
                return mesh
            }
            // The estimate was short: the volume filled up. Retry coarser rather than leave holes.
            attempt += 1
            guard attempt <= 4 else { throw ScanError.noData("scene too large for this device's memory") }
            voxel *= 1.5
        }
    }

    /// Most triangles kept for the viewer, colouring and exports.
    public static let maxTriangles = 1_500_000

    static func capped(_ mesh: ScanMesh) -> ScanMesh {
        guard mesh.triangleCount > maxTriangles else { return mesh }
        var m = mesh.decimated(keepRatio: Float(maxTriangles) / Float(mesh.triangleCount))
        if m.normals.count != m.positions.count { m.computeNormals() }
        return m
    }

    /// Truncation band in meters. It must cover the sensor noise, or noisy frames carve holes
    /// and leave double surfaces where passes overlap: about 3 sigma of the iPhone LiDAR at
    /// 2 m (Open3D and KinectFusion use 4 to 5 voxels of 1 cm), a few mm for TrueDepth.
    public static func truncation(voxel: Float, preset: ProcessingPreset, mode: ScanMode) -> Float {
        max(voxel * preset.truncationVoxels, mode == .trueDepth ? 0.005 : 0.025)
    }

    /// Fusion and meshing. Nil when the volume hit its block cap. The volume is released on return.
    ///
    /// Two passes above Fast. Pass 1 tracks each frame against the model built so far
    /// (Bylow et al. 2013). Pass 2 re-registers every frame, the first ones included, against
    /// the complete pass 1 model, then fuses again from scratch: frames now agree with the
    /// consensus surface instead of the partial one they saw, which removes the doubled
    /// walls and steps where two passes over the same area met (the same idea as the model
    /// re-registration in BundleFusion, Dai et al. 2017, without its GPU sparse features).
    static func fuse(store: KeyframeStore, infos: [KeyframeInfo], mode: ScanMode, preset: ProcessingPreset,
                     filter: TSDFVolume.Filter, voxel: Float, maxBlocks: Int,
                     progress: @escaping @Sendable (Progress) -> Void) throws -> (mesh: ScanMesh, poses: [simd_float4x4])? {
        let trunc = truncation(voxel: voxel, preset: preset, mode: mode)
        let refine = preset.quality != .fast
        let twoPass = preset.quality == .hd || preset.quality == .custom
        var params = DepthPreprocessor.Parameters(minDepth: filter.minDepth, maxDepth: filter.maxDepth, minConfidence: filter.minConfidence)
        if mode == .trueDepth {
            // TrueDepth is a structured light sensor at arm's length: tighter, millimetre scale edges.
            params.edgeAbsolute = 0.004
            params.edgeQuadratic = 0.02
        }
        var p = preset
        p.voxelSize = voxel
        let estimate = estimateSeconds(infos: infos, mode: mode, preset: p, settings: nil) * (refine ? 1.6 : 1) * (twoPass ? 2.2 : 1)
        let start = Date()
        let span = twoPass ? 0.32 : 0.65
        func report(_ f: Double, _ stage: String) {
            progress(Progress(stage: stage, fraction: f, remainingSeconds: max(0, estimate - Date().timeIntervalSince(start))))
        }

        // Pass 1: sequential tracking and fusion.
        var poses: [simd_float4x4] = []
        poses.reserveCapacity(infos.count)
        var updates = 0
        do {
            let volume = TSDFVolume(voxelSize: voxel, truncation: trunc, maxBlocks: maxBlocks)
            var correction = matrix_identity_float4x4
            for (i, info) in infos.enumerated() {
                try Task.checkCancellation()
                let kf = try store.load(info, colorMaxSide: twoPass ? 0 : (refine ? 320 : 640))
                let weights = DepthPreprocessor.weights(kf, parameters: params)
                let tracked = info.cameraToWorld
                var pose = correction * tracked
                // The first frames build the model the others align to.
                if refine && i >= 2 {
                    let result = PoseRefiner.refine(volume, points: PoseRefiner.points(kf, weights: weights), initial: pose)
                    if result.accepted {
                        pose = result.pose
                        correction = pose * tracked.inverse
                    }
                }
                poses.append(pose)
                updates += volume.integrate(kf, filter: filter, weights: weights, pose: pose)
                if volume.isFull { return nil }
                report(Double(i + 1) / Double(infos.count) * span, twoPass ? "Aligning depth \(i + 1)/\(infos.count)" : "Fusing depth \(i + 1)/\(infos.count)")
            }
            if !twoPass {
                let fusionTime = Date().timeIntervalSince(start)
                if updates > 100_000 && !refine { UserDefaults.standard.set(fusionTime / Double(updates), forKey: costKey) }
                try Task.checkCancellation()
                let mesh = SurfaceNets.mesh(volume) { f in
                    progress(Progress(stage: "Building surface", fraction: 0.65 + f * 0.15, remainingSeconds: nil))
                }
                return (mesh, poses)
            }
            // Pass 2a: every frame against the complete model. Tighter limits: pass 1 is close.
            var limits = PoseRefiner.Limits()
            limits.maxTranslation = 0.02
            limits.maxRotation = 1.5 * .pi / 180
            for (i, info) in infos.enumerated() {
                try Task.checkCancellation()
                let kf = try store.load(info, colorMaxSide: 0)
                let weights = DepthPreprocessor.weights(kf, parameters: params)
                let result = PoseRefiner.refine(volume, points: PoseRefiner.points(kf, weights: weights, step: 3),
                                                initial: poses[i], limits: limits, maxIterations: 8)
                if result.accepted { poses[i] = result.pose }
                report(span + Double(i + 1) / Double(infos.count) * 0.1, "Closing seams \(i + 1)/\(infos.count)")
            }
        } // pass 1 volume released here, before the final one is allocated

        // Pass 2b: fuse again with the consensus poses.
        let volume = TSDFVolume(voxelSize: voxel, truncation: trunc, maxBlocks: maxBlocks)
        for (i, info) in infos.enumerated() {
            try Task.checkCancellation()
            let kf = try store.load(info, colorMaxSide: 320)
            let weights = DepthPreprocessor.weights(kf, parameters: params)
            volume.integrate(kf, filter: filter, weights: weights, pose: poses[i])
            if volume.isFull { return nil }
            report(span + 0.1 + Double(i + 1) / Double(infos.count) * (0.65 - span - 0.1), "Fusing depth \(i + 1)/\(infos.count)")
        }
        try Task.checkCancellation()
        let mesh = SurfaceNets.mesh(volume) { f in
            progress(Progress(stage: "Building surface", fraction: 0.65 + f * 0.15, remainingSeconds: nil))
        }
        return (mesh, poses)
    }

    /// Picks the finest voxel size, from `requested` up, whose TSDF fits in `maxBlocks`.
    ///
    /// The scanned surface area is measured on a sample of frames: depth samples are binned
    /// in 6 cm cells, and each occupied cell counts as one patch of surface. The truncation band
    /// on both sides of the surface and the slant of surfaces through blocks roughly triple the
    /// blocks a flat, axis aligned surface would need.
    static func chooseVoxel(store: KeyframeStore, infos: [KeyframeInfo], filter: TSDFVolume.Filter,
                            requested: Float, truncation: (Float) -> Float, maxBlocks: Int) throws -> Float {
        let area = try surfaceArea(store: store, infos: infos, filter: filter)
        var voxel = requested
        while voxel < 0.05 {
            if estimatedBlocks(area: area, voxel: voxel, truncationVoxels: truncation(voxel) / voxel) <= Double(maxBlocks) * 0.8 { break }
            voxel *= 1.25
        }
        return min(voxel, 0.05)
    }

    static func estimatedBlocks(area: Double, voxel: Float, truncationVoxels: Float) -> Double {
        let side = Double(voxel) * Double(TSDFVolume.blockSide)
        let band = 1 + 2 * Double(truncationVoxels) / Double(TSDFVolume.blockSide)
        return area / (side * side) * 2 * band
    }

    /// Scanned surface in m², from up to 48 frames spread over the capture.
    static func surfaceArea(store: KeyframeStore, infos: [KeyframeInfo], filter: TSDFVolume.Filter) throws -> Double {
        let cell: Float = 0.06
        var cells = Set<SIMD3<Int32>>()
        let stride0 = max(1, infos.count / 48)
        for info in Swift.stride(from: 0, to: infos.count, by: stride0).map({ infos[$0] }) {
            try Task.checkCancellation()
            let kf = try store.load(info, colorMaxSide: 0)
            let w = info.depthWidth, h = info.depthHeight
            guard kf.depth.count == w * h else { continue }
            let hasConf = kf.confidence.count == w * h
            let m = info.cameraToWorld
            for v in Swift.stride(from: 0, to: h, by: 3) {
                for u in Swift.stride(from: 0, to: w, by: 3) {
                    let i = v * w + u
                    let d = kf.depth[i]
                    guard d > filter.minDepth, d < filter.maxDepth else { continue }
                    if hasConf && kf.confidence[i] < filter.minConfidence { continue }
                    let pc = info.intrinsics.unproject(u: Float(u) + 0.5, v: Float(v) + 0.5, depth: d)
                    let pw = m * SIMD4(pc, 1)
                    let q = SIMD3(pw.x, pw.y, pw.z)
                    if let b = filter.bounds, !b.contains(q) { continue }
                    cells.insert(SIMD3<Int32>((q / cell).rounded(.down)))
                }
            }
        }
        // A surface crossing a cube cuts about 1.3 cell faces of area on average.
        return Double(cells.count) * Double(cell * cell) * 1.3
    }

    /// Point cloud mode: the fused surface sampled at voxel spacing, with normals and colours,
    /// then statistical outlier removal. Much cleaner than the raw live points, which keep every
    /// depth sample's noise and the drift between passes.
    public static func processPointCloud(store: KeyframeStore, preset: ProcessingPreset, settings: LidarSettings?,
                                         progress: @escaping @Sendable (Progress) -> Void) throws -> PointCloud {
        var p = preset
        p.smoothingIterations = min(p.smoothingIterations, 1)
        let mesh = try process(store: store, mode: .pointCloud, preset: p, settings: settings, textured: false) { pr in
            progress(Progress(stage: pr.stage, fraction: pr.fraction * 0.95, remainingSeconds: pr.remainingSeconds))
        }
        progress(Progress(stage: "Removing outliers", fraction: 0.96, remainingSeconds: nil))
        let cloud = PointCloud(mesh: mesh).removingStatisticalOutliers(k: 8, stdRatio: 2.5)
        progress(Progress(stage: "Done", fraction: 1, remainingSeconds: 0))
        return cloud
    }

    public static func postProcess(_ input: ScanMesh, preset: ProcessingPreset) -> ScanMesh {
        var mesh = input
        if preset.removeFloaters { mesh = mesh.removingFloaters(minFraction: 0.02) }
        if preset.smoothingIterations > 0 { mesh = mesh.smoothed(iterations: preset.smoothingIterations) }
        if preset.keepRatio < 0.999 { mesh = mesh.decimated(keepRatio: preset.keepRatio) }
        if mesh.normals.count != mesh.positions.count { mesh.computeNormals() }
        return mesh
    }

    /// Point cloud straight from keyframes, without meshing.
    public static func pointCloud(store: KeyframeStore, mode: ScanMode, preset: ProcessingPreset, settings: LidarSettings?) throws -> PointCloud {
        let (voxel, f) = filter(mode: mode, preset: preset, settings: settings)
        var acc = VoxelPointAccumulator(voxelSize: voxel)
        let params = DepthPreprocessor.Parameters(minDepth: f.minDepth, maxDepth: f.maxDepth, minConfidence: f.minConfidence)
        for info in store.allInfos {
            let kf = try store.load(info, colorMaxSide: 640)
            let weights = DepthPreprocessor.weights(kf, parameters: params)
            let m = kf.info.cameraToWorld
            for v in stride(from: 0, to: info.depthHeight, by: f.pixelStep) {
                for u in stride(from: 0, to: info.depthWidth, by: f.pixelStep) {
                    let i = v * info.depthWidth + u
                    let d = kf.depth[i]
                    guard weights[i] > 0 else { continue }
                    let pc = info.intrinsics.unproject(u: Float(u) + 0.5, v: Float(v) + 0.5, depth: d)
                    let pw = m * SIMD4(pc, 1)
                    acc.add(SIMD3(pw.x, pw.y, pw.z), color: kf.color(atDepthPixel: u, v))
                }
            }
        }
        return acc.cloud()
    }
}
