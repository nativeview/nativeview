import AppSceneHybridAbi
import CNvAbi
import Foundation
import NativeViewAppSceneApple
import NativeViewHost
import XCTest

private final class CapturedAppSceneEvents: @unchecked Sendable {
    var records: [(serviceId: UInt32, eventId: UInt32, flags: UInt32, payload: [UInt8])] = []
}

private let testAppSceneEmitFn: NvDirectEventSinkFn = { ctx, _, serviceId, eventId, flags, ptr, len in
    guard let ctx else { return ModStatus.invalidArg.rawValue }
    let box = Unmanaged<CapturedAppSceneEvents>.fromOpaque(ctx).takeUnretainedValue()
    let bytes: [UInt8] = (ptr != nil && len > 0) ? Array(UnsafeBufferPointer(start: ptr!, count: len)) : []
    box.records.append((serviceId: serviceId, eventId: eventId, flags: flags, payload: bytes))
    return ModStatus.ok.rawValue
}

final class NativeViewAppSceneAppleTests: XCTestCase {
    func testCapabilitiesPresenceBadgeDisplaysAndSurfaceLifecycle() throws {
        let captured = CapturedAppSceneEvents()
        let sink = NvDirectEventSink(
            sink_ctx: Unmanaged.passUnretained(captured).toOpaque(),
            emit_fn: testAppSceneEmitFn
        )
        let host = NvAppSceneAppleHost(eventSink: sink)
        defer { host.shutdown() }
        let reg = AppSceneHostRegistration(host)
        let ops = reg.opsPointer.pointee
        let zero = NvSurfaceToken(surface_id: 0, reload_gen: 0)

        var rawCaps = NvHybridAppSceneCapabilities()
        XCTAssertEqual(ops.capabilities(ops.host_ctx, zero, &rawCaps), ModStatus.ok.rawValue)
        let caps = try AppSceneCapabilities.fromAbi(rawCaps)
        #if os(macOS)
        XCTAssertTrue(caps.supportsMultiSurface)
        XCTAssertTrue(caps.supportsAccessoryMode)
        XCTAssertTrue(caps.supportsAnchoredFlyout)
        XCTAssertTrue(caps.supportsStatusItemAnchor)
        XCTAssertTrue(caps.supportsBackdropMaterial)
        XCTAssertTrue(caps.supportsAppBadge)

        // Initial retained displays_changed emitted on create.
        XCTAssertTrue(captured.records.contains {
            $0.serviceId == AppSceneDirectConstants.serviceId &&
            $0.eventId == AppSceneDirectConstants.event_displaysChanged &&
            ($0.flags & UInt32(NV_DIRECT_EVENT_FLAG_RETAINED)) != 0
        })

        // Presence transitions (Adaptive -> Accessory with 0 promoting windows, Standard -> Regular).
        try host.setAppPresence(surface: zero, presence: .adaptive)
        XCTAssertEqual(host.activationPolicyForTesting(), 1) // Accessory
        try host.setAppPresence(surface: zero, presence: .standard)
        XCTAssertEqual(host.activationPolicyForTesting(), 0) // Regular

        // Badge set & clear.
        try host.setAppBadge(surface: zero, label: "3")
        XCTAssertEqual(host.badgeLabelForTesting(), "3")
        try host.setAppBadge(surface: zero, label: nil)
        XCTAssertNil(host.badgeLabelForTesting())

        // Displays list.
        let displays = try host.listDisplays(surface: zero)
        for d in displays {
            XCTAssertGreaterThan(d.boundsWidth, 0)
            XCTAssertGreaterThan(d.boundsHeight, 0)
            XCTAssertGreaterThan(d.scaleFactor, 0)
        }
        #else
        XCTAssertFalse(caps.supportsAccessoryMode)
        XCTAssertTrue(caps.supportsSheet)
        #endif

        // Toggle singleton flyout (open -> hibernate -> re-show -> force close).
        let flyoutSpec = SurfaceOpenSpec(
            surfaceKey: "popover",
            singleton: true,
            role: .anchoredFlyout,
            title: "",
            initialBounds: ScreenRect(x: 0, y: 0, width: 320, height: 420),
            anchorKind: .statusItem,
            anchorId: 1,
            chrome: .floatingPanel,
            sizing: .intrinsic,
            dismiss: .transient,
            material: .popoverVibrancy,
            hibernateOnDismiss: true,
            followActiveSpace: true
        )
        let sid1 = try host.toggleSurface(surface: zero, spec: flyoutSpec)
        XCTAssertNotNil(sid1)
        let sid2 = try host.toggleSurface(surface: zero, spec: flyoutSpec)
        XCTAssertNil(sid2) // hibernated
        let sid3 = try host.toggleSurface(surface: zero, spec: flyoutSpec)
        XCTAssertEqual(sid3, sid1) // re-shown same surface_id
        try host.closeSurface(surface: zero, surfaceId: sid1!, force: true)

        // Validation rejects invalid specs cleanly.
        XCTAssertThrowsError(try host.openSurface(surface: zero, spec: SurfaceOpenSpec(
            surfaceKey: "", role: .primary, initialBounds: ScreenRect(x: 0, y: 0, width: 200, height: 200)
        )))
        XCTAssertThrowsError(try host.setAppBadge(surface: zero, label: "bad\0badge"))
    }
}
