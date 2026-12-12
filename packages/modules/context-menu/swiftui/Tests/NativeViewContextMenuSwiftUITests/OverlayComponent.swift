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
