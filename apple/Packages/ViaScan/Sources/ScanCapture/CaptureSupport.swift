#if os(iOS)
import Foundation
import ARKit
import RoomPlan
import RealityKit
import SwiftUI
import CoreLocation
import ScanCore

/// Which capture modes this device supports, with a reason when not.
@MainActor
public enum CaptureSupport {
    public static func availability(_ mode: ScanMode) -> String? {
        #if targetEnvironment(simulator)
        return "Needs a real device"
        #else
        switch mode {
        case .lidar, .lidarAdvanced, .pointCloud:
            guard ARWorldTrackingConfiguration.supportsSceneReconstruction(.mesh),
                  ARWorldTrackingConfiguration.supportsFrameSemantics(.sceneDepth) else { return "Needs a LiDAR device" }
            return nil
        case .objectCapture:
            return ObjectCaptureSession.isSupported ? nil : "Needs a LiDAR device with iOS 17+"
        case .trueDepth:
            return ARFaceTrackingConfiguration.isSupported ? nil : "Needs a TrueDepth camera"
        case .roomPlan:
            return RoomCaptureSession.isSupported ? nil : "Needs a LiDAR device"
        }
        #endif
    }

    public static func isAvailable(_ mode: ScanMode) -> Bool { availability(mode) == nil }
}

/// One shot GPS fix for geotagging. Never blocks: returns nil when denied or slow.
@MainActor
public final class LocationProvider: NSObject, CLLocationManagerDelegate {
    public static let shared = LocationProvider()
    private let manager = CLLocationManager()
    private var last: CLLocation?
    private var waiters: [CheckedContinuation<CLLocation?, Never>] = []

    override init() {
        super.init()
        manager.delegate = self
        manager.desiredAccuracy = kCLLocationAccuracyBest
    }

    public func prepare() {
        if manager.authorizationStatus == .notDetermined { manager.requestWhenInUseAuthorization() }
        manager.startUpdatingLocation()
    }

    public func currentTag(timeout: TimeInterval = 3) async -> GeoTag? {
        prepare()
        if let l = last, Date().timeIntervalSince(l.timestamp) < 60 { return Self.tag(l) }
        let loc: CLLocation? = await withCheckedContinuation { cont in
            waiters.append(cont)
            Task { @MainActor in
                try? await Task.sleep(for: .seconds(timeout))
                self.resolve(self.last)
            }
        }
        return loc.map(Self.tag)
    }

    private func resolve(_ l: CLLocation?) {
        let w = waiters
        waiters.removeAll()
        w.forEach { $0.resume(returning: l) }
    }

    static func tag(_ l: CLLocation) -> GeoTag {
        GeoTag(latitude: l.coordinate.latitude, longitude: l.coordinate.longitude, altitude: l.altitude,
               horizontalAccuracy: l.horizontalAccuracy, timestamp: l.timestamp)
    }

    public nonisolated func locationManager(_ manager: CLLocationManager, didUpdateLocations locations: [CLLocation]) {
        guard let l = locations.last else { return }
        Task { @MainActor in
            self.last = l
            if l.horizontalAccuracy < 50 { self.resolve(l) }
        }
    }

    public nonisolated func locationManagerDidChangeAuthorization(_ manager: CLLocationManager) {
        Task { @MainActor in
            if manager.authorizationStatus == .denied { self.resolve(nil) }
        }
    }
}
#endif
