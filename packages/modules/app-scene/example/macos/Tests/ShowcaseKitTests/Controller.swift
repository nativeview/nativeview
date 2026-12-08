import AppSceneHybridAbi
import Combine
import Foundation
import NativeViewAppSceneApple
import NativeViewHost
import ShowcaseKit
import XCTest

@MainActor
final class AppSceneShowcaseTests: XCTestCase {
    private func waitForEvents(
        on controller: AppSceneShowcaseController,
        timeout: TimeInterval = 2.0,
        description: String,
        predicate: @escaping @MainActor ([ShowcaseEventEntry]) -> Bool
    ) {
        if predicate(controller.events) {
            return
        }
        let exp = expectation(description: description)
        var fulfilled = false
        let cancellable = controller.$events.sink { entries in
            if !fulfilled && predicate(entries) {
                fulfilled = true
                exp.fulfill()
            }
        }
        defer { cancellable.cancel() }
        if !fulfilled && predicate(controller.events) {
            fulfilled = true
            exp.fulfill()
        }
        wait(for: [exp], timeout: timeout)
    }

    func testCapabilitiesDisplaysPresenceAndBadge() {
        let controller = AppSceneShowcaseController()
        defer { controller.shutdown() }

        let caps = controller.capabilities
        XCTAssertTrue(caps.supportsMultiSurface)
        XCTAssertTrue(caps.supportsAccessoryMode)
        XCTAssertTrue(caps.supportsAnchoredFlyout)
        XCTAssertTrue(caps.supportsStatusItemAnchor)
        XCTAssertTrue(caps.supportsGlobalPositioning)
        XCTAssertTrue(caps.supportsSheet)
        XCTAssertTrue(caps.supportsPip)
        XCTAssertTrue(caps.supportsBackdropMaterial)
        XCTAssertTrue(caps.supportsAppBadge)

        waitForEvents(on: controller, description: "initial retained displaysChanged") { entries in
            entries.contains {
                if case .displaysChanged = $0.event { return true }
                return false
            }
        }

        controller.refreshDisplays()
        for display in controller.displays {
            XCTAssertGreaterThan(display.boundsWidth, 0)
            XCTAssertGreaterThan(display.boundsHeight, 0)
            XCTAssertGreaterThan(display.scaleFactor, 0)
        }

        // Presence transitions drive real NSApplication.activationPolicy.
        controller.setPresence(.adaptive)
        XCTAssertEqual(controller.host.activationPolicyForTesting(), 1) // Accessory with 0 promoting windows
        waitForEvents(on: controller, description: "presenceChanged(.adaptive)") { entries in
            entries.contains { $0.event == .presenceChanged(.adaptive) }
        }

        controller.setPresence(.accessory)
        XCTAssertEqual(controller.host.activationPolicyForTesting(), 1)
        controller.setPresence(.standard)
        XCTAssertEqual(controller.host.activationPolicyForTesting(), 0) // Regular

        // Dock badge set and clear through live NvAppSceneAppleHost.
        controller.applyBadge("7")
        XCTAssertEqual(controller.host.badgeLabelForTesting(), "7")
        XCTAssertEqual(controller.activeBadge, "7")

        controller.applyBadge(nil)
        XCTAssertNil(controller.host.badgeLabelForTesting())
        XCTAssertNil(controller.activeBadge)
    }

