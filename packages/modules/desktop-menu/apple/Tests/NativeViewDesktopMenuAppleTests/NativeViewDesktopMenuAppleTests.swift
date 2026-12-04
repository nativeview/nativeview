import CNvAbi
import DesktopMenuHybridAbi
import Foundation
import NativeViewDesktopMenuApple
import NativeViewHost
import XCTest

#if os(macOS)
import AppKit
#endif

private final class CapturedEvents: @unchecked Sendable {
    private let lock = NSLock()
    private var items: [(serviceId: UInt32, eventId: UInt32, payload: [UInt8])] = []

    func append(_ entry: (serviceId: UInt32, eventId: UInt32, payload: [UInt8])) {
        lock.lock()
        defer { lock.unlock() }
        items.append(entry)
    }

    func clear() {
        lock.lock()
        defer { lock.unlock() }
        items.removeAll()
    }

    func snapshot() -> [(serviceId: UInt32, eventId: UInt32, payload: [UInt8])] {
        lock.lock()
        defer { lock.unlock() }
        return items
    }
}

private let testEmitFn: NvDirectEventSinkFn = { ctx, _, serviceId, eventId, _, ptr, len in
    guard let ctx else { return ModStatus.invalidArg.rawValue }
    let box = Unmanaged<CapturedEvents>.fromOpaque(ctx).takeUnretainedValue()
    let bytes: [UInt8] = (ptr != nil && len > 0) ? Array(UnsafeBufferPointer(start: ptr!, count: len)) : []
    box.append((serviceId: serviceId, eventId: eventId, payload: bytes))
    return ModStatus.ok.rawValue
}

final class NativeViewDesktopMenuAppleTests: XCTestCase {
    func testEmbeddedNulValidationRejected() {
        let host = NvDesktopMenuAppleHost(applyToNSApp: false)
        let zero = NvSurfaceToken(surface_id: 0, reload_gen: 0)
        XCTAssertThrowsError(try host.setAppMenu(surface: zero, items: [
            MenuItemSpec(id: 1, parentId: 0, kind: .action, label: "Bad\0Label", enabled: true),
        ]))
        XCTAssertThrowsError(try host.setAppMenu(surface: zero, items: [
            MenuItemSpec(id: 1, parentId: 0, kind: .action, label: "Ok", accelerator: "CmdOrCtrl+S\0", enabled: true),
        ]))
        XCTAssertThrowsError(try host.updateItem(surface: zero, patch: MenuItemPatch(
            itemId: 1, label: "Patch\0Bad", enabled: nil, checked: nil
        )))
        XCTAssertThrowsError(try host.setTrayIcon(surface: zero, spec: TrayIconSpec(
            trayId: 1, title: "Title\0Bad", tooltip: "Ok", accessibleLabel: "Ok",
            iconFrames: [], isTemplate: false, visible: true, menuOnLeftClick: false, menuItems: []
        )))
        XCTAssertThrowsError(try host.setTrayIcon(surface: zero, spec: TrayIconSpec(
            trayId: 1, title: "", tooltip: "Tip\0Bad", accessibleLabel: "Ok",
            iconFrames: [], isTemplate: false, visible: true, menuOnLeftClick: false, menuItems: []
        )))
        XCTAssertThrowsError(try host.updateTrayIcon(surface: zero, patch: TrayIconPatch(
            trayId: 1, title: "Bad\0Title", tooltip: nil, visible: nil
        )))
    }

