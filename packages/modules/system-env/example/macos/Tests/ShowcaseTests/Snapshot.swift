import CNvAbi
import Foundation
import NativeViewHost
import NativeViewSystemEnvApple
import ShowcaseUI
import XCTest

private final class StubSystemEnvHost: HybridSystemEnvHost, @unchecked Sendable {
    private let lock = NSLock()
    private var theme: RawThemeSnapshot
    private var locale: LocaleSnapshot
    private var themeQueries = 0
    private var localeQueries = 0

    init(theme: RawThemeSnapshot, locale: LocaleSnapshot) {
        self.theme = theme
        self.locale = locale
    }

    var queryCounts: (theme: Int, locale: Int) {
        lock.lock()
        defer { lock.unlock() }
        return (themeQueries, localeQueries)
    }

    func update(theme: RawThemeSnapshot? = nil, locale: LocaleSnapshot? = nil) {
        lock.lock()
        if let theme { self.theme = theme }
        if let locale { self.locale = locale }
        lock.unlock()
    }

    func getTheme(surface _: NvSurfaceToken) throws -> RawThemeSnapshot {
        lock.lock()
        defer { lock.unlock() }
        themeQueries += 1
        return theme
    }

    func getLocale(surface _: NvSurfaceToken) throws -> LocaleSnapshot {
        lock.lock()
        defer { lock.unlock() }
        localeQueries += 1
        return locale
    }
}

private final class FailingSystemEnvHost: HybridSystemEnvHost, @unchecked Sendable {
    func getTheme(surface _: NvSurfaceToken) throws -> RawThemeSnapshot {
        throw DirectError.status(ModStatus.unsupported.rawValue)
    }

    func getLocale(surface _: NvSurfaceToken) throws -> LocaleSnapshot {
        throw DirectError.status(ModStatus.unsupported.rawValue)
    }
}

@MainActor
final class SystemEnvSnapshotTests: XCTestCase {
    func testLiveAppleSystemEnvHostQueriesAndSeedsRetainedEvents() {
        let host = AppleSystemEnvHost()
        let controller = SystemEnvShowcaseController(host: host)
        defer { controller.stopObserving() }

        XCTAssertNil(controller.lastError)
        XCTAssertTrue(controller.isObservingOS)
        XCTAssertFalse(controller.hasAnyOverride)

        // Verify live OS theme snapshot invariants from NativeViewSystemEnvAppleCore.
        XCTAssertGreaterThanOrEqual(controller.liveTheme.fontScaleX1000, 500)
        XCTAssertLessThanOrEqual(controller.liveTheme.fontScaleX1000, 3500)
        XCTAssertGreaterThanOrEqual(controller.liveTheme.scaleFactorX100, 50)
        XCTAssertLessThanOrEqual(controller.liveTheme.scaleFactorX100, 800)
        XCTAssertNotEqual(controller.liveTheme.accentRgba, 0)

        // Verify live OS locale snapshot invariants.
        XCTAssertFalse(controller.liveLocale.tag.isEmpty)
        XCTAssertFalse(controller.liveLocale.language.isEmpty)
        XCTAssertFalse(controller.liveLocale.timezone.isEmpty)

        // Initial startObserving() seeds both retained theme_changed and locale_changed wire events.
        XCTAssertEqual(controller.themeEventCount, 1)
        XCTAssertEqual(controller.localeEventCount, 1)
        XCTAssertEqual(controller.events.count, 2)
        XCTAssertTrue(controller.events.allSatisfy { $0.retained && $0.source == .liveOS })

        // Posting a real macOS locale notification delivers another retained locale_changed event
        // through both the direct sink and `SystemEnvClient.localeChanged` (`AsyncSequence`).
        NotificationCenter.default.post(name: NSLocale.currentLocaleDidChangeNotification, object: nil)
        let deadline = Date(timeIntervalSinceNow: 0.5)
        while Date() < deadline && (controller.clientStreamThemeCount < 1 || controller.clientStreamLocaleCount < 2) {
            RunLoop.main.run(until: Date(timeIntervalSinceNow: 0.01))
        }
        XCTAssertGreaterThanOrEqual(controller.localeEventCount, 2)
        XCTAssertGreaterThanOrEqual(controller.clientStreamThemeCount, 1)
        XCTAssertGreaterThanOrEqual(controller.clientStreamLocaleCount, 2)
    }

