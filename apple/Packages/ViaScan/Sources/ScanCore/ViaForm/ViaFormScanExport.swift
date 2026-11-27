import Foundation
import simd

/// Export of a scan to ViaForm: a `.vfscan` folder holding `scan.json` (record `viaform.scan/1`)
/// and `mesh.ply` (millimetres, Z up, scale correction applied).
///
/// Schema: `docs/research/real-virtual/2-scan-vers-cao.md`, section 5, in the ViaForm repository.
/// The record adds a `scale` block (factor, verified, sigma) and a `frame` block, which are the
/// fields `scan.insert` returns (`scale_verified`, `sigma_mm`). Sigma values are the section 3.2
/// budget, an estimate until the E0 precision bench replaces it with measured numbers.
public enum ViaFormScan {
    public static let schema = "viaform.scan/1"
    public static let recordFile = "scan.json"
    public static let meshFile = "mesh.ply"
    public static let packageExtension = "vfscan"

    // MARK: Vocabulary

    public enum Sensor: String, Codable, Sendable { case lidar, truedepth, photo }

    public enum Method: String, Codable, Sendable {
        case objectCapture = "object_capture"
        case lidarTSDF = "lidar_tsdf"
        case truedepthTSDF = "truedepth_tsdf"
    }

    public enum ProcessingSite: String, Codable, Sendable { case iphone, ipad, mac, cloud }

    public enum ReferenceSource: String, Codable, Sendable { case caliper, probe, known }

    /// Size classes of the section 3.2 budget, by the largest bounding box side.
    public enum SizeClass: String, Codable, Sendable, CaseIterable {
        case under3cm = "<3cm"
        case from3to15cm = "3-15cm"
        case from15to60cm = "15-60cm"
        case from60cmTo5m = "0.6-5m"
        case over5m = ">5m"

        public init(largestSideMM s: Double) {
            switch s {
            case ..<30: self = .under3cm
            case ..<150: self = .from3to15cm
            case ..<600: self = .from15to60cm
            case ..<5000: self = .from60cmTo5m
            default: self = .over5m
            }
        }

        /// Expected deviation after a reference dimension, upper bound of the 3.2 budget, mm.
        public var budgetAfterReferenceMM: Double {
            switch self {
            case .under3cm, .from3to15cm: 1
            case .from15to60cm: 2
            case .from60cmTo5m: 20
            case .over5m: 50
            }
        }
    }

    public enum ExportError: Error, Equatable {
        /// RoomPlan and raw point clouds have no fused mesh to send.
        case unsupportedMode(ScanMode)
        case emptyMesh
        case invalidReference
    }

    // MARK: Inputs

    /// A dimension measured on the real object and the same dimension read on the scan.
    public struct ReferenceMeasurement: Codable, Hashable, Sendable {
        public var source: ReferenceSource
        public var measuredMM: Double
        /// Distance on the scan before correction, in mm.
        public var scanMM: Double

        public init(source: ReferenceSource, measuredMM: Double, scanMM: Double) {
            self.source = source
            self.measuredMM = measuredMM
            self.scanMM = scanMM
        }
    }

    /// What the capture recorded, beyond the mesh. Everything is optional except the method.
    public struct CaptureInfo: Sendable {
        public var deviceModel: String
        public var osVersion: String
        public var durationSeconds: Double?
        public var keyframes: Int?
        public var images: Int?
        public var coverage: Double?
        public var coachTips: [String]
        public var framesDroppedBlur: Int?
        public var thermalState: String?
        public var processingSite: ProcessingSite
        public var photogrammetryDetail: String?
        public var refineRMSmm: Double?

        public init(deviceModel: String = ViaFormScan.currentDeviceModel(),
                    osVersion: String = ViaFormScan.currentOSVersion(),
                    durationSeconds: Double? = nil, keyframes: Int? = nil, images: Int? = nil,
                    coverage: Double? = nil, coachTips: [String] = [], framesDroppedBlur: Int? = nil,
                    thermalState: String? = nil, processingSite: ProcessingSite = ViaFormScan.currentSite(),
                    photogrammetryDetail: String? = nil, refineRMSmm: Double? = nil) {
            self.deviceModel = deviceModel
            self.osVersion = osVersion
            self.durationSeconds = durationSeconds
            self.keyframes = keyframes
            self.images = images
            self.coverage = coverage
            self.coachTips = coachTips
            self.framesDroppedBlur = framesDroppedBlur
            self.thermalState = thermalState
            self.processingSite = processingSite
            self.photogrammetryDetail = photogrammetryDetail
            self.refineRMSmm = refineRMSmm
        }
    }

    // MARK: Record (viaform.scan/1)

    public struct Record: Codable, Equatable, Sendable {
        public var record: String
        public var id: UUID
        public var created: Date
        public var app: String
        public var engine: String?
        public var device: Device
        public var capture: Capture
        public var processing: Processing
        public var object: Object
        public var scale: Scale
        public var frame: Frame
        public var references: [Reference]
        public var payload: Payload

