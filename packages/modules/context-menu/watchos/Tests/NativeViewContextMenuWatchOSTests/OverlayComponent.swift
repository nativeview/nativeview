import Foundation
import NativeViewContextMenuApple
import NativeViewContextMenuWatchOS
import NativeViewHost
import NativeViewWatchOS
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
                ],
                preview: NvContextMenuPreviewConfig(customNodeId: 9, width: 240, height: 120, borderRadius: 12, commitStyle: .pop),
                accessories: [
                    NvContextMenuAccessory(nodeId: 10, location: .preview, edge: .top, alignment: .center, offsetX: 0, offsetY: -12, interactive: true),
                ]
            ),
            dismissRevision: 3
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
        XCTAssertEqual(desc.dismissRevision, 3)
        XCTAssertEqual(desc.accessories.count, 1)
        XCTAssertEqual(desc.accessories[0].nodeId, 10)
        XCTAssertEqual(desc.preview?.customNodeId, 9)
    }
}
