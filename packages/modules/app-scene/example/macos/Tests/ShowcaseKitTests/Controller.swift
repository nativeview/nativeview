import AppKit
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
        XCTAssertEqual(controller.activationPolicyForTesting(), 1) // Accessory with 0 promoting windows
        waitForEvents(on: controller, description: "presenceChanged(.adaptive)") { entries in
            entries.contains { $0.event == .presenceChanged(.adaptive) }
        }

        controller.setPresence(.accessory)
        XCTAssertEqual(controller.activationPolicyForTesting(), 1)
        controller.setPresence(.standard)
        XCTAssertEqual(controller.activationPolicyForTesting(), 0) // Regular

        // Dock badge set and clear through live NvAppSceneAppleHost.
        controller.applyBadge("7")
        XCTAssertEqual(controller.badgeLabelForTesting(), "7")
        XCTAssertEqual(controller.activeBadge, "7")

        controller.applyBadge(nil)
        XCTAssertNil(controller.badgeLabelForTesting())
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
        XCTAssertEqual(controller.badgeLabelForTesting(), "5")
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

        // P2-6: corrupt/truncated payloads and trailing bytes produce .decodeError (not .unknown).
        let truncated = AppSceneEventDecoder.decode(
            eventId: AppSceneDirectConstants.event_surfaceLifecycle,
            payload: [0x01]
        )
        if case let .decodeError(eventId, detail) = truncated {
            XCTAssertEqual(eventId, AppSceneDirectConstants.event_surfaceLifecycle)
            XCTAssertFalse(detail.isEmpty)
        } else {
            XCTFail("Expected .decodeError for truncated payload, got \(truncated)")
        }

        let trailing = AppSceneEventDecoder.decode(
            eventId: AppSceneDirectConstants.event_presenceChanged,
            payload: w5.bytes + [0xFF]
        )
        if case let .decodeError(eventId, detail) = trailing {
            XCTAssertEqual(eventId, AppSceneDirectConstants.event_presenceChanged)
            XCTAssertFalse(detail.isEmpty)
        } else {
            XCTFail("Expected .decodeError for trailing bytes, got \(trailing)")
        }

        // Unknown eventId still decodes as .unknown.
        XCTAssertEqual(
            AppSceneEventDecoder.decode(eventId: 0xDEAD_BEEF, payload: []),
            .unknown(eventId: 0xDEAD_BEEF)
        )
    }

    func testRealAppKitSurfaceRealizationUpdatesReanchorAndTeardown() throws {
        let controller = AppSceneShowcaseController()
        defer { controller.shutdown() }

        // 1. Secondary -> real NSWindow (not NSPanel), title & bounds updates, hibernate & restore.
        let sid = try XCTUnwrap(controller.openSecondary())
        let secWin = try XCTUnwrap(controller.realizer.window(for: sid))
        XCTAssertEqual(controller.realizer.surfaceKind(for: sid), .window)
        XCTAssertFalse(secWin is NSPanel)
        XCTAssertEqual(secWin.title, "AppScene Settings")
        XCTAssertTrue(controller.realizer.isSurfaceVisible(sid))

        controller.updateTitle(surfaceId: sid, title: "Live AppKit Settings")
        XCTAssertEqual(secWin.title, "Live AppKit Settings")

        let resized = ScreenRect(x: 160, y: 140, width: 540, height: 380)
        controller.updateBounds(surfaceId: sid, bounds: resized)
        XCTAssertEqual(secWin.frame.width, 540, accuracy: 2.0)
        XCTAssertEqual(secWin.frame.height, 380, accuracy: 2.0)

        controller.setSurfaceState(surfaceId: sid, state: .hibernated)
        XCTAssertFalse(controller.realizer.isSurfaceVisible(sid))
        XCTAssertTrue(controller.realizer.window(for: sid) === secWin)

        // Singleton restore preserves the existing AppKit window and updated title.
        let restoredId = controller.openSecondary()
        XCTAssertEqual(restoredId, sid)
        XCTAssertTrue(controller.realizer.window(for: sid) === secWin)
        XCTAssertEqual(secWin.title, "Live AppKit Settings")
        XCTAssertEqual(controller.surfaces.first(where: { $0.id == sid })?.title, "Live AppKit Settings")
        XCTAssertTrue(controller.realizer.isSurfaceVisible(sid))

        // 2. FloatingPanel -> real vibrant floating NSPanel.
        let hudId = try XCTUnwrap(controller.openFloatingPanel())
        let hudPanel = try XCTUnwrap(controller.realizer.window(for: hudId) as? NSPanel)
        XCTAssertEqual(controller.realizer.surfaceKind(for: hudId), .floatingPanel)
        XCTAssertEqual(hudPanel.level, .floating)
        XCTAssertTrue(hudPanel.contentView is NSVisualEffectView)

        // 3. AnchoredFlyout -> real borderless vibrant NSPanel + reanchor moves frame.
        let fid = try XCTUnwrap(controller.toggleFlyout())
        let flyoutPanel = try XCTUnwrap(controller.realizer.window(for: fid) as? NSPanel)
        XCTAssertEqual(controller.realizer.surfaceKind(for: fid), .flyoutPanel)
        XCTAssertEqual(flyoutPanel.level, .popUpMenu)
        XCTAssertTrue(flyoutPanel.contentView is NSVisualEffectView)
        let originBefore = flyoutPanel.frame.origin
        controller.reanchorFlyout()
        XCTAssertNotEqual(flyoutPanel.frame.origin.x, originBefore.x)

        // 4. Sheet -> real NSPanel (attached via beginSheet if parent is visible, or modal panel fallback).
        let sheetId = try XCTUnwrap(controller.openSheet())
        let sheetPanel = try XCTUnwrap(controller.realizer.window(for: sheetId) as? NSPanel)
        XCTAssertEqual(controller.realizer.surfaceKind(for: sheetId), .sheet)
        XCTAssertEqual(sheetPanel.title, "Modal Sheet")

        // 5. Shutdown tears down every realized AppKit surface and resets badge/presence.
        controller.applyBadge("9")
        controller.setPresence(.accessory)
        controller.shutdown()
        XCTAssertTrue(controller.realizer.realizedSurfaceIds.isEmpty)
        XCTAssertNil(controller.realizer.window(for: sid))
        XCTAssertNil(controller.realizer.window(for: hudId))
        XCTAssertNil(controller.realizer.window(for: fid))
        XCTAssertNil(controller.realizer.window(for: sheetId))
        XCTAssertNil(controller.badgeLabelForTesting())
        XCTAssertEqual(controller.activationPolicyForTesting(), 0)
    }

    func testToggleSurfaceTargetsSingletonNotNonSingletonWithSameKey() throws {
        let controller = AppSceneShowcaseController()
        defer { controller.shutdown() }

        // Open a non-singleton surface with key "settings" first, then toggle the singleton "settings".
        let nonSingletonId = try XCTUnwrap(
            controller.openSurface(ShowcasePresets.secondarySpec(key: "settings", title: "Instance 1", singleton: false))
        )
        let singletonId = try XCTUnwrap(
            controller.toggleSurface(ShowcasePresets.secondarySpec(key: "settings", title: "Singleton", singleton: true))
        )
        XCTAssertNotEqual(nonSingletonId, singletonId)
        XCTAssertEqual(controller.surfaces.count, 2)

        // Toggling OFF must close ONLY the singleton entry, leaving the non-singleton instance intact.
        let toggledOff = controller.toggleSurface(ShowcasePresets.secondarySpec(key: "settings", title: "Singleton", singleton: true))
        XCTAssertNil(toggledOff)
        XCTAssertTrue(controller.surfaces.contains(where: { $0.id == nonSingletonId }))
        XCTAssertFalse(controller.surfaces.contains(where: { $0.id == singletonId }))
        XCTAssertNotNil(controller.realizer.window(for: nonSingletonId))
        XCTAssertNil(controller.realizer.window(for: singletonId))
    }

    func testPopoverDelegateCoordinatesStateTransitionsWindowFlagsAndDeinitTeardown() throws {
        final class FlippedTestView: NSView {
            override var isFlipped: Bool { true }
        }

        let controller = AppSceneShowcaseController()

        // 1. popoverRelativeRect flips Y for unflipped Cocoa NSView and preserves Y for flipped view;
        //    nsRectEdge maps top/bottom/auto according to view.isFlipped.
        let unflipped = NSView(frame: NSRect(x: 0, y: 0, width: 400, height: 300))
        let flipped = FlippedTestView(frame: NSRect(x: 0, y: 0, width: 400, height: 300))
        let localAnchor = ScreenRect(x: 20, y: 30, width: 40, height: 50)
        XCTAssertEqual(
            controller.realizer.popoverRelativeRect(localAnchor, in: unflipped),
            NSRect(x: 20, y: 220, width: 40, height: 50)
        )
        XCTAssertEqual(
            controller.realizer.popoverRelativeRect(localAnchor, in: flipped),
            NSRect(x: 20, y: 30, width: 40, height: 50)
        )
        XCTAssertEqual(controller.realizer.nsRectEdge(.top, isFlipped: false), .maxY)
        XCTAssertEqual(controller.realizer.nsRectEdge(.bottom, isFlipped: false), .minY)
        XCTAssertEqual(controller.realizer.nsRectEdge(.auto, isFlipped: false), .minY)
        XCTAssertEqual(controller.realizer.nsRectEdge(.left, isFlipped: false), .minX)
        XCTAssertEqual(controller.realizer.nsRectEdge(.right, isFlipped: false), .maxX)
        XCTAssertEqual(controller.realizer.nsRectEdge(.top, isFlipped: true), .minY)
        XCTAssertEqual(controller.realizer.nsRectEdge(.bottom, isFlipped: true), .maxY)
        XCTAssertEqual(controller.realizer.nsRectEdge(.auto, isFlipped: true), .maxY)
        XCTAssertEqual(controller.realizer.nsRectEdge(.left, isFlipped: true), .minX)
        XCTAssertEqual(controller.realizer.nsRectEdge(.right, isFlipped: true), .maxX)

        // 2. WindowFlags map resizable/closable/minimizable/always-on-top/decorated cleanly.
        var customSpec = ShowcasePresets.secondarySpec(key: "custom-flags", title: "Custom Flags", singleton: false)
        customSpec.flags = WindowFlags([.decorated, .closable, .alwaysOnTop]).rawValue
        let customId = try XCTUnwrap(controller.openSurface(customSpec))
        let customWin = try XCTUnwrap(controller.realizer.window(for: customId))
        XCTAssertTrue(customWin.styleMask.contains(.titled))
        XCTAssertTrue(customWin.styleMask.contains(.closable))
        XCTAssertFalse(customWin.styleMask.contains(.resizable))
        XCTAssertFalse(customWin.styleMask.contains(.miniaturizable))
        XCTAssertEqual(customWin.level, .floating)

        // 3. FlyoutPanel with .surfaceRect offsets anchorRect by parent window's top-left screen origin.
        let parentBounds = ScreenRect(x: 300, y: 200, width: 400, height: 300)
        controller.updateBounds(surfaceId: customId, bounds: parentBounds)
        let surfaceFlyoutSpec = SurfaceOpenSpec(
            surfaceKey: "surface-anchored-flyout",
            singleton: true,
            role: .anchoredFlyout,
            title: "Surface Flyout",
            initialBounds: ScreenRect(x: 0, y: 0, width: 200, height: 120),
            parentSurfaceId: customId,
            anchorKind: .surfaceRect,
            anchorId: 0,
            anchorRect: ScreenRect(x: 50, y: 40, width: 20, height: 20),
            preferredEdge: .right,
            chrome: .floatingPanel,
            hibernateOnDismiss: true
        )
        let sfid = try XCTUnwrap(controller.openSurface(surfaceFlyoutSpec))
        let sfWin = try XCTUnwrap(controller.realizer.window(for: sfid))
        let contentRect = customWin.contentRect(forFrameRect: customWin.frame)
        let expectedMinX = CGFloat(contentRect.origin.x + 50 + 20) + CGFloat(nv_app_scene_flyout_anchor_gap_px())
        XCTAssertEqual(sfWin.frame.origin.x, expectedMinX, accuracy: 4.0)
        // Content-rect Y avoids title-bar offset (anchor center in Cocoa = contentRect.maxY - (40 + 10)).
        let expectedCenterY = contentRect.maxY - (40 + 10)
        XCTAssertEqual(sfWin.frame.midY, expectedCenterY, accuracy: 4.0)

        // 4. Attached NSPopover sets delegate, syncs popoverDidClose, closes on minimize, and restores from hibernate via setSurfaceState(.normal).
        let popoverSpec = SurfaceOpenSpec(
            surfaceKey: "attached-popover",
            singleton: true,
            role: .anchoredFlyout,
            title: "Attached Popover",
            initialBounds: ScreenRect(x: 0, y: 0, width: 240, height: 160),
            parentSurfaceId: customId,
            anchorKind: .surfaceRect,
            anchorId: 0,
            anchorRect: ScreenRect(x: 24, y: 24, width: 32, height: 24),
            preferredEdge: .bottom,
            chrome: .attachedPopover,
            dismiss: .transient,
            hibernateOnDismiss: true
        )
        let pid = try XCTUnwrap(controller.openSurface(popoverSpec))
        let popover = try XCTUnwrap(controller.realizer.popover(for: pid))
        XCTAssertEqual(controller.realizer.surfaceKind(for: pid), .flyoutPopover)
        XCTAssertTrue(popover.delegate === controller.realizer)
        XCTAssertTrue(controller.realizer.isSurfaceVisible(pid))

        // Simulate AppKit transient popover close -> delegate syncs visibility and hibernates surface.
        controller.realizer.popoverDidClose(Notification(name: NSPopover.didCloseNotification, object: popover))
        XCTAssertFalse(controller.realizer.isSurfaceVisible(pid))
        XCTAssertEqual(controller.surfaces.first(where: { $0.id == pid })?.state, .hibernated)

        // Reanchoring a hibernated popover must NOT prematurely un-hide it.
        controller.realizer.onReanchorFlyout(
            surfaceId: pid,
            spec: FlyoutReanchorSpec(
                surfaceId: pid,
                anchorKind: .surfaceRect,
                anchorId: customId,
                anchorRect: ScreenRect(x: 40, y: 36, width: 28, height: 24),
                preferredEdge: .top
            )
        )
        XCTAssertFalse(controller.realizer.isSurfaceVisible(pid))
        XCTAssertFalse(popover.isShown)

        // Transitioning .normal from hibernated restores popover via showMain.
        controller.setSurfaceState(surfaceId: pid, state: .normal)
        XCTAssertTrue(controller.realizer.isSurfaceVisible(pid))

        // Minimizing closes popover cleanly, and reanchoring while minimized keeps it hidden.
        controller.setSurfaceState(surfaceId: pid, state: .minimized)
        XCTAssertFalse(controller.realizer.isSurfaceVisible(pid))
        XCTAssertFalse(popover.isShown)
        controller.realizer.onReanchorFlyout(
            surfaceId: pid,
            spec: FlyoutReanchorSpec(
                surfaceId: pid,
                anchorKind: .surfaceRect,
                anchorId: customId,
                anchorRect: ScreenRect(x: 60, y: 40, width: 28, height: 24),
                preferredEdge: .right
            )
        )
        XCTAssertFalse(controller.realizer.isSurfaceVisible(pid))
        XCTAssertFalse(popover.isShown)

        // Fullscreen transition from hibernated/minimized orders window front and marks visible.
        controller.setSurfaceState(surfaceId: customId, state: .hibernated)
        XCTAssertFalse(controller.realizer.isSurfaceVisible(customId))
        controller.setSurfaceState(surfaceId: customId, state: .fullscreen)
        XCTAssertTrue(controller.realizer.isSurfaceVisible(customId))

        // 5. Sheet minimize ends attached sheet + teardown ordering and deinit cleanup when shutdown() is skipped.
        let sheetId = try XCTUnwrap(controller.openSurface(ShowcasePresets.sheetSpec(parentSurfaceId: customId, key: "deinit-sheet")))
        let sheetWin = try XCTUnwrap(controller.realizer.window(for: sheetId))
        XCTAssertNotNil(sheetWin.delegate)
        controller.setSurfaceState(surfaceId: sheetId, state: .minimized)
        XCTAssertNil(controller.realizer.attachedSheetParent(for: sheetId))
        XCTAssertFalse(controller.realizer.isSurfaceVisible(sheetId))

        // Skipping controller.shutdown(): dropping controller must tear down all realized windows cleanly on deinit.
        var scopedController: AppSceneShowcaseController? = AppSceneShowcaseController()
        let leakedId = try XCTUnwrap(scopedController?.openSecondary())
        let leakedWin = try XCTUnwrap(scopedController?.realizer.window(for: leakedId))
        XCTAssertNotNil(leakedWin.delegate)
        scopedController = nil
        XCTAssertNil(leakedWin.delegate, "deinit must tear down realized windows when shutdown() was skipped")

        // Background-thread deinit of SurfaceRealizer dispatches entry/NSTextField teardown to main queue safely.
        let (bgWin, box): (NSWindow, UncheckedBox<SurfaceRealizer>) = try autoreleasepool {
            let realizer = SurfaceRealizer()
            realizer.onOpenSurface(surfaceId: 999, spec: ShowcasePresets.secondarySpec(key: "bg-deinit", title: "BG", singleton: false))
            let win = try XCTUnwrap(realizer.window(for: 999))
            XCTAssertNotNil(win.delegate)
            return (win, UncheckedBox(realizer))
        }
        let bgDrop = expectation(description: "background deinit dropped SurfaceRealizer")
        DispatchQueue.global(qos: .userInitiated).async {
            box.value = nil
            bgDrop.fulfill()
        }
        wait(for: [bgDrop], timeout: 2.0)
        let mainDrained = expectation(description: "main queue ran SurfaceRealizer teardown")
        DispatchQueue.main.async { mainDrained.fulfill() }
        wait(for: [mainDrained], timeout: 2.0)
        XCTAssertNil(bgWin.delegate, "background-thread deinit must still tear down windows on main thread")

        controller.shutdown()
        XCTAssertNil(customWin.delegate)
        XCTAssertNil(sheetWin.delegate)
        XCTAssertNil(popover.delegate)
    }
}

private final class UncheckedBox<T>: @unchecked Sendable {
    var value: T?
    init(_ value: T) { self.value = value }
}
