import Foundation
import simd

/// Photographic texture atlas for a fused mesh, built on the phone from the keyframe images.
///
/// Follows the structure of Waechter, Moehrle and Goesele, "Let There Be Color! Large-Scale
/// Texturing of 3D Reconstructions" (ECCV 2014):
/// 1. View selection per face. The data term favours views that see the face large, sharp and
///    unoccluded (projected area times a motion blur penalty, standing in for the paper's
///    gradient magnitude integral), and a Potts smoothness term favours neighbours that use the
///    same view, so the texture comes in large patches with few seams. The paper solves this
///    with graph cuts; iterated conditional modes on the top candidates gets close at a fraction
///    of the memory.
/// 2. Each connected patch with one view becomes a chart: its UVs are the projection into that
///    photo, and the photo region is copied into the atlas at up to full resolution, with real
///    pixels around the chart as padding (no bleeding at mip levels).
/// 3. Exposure differences between photos are removed with per view colour gains solved over
///    all seams (gain compensation, Brown and Lowe, IJCV 2007), in place of the paper's per
///    vertex colour leveling.
public enum TextureAtlas {
    public struct Options: Sendable {
        public var atlasSide = 4096
        /// Views kept per face before the labeling.
        public var candidates = 4
        /// Potts weight per neighbour with another view, against a data cost in 0...1.
        public var smoothness: Float = 0.22
        public var iterations = 6
        /// Most views examined (spread over the capture, sharpest preferred).
        public var maxViews = 220
        public init() {}
    }

    /// Charts and texels per photo pixel of the last atlas (1 keeps the photos' full resolution).
    nonisolated(unsafe) public static var lastStats: (labeled: Int, charts: Int, scale: Float) = (0, 0, 0)

    nonisolated(unsafe) public static var diagnostics: ((String) -> Void)?

    struct Chart {
        var view: Int
        var faces: [Int32]
        var minPx = SIMD2<Float>(repeating: .greatestFiniteMagnitude)
        var maxPx = SIMD2<Float>(repeating: -.greatestFiniteMagnitude)
        var atlasOrigin = SIMD2<Int>(0, 0)
        var size = SIMD2<Int>(0, 0)
    }

    /// One photo that can colour the mesh.
    public struct View: Sendable {
        /// Camera to world. The camera looks along -Z with +Y up (ARKit convention).
        public var cameraToWorld: simd_float4x4
        /// Intrinsics in pixels of the full colour image.
        public var intrinsics: Intrinsics
        public var imageWidth: Int
        public var imageHeight: Int
        /// 0...1, higher for a sharper photo.
        public var sharpness: Float
        public var imageURL: URL?
        /// Decode with the file's orientation applied (the intrinsics refer to the turned image).
        public var oriented: Bool
        /// Depth of the scene from this view (meters along the view axis, 0 where unknown), for occlusion.
        public var depthWidth: Int
        public var depthHeight: Int
        public var depth: @Sendable () throws -> [Float]

        public init(cameraToWorld: simd_float4x4, intrinsics: Intrinsics, imageWidth: Int, imageHeight: Int, sharpness: Float,
                    imageURL: URL?, oriented: Bool, depthWidth: Int, depthHeight: Int, depth: @escaping @Sendable () throws -> [Float]) {
            self.cameraToWorld = cameraToWorld
            self.intrinsics = intrinsics
            self.imageWidth = imageWidth
            self.imageHeight = imageHeight
            self.sharpness = sharpness
            self.imageURL = imageURL
            self.oriented = oriented
            self.depthWidth = depthWidth
            self.depthHeight = depthHeight
            self.depth = depth
        }

        func decode(maxSide: Int) -> (pixels: [UInt8], width: Int, height: Int)? {
            guard let imageURL else { return nil }
            return ImageDecoding.rgba(url: imageURL, maxSide: maxSide, oriented: oriented)
        }
    }