        public struct Device: Codable, Equatable, Sendable {
            public var model: String
            public var os: String
            public var sensor: Sensor
        }

        public struct Capture: Codable, Equatable, Sendable {
            public var method: Method
            public var durationS: Double?
            public var keyframes: Int?
            public var images: Int?
            public var coverage: Double?
            public var coachTips: [String]
            public var framesDroppedBlur: Int?
            public var thermalState: String?

            enum CodingKeys: String, CodingKey {
                case method, keyframes, images, coverage
                case durationS = "duration_s"
                case coachTips = "coach_tips"
                case framesDroppedBlur = "frames_dropped_blur"
                case thermalState = "thermal_state"
            }
        }

        public struct Processing: Codable, Equatable, Sendable {
            public var `where`: ProcessingSite
            public var preset: String?
            public var voxelMM: Double?
            public var photogrammetryDetail: String?
            public var refineRMSmm: Double?

            enum CodingKeys: String, CodingKey {
                case `where`, preset
                case voxelMM = "voxel_mm"
                case photogrammetryDetail = "photogrammetry_detail"
                case refineRMSmm = "refine_rms_mm"
            }
        }

        public struct Object: Codable, Equatable, Sendable {
            /// Bounding box after scale correction, in the exported frame (X, Y, Z up), mm.
            public var bboxMM: [Double]
            public var sizeClass: SizeClass
            public var vertices: Int
            public var triangles: Int

            enum CodingKeys: String, CodingKey {
                case vertices, triangles
                case bboxMM = "bbox_mm"
                case sizeClass = "size_class"
            }
        }

        /// The scale registration: how the scan was brought to real size and how sure we are.
        public struct Scale: Codable, Equatable, Sendable {
            public var unit: String
            /// Factor applied to the captured geometry (metres times 1000 times factor).
            public var factor: Double
            /// True once at least one reference dimension corrected the scale.
            public var verified: Bool
            /// One sigma uncertainty on a dimension of the object, mm.
            public var sigmaMM: Double
            /// `reference` when computed from residuals and budget, `budget` when only estimated.
            public var sigmaBasis: String

            enum CodingKeys: String, CodingKey {
                case unit, factor, verified
                case sigmaMM = "sigma_mm"
                case sigmaBasis = "sigma_basis"
            }
        }

        public struct Frame: Codable, Equatable, Sendable {
            public var up: String
            public var source: String
        }

        public struct Reference: Codable, Equatable, Sendable {
            public var source: ReferenceSource
            public var measuredMM: Double
            public var scanMM: Double
            public var afterMM: Double

            enum CodingKeys: String, CodingKey {
                case source
                case measuredMM = "measured_mm"
                case scanMM = "scan_mm"
                case afterMM = "after_mm"
            }
        }

        public struct Payload: Codable, Equatable, Sendable {
            public var mesh: String
        }
    }

    // MARK: Building

    /// Builds the record for a scan and its mesh (metres, Y up, as ScanCore produces it).
    public static func record(scan: Scan, mesh: ScanMesh, capture: CaptureInfo = CaptureInfo(),
                              references: [ReferenceMeasurement] = [], app: String = "viaform",
                              engine: String? = nil, meshPath: String = meshFile) throws -> Record {
        guard !mesh.isEmpty else { throw ExportError.emptyMesh }
        let (sensor, method) = try classify(scan.mode)
        for r in references where !(r.measuredMM > 0 && r.scanMM > 0 && r.measuredMM.isFinite && r.scanMM.isFinite) {
            throw ExportError.invalidReference
        }

        var factor = 1.0
        if !references.isEmpty {
            var sum = 0.0
            for r in references { sum += r.measuredMM / r.scanMM }
            factor = sum / Double(references.count)
        }
        let size = mesh.bounds.size
        // Exported frame is Z up: (x, -z, y), so sides are (x, z, y).
        let mm = 1000 * factor
        let bbox: [Double] = [Double(size.x) * mm, Double(size.z) * mm, Double(size.y) * mm]
        let sizeClass = SizeClass(largestSideMM: bbox.max() ?? 0)

        let refs = references.map { Record.Reference(source: $0.source, measuredMM: $0.measuredMM, scanMM: $0.scanMM, afterMM: $0.scanMM * factor) }
        let scale: Record.Scale
        if refs.isEmpty {
            // No reference: about 1 % of the size for LiDAR and ARKit scaled photogrammetry (3.1),
            // never better than the budget after a reference.
            let largest: Double = bbox.max() ?? 0
            let sigma = max(sizeClass.budgetAfterReferenceMM, 0.01 * largest)
            scale = .init(unit: "mm", factor: 1, verified: false, sigmaMM: sigma, sigmaBasis: "budget")
        } else {
            var sumSq = 0.0
            for r in refs { sumSq += (r.afterMM - r.measuredMM) * (r.afterMM - r.measuredMM) }
            let rms = (sumSq / Double(refs.count)).squareRoot()
            scale = .init(unit: "mm", factor: factor, verified: true,
                          sigmaMM: max(rms, sizeClass.budgetAfterReferenceMM), sigmaBasis: "reference")
        }

        let preset = scan.preset
        return Record(
            record: schema, id: scan.id,
            // Whole seconds, so the ISO 8601 JSON round-trips exactly.
            created: Date(timeIntervalSince1970: scan.createdAt.timeIntervalSince1970.rounded(.down)), app: app, engine: engine,
            device: .init(model: capture.deviceModel, os: capture.osVersion, sensor: sensor),
            capture: .init(method: method, durationS: capture.durationSeconds,
                           keyframes: capture.keyframes ?? (scan.stats.keyframeCount > 0 ? scan.stats.keyframeCount : nil),
                           images: capture.images ?? (scan.stats.imageCount > 0 ? scan.stats.imageCount : nil),
                           coverage: capture.coverage, coachTips: capture.coachTips,
                           framesDroppedBlur: capture.framesDroppedBlur, thermalState: capture.thermalState),
            processing: .init(where: capture.processingSite, preset: preset?.quality.rawValue,
                              voxelMM: preset.map { Double($0.voxelSize) * 1000 },
                              photogrammetryDetail: capture.photogrammetryDetail, refineRMSmm: capture.refineRMSmm),
            object: .init(bboxMM: bbox, sizeClass: sizeClass, vertices: mesh.vertexCount, triangles: mesh.triangleCount),
            scale: scale,
            frame: .init(up: "z", source: method == .objectCapture ? "object_capture" : "arkit_gravity"),
            references: refs,
            payload: .init(mesh: meshPath))
    }

