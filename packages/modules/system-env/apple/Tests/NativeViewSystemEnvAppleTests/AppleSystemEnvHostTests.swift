import CNvAbi
import Foundation
import NativeViewHost
import XCTest

@testable import NativeViewSystemEnvApple

final class AppleSystemEnvHostTests: XCTestCase {
    func testThemeAndLocaleSnapshotsAreValid() throws {
        let host = AppleSystemEnvHost()
        let surf = NvSurfaceToken(surface_id: 1, reload_gen: 1)
        let theme = try host.getTheme(surface: surf)
        XCTAssertGreaterThanOrEqual(theme.fontScaleX1000, 500)
        XCTAssertLessThanOrEqual(theme.fontScaleX1000, 3500)
        XCTAssertGreaterThanOrEqual(theme.scaleFactorX100, 50)
        XCTAssertLessThanOrEqual(theme.scaleFactorX100, 800)
        XCTAssertNotEqual(theme.accentRgba, 0)

        let locale = try host.getLocale(surface: surf)
        XCTAssertFalse(locale.tag.isEmpty)
        XCTAssertFalse(locale.language.isEmpty)
        XCTAssertFalse(locale.timezone.isEmpty)
    }

    func testStartObservingSeedsRetainedAndReactsToLocaleNotification() {
        final class Probe: @unchecked Sendable {
            let lock = NSLock()
            var themeCount = 0
            var localeCount = 0
        }
        let probe = Probe()
        let ctx = Unmanaged.passUnretained(probe).toOpaque()
        let emit: NvDirectEventSinkFn = { ctx, _, _, eventId, _, _, _ in
            let p = Unmanaged<Probe>.fromOpaque(ctx!).takeUnretainedValue()
            p.lock.lock()
            if eventId == 1 {
                p.themeCount += 1
            } else if eventId == 2 {
                p.localeCount += 1
            }
            p.lock.unlock()
            return 0
        }

        let host = AppleSystemEnvHost()
        host.startObserving(sink: NvDirectEventSink(sink_ctx: ctx, emit_fn: emit))
        XCTAssertEqual(probe.themeCount, 1)
        XCTAssertEqual(probe.localeCount, 1)

        NotificationCenter.default.post(name: NSLocale.currentLocaleDidChangeNotification, object: nil)
        RunLoop.main.run(until: Date(timeIntervalSinceNow: 0.02))
        XCTAssertGreaterThanOrEqual(probe.localeCount, 2)

        host.stopObserving()
        let before = probe.localeCount
        NotificationCenter.default.post(name: NSLocale.currentLocaleDidChangeNotification, object: nil)
        RunLoop.main.run(until: Date(timeIntervalSinceNow: 0.02))
        XCTAssertEqual(probe.localeCount, before)
    }
}
