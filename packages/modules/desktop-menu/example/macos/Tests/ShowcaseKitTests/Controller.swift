import Combine
import Foundation
import NativeViewDesktopMenuApple
import NativeViewHost
import ShowcaseKit
import XCTest

@MainActor
final class DesktopMenuShowcaseTests: XCTestCase {
    private func waitForEvents(
        on controller: DesktopMenuShowcaseController,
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

    func testCapabilitiesAndAppMenuPatches() throws {
        let controller = DesktopMenuShowcaseController(applyToNSApp: false)
        defer { controller.shutdown() }

        XCTAssertTrue(controller.capabilities.hasAppMenuBar)
        XCTAssertTrue(controller.capabilities.hasNativeContextMenu)
        XCTAssertTrue(controller.capabilities.hasSystemTray)
        XCTAssertTrue(controller.capabilities.hasTraySplitClicks)

        controller.installAppMenu()
        XCTAssertTrue(controller.appMenuInstalled)
        XCTAssertNil(controller.lastError)

        // Verify live NSMenuItem inspection and O(1) patches.
        let initialSave = controller.host.inspectItemForTesting(itemId: ShowcaseMenuIDs.saveItem)
        XCTAssertEqual(initialSave?.title, "Save")
        XCTAssertEqual(initialSave?.enabled, true)

        controller.toggleDirtySaveLabel()
        XCTAssertEqual(controller.host.inspectItemForTesting(itemId: ShowcaseMenuIDs.saveItem)?.title, "Save*")

        controller.toggleAutoSave()
        XCTAssertEqual(controller.autoSaveChecked, false)
        XCTAssertEqual(controller.host.inspectItemForTesting(itemId: ShowcaseMenuIDs.autoSaveItem)?.checked, false)

        controller.toggleExportEnabled()
        XCTAssertEqual(controller.exportEnabled, false)
        XCTAssertEqual(controller.host.inspectItemForTesting(itemId: ShowcaseMenuIDs.exportItem)?.enabled, false)

        controller.selectZoom(ShowcaseMenuIDs.zoom150Item)
        XCTAssertEqual(controller.host.inspectItemForTesting(itemId: ShowcaseMenuIDs.zoom100Item)?.checked, false)
        XCTAssertEqual(controller.host.inspectItemForTesting(itemId: ShowcaseMenuIDs.zoom150Item)?.checked, true)

        // Trigger a real NSMenuItem target-action and verify wire event decode without fixed sleeps.
        XCTAssertTrue(controller.host.performItemActionForTesting(itemId: ShowcaseMenuIDs.saveItem))
        waitForEvents(on: controller, description: "menuAction(save) received") { events in
            events.contains {
                $0.event == .menuAction(source: .appMenuBar, surfaceId: 0, itemId: ShowcaseMenuIDs.saveItem)
            }
        }

        // Native Auto Save click must patch NSMenuItem via host.updateItem so native checkmark stays synced.
        XCTAssertTrue(controller.host.performItemActionForTesting(itemId: ShowcaseMenuIDs.autoSaveItem))
        waitForEvents(on: controller, description: "menuAction(autoSave) received") { events in
            events.contains {
                $0.event == .menuAction(source: .appMenuBar, surfaceId: 0, itemId: ShowcaseMenuIDs.autoSaveItem)
            }
        }
        XCTAssertEqual(controller.autoSaveChecked, true)
        XCTAssertEqual(controller.host.inspectItemForTesting(itemId: ShowcaseMenuIDs.autoSaveItem)?.checked, true)

        // Native Zoom radio click must update selectedZoomId and sync all 3 native radio checkmarks.
        XCTAssertTrue(controller.host.performItemActionForTesting(itemId: ShowcaseMenuIDs.zoom125Item))
        waitForEvents(on: controller, description: "menuAction(zoom125) received") { events in
            events.contains {
                $0.event == .menuAction(source: .appMenuBar, surfaceId: 0, itemId: ShowcaseMenuIDs.zoom125Item)
            }
        }
        XCTAssertEqual(controller.selectedZoomId, ShowcaseMenuIDs.zoom125Item)
        XCTAssertEqual(controller.host.inspectItemForTesting(itemId: ShowcaseMenuIDs.zoom100Item)?.checked, false)
        XCTAssertEqual(controller.host.inspectItemForTesting(itemId: ShowcaseMenuIDs.zoom125Item)?.checked, true)
        XCTAssertEqual(controller.host.inspectItemForTesting(itemId: ShowcaseMenuIDs.zoom150Item)?.checked, false)

        // Resetting demo state restores all flags and reinstalls the app menu cleanly.
        controller.resetDemoState()
        XCTAssertEqual(controller.autoSaveChecked, true)
        XCTAssertEqual(controller.exportEnabled, true)
        XCTAssertEqual(controller.dirtySaveLabel, false)
        XCTAssertEqual(controller.selectedZoomId, ShowcaseMenuIDs.zoom100Item)
        XCTAssertEqual(controller.contextPinned, false)
        XCTAssertEqual(controller.host.inspectItemForTesting(itemId: ShowcaseMenuIDs.saveItem)?.title, "Save")
        XCTAssertEqual(controller.host.inspectItemForTesting(itemId: ShowcaseMenuIDs.exportItem)?.enabled, true)
        XCTAssertEqual(controller.host.inspectItemForTesting(itemId: ShowcaseMenuIDs.zoom100Item)?.checked, true)
        XCTAssertEqual(controller.host.inspectItemForTesting(itemId: ShowcaseMenuIDs.zoom125Item)?.checked, false)
    }

    func testRetinaTrayLifecycleAndSplitClicks() throws {
        let controller = DesktopMenuShowcaseController(applyToNSApp: false)
        defer { controller.shutdown() }

        controller.installTrayIcon(menuOnLeftClick: false)
        XCTAssertTrue(controller.trayInstalled)
        XCTAssertNil(controller.lastError)

        let inspected = controller.host.inspectTrayForTesting(trayId: ShowcaseMenuIDs.trayId)
        XCTAssertEqual(inspected?.title, "NV")
        XCTAssertEqual(inspected?.visible, true)
        XCTAssertEqual(inspected?.menuOnLeftClick, false)
        XCTAssertEqual(inspected?.repCount, 2)

        let imgSize = controller.host.inspectTrayImageSizeForTesting(trayId: ShowcaseMenuIDs.trayId)
        XCTAssertEqual(imgSize?.width ?? 0, 18.0, accuracy: 0.01)
        XCTAssertEqual(imgSize?.height ?? 0, 18.0, accuracy: 0.01)

        controller.bumpTrayBadge()
        XCTAssertEqual(controller.host.inspectTrayForTesting(trayId: ShowcaseMenuIDs.trayId)?.title, "NV 1")

        // Trigger split left-click through NSStatusBarButton test hook.
        XCTAssertTrue(controller.host.performTrayClickForTesting(trayId: ShowcaseMenuIDs.trayId, trigger: .leftClick))
        waitForEvents(on: controller, description: "trayActivated received") { events in
            events.contains { entry in
                if case let .trayActivated(trayId, trigger, _) = entry.event {
                    return trayId == ShowcaseMenuIDs.trayId && trigger == .leftClick
                }
                return false
            }
        }

        // Trigger native tray "Bring Showcase Front" item action.
        XCTAssertTrue(controller.host.performItemActionForTesting(itemId: ShowcaseMenuIDs.trayShowItem))
        waitForEvents(on: controller, description: "trayShowItem received") { events in
            events.contains {
                $0.event == .menuAction(source: .trayMenu, surfaceId: 0, itemId: ShowcaseMenuIDs.trayShowItem)
            }
        }
        XCTAssertEqual(controller.statusMessage, "Activated showcase app from tray")

        controller.toggleTrayVisibility()
        XCTAssertEqual(controller.trayVisible, false)
        XCTAssertNil(controller.trayAnchor)

        controller.removeTrayIcon()
        XCTAssertFalse(controller.trayInstalled)
        XCTAssertFalse(controller.host.hasTrayIconForTesting(trayId: ShowcaseMenuIDs.trayId))
    }

    func testGeneratedWireEventDecodersRoundTrip() throws {
        var menuWriter = WireWriter()
        try DesktopMenuMenuActionEvent(source: .contextMenu, surfaceId: 7, itemId: ShowcaseMenuIDs.contextResetItem)
            .encodeWire(into: &menuWriter)
        XCTAssertEqual(
            DesktopMenuEventDecoder.decode(
                eventId: DesktopMenuDirectConstants.event_menuAction,
                payload: menuWriter.bytes
            ),
            .menuAction(source: .contextMenu, surfaceId: 7, itemId: ShowcaseMenuIDs.contextResetItem)
        )

        var closedWriter = WireWriter()
        try DesktopMenuContextMenuClosedEvent(requestId: 42).encodeWire(into: &closedWriter)
        XCTAssertEqual(
            DesktopMenuEventDecoder.decode(
                eventId: DesktopMenuDirectConstants.event_contextMenuClosed,
                payload: closedWriter.bytes
            ),
            .contextMenuClosed(requestId: 42)
        )

        let anchor = TrayAnchorRect(x: 10, y: 20, width: 18, height: 18, scaleFactor: 2.0, displayId: 1, barEdge: .top, isExact: true)
        var trayWriter = WireWriter()
        try DesktopMenuTrayActivatedEvent(trayId: ShowcaseMenuIDs.trayId, trigger: .rightClick, anchor: anchor)
            .encodeWire(into: &trayWriter)
        XCTAssertEqual(
            DesktopMenuEventDecoder.decode(
                eventId: DesktopMenuDirectConstants.event_trayActivated,
                payload: trayWriter.bytes
            ),
            .trayActivated(trayId: ShowcaseMenuIDs.trayId, trigger: .rightClick, anchor: anchor)
        )

        var availWriter = WireWriter()
        try DesktopMenuTrayAvailabilityChangedEvent(available: true).encodeWire(into: &availWriter)
        XCTAssertEqual(
            DesktopMenuEventDecoder.decode(
                eventId: DesktopMenuDirectConstants.event_trayAvailabilityChanged,
                payload: availWriter.bytes
            ),
            .trayAvailabilityChanged(available: true)
        )
    }

    func testEmbeddedNulValidationProbesPreserveState() {
        let controller = DesktopMenuShowcaseController(applyToNSApp: false)
        defer { controller.shutdown() }

        controller.installAppMenu()
        controller.probeInvalidNulLabel()
        XCTAssertTrue(controller.lastError?.contains("Rejected embedded-NUL label") == true)
        XCTAssertEqual(controller.host.inspectItemForTesting(itemId: ShowcaseMenuIDs.saveItem)?.title, "Save")

        controller.installTrayIcon(menuOnLeftClick: false)
        controller.probeInvalidTrayPatch()
        XCTAssertTrue(controller.lastError?.contains("Rejected embedded-NUL tray patch") == true)
        XCTAssertEqual(controller.host.inspectTrayForTesting(trayId: ShowcaseMenuIDs.trayId)?.title, "NV")
    }
}