    #if os(macOS)
    func testModifierlessAcceleratorsFunctionKeysRetinaTrayAndShutdownSafety() throws {
        let captured = CapturedEvents()
        let sink = NvDirectEventSink(sink_ctx: Unmanaged.passUnretained(captured).toOpaque(), emit_fn: testEmitFn)
        let host = NvDesktopMenuAppleHost(eventSink: sink, applyToNSApp: false)
        let zero = NvSurfaceToken(surface_id: 0, reload_gen: 0)

        // Initial retained tray_availability_changed(true) emitted upon host init.
        let initialEvents = captured.snapshot()
        XCTAssertEqual(initialEvents.count, 1)
        XCTAssertEqual(initialEvents[0].eventId, DesktopMenuDirectConstants.event_trayAvailabilityChanged)
        captured.clear()

        // Modifierless F5 / Escape / Home / End / PageUp / PageDown / Insert must have modifierMask == 0 (not Command).
        let items: [MenuItemSpec] = [
            MenuItemSpec(id: 1, parentId: 0, kind: .submenu, label: "Nav", enabled: true),
            MenuItemSpec(id: 10, parentId: 1, kind: .action, label: "Reload", accelerator: "F5", enabled: true),
            MenuItemSpec(id: 11, parentId: 1, kind: .action, label: "Cancel", accelerator: "Escape", enabled: true),
            MenuItemSpec(id: 12, parentId: 1, kind: .action, label: "Top", accelerator: "Home", enabled: true),
            MenuItemSpec(id: 13, parentId: 1, kind: .action, label: "Bottom", accelerator: "End", enabled: true),
            MenuItemSpec(id: 14, parentId: 1, kind: .action, label: "Page Up", accelerator: "PageUp", enabled: true),
            MenuItemSpec(id: 15, parentId: 1, kind: .action, label: "Page Down", accelerator: "PageDown", enabled: true),
            MenuItemSpec(id: 16, parentId: 1, kind: .action, label: "Insert", accelerator: "Insert", enabled: true),
            MenuItemSpec(id: 17, parentId: 1, kind: .action, label: "Zoom In", accelerator: "CmdOrCtrl+Plus", enabled: true),
            MenuItemSpec(id: 18, parentId: 1, kind: .action, label: "Save Code", accelerator: "CmdOrCtrl+KeyS", enabled: true),
            MenuItemSpec(id: 19, parentId: 1, kind: .action, label: "Tab Five", accelerator: "Alt+Digit5", enabled: true),
            MenuItemSpec(id: 20, parentId: 1, kind: .action, label: "Quick Look", accelerator: "Shift+Spacebar", enabled: true),
            MenuItemSpec(id: 21, parentId: 1, kind: .action, label: "Move Up", accelerator: "Ctrl+ArrowUp", enabled: true),
            MenuItemSpec(id: 22, parentId: 1, kind: .action, label: "Move Down", accelerator: "ArrowDown", enabled: true),
            MenuItemSpec(id: 23, parentId: 1, kind: .action, label: "Move Left", accelerator: "ArrowLeft", enabled: true),
            MenuItemSpec(id: 24, parentId: 1, kind: .action, label: "Move Right", accelerator: "ArrowRight", enabled: true),
            MenuItemSpec(id: 25, parentId: 1, kind: .action, label: "DevTools", accelerator: "F12", enabled: true),
            MenuItemSpec(id: 26, parentId: 1, kind: .action, label: "Bad Key", accelerator: "CmdOrCtrl+Bogus", enabled: true),
            MenuItemSpec(id: 27, parentId: 1, kind: .action, label: "Bad F0", accelerator: "Ctrl+F0", enabled: true),
            MenuItemSpec(id: 28, parentId: 1, kind: .action, label: "Bad F25", accelerator: "Ctrl+F25", enabled: true),
            MenuItemSpec(id: 29, parentId: 1, kind: .action, label: "Dup Mod", accelerator: "Shift+Shift+KeyA", enabled: true),
        ]
        try host.setAppMenu(surface: zero, items: items)

        for id in UInt32(10)...UInt32(16) {
            let eq = host.inspectKeyEquivalentForTesting(itemId: id)
            XCTAssertNotNil(eq)
            XCTAssertFalse(eq?.keyEquivalent.isEmpty ?? true, "item \(id) should have non-empty keyEquivalent")
            XCTAssertEqual(eq?.modifierMask, 0, "modifierless item \(id) must not inherit default Command mask")
        }
        let zoomEq = host.inspectKeyEquivalentForTesting(itemId: 17)
        XCTAssertEqual(zoomEq?.keyEquivalent, "+")
        XCTAssertEqual(zoomEq?.modifierMask, NSEvent.ModifierFlags.command.rawValue)

        let keySEq = host.inspectKeyEquivalentForTesting(itemId: 18)
        XCTAssertEqual(keySEq?.keyEquivalent, "s")
        XCTAssertEqual(keySEq?.modifierMask, NSEvent.ModifierFlags.command.rawValue)

        let digit5Eq = host.inspectKeyEquivalentForTesting(itemId: 19)
        XCTAssertEqual(digit5Eq?.keyEquivalent, "5")
        XCTAssertEqual(digit5Eq?.modifierMask, NSEvent.ModifierFlags.option.rawValue)

        let spaceEq = host.inspectKeyEquivalentForTesting(itemId: 20)
        XCTAssertEqual(spaceEq?.keyEquivalent, " ")
        XCTAssertEqual(spaceEq?.modifierMask, NSEvent.ModifierFlags.shift.rawValue)

        let arrowUpEq = host.inspectKeyEquivalentForTesting(itemId: 21)
        XCTAssertEqual(arrowUpEq?.keyEquivalent, String(UnicodeScalar(NSUpArrowFunctionKey)!))
        XCTAssertEqual(arrowUpEq?.modifierMask, NSEvent.ModifierFlags.control.rawValue)

        let arrowDownEq = host.inspectKeyEquivalentForTesting(itemId: 22)
        XCTAssertEqual(arrowDownEq?.keyEquivalent, String(UnicodeScalar(NSDownArrowFunctionKey)!))
        XCTAssertEqual(arrowDownEq?.modifierMask, 0)

        let arrowLeftEq = host.inspectKeyEquivalentForTesting(itemId: 23)
        XCTAssertEqual(arrowLeftEq?.keyEquivalent, String(UnicodeScalar(NSLeftArrowFunctionKey)!))
        XCTAssertEqual(arrowLeftEq?.modifierMask, 0)

        let arrowRightEq = host.inspectKeyEquivalentForTesting(itemId: 24)
        XCTAssertEqual(arrowRightEq?.keyEquivalent, String(UnicodeScalar(NSRightArrowFunctionKey)!))
        XCTAssertEqual(arrowRightEq?.modifierMask, 0)

        let f12Eq = host.inspectKeyEquivalentForTesting(itemId: 25)
        XCTAssertEqual(f12Eq?.keyEquivalent, String(UnicodeScalar(NSF12FunctionKey)!))
        XCTAssertEqual(f12Eq?.modifierMask, 0)

        for badId in UInt32(26)...UInt32(29) {
            let badEq = host.inspectKeyEquivalentForTesting(itemId: badId)
            XCTAssertEqual(badEq?.keyEquivalent, "", "invalid accelerator item \(badId) must be rejected")
            XCTAssertEqual(badEq?.modifierMask, 0, "invalid accelerator item \(badId) must have empty modifier mask")
        }

        // Multi-frame 1x + 2x Retina tray icon + split clicks + O(1) updateTrayIcon + getTrayAnchorRect.
        let rgba18 = [UInt8](repeating: 0xEE, count: 18 * 18 * 4)
        let rgba36 = [UInt8](repeating: 0xFF, count: 36 * 36 * 4)
        try host.setTrayIcon(surface: zero, spec: TrayIconSpec(
            trayId: 9,
            title: "3m",
            tooltip: "Retina Tray",
            accessibleLabel: "Retina Tray",
            iconFrames: [
                TrayIconFrame(width: 18, height: 18, scaleX100: 100, rgba: rgba18),
                TrayIconFrame(width: 36, height: 36, scaleX100: 200, rgba: rgba36),
            ],
            isTemplate: true,
            visible: true,
            menuOnLeftClick: false,
            menuItems: [MenuItemSpec(id: 200, parentId: 0, kind: .action, label: "Open", enabled: true)]
        ))
        let sz = host.inspectTrayImageSizeForTesting(trayId: 9)
        XCTAssertNotNil(sz)
        XCTAssertEqual(sz?.width ?? 0, 18.0, accuracy: 0.01)
        XCTAssertEqual(sz?.height ?? 0, 18.0, accuracy: 0.01)

        let inspected = host.inspectTrayForTesting(trayId: 9)
        XCTAssertEqual(inspected?.visible, true)
        XCTAssertEqual(inspected?.hasStatusItemMenu, false, "menu_on_left_click=false must keep statusItem.menu == nil")
        XCTAssertEqual(inspected?.repCount, 2)
        XCTAssertEqual(inspected?.title, "3m")

        // O(1) updateTrayIcon mutates title + visible in place; hidden tray returns nil anchor rect.
        try host.updateTrayIcon(surface: zero, patch: TrayIconPatch(
            trayId: 9, title: "5m", tooltip: "New Tip", visible: false
        ))
        let updated = host.inspectTrayForTesting(trayId: 9)
        XCTAssertEqual(updated?.visible, false)
        XCTAssertEqual(updated?.title, "5m")
        XCTAssertNil(try host.getTrayAnchorRect(surface: zero, trayId: 9))

        // Shutdown invalidates sink before queued context menu runs (zero UAF / zero stale emit).
        try host.showContextMenu(surface: zero, req: ContextMenuRequest(
            requestId: 55, surfaceId: 1, x: 10, y: 10,
            items: [MenuItemSpec(id: 1, parentId: 0, kind: .action, label: "Copy", enabled: true)]
        ))
        host.shutdown()
        RunLoop.main.run(until: Date().addingTimeInterval(0.02))
        XCTAssertTrue(captured.snapshot().isEmpty)
        XCTAssertFalse(host.hasTrayIconForTesting(trayId: 9))
    }
    #endif
}
