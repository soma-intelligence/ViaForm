// swift-tools-version: 6.2
import PackageDescription

// ViaScan: scan capture and processing for ViaForm, extracted from SomaScan's ScanKit.
// Self-contained on purpose: no dependency on SomaUI and no relative path outside this folder.
let package = Package(
    name: "ViaScan",
    platforms: [.iOS(.v26), .macOS(.v26)],
    products: [
        .library(name: "ScanCore", targets: ["ScanCore"]),
        .library(name: "ScanCapture", targets: ["ScanCapture"]),
    ],
    targets: [
        .target(name: "ScanCore"),
        .target(name: "ScanCapture", dependencies: ["ScanCore"]),
        .testTarget(name: "ScanCoreTests", dependencies: ["ScanCore"]),
    ],
    swiftLanguageModes: [.v5]
)
