import CoreBluetooth
import Foundation

/// Bluetooth scan for real sensor kits (scan only, no connection yet).
@MainActor @Observable
final class RealKitScanner: NSObject, CBCentralManagerDelegate {
    struct Peripheral: Identifiable, Equatable {
        let id: UUID
        var name: String
        var rssi: Int
        var lastSeen: Date
        var isKit: Bool
    }

    private(set) var stateText = "Not started"
    private(set) var isPoweredOn = false
    private(set) var isScanning = false
    private(set) var peripherals: [UUID: Peripheral] = [:]
    @ObservationIgnored private var central: CBCentralManager?

    /// Kits first, then by signal.
    func list(showAll: Bool) -> [Peripheral] {
        peripherals.values
            .filter { showAll || $0.isKit }
            .sorted { ($0.isKit ? 1 : 0, $0.rssi) > ($1.isKit ? 1 : 0, $1.rssi) }
    }

    func start() {
        if central == nil {
            central = CBCentralManager(delegate: self, queue: .main)
        } else if isPoweredOn {
            beginScan()
        }
    }

    func stop() {
        central?.stopScan()
        isScanning = false
    }

    private func beginScan() {
        guard let central, isPoweredOn else { return }
        central.scanForPeripherals(withServices: nil, options: [CBCentralManagerScanOptionAllowDuplicatesKey: false])
        isScanning = true
    }

    static func isKitName(_ name: String) -> Bool {
        name.localizedCaseInsensitiveContains("ViaForm") || name.uppercased().hasPrefix("K1")
            || name.uppercased().contains(" K1") || name.uppercased().contains("-K1")
    }

    nonisolated func centralManagerDidUpdateState(_ central: CBCentralManager) {
        let state = central.state
        MainActor.assumeIsolated {
            isPoweredOn = state == .poweredOn
            switch state {
            case .poweredOn: stateText = "Bluetooth on"
            case .poweredOff: stateText = "Bluetooth is off"
            case .unauthorized: stateText = "Bluetooth access is off for ViaForm"
            case .unsupported: stateText = "Bluetooth LE is not supported here"
            case .resetting: stateText = "Bluetooth is resetting"
            default: stateText = "Bluetooth state unknown"
            }
            if isPoweredOn { beginScan() } else { isScanning = false }
        }
    }

    nonisolated func centralManager(_ central: CBCentralManager, didDiscover peripheral: CBPeripheral,
                                    advertisementData: [String: Any], rssi RSSI: NSNumber) {
        let id = peripheral.identifier
        let name = (advertisementData[CBAdvertisementDataLocalNameKey] as? String) ?? peripheral.name ?? ""
        let rssi = RSSI.intValue
        MainActor.assumeIsolated {
            let shown = name.isEmpty ? (peripherals[id]?.name ?? "") : name
            peripherals[id] = Peripheral(id: id, name: shown, rssi: rssi, lastSeen: Date(),
                                         isKit: Self.isKitName(shown))
        }
    }
}
