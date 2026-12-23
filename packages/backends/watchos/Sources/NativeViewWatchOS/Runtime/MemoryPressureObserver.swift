import CNvAbi
import Foundation

/// Observes OS memory-pressure notifications via GCD `DISPATCH_SOURCE_TYPE_MEMORYPRESSURE`,
/// forwarding mapped `NvMemoryPressureLevel` values on the main queue and cancelling cleanly
/// on `stop()` / `deinit`.
internal final class NvMemoryPressureObserver {
    private var source: DispatchSourceMemoryPressure?

    init(handler: @escaping @Sendable (NvMemoryPressureLevel) -> Void) {
        let src = DispatchSource.makeMemoryPressureSource(
            eventMask: [.warning, .critical],
            queue: .main
        )
        src.setEventHandler { [weak src] in
            guard let src else { return }
            let event = src.data
            let level: NvMemoryPressureLevel = event.contains(.critical)
                ? NV_MEMORY_PRESSURE_CRITICAL
                : NV_MEMORY_PRESSURE_MODERATE
            handler(level)
        }
        src.resume()
        source = src
    }

    func stop() {
        source?.cancel()
        source = nil
    }

    deinit {
        stop()
    }
}

extension NvSurfaceController {
    /// Broadcasts OS memory pressure `level` to this surface's Rust `MemoryPressureHub` and
    /// every registered SwiftUI paint and overlay component.
    @discardableResult
    public func notifyMemoryPressure(_ level: NvMemoryPressureLevel) -> NvMemoryTrimReport {
        let report = (try? session.notifyMemoryPressure(level)) ?? NvMemoryTrimReport()
        store.components.notifyMemoryPressure(level)
        return report
    }
}
