import Foundation
import MetalKit
import ImageIO
import UniformTypeIdentifiers

/// `--import-check=<file>[,<file>...] [--import-check-out=<dir>]`: opens each file as Open does,
/// with no window, prints how long the import and the scene took and what came in, and writes
/// one offscreen frame per file. Used to test the app on real projects (HandKit parts and
/// plates) where no window can be shown.
enum ImportCheck {
    @MainActor static func runIfAsked() {
        let args = ProcessInfo.processInfo.arguments
        guard let a = args.first(where: { $0.hasPrefix("--import-check=") }) else { return }
        let files = a.dropFirst("--import-check=".count).split(separator: ",").map(String.init)
        let out = args.first(where: { $0.hasPrefix("--import-check-out=") }).map { String($0.dropFirst("--import-check-out=".count)) }
        var failures = 0
        for path in files {
            let m = DesignModel()
            m.viewSize = CGSize(width: 1200, height: 800)
            let t0 = Date()
            m.open(URL(fileURLWithPath: path))
            // A scene that took long builds on the worker; wait for it to land, as a window would.
            let deadline = Date().addingTimeInterval(120)
            while m.sceneBuilding && Date() < deadline {
                RunLoop.main.run(until: Date().addingTimeInterval(0.05))
            }
            let seconds = Date().timeIntervalSince(t0)
            let triangles = m.scene.meshes.reduce(0) { $0 + $1.indices.count / 3 }
            let ok = !m.scene.meshes.isEmpty && triangles > 0
            if !ok { failures += 1 }
            let name = (path as NSString).lastPathComponent
            print("\(ok ? "PASS" : "FAIL") import \(name): \(String(format: "%.2f", seconds)) s, \(m.scene.meshes.count) meshes, \(triangles) triangles, \(m.snapshot.bodies.count) bodies, \(m.scene.meshes.reduce(0) { $0 + $1.edges.count }) edge lines, \(m.scene.meshes.reduce(0) { $0 + $1.edges.reduce(0) { $0 + $1.count } }) edge points\(m.message.map { ", message: \($0)" } ?? "")")
            if let out, ok, let device = MTLCreateSystemDefaultDevice() {
                let w = 1200, h = 800
                let view = MTKView(frame: CGRect(x: 0, y: 0, width: w, height: h), device: device)
                if let r = Renderer(view: view, theme: ViaFormTheme().viewportTheme) {
                    r.camera = m.camera
                    r.update(scene: m.scene)
                    if let px = r.renderOffscreen(width: w, height: h) {
                        write(px, width: w, height: h, to: URL(fileURLWithPath: out).appendingPathComponent(name + ".png"))
                    }
                }
            }
        }
        print(failures == 0 ? "IMPORT CHECK PASS" : "IMPORT CHECK FAIL \(failures)")
        exit(failures == 0 ? 0 : 1)
    }

    private static func write(_ px: [UInt8], width: Int, height: Int, to url: URL) {
        var bytes = px
        let info = CGBitmapInfo(rawValue: CGImageAlphaInfo.premultipliedFirst.rawValue | CGBitmapInfo.byteOrder32Little.rawValue)
        guard let ctx = CGContext(data: &bytes, width: width, height: height, bitsPerComponent: 8, bytesPerRow: width * 4,
                                  space: CGColorSpaceCreateDeviceRGB(), bitmapInfo: info.rawValue),
              let image = ctx.makeImage(),
              let dest = CGImageDestinationCreateWithURL(url as CFURL, UTType.png.identifier as CFString, 1, nil) else { return }
        CGImageDestinationAddImage(dest, image, nil)
        CGImageDestinationFinalize(dest)
    }
}
