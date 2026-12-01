import Foundation
#if os(iOS)
import os
#endif

/// How much memory the heavy processing steps may use on this device right now.
///
/// iOS ends an app that passes its memory limit without any error the app could catch, so
/// every large allocation is sized from what the system reports as still available.
public enum MemoryBudget {
    /// Bytes the app can still allocate before iOS ends it.
    public static var availableBytes: Int {
        #if os(iOS)
        let v = Int(os_proc_available_memory())
        if v > 0 { return v }
        #endif
        return Int(min(ProcessInfo.processInfo.physicalMemory / 4, 4 << 30))
    }

    /// Block cap for one TSDF volume: about 35 % of the free memory, leaving the rest for
    /// meshing, colouring and the viewer. Bounded to 48 MB at least and 1.5 GB at most.
    public static func fusionBlocks(available: Int = availableBytes) -> Int {
        let bytes = max(48 << 20, min(1536 << 20, available * 35 / 100))
        return bytes / TSDFVolume.bytesPerBlock
    }
}
