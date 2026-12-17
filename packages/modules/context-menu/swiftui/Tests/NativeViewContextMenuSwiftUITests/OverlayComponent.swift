import Foundation
import NativeViewContextMenuApple
import NativeViewContextMenuSwiftUI
import NativeViewHost
import NativeViewSwiftUI
import SwiftUI
import XCTest

final class ContextMenuSwiftUIOverlayTests: XCTestCase {
    func testOverlayComponentRegistrationAndDescriptor() {
        let comp = NvContextMenuOverlayComponent()
        XCTAssertEqual(comp.tableKey, NvContextMenuTables.ContextMenu.key)
        XCTAssertTrue(comp.mountsNativeOverlays)
        XCTAssertFalse(comp.rendersChildrenInOverlay)

        let model = NvContextMenuModel(
            spec: NvContextMenuSpec(
                title: "Options",
                items: [
                    .action(id: 1, title: "Copy", subtitle: nil, icon: "doc.on.doc", attributes: [], state: .off),
                    .action(id: 2, title: "Delete", subtitle: nil, icon: "trash", attributes: [.destructive], state: .off),
                ]
            )
        )
        let desc = NvContextMenuDescriptor(
            id: NodeId(raw: 5),
            frame: CGRect(x: 0, y: 0, width: 120, height: 44),
            visibleClip: nil,
            model: model,
            coreDisabled: false
        )
        XCTAssertFalse(desc.isDisabled)
        XCTAssertEqual(desc.model.resolvedItems().count, 2)
    }
}

#if os(macOS)
import AppKit
import NativeViewSwiftUITestSupport
@testable import NativeViewContextMenuSwiftUI

@MainActor
final class ContextMenuAppKitTargetTests: XCTestCase {
    private let scene = NvSwiftUISceneDouble.shared

    override func setUp() {
        super.setUp()
        NvSwiftUISceneDouble.shared.reset()
    }

    private func descriptor(_ deferred: NvContextMenuDeferred = NvContextMenuDeferred(), disabled: Bool = false) -> NvContextMenuDescriptor {
        NvContextMenuDescriptor(
            id: NodeId(raw: 7),
            frame: CGRect(x: 40, y: 30, width: 200, height: 80),
            visibleClip: nil,
            model: NvContextMenuModel(
                spec: NvContextMenuSpec(title: "Card", items: [
                    .action(id: 1, title: "Pin", subtitle: nil, icon: "pin", attributes: [], state: .on),
                    .separator,
                    .deferred(deferredId: 9),
                    .action(id: 2, title: "Delete", subtitle: nil, icon: nil, attributes: [.destructive], state: .off),
                ]),
                deferred: deferred, disabled: disabled),
            coreDisabled: false)
    }

    private func mouse(_ type: NSEvent.EventType, at p: NSPoint, in view: NSView, flags: NSEvent.ModifierFlags = []) -> NSEvent {
        NSEvent.mouseEvent(
            with: type, location: view.convert(p, to: nil), modifierFlags: flags, timestamp: 1,
            windowNumber: view.window?.windowNumber ?? 0, context: nil, eventNumber: 0, clickCount: 1, pressure: 1)!
    }

    private func tableEvents() -> [(UInt32, UInt32)] {
        scene.dispatchedRecords.flatMap { $0 }
            .filter { $0.table == NvContextMenuTables.ContextMenu.key }
            .map { ($0.event, $0.p0) }
    }

    func testPrimaryPressesReachTheSceneAndASecondaryClickOpensTheNativeMenuWithItsLifecycle() throws {
        let controller = try scene.makeController()
        let view = NvContextMenuTargetView(descriptor: descriptor(), controller: controller, origin: CGPoint(x: 40, y: 30))
        view.frame = NSRect(x: 0, y: 0, width: 200, height: 80)
        let window = NSWindow(contentRect: view.frame, styleMask: .borderless, backing: .buffered, defer: true)
        window.contentView = NSView(frame: view.frame)
        window.contentView?.addSubview(view)

        // A primary click inside the target is the scene's (not swallowed), at surface coordinates.
        view.mouseDown(with: mouse(.leftMouseDown, at: NSPoint(x: 10, y: 70), in: view))
        view.mouseUp(with: mouse(.leftMouseUp, at: NSPoint(x: 10, y: 70), in: view))
        let raw = scene.dispatchedRecords.flatMap { $0 }.map(\.event)
        XCTAssertEqual(raw.filter { $0 == InteractionEventId.pointerDown.rawValue }.count, 1)
        XCTAssertEqual(raw.filter { $0 == InteractionEventId.pointerUp.rawValue }.count, 1)
        XCTAssertTrue(tableEvents().isEmpty, "a primary click opens no menu")

        // Right click: the OS menu, built from the spec, and no scene pointer-down.
        scene.dispatchedRecords.removeAll()
        let menu = try XCTUnwrap(view.sceneContextMenu(for: mouse(.rightMouseDown, at: NSPoint(x: 10, y: 10), in: view)))
        XCTAssertEqual(menu.items.map(\.title), ["Card", "Pin", "", "Loading\u{2026}", "Delete"])
        XCTAssertEqual(menu.items[1].state, .on)
        XCTAssertFalse(menu.items[3].isEnabled, "deferred placeholder")
        XCTAssertEqual(tableEvents().map(\.0), [NvContextMenuTables.ContextMenu.Event.deferredRequest.rawValue])
        XCTAssertEqual(tableEvents().first?.1, 9)

        // Lifecycle and actions through the menu delegate.
        scene.dispatchedRecords.removeAll()
        view.menuWillOpen(menu)
        // Rust resolves the deferred element while the menu is open: the placeholder is replaced live.
        let resolved = descriptor(NvContextMenuDeferred(revision: 1, entries: [
            9: [.action(id: 3, title: "Share", subtitle: nil, icon: nil, attributes: [], state: .off)],
        ]))
        view.update(resolved, controller: controller, origin: CGPoint(x: 40, y: 30))
        XCTAssertEqual(menu.items.map(\.title), ["Card", "Pin", "", "Share", "Delete"])
        let share = menu.items[3]
        _ = (share.target as? NSObject)?.perform(share.action, with: share)
        view.menuDidClose(menu)
        typealias E = NvContextMenuTables.ContextMenu.Event
        XCTAssertEqual(tableEvents().map(\.0), [E.willOpen, .didOpen, .action, .willClose, .didClose].map(\.rawValue))
        XCTAssertEqual(tableEvents()[2].1, 3)

        // Control-click opens the menu too; a disabled target falls through to the scene.
        view.update(descriptor(disabled: true), controller: controller, origin: CGPoint(x: 40, y: 30))
        XCTAssertNil(view.sceneContextMenu(for: mouse(.rightMouseDown, at: NSPoint(x: 10, y: 10), in: view)))
    }
}
#endif