    /// JSON of a record: sorted keys, ISO 8601 dates, no nulls for missing optionals.
    public static func encode(_ record: Record) throws -> Data {
        let e = JSONEncoder()
        e.outputFormatting = [.prettyPrinted, .sortedKeys, .withoutEscapingSlashes]
        e.dateEncodingStrategy = .iso8601
        return try e.encode(record)
    }

    public static func decode(_ data: Data) throws -> Record {
        let d = JSONDecoder()
        d.dateDecodingStrategy = .iso8601
        return try d.decode(Record.self, from: data)
    }

    /// The mesh as ViaForm reads it: binary PLY, millimetres, Z up, scale factor applied.
    public static func meshData(_ mesh: ScanMesh, factor: Double) -> Data {
        var scaled = mesh
        let f = Float(factor)
        if f != 1 { scaled.positions = mesh.positions.map { $0 * f } }
        return MeshExporters.ply(scaled, options: ExportOptions(unit: .millimeters, zUp: true, includeColors: true))
    }

    /// Writes `<directory>/<name>.vfscan/` with `scan.json` and `mesh.ply`. Returns the package URL.
    @discardableResult
    public static func writePackage(scan: Scan, mesh: ScanMesh, to directory: URL, name: String? = nil,
                                    capture: CaptureInfo = CaptureInfo(), references: [ReferenceMeasurement] = [],
                                    app: String = "viaform", engine: String? = nil) throws -> URL {
        let rec = try record(scan: scan, mesh: mesh, capture: capture, references: references, app: app, engine: engine)
        let base = (name ?? scan.id.uuidString).replacingOccurrences(of: "/", with: "-")
        let pkg = directory.appendingPathComponent(base).appendingPathExtension(packageExtension)
        try FileManager.default.createDirectory(at: pkg, withIntermediateDirectories: true)
        try meshData(mesh, factor: rec.scale.factor).write(to: pkg.appendingPathComponent(meshFile), options: .atomic)
        try encode(rec).write(to: pkg.appendingPathComponent(recordFile), options: .atomic)
        return pkg
    }

    // MARK: Helpers

    static func classify(_ mode: ScanMode) throws -> (Sensor, Method) {
        switch mode {
        case .lidar, .lidarAdvanced: (.lidar, .lidarTSDF)
        case .trueDepth: (.truedepth, .truedepthTSDF)
        case .objectCapture: (.photo, .objectCapture)
        case .pointCloud, .roomPlan: throw ExportError.unsupportedMode(mode)
        }
    }

    public static func currentDeviceModel() -> String {
        var info = utsname()
        uname(&info)
        return withUnsafeBytes(of: &info.machine) { raw in
            String(decoding: raw.prefix { $0 != 0 }, as: UTF8.self)
        }
    }

    public static func currentOSVersion() -> String {
        let v = ProcessInfo.processInfo.operatingSystemVersion
        return "\(v.majorVersion).\(v.minorVersion)" + (v.patchVersion > 0 ? ".\(v.patchVersion)" : "")
    }

    public static func currentSite() -> ProcessingSite {
        #if os(macOS)
        return .mac
        #elseif os(iOS)
        return ProcessInfo.processInfo.isiOSAppOnMac ? .mac : (isPad ? .ipad : .iphone)
        #else
        return .cloud
        #endif
    }

    #if os(iOS)
    private static var isPad: Bool { currentDeviceModel().hasPrefix("iPad") }
    #endif
}
