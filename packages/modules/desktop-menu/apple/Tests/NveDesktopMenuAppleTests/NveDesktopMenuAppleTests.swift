import CNveAbi
import DesktopMenuHybridAbi
import Foundation
import NveDesktopMenuApple
import NveHost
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

    func snapshot() -> [(serviceId: UInt32, eventId: UInt32, payload: [UInt8])] {
        lock.lock()
        defer { lock.unlock() }
        return items
    }
}

private let testEmitFn: NveDirectEventSinkFn = { ctx, _, serviceId, eventId, _, ptr, len in
    guard let ctx else { return ModStatus.invalidArg.rawValue }
    let box = Unmanaged<CapturedEvents>.fromOpaque(ctx).takeUnretainedValue()
    let bytes: [UInt8] = (ptr != nil && len > 0) ? Array(UnsafeBufferPointer(start: ptr!, count: len)) : []
    box.append((serviceId: serviceId, eventId: eventId, payload: bytes))
    return ModStatus.ok.rawValue
}

final class NveDesktopMenuAppleTests: XCTestCase {
    func testEmbeddedNulValidationRejected() {
        let host = NveDesktopMenuAppleHost(applyToNSApp: false)
        let zero = NveSurfaceToken(surface_id: 0, reload_gen: 0)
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
            trayId: 1, tooltip: "Tip\0Bad", iconWidth: 0, iconHeight: 0, iconRgba: [], isTemplate: false, menuItems: []
        )))
    }

    #if os(macOS)
    func testModifierlessAcceleratorsFunctionKeysRetinaTrayAndShutdownSafety() throws {
        let captured = CapturedEvents()
        let sink = NveDirectEventSink(sink_ctx: Unmanaged.passUnretained(captured).toOpaque(), emit_fn: testEmitFn)
        let host = NveDesktopMenuAppleHost(eventSink: sink, applyToNSApp: false)
        let zero = NveSurfaceToken(surface_id: 0, reload_gen: 0)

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

        // 36x36 Retina tray icon clamps proportionally to 18x18 pt.
        let rgba36 = [UInt8](repeating: 0xFF, count: 36 * 36 * 4)
        try host.setTrayIcon(surface: zero, spec: TrayIconSpec(
            trayId: 9,
            tooltip: "Retina Tray",
            iconWidth: 36,
            iconHeight: 36,
            iconRgba: rgba36,
            isTemplate: true,
            menuItems: []
        ))
        let sz = host.inspectTrayImageSizeForTesting(trayId: 9)
        XCTAssertNotNil(sz)
        XCTAssertEqual(sz?.width ?? 0, 18.0, accuracy: 0.01)
        XCTAssertEqual(sz?.height ?? 0, 18.0, accuracy: 0.01)

        // Shutdown invalidates sink before queued context menu runs (zero UAF / zero stale emit).
        try host.showContextMenu(surface: zero, req: ContextMenuRequest(
            requestId: 55, windowId: 1, x: 10, y: 10,
            items: [MenuItemSpec(id: 1, parentId: 0, kind: .action, label: "Copy", enabled: true)]
        ))
        host.shutdown()
        RunLoop.main.run(until: Date().addingTimeInterval(0.02))
        XCTAssertTrue(captured.snapshot().isEmpty)
        XCTAssertFalse(host.hasTrayIconForTesting(trayId: 9))
    }
    #endif
}