    /// LiDAR keyframes: the views come from the keyframe store, with the sensor depth for occlusion.
    public static func build(_ mesh: ScanMesh, store: KeyframeStore, infos allInfos: [KeyframeInfo], poses allPoses: [simd_float4x4],
                             options: Options = Options(), progress: (Double) -> Void = { _ in }) throws -> ScanMesh {
        guard mesh.triangleCount > 0, allInfos.count == allPoses.count else { return mesh }
        // Views that have a colour image, thinned to `maxViews` keeping the sharpest of each run.
        var viewIdx = allInfos.indices.filter { allInfos[$0].imageWidth > 0 }
        guard !viewIdx.isEmpty else { return mesh }
        if viewIdx.count > options.maxViews {
            let run = Double(viewIdx.count) / Double(options.maxViews)
            var picked: [Int] = []
            for k in 0..<options.maxViews {
                let lo = Int(Double(k) * run), hi = min(viewIdx.count, Int(Double(k + 1) * run))
                guard lo < hi else { continue }
                picked.append(viewIdx[lo..<hi].min { (allInfos[$0].motionBlur ?? 0) < (allInfos[$1].motionBlur ?? 0) }!)
            }
            viewIdx = picked
        }
        let views = viewIdx.map { i -> View in
            let info = allInfos[i]
            let blurPx = (info.motionBlur ?? 0) * Float(max(info.imageWidth, info.imageHeight)) / 1920
            let size = SIMD2<Float>(Float(info.depthWidth), Float(info.depthHeight))
            let full = SIMD2<Float>(Float(info.imageWidth), Float(info.imageWidth) * size.y / size.x)
            return View(cameraToWorld: allPoses[i], intrinsics: info.intrinsics.scaled(from: size, to: full),
                        imageWidth: info.imageWidth, imageHeight: info.imageHeight, sharpness: 1 / (1 + blurPx * blurPx * 0.5),
                        imageURL: store.imageURL(info), oriented: false, depthWidth: info.depthWidth, depthHeight: info.depthHeight,
                        depth: { try store.load(info, colorMaxSide: 0).depth })
        }
        return try build(mesh, views: views, options: options, progress: progress)
    }

