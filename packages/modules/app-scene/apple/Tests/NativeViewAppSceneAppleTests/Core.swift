#if os(macOS)
import AppKit
#endif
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
    @MainActor
    func testCapabilitiesPresenceBadgeDisplaysAndSurfaceLifecycle() throws {
        #if os(macOS)
        // The SwiftPM runner has no NSApplicationMain to finish registration with Launch Services.
        NSApplication.shared.finishLaunching()
        #endif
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
            $0.eventId == AppSceneDirectConstants.eventDisplaysChanged &&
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

    func testValidationEdgeCasesAndCloseRequestDedup() throws {
        let captured = CapturedAppSceneEvents()
        let sink = NvDirectEventSink(
            sink_ctx: Unmanaged.passUnretained(captured).toOpaque(),
            emit_fn: testAppSceneEmitFn
        )
        let host = NvAppSceneAppleHost(eventSink: sink)
        defer { host.shutdown() }
        let zero = NvSurfaceToken(surface_id: 0, reload_gen: 0)

        func expectInvalidArg(_ body: () throws -> Void, file: StaticString = #filePath, line: UInt = #line) {
            do {
                try body()
                XCTFail("Expected DirectError.status(INVALID_ARG)", file: file, line: line)
            } catch let DirectError.status(code) {
                XCTAssertEqual(code, ModStatus.invalidArg.rawValue, file: file, line: line)
            } catch {
                XCTFail("Unexpected error: \(error)", file: file, line: line)
            }
        }

        // initialProps > cap
        let maxProps = Int(nv_app_scene_max_initial_props_bytes())
        expectInvalidArg {
            _ = try host.openSurface(
                surface: zero,
                spec: SurfaceOpenSpec(
                    surfaceKey: "oversized-props",
                    role: .secondary,
                    initialProps: [UInt8](repeating: 0x41, count: maxProps + 1),
                    initialBounds: ScreenRect(x: 0, y: 0, width: 200, height: 200)
                )
            )
        }

        // Sub-epsilon bounds rejected (matching Rust validate.rs `>= f32::EPSILON`)
        let subEpsilon = Float.ulpOfOne * 0.5
        expectInvalidArg {
            _ = try host.openSurface(
                surface: zero,
                spec: SurfaceOpenSpec(
                    surfaceKey: "sub-eps-w",
                    role: .secondary,
                    initialBounds: ScreenRect(x: 0, y: 0, width: subEpsilon, height: 100)
                )
            )
        }
        expectInvalidArg {
            _ = try host.openSurface(
                surface: zero,
                spec: SurfaceOpenSpec(
                    surfaceKey: "sub-eps-h",
                    role: .secondary,
                    initialBounds: ScreenRect(x: 0, y: 0, width: 100, height: subEpsilon)
                )
            )
        }

        // Embedded NUL byte in title (including adjacent to combining scalar) rejected via UTF-8 byte scan
        expectInvalidArg {
            _ = try host.openSurface(
                surface: zero,
                spec: SurfaceOpenSpec(
                    surfaceKey: "nul-title",
                    role: .secondary,
                    title: "e\u{0301}\0tail",
                    initialBounds: ScreenRect(x: 0, y: 0, width: 200, height: 200)
                )
            )
        }

        // Unknown WindowFlags bits rejected via generated VALID_WINDOW_FLAGS_MASK
        expectInvalidArg {
            _ = try host.openSurface(
                surface: zero,
                spec: SurfaceOpenSpec(
                    surfaceKey: "bad-flags",
                    role: .secondary,
                    initialBounds: ScreenRect(x: 0, y: 0, width: 200, height: 200),
                    flags: nv_app_scene_valid_window_flags_mask() + 1
                )
            )
        }

        // StatusItem anchor with anchorId == 0
        expectInvalidArg {
            _ = try host.openSurface(
                surface: zero,
                spec: SurfaceOpenSpec(
                    surfaceKey: "flyout-status-zero",
                    role: .anchoredFlyout,
                    initialBounds: ScreenRect(x: 0, y: 0, width: 200, height: 200),
                    anchorKind: .statusItem,
                    anchorId: 0
                )
            )
        }

        // SurfaceRect anchor missing anchorRect (and parentSurfaceId == 0)
        expectInvalidArg {
            _ = try host.openSurface(
                surface: zero,
                spec: SurfaceOpenSpec(
                    surfaceKey: "flyout-surf-missing-rect",
                    role: .anchoredFlyout,
                    initialBounds: ScreenRect(x: 0, y: 0, width: 200, height: 200),
                    parentSurfaceId: 1,
                    anchorKind: .surfaceRect,
                    anchorRect: nil
                )
            )
        }
        expectInvalidArg {
            _ = try host.openSurface(
                surface: zero,
                spec: SurfaceOpenSpec(
                    surfaceKey: "flyout-surf-zero-parent",
                    role: .anchoredFlyout,
                    initialBounds: ScreenRect(x: 0, y: 0, width: 200, height: 200),
                    parentSurfaceId: 0,
                    anchorKind: .surfaceRect,
                    anchorRect: ScreenRect(x: 10, y: 10, width: 20, height: 20)
                )
            )
        }

        // ScreenRect anchor missing anchorRect
        expectInvalidArg {
            _ = try host.openSurface(
                surface: zero,
                spec: SurfaceOpenSpec(
                    surfaceKey: "flyout-screen-missing-rect",
                    role: .anchoredFlyout,
                    initialBounds: ScreenRect(x: 0, y: 0, width: 200, height: 200),
                    anchorKind: .screenRect,
                    anchorRect: nil
                )
            )
        }

        // Open a real surface and validate setSurfaceBounds & reanchorFlyout invalid cases
        let sid = try host.openSurface(
            surface: zero,
            spec: SurfaceOpenSpec(
                surfaceKey: "bounds-target",
                role: .secondary,
                title: "Target",
                initialBounds: ScreenRect(x: 10, y: 10, width: 200, height: 200)
            )
        )
        expectInvalidArg {
            try host.setSurfaceBounds(surface: zero, surfaceId: 0, bounds: ScreenRect(x: 0, y: 0, width: 100, height: 100))
        }
        expectInvalidArg {
            try host.setSurfaceBounds(surface: zero, surfaceId: sid, bounds: ScreenRect(x: 0, y: 0, width: 0, height: 100))
        }
        expectInvalidArg {
            try host.setSurfaceBounds(surface: zero, surfaceId: sid, bounds: ScreenRect(x: 0, y: 0, width: subEpsilon, height: 100))
        }
        expectInvalidArg {
            try host.setSurfaceBounds(surface: zero, surfaceId: sid, bounds: ScreenRect(x: .nan, y: 0, width: 100, height: 100))
        }
        expectInvalidArg {
            try host.setSurfaceBounds(surface: zero, surfaceId: sid, bounds: ScreenRect(x: 0, y: 0, width: 100, height: .infinity))
        }

        // Reanchor flyout invalid anchors
        let fid = try host.openSurface(
            surface: zero,
            spec: SurfaceOpenSpec(
                surfaceKey: "reanchor-target",
                role: .anchoredFlyout,
                initialBounds: ScreenRect(x: 0, y: 0, width: 200, height: 200),
                anchorKind: .screenRect,
                anchorRect: ScreenRect(x: 50, y: 50, width: 24, height: 24)
            )
        )
        expectInvalidArg {
            try host.reanchorFlyout(
                surface: zero,
                spec: FlyoutReanchorSpec(surfaceId: fid, anchorKind: .statusItem, anchorId: 0, anchorRect: nil, preferredEdge: .auto)
            )
        }
        expectInvalidArg {
            try host.reanchorFlyout(
                surface: zero,
                spec: FlyoutReanchorSpec(surfaceId: fid, anchorKind: .surfaceRect, anchorId: sid, anchorRect: nil, preferredEdge: .auto)
            )
        }
        expectInvalidArg {
            try host.reanchorFlyout(
                surface: zero,
                spec: FlyoutReanchorSpec(surfaceId: fid, anchorKind: .screenRect, anchorId: 0, anchorRect: nil, preferredEdge: .auto)
            )
        }

        // P2-5: duplicate graceful closeSurface(force: false) must emit closeRequested only once
        captured.records.removeAll()
        try host.closeSurface(surface: zero, surfaceId: sid, force: false)
        try host.closeSurface(surface: zero, surfaceId: sid, force: false)
        let closeReqCount = captured.records.filter {
            $0.eventId == AppSceneDirectConstants.eventSurfaceLifecycle
        }.count
        XCTAssertEqual(closeReqCount, 1, "duplicate graceful closeSurface emitted multiple closeRequested events")
        try host.respondCloseRequest(surface: zero, surfaceId: sid, allow: true)
        try host.closeSurface(surface: zero, surfaceId: fid, force: true)
    }

    func testSingletonReusePreservesUpdatedTitleBoundsAndAnchorSpec() throws {
        final class RecordingDelegate: NvAppSceneSurfaceDelegate, @unchecked Sendable {
            let lock = NSLock()
            var shownSpecs: [(UInt32, SurfaceOpenSpec)] = []

            func onOpenSurface(surfaceId: UInt32, spec: SurfaceOpenSpec) {}
            func onShowSurface(surfaceId: UInt32, spec: SurfaceOpenSpec) {
                lock.lock()
                shownSpecs.append((surfaceId, spec))
                lock.unlock()
            }
            func onHibernateSurface(surfaceId: UInt32) {}
            func onCloseSurface(surfaceId: UInt32) {}
            func onFocusSurface(surfaceId: UInt32) {}
            func onSetSurfaceTitle(surfaceId: UInt32, title: String) {}
            func onSetSurfaceBounds(surfaceId: UInt32, bounds: ScreenRect) {}
            func onSetSurfaceState(surfaceId: UInt32, state: SceneState) {}
            func onReanchorFlyout(surfaceId: UInt32, spec: FlyoutReanchorSpec) {}
            func onRequestAppQuit() {}
        }

        let delegate = RecordingDelegate()
        let host = NvAppSceneAppleHost(delegate: delegate)
        defer { host.shutdown() }
        let zero = NvSurfaceToken(surface_id: 0, reload_gen: 0)

        let initialSpec = SurfaceOpenSpec(
            surfaceKey: "singleton-flyout",
            singleton: true,
            role: .anchoredFlyout,
            title: "Original Title",
            initialBounds: ScreenRect(x: 10, y: 20, width: 300, height: 200),
            anchorKind: .screenRect,
            anchorId: 0,
            anchorRect: ScreenRect(x: 50, y: 60, width: 20, height: 20),
            preferredEdge: .bottom,
            hibernateOnDismiss: true
        )
        let sid = try host.openSurface(surface: zero, spec: initialSpec)

        let updatedBounds = ScreenRect(x: 120, y: 140, width: 420, height: 310)
        try host.setSurfaceTitle(surface: zero, surfaceId: sid, title: "Updated Title")
        try host.setSurfaceBounds(surface: zero, surfaceId: sid, bounds: updatedBounds)
        let updatedAnchorRect = ScreenRect(x: 320, y: 88, width: 32, height: 28)
        try host.reanchorFlyout(
            surface: zero,
            spec: FlyoutReanchorSpec(
                surfaceId: sid,
                anchorKind: .statusItem,
                anchorId: 7,
                anchorRect: updatedAnchorRect,
                preferredEdge: .right
            )
        )

        // Hibernate via graceful close, then re-open with stale initialSpec.
        try host.closeSurface(surface: zero, surfaceId: sid, force: false)
        let reopened = try host.openSurface(surface: zero, spec: initialSpec)
        XCTAssertEqual(reopened, sid)

        delegate.lock.lock()
        let shown = delegate.shownSpecs.last
        delegate.lock.unlock()
        let shownRecord = try XCTUnwrap(shown)
        XCTAssertEqual(shownRecord.0, sid)
        XCTAssertEqual(shownRecord.1.title, "Updated Title")
        XCTAssertEqual(shownRecord.1.initialBounds, updatedBounds)
        XCTAssertEqual(shownRecord.1.anchorKind, .statusItem)
        XCTAssertEqual(shownRecord.1.anchorId, 7)
        XCTAssertEqual(shownRecord.1.anchorRect, updatedAnchorRect)
        XCTAssertEqual(shownRecord.1.preferredEdge, .right)

        // Reanchoring with .surfaceRect must also sync parentSurfaceId for subsequent hibernate -> reopen.
        let parentSid = try host.openSurface(
            surface: zero,
            spec: SurfaceOpenSpec(
                surfaceKey: "reanchor-parent",
                role: .secondary,
                title: "Parent",
                initialBounds: ScreenRect(x: 40, y: 40, width: 400, height: 300)
            )
        )
        let surfaceAnchorRect = ScreenRect(x: 16, y: 24, width: 44, height: 28)
        try host.reanchorFlyout(
            surface: zero,
            spec: FlyoutReanchorSpec(
                surfaceId: sid,
                anchorKind: .surfaceRect,
                anchorId: parentSid,
                anchorRect: surfaceAnchorRect,
                preferredEdge: .top
            )
        )
        try host.closeSurface(surface: zero, surfaceId: sid, force: false)
        let reopenedAfterSurfaceReanchor = try host.openSurface(surface: zero, spec: initialSpec)
        XCTAssertEqual(reopenedAfterSurfaceReanchor, sid)

        delegate.lock.lock()
        let shownAfterSurfaceReanchor = delegate.shownSpecs.last
        delegate.lock.unlock()
        let surfaceRecord = try XCTUnwrap(shownAfterSurfaceReanchor)
        XCTAssertEqual(surfaceRecord.0, sid)
        XCTAssertEqual(surfaceRecord.1.anchorKind, .surfaceRect)
        XCTAssertEqual(surfaceRecord.1.anchorId, parentSid)
        XCTAssertEqual(surfaceRecord.1.parentSurfaceId, parentSid)
        XCTAssertEqual(surfaceRecord.1.anchorRect, surfaceAnchorRect)
        XCTAssertEqual(surfaceRecord.1.preferredEdge, .top)

        try host.closeSurface(surface: zero, surfaceId: sid, force: true)
        try host.closeSurface(surface: zero, surfaceId: parentSid, force: true)
    }
}
