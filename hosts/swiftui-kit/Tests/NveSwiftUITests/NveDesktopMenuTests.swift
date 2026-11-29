import CNveAbi
import DesktopMenuHybridAbi
import Foundation
import NveDesktopMenuApple
import NveHost
import NveSwiftUI
import XCTest

#if os(macOS)
import AppKit
#endif

private final class CapturedDirectEvents: @unchecked Sendable {
    var records: [(serviceId: UInt32, eventId: UInt32, payload: [UInt8])] = []
}

private let swiftTestEmitFn: NveDirectEventSinkFn = { ctx, _, serviceId, eventId, _, ptr, len in
    guard let ctx else { return ModStatus.invalidArg.rawValue }
    let box = Unmanaged<CapturedDirectEvents>.fromOpaque(ctx).takeUnretainedValue()
    let bytes: [UInt8] = (ptr != nil && len > 0) ? Array(UnsafeBufferPointer(start: ptr!, count: len)) : []
    box.records.append((serviceId: serviceId, eventId: eventId, payload: bytes))
    return ModStatus.ok.rawValue
}

final class NveDesktopMenuTests: XCTestCase {
    func testAppleHostCapabilitiesMenuUpdateActionTrayAndValidation() throws {
        let captured = CapturedDirectEvents()
        let capturedPtr = Unmanaged.passUnretained(captured).toOpaque()
        let sink = NveDirectEventSink(sink_ctx: capturedPtr, emit_fn: swiftTestEmitFn)

        let host = NveDesktopMenuAppleHost(eventSink: sink, applyToNSApp: false)
        let reg = DesktopMenuHostRegistration(host)
        let ops = reg.opsPointer.pointee
        let zeroSurface = NveSurfaceToken(surface_id: 0, reload_gen: 0)

        // 1. Capabilities through real C-ABI ops table.
        var rawCaps = NveHybridDesktopMenuCapabilities()
        let capRc = ops.capabilities(ops.host_ctx, zeroSurface, &rawCaps)
        XCTAssertEqual(capRc, ModStatus.ok.rawValue)
        let caps = try DesktopMenuCapabilities.fromAbi(rawCaps)
        #if os(macOS)
        XCTAssertTrue(caps.hasAppMenuBar)
        XCTAssertFalse(caps.hasWindowMenuBar)
        XCTAssertTrue(caps.hasNativeContextMenu)
        XCTAssertTrue(caps.hasSystemTray)
        #else
        XCTAssertFalse(caps.hasAppMenuBar)
        XCTAssertFalse(caps.hasWindowMenuBar)
        XCTAssertFalse(caps.hasNativeContextMenu)
        XCTAssertFalse(caps.hasSystemTray)
        #endif

        // 2. Adversarial DAG / patch / tray validation rejects malformed payloads cleanly.
        XCTAssertThrowsError(try host.setAppMenu(surface: zeroSurface, items: [
            MenuItemSpec(id: 0, parentId: 0, kind: .action, label: "BadZero", enabled: true),
        ]))
        XCTAssertThrowsError(try host.setAppMenu(surface: zeroSurface, items: [
            MenuItemSpec(id: 1, parentId: 99, kind: .action, label: "Orphan", enabled: true),
        ]))
        XCTAssertThrowsError(try host.setAppMenu(surface: zeroSurface, items: [
            MenuItemSpec(id: 1, parentId: 0, kind: .submenu, label: "A", enabled: true),
            MenuItemSpec(id: 1, parentId: 0, kind: .action, label: "Dup", enabled: true),
        ]))
        XCTAssertThrowsError(try host.setTrayIcon(surface: zeroSurface, spec: TrayIconSpec(
            trayId: 1, tooltip: "Bad", iconWidth: 1, iconHeight: 1, iconRgba: [1, 2, 3], isTemplate: false, menuItems: []
        )))

        #if os(macOS)
        // 3. Real AppKit NSMenu installation, O(1) updateItem, and target-action -> Direct-FFI menu_action.
        let items: [MenuItemSpec] = [
            MenuItemSpec(id: 1, parentId: 0, kind: .submenu, label: "File", enabled: true),
            MenuItemSpec(id: 10, parentId: 1, kind: .action, label: "New Task", accelerator: "CmdOrCtrl+N", enabled: true),
            MenuItemSpec(id: 11, parentId: 1, kind: .checkbox, label: "Show Studio", accelerator: "CmdOrCtrl+Shift+S", enabled: true, checked: false),
            MenuItemSpec(id: 12, parentId: 1, kind: .radio, label: "Light", enabled: true, checked: true, radioGroup: 1),
            MenuItemSpec(id: 13, parentId: 1, kind: .radio, label: "Dark", enabled: true, checked: false, radioGroup: 1),
            MenuItemSpec(id: 14, parentId: 1, kind: .separator, enabled: true),
            MenuItemSpec(id: 15, parentId: 1, kind: .predefined, role: .quit, label: "", enabled: true),
        ]
        try host.setAppMenu(surface: zeroSurface, items: items)

        guard let before = host.inspectItemForTesting(itemId: 10) else {
            XCTFail("expected item 10")
            return
        }
        XCTAssertEqual(before.title, "New Task")
        XCTAssertTrue(before.enabled)

        try host.updateItem(surface: zeroSurface, patch: MenuItemPatch(itemId: 10, label: "Create Task", enabled: true, checked: nil))
        guard let after = host.inspectItemForTesting(itemId: 10) else {
            XCTFail("expected item 10 after update")
            return
        }
        XCTAssertEqual(after.title, "Create Task")

        XCTAssertTrue(host.performItemActionForTesting(itemId: 10))
        XCTAssertTrue(host.performItemActionForTesting(itemId: 11))
        XCTAssertTrue(host.performItemActionForTesting(itemId: 13))

        XCTAssertEqual(host.inspectItemForTesting(itemId: 11)?.checked, true)
        XCTAssertEqual(host.inspectItemForTesting(itemId: 12)?.checked, false)
        XCTAssertEqual(host.inspectItemForTesting(itemId: 13)?.checked, true)

        XCTAssertEqual(captured.records.count, 3)
        XCTAssertEqual(captured.records[0].serviceId, DesktopMenuDirectConstants.serviceId)
        XCTAssertEqual(captured.records[0].eventId, DesktopMenuDirectConstants.event_menuAction)

        var r0 = WireReader(captured.records[0].payload)
        XCTAssertEqual(try r0.readU8(), MenuEventSource.appMenuBar.rawValue)
        XCTAssertEqual(try r0.readU64(), 0)
        XCTAssertEqual(try r0.readU32(), 10)
        try r0.requireEnd()

        // 4. setWindowMenu is honestly Unsupported on macOS.
        XCTAssertThrowsError(try host.setWindowMenu(surface: zeroSurface, windowId: 1, items: items)) { err in
            guard case let DirectError.status(code) = err else {
                XCTFail("expected DirectError.status, got \(err)")
                return
            }
            XCTAssertEqual(code, ModStatus.unsupported.rawValue)
        }

        // 5. Real AppKit NSStatusItem setTrayIcon + removeTrayIcon.
        let rgba = [UInt8](repeating: 0xFF, count: 16 * 16 * 4)
        try host.setTrayIcon(surface: zeroSurface, spec: TrayIconSpec(
            trayId: 7,
            tooltip: "NVE SwiftUI Tray",
            iconWidth: 16,
            iconHeight: 16,
            iconRgba: rgba,
            isTemplate: true,
            menuItems: [MenuItemSpec(id: 200, parentId: 0, kind: .action, label: "Open", enabled: true)]
        ))
        XCTAssertTrue(host.hasTrayIconForTesting(trayId: 7))
        try host.removeTrayIcon(surface: zeroSurface, trayId: 7)
        XCTAssertFalse(host.hasTrayIconForTesting(trayId: 7))
        #endif
    }