    /// Any set of calibrated photos (Object Capture, or keyframes through the overload above).
    public static func build(_ mesh: ScanMesh, views: [View], options: Options = Options(), progress: (Double) -> Void = { _ in }) throws -> ScanMesh {
        let faceCount = mesh.triangleCount
        guard faceCount > 0, !views.isEmpty else { return mesh }
        let V = views.count
        let K = options.candidates

        // Face geometry.
        var centroid = [SIMD3<Float>](repeating: .zero, count: faceCount)
        var normal = [SIMD3<Float>](repeating: .zero, count: faceCount)
        for f in 0..<faceCount {
            let (a, b, c) = mesh.triangle(f)
            centroid[f] = (a + b + c) / 3
            let n = simd_cross(b - a, c - a)
            let l = simd_length(n)
            normal[f] = l > 0 ? n / l : .zero
        }

        // 1. Candidate views per face: top K by score.
        var candView = [Int32](repeating: -1, count: faceCount * K)
        var candScore = [Float](repeating: 0, count: faceCount * K)
        let chunks = max(1, min(64, faceCount / 4096))
        let chunkSize = (faceCount + chunks - 1) / chunks
        let positions = mesh.positions, indices = mesh.indices
        for (k, info) in views.enumerated() {
            try Task.checkCancellation()
            let depth = try info.depth()
            guard depth.count >= info.depthWidth * info.depthHeight else { continue }
            let toCam = info.cameraToWorld.inverse
            let eye = SIMD3(info.cameraToWorld.columns.3.x, info.cameraToWorld.columns.3.y, info.cameraToWorld.columns.3.z)
            let dw = info.depthWidth, dh = info.depthHeight
            let scale = Float(info.imageWidth) / Float(dw)
            let Kd = info.intrinsics.scaled(from: SIMD2(Float(info.imageWidth), Float(info.imageWidth) * Float(dh) / Float(dw)),
                                            to: SIMD2(Float(dw), Float(dh)))
            let sharp = info.sharpness
            let view = Int32(k)
            depth.withUnsafeBufferPointer { D in
                candView.withUnsafeMutableBufferPointer { CVb in
                    candScore.withUnsafeMutableBufferPointer { CSb in
                        let CV = CVb, CS = CSb
                        DispatchQueue.concurrentPerform(iterations: chunks) { chunk in
                            let lo = chunk * chunkSize, hi = min(faceCount, lo + chunkSize)
                            guard lo < hi else { return }
                            for f in lo..<hi {
                                let toEye = eye - centroid[f]
                                let dist = simd_length(toEye)
                                guard dist > 0.05 else { continue }
                                let cosine = simd_dot(normal[f], toEye / dist)
                                guard cosine > 0.15 else { continue }
                                var p0 = SIMD2<Float>.zero, p1 = SIMD2<Float>.zero, p2 = SIMD2<Float>.zero
                                var ok = true
                                for j in 0..<3 {
                                    let p = positions[Int(indices[f * 3 + j])]
                                    let q4 = toCam * SIMD4(p, 1)
                                    let q = SIMD3(q4.x, q4.y, q4.z)
                                    guard let uv = Kd.project(q) else { ok = false; break }
                                    let u = Int(uv.x), v = Int(uv.y)
                                    guard u >= 1, v >= 1, u < dw - 1, v < dh - 1 else { ok = false; break }
                                    let z = -q.z
                                    let d = D[v * dw + u]
                                    // Occluded, or the depth there belongs to another surface.
                                    guard d > 0, abs(d - z) < 0.015 + 0.02 * z else { ok = false; break }
                                    switch j {
                                    case 0: p0 = uv * scale
                                    case 1: p1 = uv * scale
                                    default: p2 = uv * scale
                                    }
                                }
                                guard ok else { continue }
                                let e1 = p1 - p0, e2 = p2 - p0
                                let area = abs(e1.x * e2.y - e1.y * e2.x) * 0.5
                                let score = area * sharp * (0.5 + 0.5 * cosine)
                                guard score > CS[f * K + K - 1] else { continue }
                                var j = K - 1
                                while j > 0 && CS[f * K + j - 1] < score {
                                    CS[f * K + j] = CS[f * K + j - 1]
                                    CV[f * K + j] = CV[f * K + j - 1]
                                    j -= 1
                                }
                                CS[f * K + j] = score
                                CV[f * K + j] = view
                            }
                        }
                    }
                }
            }
            progress(0.35 * Double(k + 1) / Double(V))
        }

        // Face adjacency through shared edges.
        var neighbors = [Int32](repeating: -1, count: faceCount * 3)
        do {
            var firstFace: [UInt64: Int32] = [:]
            firstFace.reserveCapacity(faceCount * 2)
            for f in 0..<faceCount {
                for e in 0..<3 {
                    let a = indices[f * 3 + e], b = indices[f * 3 + (e + 1) % 3]
                    let key = UInt64(min(a, b)) << 32 | UInt64(max(a, b))
                    if let g = firstFace.removeValue(forKey: key) {
                        let gi = Int(g)
                        neighbors[f * 3 + e] = Int32(gi / 3)
                        neighbors[gi] = Int32(f)
                    } else {
                        firstFace[key] = Int32(f * 3 + e)
                    }
                }
            }
        }
        try Task.checkCancellation()

        // 2. Labeling: iterated conditional modes over the candidates.
        var label = (0..<faceCount).map { candView[$0 * K] }
        for _ in 0..<options.iterations {
            var changed = 0
            for f in 0..<faceCount {
                let best = candScore[f * K]
                var bestLabel = label[f]
                var bestCost = Float.greatestFiniteMagnitude
                func cost(_ l: Int32, data: Float) -> Float {
                    var c = data
                    for e in 0..<3 {
                        let g = neighbors[f * 3 + e]
                        if g >= 0 && label[Int(g)] != l { c += options.smoothness }
                    }
                    return c
                }
                if best > 0 {
                    for j in 0..<K {
                        let l = candView[f * K + j]
                        guard l >= 0 else { break }
                        let c = cost(l, data: 1 - candScore[f * K + j] / best)
                        if c < bestCost { bestCost = c; bestLabel = l }
                    }
                } else {
                    // Never seen cleanly: borrow the most common neighbour view.
                    for e in 0..<3 {
                        let g = neighbors[f * 3 + e]
                        guard g >= 0, label[Int(g)] >= 0 else { continue }
                        let c = cost(label[Int(g)], data: 0)
                        if c < bestCost { bestCost = c; bestLabel = label[Int(g)] }
                    }
                }
                if bestLabel != label[f] { label[f] = bestLabel; changed += 1 }
            }
            if changed == 0 { break }
        }
        // Island removal: the local solver leaves small patches on dense meshes, and every patch
        // costs a chart, padding and a seam. A face of a small patch takes the most common view
        // among its neighbours outside the patch, when that view also sees it.
        let minPatch = max(24, faceCount / 25_000)
        for _ in 0..<6 {
            var comp = [Int32](repeating: -1, count: faceCount)
            var sizes: [Int] = []
            var stack: [Int32] = []
            for f in 0..<faceCount where comp[f] < 0 {
                let id = Int32(sizes.count)
                var n = 0
                comp[f] = id
                stack.append(Int32(f))
                while let g = stack.popLast() {
                    n += 1
                    for e in 0..<3 {
                        let h = neighbors[Int(g) * 3 + e]
                        if h >= 0, comp[Int(h)] < 0, label[Int(h)] == label[f] { comp[Int(h)] = id; stack.append(h) }
                    }
                }
                sizes.append(n)
            }
            var changed = 0
            for f in 0..<faceCount where sizes[Int(comp[f])] < minPatch {
                var bestLabel: Int32 = -1, bestCount = 0
                for e in 0..<3 {
                    let g = neighbors[f * 3 + e]
                    guard g >= 0, comp[Int(g)] != comp[f] else { continue }
                    let l = label[Int(g)]
                    guard l >= 0 else { continue }
                    let sees = (0..<K).contains { candView[f * K + $0] == l } || candScore[f * K] <= 0
                    guard sees else { continue }
                    var count = 0
                    for e2 in 0..<3 where neighbors[f * 3 + e2] >= 0 && label[Int(neighbors[f * 3 + e2])] == l { count += 1 }
                    if count > bestCount { bestCount = count; bestLabel = l }
                }
                if bestLabel >= 0, bestLabel != label[f] { label[f] = bestLabel; changed += 1 }
            }
            if changed == 0 { break }
        }
        progress(0.42)

        // 3. Charts: connected faces with the same view.
        var chartOf = [Int32](repeating: -1, count: faceCount)
        var charts: [Chart] = []
        var stack: [Int32] = []
        for f in 0..<faceCount where label[f] >= 0 && chartOf[f] < 0 {
            let c = Int32(charts.count)
            var chart = Chart(view: Int(label[f]), faces: [])
            chartOf[f] = c
            stack.append(Int32(f))
            while let g = stack.popLast() {
                chart.faces.append(g)
                for e in 0..<3 {
                    let h = neighbors[Int(g) * 3 + e]
                    if h >= 0, chartOf[Int(h)] < 0, label[Int(h)] == label[f] {
                        chartOf[Int(h)] = c
                        stack.append(h)
                    }
                }
            }
            charts.append(chart)
        }

        // Projected UVs (source image pixels) per chart corner, and chart extents.
        var cornerPx = [SIMD2<Float>](repeating: .zero, count: faceCount * 3)
        for ci in charts.indices {
            let info = views[charts[ci].view]
            let toCam = info.cameraToWorld.inverse
            for f in charts[ci].faces {
                for j in 0..<3 {
                    let p = positions[Int(indices[Int(f) * 3 + j])]
                    let q4 = toCam * SIMD4(p, 1)
                    let qc = SIMD3(q4.x, q4.y, min(q4.z, -1e-3))
                    let d = -qc.z
                    let uv = SIMD2(info.intrinsics.fx * qc.x / d + info.intrinsics.cx,
                                   -info.intrinsics.fy * qc.y / d + info.intrinsics.cy)
                    let clamped = simd_clamp(uv, SIMD2(0, 0), SIMD2(Float(info.imageWidth), Float(info.imageHeight)))
                    cornerPx[Int(f) * 3 + j] = clamped
                    charts[ci].minPx = simd_min(charts[ci].minPx, clamped)
                    charts[ci].maxPx = simd_max(charts[ci].maxPx, clamped)
                }
            }
        }

        // Charts whose faces fill little of their box (long diagonal strips, scattered islands)
        // waste atlas area and lower the texel density of everything: split them across their
        // longer side until they fill their box. Pieces of one chart share one projection, so the
        // new seams are invisible.
        let labeledCharts = charts.count
        if let diag = diagnostics {
            let unseen = (0..<faceCount).filter { candScore[$0 * K] <= 0 }.count
            let ones = (0..<faceCount).filter { candView[$0 * K + 1] < 0 && candScore[$0 * K] > 0 }.count
            let small = charts.filter { $0.faces.count < 24 }.count
            diag("faces \(faceCount), unseen \(unseen), one view \(ones), charts \(charts.count), under 24 faces \(small)")
        }
        do {
            var work = charts
            var done: [Chart] = []
            while var c = work.popLast() {
                let size = c.maxPx - c.minPx
                let box = (size.x + 1) * (size.y + 1)
                var filled: Float = 0
                for f in c.faces {
                    let a = cornerPx[Int(f) * 3], b = cornerPx[Int(f) * 3 + 1], d = cornerPx[Int(f) * 3 + 2]
                    filled += abs((b.x - a.x) * (d.y - a.y) - (b.y - a.y) * (d.x - a.x)) * 0.5
                }
                guard c.faces.count >= 16, box > 96 * 96, filled / box < 0.25 else { done.append(c); continue }
                let axis = size.x >= size.y ? 0 : 1
                let mid = (c.minPx[axis] + c.maxPx[axis]) / 2
                var lo = Chart(view: c.view, faces: []), hi = Chart(view: c.view, faces: [])
                for f in c.faces {
                    let centre = (cornerPx[Int(f) * 3] + cornerPx[Int(f) * 3 + 1] + cornerPx[Int(f) * 3 + 2]) / 3
                    if centre[axis] < mid { lo.faces.append(f) } else { hi.faces.append(f) }
                }
                guard !lo.faces.isEmpty, !hi.faces.isEmpty else { done.append(c); continue }
                for var part in [lo, hi] {
                    for f in part.faces {
                        for j in 0..<3 {
                            part.minPx = simd_min(part.minPx, cornerPx[Int(f) * 3 + j])
                            part.maxPx = simd_max(part.maxPx, cornerPx[Int(f) * 3 + j])
                        }
                    }
                    work.append(part)
                }
                c.faces = []
            }
            charts = done
            for (ci, c) in charts.enumerated() { for f in c.faces { chartOf[Int(f)] = Int32(ci) } }
        }

        // 4. Packing. Shelf packing by height with a global scale so everything fits.
        let side = options.atlasSide
        let pad = 2
        let rawArea = charts.reduce(0.0) { acc, c in
            let s = c.maxPx - c.minPx
            return acc + Double((s.x + 1) * (s.y + 1))
        }
        var scale = Float(min(1, (Double(side * side) * 0.72 / max(1, rawArea)).squareRoot()))
        let order = charts.indices.sorted { (charts[$0].maxPx.y - charts[$0].minPx.y) > (charts[$1].maxPx.y - charts[$1].minPx.y) }
        var packed = false
        for _ in 0..<12 {
            var x = 0, y = 0, shelf = 0
            var fits = true
            for ci in order {
                let s = charts[ci].maxPx - charts[ci].minPx
                let w = min(side - 2 * pad, max(1, Int((s.x * scale).rounded(.up)) + 1)) + 2 * pad
                let h = min(side - 2 * pad, max(1, Int((s.y * scale).rounded(.up)) + 1)) + 2 * pad
                if x + w > side { x = 0; y += shelf; shelf = 0 }
                if y + h > side { fits = false; break }
                charts[ci].atlasOrigin = SIMD2(x + pad, y + pad)
                charts[ci].size = SIMD2(w - 2 * pad, h - 2 * pad)
                x += w
                shelf = max(shelf, h)
            }
            if fits { packed = true; break }
            scale *= 0.88
        }
        guard packed else { return mesh }
        lastStats = (labeledCharts, charts.count, scale)
        // When the photos, not the atlas, limit resolution, drop the unused rows.
        let usedRows = charts.reduce(0) { max($0, $1.atlasOrigin.y + $1.size.y + pad) }
        let height = min(side, max(64, (usedRows + 63) / 64 * 64))
        progress(0.48)

        // 5. Exposure gains from colours on both sides of every seam.
        struct SeamSample { var a: Int32; var b: Int32; var pa: SIMD2<Float>; var pb: SIMD2<Float> }
        var seams: [SeamSample] = []
        for f in 0..<faceCount where chartOf[f] >= 0 {
            for e in 0..<3 {
                let g = Int(neighbors[f * 3 + e])
                guard g > f, chartOf[g] >= 0, label[g] != label[f] else { continue }
                // Midpoint of the shared edge, seen in both views.
                let va = indices[f * 3 + e], vb = indices[f * 3 + (e + 1) % 3]
                var pg = SIMD2<Float>.zero
                var n = 0
                for j in 0..<3 where indices[g * 3 + j] == va || indices[g * 3 + j] == vb {
                    pg += cornerPx[g * 3 + j]; n += 1
                }
                guard n == 2 else { continue }
                let pf = (cornerPx[f * 3 + e] + cornerPx[f * 3 + (e + 1) % 3]) / 2
                seams.append(SeamSample(a: label[f], b: label[g], pa: pf, pb: pg / 2))
            }
        }
        if seams.count > 400_000 { seams = Swift.stride(from: 0, to: seams.count, by: seams.count / 400_000 + 1).map { seams[$0] } }
        var colorA = [SIMD3<Float>](repeating: .zero, count: seams.count)
        var colorB = [SIMD3<Float>](repeating: .zero, count: seams.count)
        let usedViews = Set(charts.map(\.view))
        var seamsByView: [Int: [Int]] = [:]
        for (i, s) in seams.enumerated() {
            seamsByView[Int(s.a), default: []].append(i)
            seamsByView[Int(s.b), default: []].append(i)
        }
        let seamViews = usedViews.filter { seamsByView[$0] != nil }.sorted()
        for (n, k) in seamViews.enumerated() {
            try Task.checkCancellation()
            // Seam colours only need a coarse copy of the photo.
            guard let img = views[k].decode(maxSide: 1024),
                  img.pixels.count >= img.width * img.height * 4, img.width > 1, img.height > 1 else { continue }
            let sx = Float(img.width) / Float(views[k].imageWidth)
            img.pixels.withUnsafeBufferPointer { P in
                for i in seamsByView[k] ?? [] {
                    let s = seams[i]
                    if Int(s.a) == k { colorA[i] = ViewColoring.bilinear(P, img.width, img.height, s.pa.x * sx - 0.5, s.pa.y * sx - 0.5) }
                    if Int(s.b) == k { colorB[i] = ViewColoring.bilinear(P, img.width, img.height, s.pb.x * sx - 0.5, s.pb.y * sx - 0.5) }
                }
            }
            progress(0.48 + 0.17 * Double(n + 1) / Double(max(1, seamViews.count)))
        }
        let gains = solveGains(views: V, seams: seams.indices.map { (Int(seams[$0].a), Int(seams[$0].b), colorA[$0], colorB[$0]) })

        // 6. Atlas fill: each used photo decoded once at full resolution.
        var atlas = [UInt8](repeating: 128, count: side * height * 4)
        var chartsByView: [Int: [Int]] = [:]
        for ci in charts.indices { chartsByView[charts[ci].view, default: []].append(ci) }
        let usedList = chartsByView.keys.sorted()
        for (n, k) in usedList.enumerated() {
            try Task.checkCancellation()
            guard let img = views[k].decode(maxSide: max(views[k].imageWidth, views[k].imageHeight)),
                  img.pixels.count >= img.width * img.height * 4, img.width > 1, img.height > 1 else { continue }
            let sx = Float(img.width) / Float(views[k].imageWidth)
            let gain = gains[k]
            let list = chartsByView[k] ?? []
            img.pixels.withUnsafeBufferPointer { P in
                atlas.withUnsafeMutableBufferPointer { Ab in
                    let A = Ab
                    DispatchQueue.concurrentPerform(iterations: max(1, min(16, list.count))) { part in
                        var ci = part
                        while ci < list.count {
                            let c = charts[list[ci]]
                            // Chart area plus the padding ring, sampled from the photo.
                            for y in -pad..<(c.size.y + pad) {
                                let ay = c.atlasOrigin.y + y
                                guard ay >= 0, ay < side else { continue }
                                for x in -pad..<(c.size.x + pad) {
                                    let ax = c.atlasOrigin.x + x
                                    guard ax >= 0, ax < side else { continue }
                                    let src = c.minPx + (SIMD2(Float(x), Float(y)) + 0.5) / scale
                                    let col = ViewColoring.bilinear(P, img.width, img.height, src.x * sx - 0.5, src.y * sx - 0.5) * gain
                                    let o = (ay * side + ax) * 4
                                    A[o] = UInt8(max(0, min(255, col.x * 255 + 0.5)))
                                    A[o + 1] = UInt8(max(0, min(255, col.y * 255 + 0.5)))
                                    A[o + 2] = UInt8(max(0, min(255, col.z * 255 + 0.5)))
                                    A[o + 3] = 255
                                }
                            }
                            ci += 16
                        }
                    }
                }
            }
            progress(0.65 + 0.3 * Double(n + 1) / Double(max(1, usedList.count)))
        }

        // 7. Output mesh: vertices split per chart, UVs into the atlas.
        var out = ScanMesh()
        let hasN = mesh.normals.count == mesh.vertexCount
        out.positions.reserveCapacity(mesh.vertexCount * 5 / 4)
        out.indices.reserveCapacity(faceCount * 3)
        var lastChart = [Int32](repeating: -1, count: mesh.vertexCount)
        var lastIndex = [UInt32](repeating: 0, count: mesh.vertexCount)
        let inv = SIMD2<Float>(1 / Float(side), 1 / Float(height))
        // Faces never textured share one texel in the padding of the first chart corner.
        let fallbackUV = SIMD2<Float>(0.5, 0.5) * inv
        for ci in charts.indices {
            let c = charts[ci]
            let origin = SIMD2<Float>(Float(c.atlasOrigin.x), Float(c.atlasOrigin.y))
            for f in c.faces {
                for j in 0..<3 {
                    let v = Int(indices[Int(f) * 3 + j])
                    // A vertex shared by faces of one chart has one projection, so it is reused.
                    if lastChart[v] == Int32(ci) {
                        out.indices.append(lastIndex[v])
                        continue
                    }
                    lastChart[v] = Int32(ci)
                    lastIndex[v] = UInt32(out.positions.count)
                    out.indices.append(UInt32(out.positions.count))
                    out.positions.append(positions[v])
                    if hasN { out.normals.append(mesh.normals[v]) }
                    if mesh.hasColors { out.colors.append(mesh.colors[v]) }
                    out.uvs.append((origin + (cornerPx[Int(f) * 3 + j] - c.minPx) * scale) * inv)
                }
            }
        }
        for f in 0..<faceCount where chartOf[f] < 0 {
            for j in 0..<3 {
                let v = Int(indices[f * 3 + j])
                out.indices.append(UInt32(out.positions.count))
                out.positions.append(positions[v])
                if hasN { out.normals.append(mesh.normals[v]) }
                if mesh.hasColors { out.colors.append(mesh.colors[v]) }
                out.uvs.append(fallbackUV)
            }
        }
        guard let jpeg = ImageDecoding.jpeg(rgba: atlas, width: side, height: height, quality: 0.9) else { return mesh }
        out.texture = TextureImage(jpeg: jpeg, width: side, height: height)
        progress(1)
        return out
    }

