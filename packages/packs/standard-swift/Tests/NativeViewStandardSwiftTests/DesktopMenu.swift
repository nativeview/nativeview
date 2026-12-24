import CNvAbi
import DesktopMenuHybridAbi
import Foundation
import NativeViewDesktopMenuApple
import NativeViewHost
import NativeViewHostAbi
import NativeViewStandardSwift
import NativeViewWatchOS
import XCTest

#if os(macOS)
import AppKit
#endif

private final class CapturedDirectEvents: @unchecked Sendable {
    var records: [(serviceId: UInt32, eventId: UInt32, payload: [UInt8])] = []
}

private let swiftTestEmitFn: NvDirectEventSinkFn = { ctx, _, serviceId, eventId, _, ptr, len in
    guard let ctx else { return ModStatus.invalidArg.rawValue }
    let box = Unmanaged<CapturedDirectEvents>.fromOpaque(ctx).takeUnretainedValue()
    let bytes: [UInt8] = (ptr != nil && len > 0) ? Array(UnsafeBufferPointer(start: ptr!, count: len)) : []
    box.records.append((serviceId: serviceId, eventId: eventId, payload: bytes))
    return ModStatus.ok.rawValue
}

final class NvDesktopMenuTests: XCTestCase {
    func testAppleHostCapabilitiesMenuUpdateActionTrayAndValidation() throws {
        let captured = CapturedDirectEvents()
        let capturedPtr = Unmanaged.passUnretained(captured).toOpaque()
        let sink = NvDirectEventSink(sink_ctx: capturedPtr, emit_fn: swiftTestEmitFn)

        let host = NvDesktopMenuAppleHost(eventSink: sink, applyToNSApp: false)
        let reg = DesktopMenuHostRegistration(host)
        let ops = reg.opsPointer.pointee
        let zeroSurface = NvSurfaceToken(surface_id: 0, reload_gen: 0)

        // 0. Retained tray_availability_changed emitted on macOS host init.
        #if os(macOS)
        XCTAssertEqual(captured.records.count, 1)
        XCTAssertEqual(captured.records[0].eventId, DesktopMenuDirectConstants.eventTrayAvailabilityChanged)
        captured.records.removeAll()
        #endif

        // 1. Capabilities through real C-ABI ops table (8-byte POD).
        var rawCaps = NvHybridDesktopMenuCapabilities()
        let capRc = ops.capabilities(ops.host_ctx, zeroSurface, &rawCaps)
        XCTAssertEqual(capRc, ModStatus.ok.rawValue)
        let caps = try DesktopMenuCapabilities.fromAbi(rawCaps)
        #if os(macOS)
        XCTAssertTrue(caps.hasAppMenuBar)
        XCTAssertFalse(caps.hasWindowMenuBar)
        XCTAssertTrue(caps.hasNativeContextMenu)
        XCTAssertTrue(caps.hasSystemTray)
        XCTAssertTrue(caps.hasTrayTitle)
        XCTAssertTrue(caps.hasTrayAnchorRect)
        XCTAssertTrue(caps.hasTraySplitClicks)
        #else
        XCTAssertFalse(caps.hasAppMenuBar)
        XCTAssertFalse(caps.hasWindowMenuBar)
        XCTAssertFalse(caps.hasNativeContextMenu)
        XCTAssertFalse(caps.hasSystemTray)
        XCTAssertFalse(caps.hasTrayTitle)
        XCTAssertFalse(caps.hasTrayAnchorRect)
        XCTAssertFalse(caps.hasTraySplitClicks)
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
            trayId: 1, title: "", tooltip: "Bad", accessibleLabel: "",
            iconFrames: [TrayIconFrame(width: 1, height: 1, scaleX100: 100, rgba: [1, 2, 3])],
            isTemplate: false, visible: true, menuOnLeftClick: false, menuItems: []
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
        XCTAssertEqual(captured.records[0].eventId, DesktopMenuDirectConstants.eventMenuAction)

        var r0 = WireReader(captured.records[0].payload)
        XCTAssertEqual(try r0.readU8(), MenuEventSource.appMenuBar.rawValue)
        XCTAssertEqual(try r0.readU32(), 0)
        XCTAssertEqual(try r0.readU32(), 10)
        try r0.requireEnd()

        // 4. setWindowMenu is honestly Unsupported on macOS.
        XCTAssertThrowsError(try host.setWindowMenu(surface: zeroSurface, surfaceId: 1, items: items)) { err in
            guard case let DirectError.status(code) = err else {
                XCTFail("expected DirectError.status, got \(err)")
                return
            }
            XCTAssertEqual(code, ModStatus.unsupported.rawValue)
        }

        // 5. Real AppKit NSStatusItem setTrayIcon + split-click + updateTrayIcon + removeTrayIcon.
        let rgba = [UInt8](repeating: 0xFF, count: 16 * 16 * 4)
        try host.setTrayIcon(surface: zeroSurface, spec: TrayIconSpec(
            trayId: 7,
            title: "OK",
            tooltip: "NV SwiftUI Tray",
            accessibleLabel: "NV SwiftUI Tray",
            iconFrames: [TrayIconFrame(width: 16, height: 16, scaleX100: 100, rgba: rgba)],
            isTemplate: true,
            visible: true,
            menuOnLeftClick: false,
            menuItems: [MenuItemSpec(id: 200, parentId: 0, kind: .action, label: "Open", enabled: true)]
        ))
        XCTAssertTrue(host.hasTrayIconForTesting(trayId: 7))
        XCTAssertTrue(host.performTrayClickForTesting(trayId: 7, trigger: .leftClick))
        XCTAssertEqual(captured.records.count, 4)
        XCTAssertEqual(captured.records[3].eventId, DesktopMenuDirectConstants.eventTrayActivated)

        try host.updateTrayIcon(surface: zeroSurface, patch: TrayIconPatch(
            trayId: 7, title: "99", tooltip: nil, visible: false
        ))
        XCTAssertNil(try host.getTrayAnchorRect(surface: zeroSurface, trayId: 7))

        try host.removeTrayIcon(surface: zeroSurface, trayId: 7)
        XCTAssertFalse(host.hasTrayIconForTesting(trayId: 7))
        #endif
    }