    func testDesktopMenuBridgeRegistersAndUnregistersEvenAfterSessionDeinit() throws {
        MockRuntime.shared.reset()
        let bridge = NveDesktopMenuBridge(applyToNSApp: false)
        do {
            let session = try NveRuntimeSession(api: MockRuntime.api)
            XCTAssertEqual(bridge.register(with: session), 0)
            XCTAssertEqual(bridge.registration.opsPointer.pointee.interface_id, DesktopMenuDirectConstants.serviceId)
            XCTAssertEqual(bridge.registration.opsPointer.pointee.schema_hash, DesktopMenuDirectConstants.schemaHash)
            XCTAssertEqual(Int(bridge.registration.opsPointer.pointee.struct_size), MemoryLayout<NveModDesktopMenuHostOps>.stride)
        }
        // Session is now deallocated; unregister() must still invoke MockRuntime's unregister callback (P1-8).
        bridge.unregister()
        XCTAssertEqual(MockRuntime.shared.unregisteredInterfaces.filter { $0 == DesktopMenuDirectConstants.serviceId }.count, 1)
    }

    func testDirectOsModulesRegistersDesktopMenuAlongsideOtherLeaves() throws {
        MockRuntime.shared.reset()
        let session = try NveRuntimeSession(api: MockRuntime.api)
        let modules = NveDirectOsModules(applyMenuToNSApp: false)
        XCTAssertEqual(modules.registerAll(on: session), 0)
        XCTAssertTrue(MockRuntime.shared.registeredInterfaces.contains(DesktopMenuDirectConstants.serviceId))
        modules.unregisterAll()
        XCTAssertTrue(MockRuntime.shared.unregisteredInterfaces.contains(DesktopMenuDirectConstants.serviceId))
    }
}
