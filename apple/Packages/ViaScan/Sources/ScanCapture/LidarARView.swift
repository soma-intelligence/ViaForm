#if os(iOS)
import SwiftUI
import ARKit
import SceneKit
import ScanCore

/// Camera preview with the AR overlay of what is scanned:
/// ARKit mesh colored by the coverage heatmap (red poor, green good), or live points.
public struct LidarARView: UIViewRepresentable {
    let session: LidarCaptureSession
    var showMesh: Bool

    public init(session: LidarCaptureSession, showMesh: Bool = true) {
        self.session = session
        self.showMesh = showMesh
    }

    public func makeCoordinator() -> Coordinator { Coordinator(session: session) }

    public func makeUIView(context: Context) -> ARSCNView {
        let view = ARSCNView(frame: .zero)
        view.session = session.arSession
        view.delegate = context.coordinator
        view.automaticallyUpdatesLighting = false
        view.rendersCameraGrain = false
        view.scene = SCNScene()
        view.scene.rootNode.addChildNode(context.coordinator.pointsRoot)
        context.coordinator.view = view
        context.coordinator.startPointTimer()
        return view
    }

    public func updateUIView(_ view: ARSCNView, context: Context) {
        context.coordinator.setDisplay(showMesh: showMesh, mode: session.mode)
    }

    public static func dismantleUIView(_ view: ARSCNView, coordinator: Coordinator) {
        coordinator.timer?.invalidate()
    }

    /// ARSCNView calls its delegate on the SceneKit render thread, never on the main actor.
    /// Everything the render callbacks read is copied here under a lock from the main actor.
    public final class Coordinator: NSObject, ARSCNViewDelegate, @unchecked Sendable {
        let session: LidarCaptureSession
        weak var view: ARSCNView?
        let pointsRoot = SCNNode()
        var timer: Timer?

        private let lock = NSLock()
        private var showMesh = true
        private var mode: ScanMode = .lidar
        private var lastMeshUpdate: [UUID: TimeInterval] = [:]
        private let coverage: CoverageMap

        // Live points, main actor only.
        private var renderedPoints = 0
        private var pointNodes: [SCNNode] = []
        /// Points drawn live; beyond this the preview thins out (the saved cloud keeps everything).
        private static let maxLivePoints = 400_000
        private static let pointsPerNode = 20_000

        init(session: LidarCaptureSession) {
            self.session = session
            self.coverage = session.coverage
        }

        @MainActor func setDisplay(showMesh: Bool, mode: ScanMode) {
            lock.withLock { self.showMesh = showMesh; self.mode = mode }
        }

        private var display: (Bool, ScanMode) { lock.withLock { (showMesh, mode) } }

        func startPointTimer() {
            timer = Timer.scheduledTimer(withTimeInterval: 0.25, repeats: true) { [weak self] _ in
                MainActor.assumeIsolated { self?.flushPoints() }
            }
        }

        @MainActor
        private func flushPoints() {
            setDisplay(showMesh: display.0, mode: session.mode)
            let live = session.livePoints
            let count = live.count
            if count < renderedPoints || session.mode != .pointCloud {
                pointNodes.forEach { $0.removeFromParentNode() }
                pointNodes = []
                renderedPoints = 0
            }
            guard session.mode == .pointCloud, count > renderedPoints else { return }
            var batch = live.points(from: renderedPoints)
            renderedPoints = count
            // Keep the preview responsive: thin new points once the budget is spent.
            let drawn = pointNodes.reduce(0) { $0 + ($1.geometry?.sources.first?.vectorCount ?? 0) }
            if drawn > Self.maxLivePoints {
                let step = max(2, drawn / Self.maxLivePoints * 2)
                batch = PointCloud(positions: stride(from: 0, to: batch.count, by: step).map { batch.positions[$0] },
                                   colors: batch.colors.count == batch.count ? stride(from: 0, to: batch.count, by: step).map { batch.colors[$0] } : [])
            }
            guard batch.count > 0 else { return }
            // Merge into the last node until it is full, so the scene holds few draw calls.
            if let last = pointNodes.last, let g = last.geometry, let n = g.sources.first?.vectorCount, n + batch.count <= Self.pointsPerNode,
               let prev = last.value(forKey: "cloud") as? PointCloudBox {
                var merged = prev.cloud
                merged.positions += batch.positions
                merged.colors += batch.colors
                last.geometry = GeometryFactory.points(merged, size: 3)
                last.setValue(PointCloudBox(merged), forKey: "cloud")
            } else {
                let node = SCNNode(geometry: GeometryFactory.points(batch, size: 3))
                node.setValue(PointCloudBox(batch), forKey: "cloud")
                pointsRoot.addChildNode(node)
                pointNodes.append(node)
            }
        }

