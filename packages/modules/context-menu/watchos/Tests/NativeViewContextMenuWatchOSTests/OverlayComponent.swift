import CNvAbi
import Foundation
import NativeViewContextMenuApple
import NativeViewContextMenuWatchOS
import NativeViewHost
import NativeViewWatchOS
import NativeViewWatchOSTestSupport
import SwiftUI
import XCTest

final class ContextMenuSwiftUIOverlayTests: XCTestCase {
    private var d: NvSwiftUISceneDouble { NvSwiftUISceneDouble.shared }

    override func setUp() {
        super.setUp()
        NvSwiftUISceneDouble.shared.reset()
    }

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

    @MainActor
    func testSwiftUIScrubberHoldDragReleaseAndCancel() throws {
        let root = d.addNode(rect: CGRect(x: 0, y: 0, width: 320, height: 400))
        let bar = d.addNode(parent: root, rect: CGRect(x: 40, y: 80, width: 200, height: 44))
        let reactionBtn = d.addNode(parent: bar, rect: CGRect(x: 48, y: 84, width: 40, height: 36))
        let passiveBar = d.addNode(parent: root, rect: CGRect(x: 40, y: 20, width: 200, height: 44))
        let passiveBtn = d.addNode(parent: passiveBar, rect: CGRect(x: 48, y: 24, width: 40, height: 36))
        d.setChildren(root, [bar, passiveBar])
        d.setChildren(bar, [reactionBtn])
        d.setChildren(passiveBar, [passiveBtn])

        d.edit(NvTables.Interaction.key, words: NvTables.Interaction.words, sparse: true, defaults: NvTables.Interaction.defaults, reactionBtn) {
            $0[Int(NvTables.Interaction.eventsWord)] = NvInteractionEventSet.press
        }
        d.edit(NvTables.Interaction.key, words: NvTables.Interaction.words, sparse: true, defaults: NvTables.Interaction.defaults, passiveBtn) {
            $0[Int(NvTables.Interaction.eventsWord)] = NvInteractionEventSet.press
        }

        let controller = try d.makeController(surfaceId: 91, components: NvSwiftUIComponentRegistry(overlays: [NvContextMenuOverlayComponent()]))
        controller.store.sync()

        let accessories = [
            NvContextMenuAccessory(nodeId: bar.raw, location: .preview, edge: .top, alignment: .center, interactive: true),
            NvContextMenuAccessory(nodeId: passiveBar.raw, location: .preview, edge: .top, alignment: .center, interactive: false),
        ]

        let scrubber = NvContextMenuScrubber(controller: controller)
        XCTAssertEqual(scrubber.resolveAccessoryNode(at: CGPoint(x: 64, y: 100), accessories: accessories), reactionBtn.raw)
        XCTAssertEqual(scrubber.resolveAccessoryNode(at: CGPoint(x: 64, y: 40), accessories: accessories), 0, "non-interactive accessory must not resolve")
        XCTAssertEqual(scrubber.resolveAccessoryNode(at: CGPoint(x: 10, y: 10), accessories: accessories), 0)

        d.dispatchedBatches.removeAll()
        _ = scrubber.begin(at: CGPoint(x: 100, y: 200))
        XCTAssertTrue(scrubber.active)
        _ = scrubber.update(at: CGPoint(x: 64, y: 100), accessories: accessories)
        _ = scrubber.end(at: CGPoint(x: 64, y: 100), accessories: accessories)
        XCTAssertFalse(scrubber.active)

        let scrubEvents = d.dispatchedBatches.flatMap { $0 }.map(\.record).filter { $0.flags.contains(.scrub) }
        XCTAssertEqual(scrubEvents.count, 3)
        XCTAssertEqual(scrubEvents[0].event, InteractionEventId.pointerDown.rawValue)
        XCTAssertEqual(scrubEvents[0].node, 0)
        XCTAssertEqual(scrubEvents[1].event, InteractionEventId.pointerMove.rawValue)
        XCTAssertEqual(scrubEvents[1].node, reactionBtn.raw)
        XCTAssertEqual(scrubEvents[2].event, InteractionEventId.pointerUp.rawValue)
        XCTAssertEqual(scrubEvents[2].node, reactionBtn.raw)

        // Cancel emits POINTER_CANCEL with node=0 and clears active state.
        d.dispatchedBatches.removeAll()
        _ = scrubber.begin(at: CGPoint(x: 100, y: 200))
        _ = scrubber.cancel()
        XCTAssertFalse(scrubber.active)
        let cancelEvents = d.dispatchedBatches.flatMap { $0 }.map(\.record).filter { $0.flags.contains(.scrub) }
        XCTAssertEqual(cancelEvents.map(\.event), [InteractionEventId.pointerDown.rawValue, InteractionEventId.pointerCancel.rawValue])
        XCTAssertEqual(cancelEvents.last?.node, 0)
    }

    @MainActor
    func testSwiftUIScrubberSkipsDisplayNoneAndDisabledSubtrees() throws {
        let root = d.addNode(rect: CGRect(x: 0, y: 0, width: 320, height: 400))
        let bar = d.addNode(parent: root, rect: CGRect(x: 40, y: 100, width: 200, height: 44))
        let visibleBtn = d.addNode(parent: bar, rect: CGRect(x: 48, y: 104, width: 40, height: 36))
        let hiddenBtn = d.addNode(parent: bar, rect: CGRect(x: 100, y: 104, width: 40, height: 36))
        d.setChildren(root, [bar])
        d.setChildren(bar, [visibleBtn, hiddenBtn])

        d.edit(NvTables.Interaction.key, words: NvTables.Interaction.words, sparse: true, defaults: NvTables.Interaction.defaults, visibleBtn) {
            $0[Int(NvTables.Interaction.eventsWord)] = NvInteractionEventSet.press
        }
        d.edit(NvTables.Interaction.key, words: NvTables.Interaction.words, sparse: true, defaults: NvTables.Interaction.defaults, hiddenBtn) {
            $0[Int(NvTables.Interaction.eventsWord)] = NvInteractionEventSet.press
        }
        d.boxKinds[Int(hiddenBtn.index)] = UInt8(nvBoxKindNone)

        let controller = try d.makeController(surfaceId: 92, components: NvSwiftUIComponentRegistry(overlays: [NvContextMenuOverlayComponent()]))
        controller.store.sync()

        let accessories = [
            NvContextMenuAccessory(nodeId: bar.raw, location: .preview, edge: .top, alignment: .center, interactive: true),
        ]
        let scrubber = NvContextMenuScrubber(controller: controller)
        XCTAssertEqual(scrubber.resolveAccessoryNode(at: CGPoint(x: 64, y: 120), accessories: accessories), visibleBtn.raw)
        XCTAssertEqual(scrubber.resolveAccessoryNode(at: CGPoint(x: 120, y: 120), accessories: accessories), 0, "display:none node must not hit")
    }
}
