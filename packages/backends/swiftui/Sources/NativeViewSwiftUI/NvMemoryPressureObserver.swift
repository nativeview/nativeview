import CNvAbi
import Foundation
#if canImport(UIKit) && !os(watchOS)
import UIKit
#endif

/// Observes OS memory-pressure and background lifecycle notifications on macOS (GCD
/// `DISPATCH_SOURCE_TYPE_MEMORYPRESSURE`) and iOS/tvOS/visionOS (`UIApplication`), forwarding
/// mapped `NvMemoryPressureLevel` values on the main queue and cancelling cleanly on `stop()` / `deinit`.
internal final class NvMemoryPressureObserver {
    #if os(macOS)
    private var source: DispatchSourceMemoryPressure?
    #elseif canImport(UIKit) && !os(watchOS)
    private var memoryWarningToken: NSObjectProtocol?
    private var backgroundToken: NSObjectProtocol?
    #endif

    init(handler: @escaping @Sendable (NvMemoryPressureLevel) -> Void) {
        #if os(macOS)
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
        #elseif canImport(UIKit) && !os(watchOS)
        let center = NotificationCenter.default
        memoryWarningToken = center.addObserver(
            forName: UIApplication.didReceiveMemoryWarningNotification,
            object: nil,
            queue: .main
        ) { _ in
            handler(NV_MEMORY_PRESSURE_CRITICAL)
        }
        backgroundToken = center.addObserver(
            forName: UIApplication.didEnterBackgroundNotification,
            object: nil,
            queue: .main
        ) { _ in
            handler(NV_MEMORY_PRESSURE_BACKGROUND)
        }
        #else
        _ = handler
        #endif
    }

    func stop() {
        #if os(macOS)
        source?.cancel()
        source = nil
        #elseif canImport(UIKit) && !os(watchOS)
        let center = NotificationCenter.default
        if let token = memoryWarningToken {
            center.removeObserver(token)
            memoryWarningToken = nil
        }
        if let token = backgroundToken {
            center.removeObserver(token)
            backgroundToken = nil
        }
        #endif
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