    func testSurfaceLifecycleBoundsHibernateRestoreAndCloseVeto() {
        let controller = AppSceneShowcaseController()
        defer { controller.shutdown() }

        // Open secondary singleton window and verify bounds, title, focus, and state transitions.
        let secondaryId = controller.openSecondary()
        XCTAssertNotNil(secondaryId)
        let sid = secondaryId!
        waitForEvents(on: controller, description: "secondary opened") { entries in
            entries.contains { $0.event == .surfaceLifecycle(surfaceId: sid, kind: .opened) }
        }

        controller.updateTitle(surfaceId: sid, title: "Updated Settings")
        XCTAssertEqual(controller.surfaces.first(where: { $0.id == sid })?.title, "Updated Settings")

        let moved = ScreenRect(x: 140, y: 120, width: 520, height: 360)
        controller.updateBounds(surfaceId: sid, bounds: moved)
        waitForEvents(on: controller, description: "surfaceBoundsChanged emitted") { entries in
            entries.contains {
                if case let .surfaceBoundsChanged(update) = $0.event {
                    return update.surfaceId == sid && update.width == 520 && update.height == 360
                }
                return false
            }
        }

        controller.setSurfaceState(surfaceId: sid, state: .minimized)
        waitForEvents(on: controller, description: "state minimized") { entries in
            entries.contains { $0.event == .surfaceStateChanged(surfaceId: sid, state: .minimized) }
        }

        controller.setSurfaceState(surfaceId: sid, state: .hibernated)
        waitForEvents(on: controller, description: "state hibernated") { entries in
            entries.contains { $0.event == .surfaceStateChanged(surfaceId: sid, state: .hibernated) }
        }

        // Re-opening singleton secondary restores it with the same surfaceId.
        let restoredId = controller.openSecondary()
        XCTAssertEqual(restoredId, sid)
        waitForEvents(on: controller, description: "restored shown") { entries in
            entries.contains { $0.event == .surfaceLifecycle(surfaceId: sid, kind: .shown) }
        }

        // Enable close veto: graceful close must keep the surface open.
        controller.vetoCloseRequests = true
        controller.closeSurface(surfaceId: sid, force: false)
        waitForEvents(on: controller, description: "closeRequested received") { entries in
            entries.contains { $0.event == .surfaceLifecycle(surfaceId: sid, kind: .closeRequested) }
        }
        XCTAssertTrue(controller.surfaces.contains(where: { $0.id == sid }))
        XCTAssertFalse(controller.events.contains { $0.event == .surfaceLifecycle(surfaceId: sid, kind: .closed) })

        // Disable close veto: graceful close must now allow close and emit .closed.
        controller.vetoCloseRequests = false
        controller.closeSurface(surfaceId: sid, force: false)
        waitForEvents(on: controller, description: "secondary closed after veto disabled") { entries in
            entries.contains { $0.event == .surfaceLifecycle(surfaceId: sid, kind: .closed) }
        }
        XCTAssertFalse(controller.surfaces.contains(where: { $0.id == sid }))
    }

    func testFlyoutHibernateRestoreReanchorFloatingAndSheet() {
        let controller = AppSceneShowcaseController()
        defer { controller.shutdown() }

        // Anchored flyout singleton toggle: open -> hibernate -> re-show same id -> reanchor -> force close.
        let flyout1 = controller.toggleFlyout()
        XCTAssertNotNil(flyout1)
        let fid = flyout1!

        let flyout2 = controller.toggleFlyout()
        XCTAssertNil(flyout2)
        waitForEvents(on: controller, description: "flyout hibernated") { entries in
            entries.contains { $0.event == .surfaceLifecycle(surfaceId: fid, kind: .hibernated) }
        }

        let flyout3 = controller.toggleFlyout()
        XCTAssertEqual(flyout3, fid)
        waitForEvents(on: controller, description: "flyout re-shown") { entries in
            entries.contains { $0.event == .surfaceLifecycle(surfaceId: fid, kind: .shown) }
        }

        controller.reanchorFlyout()
        XCTAssertNil(controller.lastError)

        controller.closeSurface(surfaceId: fid, force: true)
        waitForEvents(on: controller, description: "flyout force closed") { entries in
            entries.contains { $0.event == .surfaceLifecycle(surfaceId: fid, kind: .closed) }
        }

        // Floating panel and sheet open + force close.
        let hudId = controller.openFloatingPanel()
        XCTAssertNotNil(hudId)
        let sheetId = controller.openSheet()
        XCTAssertNotNil(sheetId)
        XCTAssertNotEqual(hudId, sheetId)

        controller.closeSurface(surfaceId: sheetId!, force: true)
        controller.closeSurface(surfaceId: hudId!, force: true)
        waitForEvents(on: controller, description: "sheet and hud closed") { entries in
            entries.contains { $0.event == .surfaceLifecycle(surfaceId: sheetId!, kind: .closed) }
                && entries.contains { $0.event == .surfaceLifecycle(surfaceId: hudId!, kind: .closed) }
        }
    }