        public func renderer(_ renderer: SCNSceneRenderer, nodeFor anchor: ARAnchor) -> SCNNode? {
            guard anchor is ARMeshAnchor else { return nil }
            return SCNNode()
        }

        public func renderer(_ renderer: SCNSceneRenderer, didAdd node: SCNNode, for anchor: ARAnchor) {
            update(node, anchor)
        }

        public func renderer(_ renderer: SCNSceneRenderer, didUpdate node: SCNNode, for anchor: ARAnchor) {
            update(node, anchor)
        }

        /// Render thread.
        private func update(_ node: SCNNode, _ anchor: ARAnchor) {
            guard let mesh = anchor as? ARMeshAnchor else { return }
            let (show, mode) = display
            guard show, mode != .pointCloud else { node.geometry = nil; return }
            let now = CACurrentMediaTime()
            let due: Bool = lock.withLock {
                if let last = lastMeshUpdate[anchor.identifier], now - last < 0.5 { return false }
                lastMeshUpdate[anchor.identifier] = now
                return true
            }
            guard due else { return }
            // Mesh in anchor space, colors from world space coverage.
            var local = LidarCaptureSession.mesh(from: mesh)
            local.colors = local.positions.map { CoverageMap.color(coverage.quality(at: $0)) }
            local = local.transformed(mesh.transform.inverse)
            let geometry = GeometryFactory.mesh(local, colors: true)
            let material = SCNMaterial()
            material.lightingModel = .constant
            material.diffuse.contents = UIColor.white
            // Light tint: the camera image stays readable under the coverage colours.
            material.transparency = 0.22
            material.isDoubleSided = true
            material.writesToDepthBuffer = false
            material.readsFromDepthBuffer = true
            geometry.materials = [material]
            node.geometry = geometry
        }
    }
}

/// Holds a point batch on its SceneKit node so later batches can be merged into it.
final class PointCloudBox: NSObject {
    let cloud: PointCloud
    init(_ cloud: PointCloud) { self.cloud = cloud }
}

/// SceneKit geometry builders shared by capture and viewer.
public enum GeometryFactory {
    public static func mesh(_ mesh: ScanMesh, colors: Bool, uvs: Bool = false) -> SCNGeometry {
        var sources = [SCNGeometrySource(vertices: mesh.positions.map { SCNVector3($0.x, $0.y, $0.z) })]
        if mesh.normals.count == mesh.vertexCount {
            sources.append(SCNGeometrySource(normals: mesh.normals.map { SCNVector3($0.x, $0.y, $0.z) }))
        }
        if uvs && mesh.hasTexture {
            sources.append(SCNGeometrySource(textureCoordinates: mesh.uvs.map { CGPoint(x: CGFloat($0.x), y: CGFloat($0.y)) }))
        } else if colors && mesh.hasColors {
            sources.append(colorSource(mesh.colors))
        }
        let element = SCNGeometryElement(indices: mesh.indices, primitiveType: .triangles)
        return SCNGeometry(sources: sources, elements: [element])
    }

    public static func points(_ cloud: PointCloud, size: CGFloat) -> SCNGeometry {
        let vertex = SCNGeometrySource(vertices: cloud.positions.map { SCNVector3($0.x, $0.y, $0.z) })
        var sources = [vertex]
        if cloud.colors.count == cloud.count { sources.append(colorSource(cloud.colors)) }
        let element = SCNGeometryElement(indices: Array(0..<UInt32(cloud.count)), primitiveType: .point)
        element.pointSize = size
        element.minimumPointScreenSpaceRadius = 1
        element.maximumPointScreenSpaceRadius = size
        let geometry = SCNGeometry(sources: sources, elements: [element])
        let m = SCNMaterial()
        m.lightingModel = .constant
        m.diffuse.contents = UIColor.white
        geometry.materials = [m]
        return geometry
    }

    static func colorSource(_ colors: [SIMD3<Float>]) -> SCNGeometrySource {
        let data = colors.withUnsafeBufferPointer { buf -> Data in
            var d = Data(capacity: buf.count * 12)
            for c in buf { withUnsafeBytes(of: (c.x, c.y, c.z)) { d.append(contentsOf: $0) } }
            return d
        }
        return SCNGeometrySource(data: data, semantic: .color, vectorCount: colors.count, usesFloatComponents: true,
                                 componentsPerVector: 3, bytesPerComponent: 4, dataOffset: 0, dataStride: 12)
    }
}
#endif
