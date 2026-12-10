import CNvAbi
import Foundation
import NativeViewHost
import NativeViewSplashApple
import NativeViewSplashAppleCore
import XCTest

#if canImport(AppKit)
import AppKit
#endif

final class AppleSplashHostTests: XCTestCase {
    private let token = NvSurfaceToken(surface_id: 1, reload_gen: 1)

    func testSupportedAndUnconfiguredStartsHidden() throws {
        XCTAssertEqual(nv_splash_apple_is_supported(), 1)
        let host = AppleSplashHost(config: SplashAppleConfig(hasSplash: false))
        XCTAssertEqual(try host.state(surface: token), .hidden)
        let metrics = try host.metrics(surface: token)
        XCTAssertFalse(metrics.visible)
        XCTAssertFalse(metrics.hasIconRect)
    }

    func testFirstFrameAutoHideAndHoldPolicies() throws {
        let autoHost = AppleSplashHost(config: SplashAppleConfig(holdManual: false, hasSplash: true))
        XCTAssertEqual(try autoHost.state(surface: token), .visible)
        autoHost.notifyFirstFrame()
        XCTAssertEqual(try autoHost.state(surface: token), .hidden)

        let preventedHost = AppleSplashHost(config: SplashAppleConfig(holdManual: false, hasSplash: true))
        try preventedHost.preventAutoHide(surface: token)
        preventedHost.notifyFirstFrame()
        XCTAssertEqual(try preventedHost.state(surface: token), .visible)

        let manualHost = AppleSplashHost(config: SplashAppleConfig(holdManual: true, hasSplash: true))
        manualHost.notifyFirstFrame()
        XCTAssertEqual(try manualHost.state(surface: token), .visible)
    }

    func testInstantFadeScaleFadeTransitionsAndValidation() throws {
        let host = AppleSplashHost(config: SplashAppleConfig(holdManual: true, hasSplash: true))

        // Invalid arguments rejected with INVALID_ARG without changing state.
        XCTAssertThrowsError(
            try host.hide(surface: token, exit: SplashExit(kind: .instant, durationMs: 50, scaleX1000: 0))
        ) { err in
            XCTAssertEqual(err as? DirectError, .status(ModStatus.invalidArg.rawValue))
        }
        XCTAssertThrowsError(
            try host.hide(surface: token, exit: SplashExit(kind: .fade, durationMs: 5001, scaleX1000: 0))
        ) { err in
            XCTAssertEqual(err as? DirectError, .status(ModStatus.invalidArg.rawValue))
        }
        XCTAssertThrowsError(
            try host.hide(surface: token, exit: SplashExit(kind: .scaleFade, durationMs: 240, scaleX1000: 499))
        ) { err in
            XCTAssertEqual(err as? DirectError, .status(ModStatus.invalidArg.rawValue))
        }
        XCTAssertEqual(try host.state(surface: token), .visible)

        // Instant hide settles synchronously.
        try host.hide(surface: token, exit: SplashExit(kind: .instant, durationMs: 0, scaleX1000: 0))
        XCTAssertEqual(try host.state(surface: token), .hidden)
        // Idempotent when already hidden.
        try host.hide(surface: token, exit: SplashExit(kind: .instant, durationMs: 0, scaleX1000: 0))
        XCTAssertEqual(try host.state(surface: token), .hidden)

        // ScaleFade transitions Visible -> Hiding -> Hidden.
        let animHost = AppleSplashHost(config: SplashAppleConfig(holdManual: true, hasSplash: true))
        try animHost.hide(surface: token, exit: SplashExit(kind: .scaleFade, durationMs: 40, scaleX1000: 1080))
        XCTAssertEqual(try animHost.state(surface: token), .hiding)
        // Idempotent while hiding.
        try animHost.hide(surface: token, exit: SplashExit(kind: .instant, durationMs: 0, scaleX1000: 0))
        XCTAssertEqual(try animHost.state(surface: token), .hiding)

        let settled = expectation(description: "splash animation completes")
        DispatchQueue.main.asyncAfter(deadline: .now() + 0.15) {
            settled.fulfill()
        }
        wait(for: [settled], timeout: 2.0)
        XCTAssertEqual(try animHost.state(surface: token), .hidden)
    }

    #if canImport(AppKit)
    @MainActor
    func testMacOSWindowOverlayMetricsTopLeftOriginAndRemoval() throws {
        let window = NSWindow(
            contentRect: NSRect(x: 0, y: 0, width: 640, height: 480),
            styleMask: [.titled, .closable],
            backing: .buffered,
            defer: false
        )
        let host = AppleSplashHost(
            config: SplashAppleConfig(
                backgroundHex: "#101828",
                darkBackgroundHex: "#020617",
                imageName: NSImage.applicationIconName,
                imageWidthPt: 120,
                holdManual: true,
                hasSplash: true
            )
        )
        host.setReduceMotionOverride(true)
        host.attachWindow(window)

        let metrics = try host.metrics(surface: token)
        XCTAssertTrue(metrics.visible)
        XCTAssertEqual(metrics.viewportWidth, 640, accuracy: 1.0)
        XCTAssertEqual(metrics.viewportHeight, 480, accuracy: 1.0)
        XCTAssertTrue(metrics.hasIconRect)
        XCTAssertEqual(metrics.iconWidth, 120, accuracy: 1.0)
        XCTAssertEqual(metrics.iconHeight, 120, accuracy: 1.0)
        XCTAssertEqual(metrics.iconX, 260, accuracy: 1.0)
        XCTAssertEqual(metrics.iconY, 180, accuracy: 1.0)

        try host.hide(surface: token, exit: SplashExit(kind: .instant, durationMs: 0, scaleX1000: 0))
        XCTAssertEqual(try host.state(surface: token), .hidden)
        let after = try host.metrics(surface: token)
        XCTAssertFalse(after.visible)
        XCTAssertFalse(after.hasIconRect)
    }
    #endif
}