    func testGeneratedPolicyValidationProbesAndWireEventRoundTrips() throws {
        let controller = AppSceneShowcaseController()
        defer { controller.shutdown() }

        // Verify generated policy values match C ABI helpers.
        XCTAssertEqual(controller.policy.maxSurfaceKeyBytes, Int(nv_app_scene_max_surface_key_bytes()))
        XCTAssertEqual(controller.policy.maxWindowTitleBytes, Int(nv_app_scene_max_window_title_bytes()))
        XCTAssertEqual(controller.policy.maxAppBadgeBytes, Int(nv_app_scene_max_app_badge_bytes()))

        // All 16 validation probes must reject with INVALID_ARG and leave state untouched.
        controller.applyBadge("5")
        XCTAssertTrue(controller.runAllValidationProbes())
        XCTAssertNil(controller.lastError)
        XCTAssertEqual(controller.host.badgeLabelForTesting(), "5")
        XCTAssertTrue(controller.surfaces.isEmpty)

        // Wire event round-trip checks for all 5 generated event structs.
        var w1 = WireWriter()
        try AppSceneSurfaceLifecycleEvent(surfaceId: 9, kind: .focused).encodeWire(into: &w1)
        XCTAssertEqual(
            AppSceneEventDecoder.decode(eventId: AppSceneDirectConstants.event_surfaceLifecycle, payload: w1.bytes),
            .surfaceLifecycle(surfaceId: 9, kind: .focused)
        )

        var w2 = WireWriter()
        let boundsUpdate = SurfaceBoundsUpdate(surfaceId: 9, x: 10, y: 20, width: 300, height: 200, scaleFactor: 2.0)
        try AppSceneSurfaceBoundsChangedEvent(update: boundsUpdate).encodeWire(into: &w2)
        XCTAssertEqual(
            AppSceneEventDecoder.decode(eventId: AppSceneDirectConstants.event_surfaceBoundsChanged, payload: w2.bytes),
            .surfaceBoundsChanged(boundsUpdate)
        )

        var w3 = WireWriter()
        try AppSceneSurfaceStateChangedEvent(surfaceId: 9, state: .hibernated).encodeWire(into: &w3)
        XCTAssertEqual(
            AppSceneEventDecoder.decode(eventId: AppSceneDirectConstants.event_surfaceStateChanged, payload: w3.bytes),
            .surfaceStateChanged(surfaceId: 9, state: .hibernated)
        )

        var w4 = WireWriter()
        let sampleDisplay = DisplayInfo(
            displayId: 1, boundsX: 0, boundsY: 0, boundsWidth: 1440, boundsHeight: 900,
            workX: 0, workY: 25, workWidth: 1440, workHeight: 875, scaleFactor: 2.0, isPrimary: true
        )
        try AppSceneDisplaysChangedEvent(displays: [sampleDisplay]).encodeWire(into: &w4)
        XCTAssertEqual(
            AppSceneEventDecoder.decode(eventId: AppSceneDirectConstants.event_displaysChanged, payload: w4.bytes),
            .displaysChanged([sampleDisplay])
        )

        var w5 = WireWriter()
        try AppScenePresenceChangedEvent(presence: .adaptive).encodeWire(into: &w5)
        XCTAssertEqual(
            AppSceneEventDecoder.decode(eventId: AppSceneDirectConstants.event_presenceChanged, payload: w5.bytes),
            .presenceChanged(.adaptive)
        )
    }
}