    func testThemePresetsTogglesAndSlidersClampAndEmitWireEvents() {
        let initialTheme = SystemEnvCatalog.themePresets[0].snapshot
        let initialLocale = SystemEnvCatalog.localePresets[0].snapshot
        let stub = StubSystemEnvHost(theme: initialTheme, locale: initialLocale)
        let controller = SystemEnvShowcaseController(host: stub)

        XCTAssertEqual(controller.themeEventCount, 1)
        XCTAssertEqual(controller.localeEventCount, 1)

        // Apply High Contrast + Reduced Motion preset.
        let highContrast = SystemEnvCatalog.themePresets[2]
        controller.applyThemePreset(highContrast)
        XCTAssertTrue(controller.isThemeOverridden)
        XCTAssertEqual(controller.activeTheme, highContrast.snapshot)
        XCTAssertEqual(controller.events.first?.kind, .themeChanged)
        XCTAssertEqual(controller.events.first?.source, .override)
        XCTAssertTrue(controller.events.first?.retained == true)

        // Exercise toggles and slider clamping bounds.
        controller.setColorScheme(.light)
        XCTAssertEqual(controller.activeTheme.colorScheme, .light)
        controller.setContrast(.standard)
        XCTAssertEqual(controller.activeTheme.contrast, .standard)
        controller.setReducedMotion(false)
        XCTAssertFalse(controller.activeTheme.reducedMotion)
        controller.setReducedTransparency(false)
        XCTAssertFalse(controller.activeTheme.reducedTransparency)

        controller.setFontScale(0.1)
        XCTAssertEqual(controller.activeTheme.fontScaleX1000, 500)
        controller.setFontScale(9.0)
        XCTAssertEqual(controller.activeTheme.fontScaleX1000, 3500)
        controller.setFontScale(1e300)
        XCTAssertEqual(controller.activeTheme.fontScaleX1000, 3500)
        controller.setFontScale(.nan)
        XCTAssertEqual(controller.activeTheme.fontScaleX1000, 1000)

        controller.setScaleFactor(0.1)
        XCTAssertEqual(controller.activeTheme.scaleFactorX100, 50)
        controller.setScaleFactor(15.0)
        XCTAssertEqual(controller.activeTheme.scaleFactorX100, 800)
        controller.setScaleFactor(1e300)
        XCTAssertEqual(controller.activeTheme.scaleFactorX100, 800)
        controller.setScaleFactor(-2.0)
        XCTAssertEqual(controller.activeTheme.scaleFactorX100, 100)
    }

    func testLocalePresetsIncludingRtlAndLiveRefreshRestoreState() {
        let liveTheme = SystemEnvCatalog.themePresets[0].snapshot
        let liveLocale = SystemEnvCatalog.localePresets[0].snapshot
        let stub = StubSystemEnvHost(theme: liveTheme, locale: liveLocale)
        let controller = SystemEnvShowcaseController(host: stub)

        let arPreset = SystemEnvCatalog.localePresets[1]
        XCTAssertEqual(arPreset.snapshot.tag, "ar-EG")
        XCTAssertEqual(arPreset.snapshot.textDirection, .rtl)

        controller.applyLocalePreset(arPreset)
        XCTAssertTrue(controller.isLocaleOverridden)
        XCTAssertEqual(controller.activeLocale.tag, "ar-EG")
        XCTAssertEqual(controller.activeLocale.textDirection, .rtl)
        XCTAssertTrue(controller.activeLocale.uses24hClock)
        XCTAssertEqual(controller.events.first?.kind, .localeChanged)
        XCTAssertEqual(controller.events.first?.source, .override)

        let hePreset = SystemEnvCatalog.localePresets[2]
        controller.applyLocalePreset(hePreset)
        XCTAssertEqual(controller.activeLocale.tag, "he-IL")
        XCTAssertEqual(controller.activeLocale.textDirection, .rtl)

        let jaPreset = SystemEnvCatalog.localePresets[3]
        controller.applyLocalePreset(jaPreset)
        XCTAssertEqual(controller.activeLocale.tag, "ja-JP")
        XCTAssertEqual(controller.activeLocale.textDirection, .ltr)
        XCTAssertTrue(controller.activeLocale.uses24hClock)

        // Update underlying live host and verify refreshFromLiveOS clears overrides and queries live host.
        let updatedLiveTheme = SystemEnvCatalog.themePresets[1].snapshot
        stub.update(theme: updatedLiveTheme, locale: liveLocale)
        controller.refreshFromLiveOS(clearOverrides: true)

        XCTAssertFalse(controller.hasAnyOverride)
        XCTAssertEqual(controller.activeTheme, updatedLiveTheme)
        XCTAssertEqual(controller.activeLocale, liveLocale)
        XCTAssertEqual(stub.queryCounts.theme, 2)
        XCTAssertEqual(stub.queryCounts.locale, 2)
    }

    func testFailingHostSurfacesErrorAndClearLogResetsHistory() {
        let controller = SystemEnvShowcaseController(host: FailingSystemEnvHost(), autoObserve: false)
        XCTAssertNotNil(controller.lastError)

        controller.applyThemePreset(SystemEnvCatalog.themePresets[1])
        XCTAssertEqual(controller.events.count, 1)

        controller.clearLog()
        XCTAssertTrue(controller.events.isEmpty)
        XCTAssertNil(controller.lastError)
    }
}