    func testDesktopMenuBridgeRegistersAndUnregistersEvenAfterSessionDeinit() throws {
        PackMockRuntime.shared.reset()
        let bridge = NvDesktopMenuBridge(applyToNSApp: false)
        do {
            let session = try NvRuntimeSession(api: PackMockRuntime.api)
            XCTAssertEqual(bridge.register(with: session), 0)
            XCTAssertEqual(bridge.registration.opsPointer.pointee.interface_id, DesktopMenuDirectConstants.serviceId)
            XCTAssertEqual(bridge.registration.opsPointer.pointee.schema_hash, DesktopMenuDirectConstants.schemaHash)
            XCTAssertEqual(Int(bridge.registration.opsPointer.pointee.struct_size), MemoryLayout<NvModDesktopMenuHostOps>.stride)
        }
        // Session is now deallocated; unregister() must still invoke PackMockRuntime's unregister callback (P1-8).
        bridge.unregister()
        XCTAssertEqual(PackMockRuntime.shared.unregisteredInterfaces.filter { $0 == DesktopMenuDirectConstants.serviceId }.count, 1)
    }

    func testDirectOsModulesRegistersDesktopMenuAlongsideOtherLeaves() throws {
        PackMockRuntime.shared.reset()
        let session = try NvRuntimeSession(api: PackMockRuntime.api)
        let modules = NvDirectOsModules(applyMenuToNSApp: false)
        XCTAssertEqual(modules.registerAll(on: session), 0)
        XCTAssertTrue(PackMockRuntime.shared.registeredInterfaces.contains(DesktopMenuDirectConstants.serviceId))
        modules.unregisterAll()
        XCTAssertTrue(PackMockRuntime.shared.unregisteredInterfaces.contains(DesktopMenuDirectConstants.serviceId))
    }
}