    /// Per view RGB gains minimising colour differences across seams, pulled weakly to 1.
    static func solveGains(views: Int, seams: [(Int, Int, SIMD3<Float>, SIMD3<Float>)]) -> [SIMD3<Float>] {
        var g = [SIMD3<Float>](repeating: .one, count: views)
        guard !seams.isEmpty else { return g }
        var byView = [[Int]](repeating: [], count: views)
        for (i, s) in seams.enumerated() { byView[s.0].append(i); byView[s.1].append(i) }
        // Prior strength: comparable to a handful of seam samples per view.
        let prior: Float = 8 * 0.25
        for _ in 0..<60 {
            for k in 0..<views where !byView[k].isEmpty {
                var num = SIMD3<Float>(repeating: prior), den = SIMD3<Float>(repeating: prior)
                for i in byView[k] {
                    let s = seams[i]
                    let (own, other, go) = s.0 == k ? (s.2, s.3, g[s.1]) : (s.3, s.2, g[s.0])
                    num += own * other * go
                    den += own * own
                }
                g[k] = simd_clamp(num / den, SIMD3(repeating: 0.6), SIMD3(repeating: 1.6))
            }
        }
        // Keep the overall brightness: normalise the mean gain to 1.
        let used = (0..<views).filter { !byView[$0].isEmpty }
        let mean = used.reduce(SIMD3<Float>.zero) { $0 + g[$1] } / Float(max(1, used.count))
        return g.map { $0 / simd_max(mean, SIMD3(repeating: 0.01)) }
    }
}
