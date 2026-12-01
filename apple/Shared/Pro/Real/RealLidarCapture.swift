#if os(iOS)
import ScanCapture
import ScanCore
import SwiftUI

/// Whether this device can capture a LiDAR mesh (false on the simulator and non-LiDAR devices).
@MainActor
enum RealLidarAvailability {
    static var isAvailable: Bool { CaptureSupport.isAvailable(.lidar) }
}

/// A short LiDAR capture: walk around the part, stop, and the ARKit mesh is written as an OBJ in
/// millimetres, Z up, for scan.insert.
struct RealLidarCaptureSheet: View {
    let onDone: (URL?) -> Void

    @State private var session = LidarCaptureSession()
    @State private var failure: String?
    @State private var saving = false

    var body: some View {
        NavigationStack {
            ZStack(alignment: .bottom) {
                LidarARView(session: session, showMesh: true)
                    .ignoresSafeArea()
                VStack(spacing: 12) {
                    if let tip = session.trackingMessage {
                        Text(tip).font(.callout).padding(8).background(.regularMaterial, in: Capsule())
                    }
                    if let failure {
                        Text(failure).font(.callout).foregroundStyle(.red)
                            .padding(8).background(.regularMaterial, in: Capsule())
                    }
                    controls
                }
                .padding(.bottom, 24)
            }
            .navigationTitle("LiDAR capture")
            .navigationBarTitleDisplayMode(.inline)
            .toolbar {
                ToolbarItem(placement: .cancellationAction) {
                    Button("Cancel") {
                        session.cancel()
                        session.pause()
                        onDone(nil)
                    }
                }
            }
        }
        .onAppear { session.startPreview(mode: .lidar, settings: .automatic) }
        .onDisappear { session.pause() }
    }

    @ViewBuilder private var controls: some View {
        switch session.state {
        case .recording:
            Button {
                Task { await finish() }
            } label: {
                Label("Stop (\(Int(session.elapsed)) s)", systemImage: "stop.fill")
            }
            .buttonStyle(.borderedProminent)
            .tint(.red)
        case .finishing, .finished:
            ProgressView("Building the mesh")
                .padding(10)
                .background(.regularMaterial, in: RoundedRectangle(cornerRadius: 10))
        default:
            Button {
                let dir = RealFiles.url("lidar-keyframes-\(Int(Date().timeIntervalSince1970))")
                session.startRecording(into: KeyframeStore(directory: dir))
            } label: {
                Label("Record", systemImage: "record.circle")
            }
            .buttonStyle(.borderedProminent)
            .disabled(saving)
        }
    }

    private func finish() async {
        saving = true
        defer { saving = false }
        let result = await session.finish()
        session.pause()
        guard let mesh = result.arkitMesh, mesh.vertexCount > 0 else {
            failure = "No mesh was captured. Move slowly around the part and try again."
            return
        }
        let url = RealFiles.url("lidar-\(Int(Date().timeIntervalSince1970)).obj")
        do {
            try MeshExporters.obj(mesh, options: .cad, name: "lidar").write(to: url, options: .atomic)
            onDone(url)
        } catch {
            failure = error.localizedDescription
        }
    }
}
#endif
