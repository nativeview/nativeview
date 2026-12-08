import Foundation
import NativeViewDesktopMenuApple
import ShowcaseKit
import XCTest

@MainActor
final class DesktopMenuShowcaseTests: XCTestCase {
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

        // Trigger a real NSMenuItem target-action and verify wire event decode.
        XCTAssertTrue(controller.host.performItemActionForTesting(itemId: ShowcaseMenuIDs.saveItem))
        let exp = expectation(description: "menuAction received")
        Task { @MainActor in
            try? await Task.sleep(for: .milliseconds(30))
            exp.fulfill()
        }
        wait(for: [exp], timeout: 2.0)
        XCTAssertTrue(controller.events.contains { entry in
            entry.event == .menuAction(source: .appMenuBar, surfaceId: 0, itemId: ShowcaseMenuIDs.saveItem)
        })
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
        let exp = expectation(description: "trayActivated received")
        Task { @MainActor in
            try? await Task.sleep(for: .milliseconds(30))
            exp.fulfill()
        }
        wait(for: [exp], timeout: 2.0)
        XCTAssertTrue(controller.events.contains { entry in
            if case let .trayActivated(trayId, trigger, _) = entry.event {
                return trayId == ShowcaseMenuIDs.trayId && trigger == .leftClick
            }
            return false
        })

        controller.toggleTrayVisibility()
        XCTAssertEqual(controller.trayVisible, false)
        XCTAssertNil(controller.trayAnchor)

        controller.removeTrayIcon()
        XCTAssertFalse(controller.trayInstalled)
        XCTAssertFalse(controller.host.hasTrayIconForTesting(trayId: ShowcaseMenuIDs.trayId))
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
