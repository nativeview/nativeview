import CNvAbi
import CoreGraphics
import Foundation
import NativeViewHost
import NativeViewHostAbi
@testable import NativeViewWatchOS
import XCTest

final class NvZoomTransitionTests: XCTestCase {
    override func setUp() {
        super.setUp()
        MockRuntime.shared.reset()
    }

    func testExtractsVisibleSourcesAndFiltersHiddenAndCrossPlatform() throws {
        var b = SceneBuilder()
        let root = b.node(rect: CGRect(x: 0, y: 0, width: 390, height: 844))
        let thumb = b.node(parent: root, rect: CGRect(x: 16, y: 80, width: 120, height: 120))
        let hidden = b.node(parent: root, rect: CGRect(x: 16, y: 220, width: 120, height: 120))
        let optOut = b.node(parent: root, rect: CGRect(x: 160, y: 80, width: 120, height: 120))
        let dest = b.node(parent: root, rect: CGRect(x: 0, y: 0, width: 390, height: 844))
        let destChildHero = b.node(parent: dest, rect: CGRect(x: 0, y: 0, width: 390, height: 300))

        b.setChildren(root, [thumb, hidden, optOut, dest])
        b.setChildren(dest, [destChildHero])
        b.boxKind(hidden, UInt32(NV_BOX_KIND_NONE))

        let photoTag = b.str("photo-1")
        let hiddenTag = b.str("hidden-photo")
        let optOutTag = b.str("opt-out")

        b.sparse(NvTables.SharedTransition.key, words: NvTables.SharedTransition.words, defaults: NvTables.SharedTransition.defaults, thumb) {
            SceneBuilder.put(&$0, NvTables.SharedTransition.tag, photoTag)
            SceneBuilder.put(&$0, NvTables.SharedTransition.mode, NvHeroTransitionMode.native.rawValue)
            SceneBuilder.put(&$0, NvTables.SharedTransition.role, NvSharedTransitionRole.element.rawValue)
        }
        b.sparse(NvTables.SharedTransition.key, words: NvTables.SharedTransition.words, defaults: NvTables.SharedTransition.defaults, hidden) {
            SceneBuilder.put(&$0, NvTables.SharedTransition.tag, hiddenTag)
            SceneBuilder.put(&$0, NvTables.SharedTransition.mode, NvHeroTransitionMode.native.rawValue)
            SceneBuilder.put(&$0, NvTables.SharedTransition.role, NvSharedTransitionRole.element.rawValue)
        }
        b.sparse(NvTables.SharedTransition.key, words: NvTables.SharedTransition.words, defaults: NvTables.SharedTransition.defaults, optOut) {
            SceneBuilder.put(&$0, NvTables.SharedTransition.tag, optOutTag)
            SceneBuilder.put(&$0, NvTables.SharedTransition.mode, NvHeroTransitionMode.crossPlatform.rawValue)
            SceneBuilder.put(&$0, NvTables.SharedTransition.role, NvSharedTransitionRole.element.rawValue)
        }
        b.sparse(NvTables.SharedTransition.key, words: NvTables.SharedTransition.words, defaults: NvTables.SharedTransition.defaults, dest) {
            SceneBuilder.put(&$0, NvTables.SharedTransition.tag, photoTag)
            SceneBuilder.put(&$0, NvTables.SharedTransition.mode, NvHeroTransitionMode.native.rawValue)
            SceneBuilder.put(&$0, NvTables.SharedTransition.role, NvSharedTransitionRole.zoomDestination.rawValue)
        }
        b.sparse(NvTables.SharedTransition.key, words: NvTables.SharedTransition.words, defaults: NvTables.SharedTransition.defaults, destChildHero) {
            SceneBuilder.put(&$0, NvTables.SharedTransition.tag, photoTag)
            SceneBuilder.put(&$0, NvTables.SharedTransition.mode, NvHeroTransitionMode.native.rawValue)
            SceneBuilder.put(&$0, NvTables.SharedTransition.role, NvSharedTransitionRole.element.rawValue)
        }

        MockRuntime.shared.scene = b
        let controller = try NvSurfaceController(
            surfaceId: 33, getInterface: nil, runtimeApi: MockRuntime.api, textMeasurer: nil
        )
        controller.store.sync()
        let layered = controller.store.layeredSceneOverlays()

        // Only the visible non-descendant native source `thumb` appears.
        XCTAssertEqual(layered.zoomSources.count, 1)
        XCTAssertEqual(layered.zoomSources.first?.id, thumb)
        XCTAssertEqual(layered.zoomSources.first?.tag, "photo-1")
        XCTAssertEqual(layered.zoomSources.first?.frame, CGRect(x: 16, y: 80, width: 120, height: 120))

        // On macOS / iOS < 18, `NvZoomTransitionSupport.isAvailable` is false so destination stays inline.
        if NvZoomTransitionSupport.isAvailable {
            XCTAssertEqual(layered.zoomDestination?.id, dest)
            XCTAssertEqual(layered.zoomDestination?.tag, "photo-1")
            XCTAssertEqual(layered.zoomDestination?.preventDismiss, false)
            XCTAssertEqual(layered.zoomDestinationIds, [dest])
        } else {
            XCTAssertNil(layered.zoomDestination)
            XCTAssertTrue(layered.zoomDestinationIds.isEmpty)
        }
    }

    func testZoomDismissCoordinatorBlocksRestoresAndIgnoresProgrammaticReplacement() {
        let destId = NodeId(raw: 42)
        let otherId = NodeId(raw: 99)
        let unguarded = NvZoomDestinationItem(
            id: destId, tag: "photo-1", frame: CGRect(x: 0, y: 0, width: 390, height: 844),
            preventDismiss: false, overlays: [], selectableTexts: [], accessibilityLayer: []
        )
        let guarded = NvZoomDestinationItem(
            id: destId, tag: "photo-1", frame: CGRect(x: 0, y: 0, width: 390, height: 844),
            preventDismiss: true, overlays: [], selectableTexts: [], accessibilityLayer: []
        )
        let other = NvZoomDestinationItem(
            id: otherId, tag: "photo-2", frame: CGRect(x: 0, y: 0, width: 390, height: 844),
            preventDismiss: false, overlays: [], selectableTexts: [], accessibilityLayer: []
        )

        var coord = NvZoomDismissCoordinator()
        coord.sync(unguarded)
        XCTAssertEqual(coord.presented?.item, unguarded)

        // Leave guard turns on dynamically: presented item updates in place with same generation.
        let initialGen = coord.presented?.generation
        coord.sync(guarded)
        XCTAssertEqual(coord.presented?.item.preventDismiss, true)
        XCTAssertEqual(coord.presented?.generation, initialGen)

        // Raced OS dismiss while guard holds: SwiftUI clears `$presented` before calling onDismiss.
        coord.presented = nil
        let dismissedId = coord.beginOsDismiss()
        XCTAssertEqual(dismissedId, destId)
        let restored = coord.finishOsDismiss(dismissedId: destId, liveDestination: guarded, isPaired: true)
        XCTAssertEqual(restored, guarded)
        XCTAssertNil(coord.dismissedByOsId)
        XCTAssertNil(coord.presented)
        coord.sync(guarded)
        XCTAssertEqual(coord.presented?.item, guarded)

        // Leave guard clears: interactive dismiss succeeds even in paired async mode where live
        // destination hasn't unmounted yet (unguarded live node must latch dismissedByOsId).
        coord.sync(unguarded)
        coord.presented = nil
        XCTAssertEqual(coord.beginOsDismiss(), destId)
        let afterClear = coord.finishOsDismiss(dismissedId: destId, liveDestination: unguarded, isPaired: true)
        XCTAssertNil(afterClear)
        XCTAssertEqual(coord.dismissedByOsId, destId)
        XCTAssertNil(coord.presented)

        // Duplicate sync for same unguarded id stays dismissed until route unmounts.
        coord.sync(unguarded)
        XCTAssertNil(coord.presented)

        // If guard turns back on while node is still live, coordinator clears latch and re-presents.
        coord.sync(guarded)
        XCTAssertEqual(coord.presented?.item, guarded)
        XCTAssertNil(coord.dismissedByOsId)

        // Programmatic replacement (destA -> destB) suppresses spurious onDismiss for destA while destB is presented.
        coord.sync(other)
        XCTAssertEqual(coord.presented?.item, other)
        XCTAssertNil(coord.beginOsDismiss())

        // Rust-driven unmount suppresses spurious onDismiss for destB.
        coord.sync(nil)
        XCTAssertNil(coord.presented)
        XCTAssertNil(coord.beginOsDismiss())
        XCTAssertNil(coord.dismissedByOsId)

        // Programmatic dismiss of destA -> immediate reopen of destA before stale onDismiss ->
        // subsequent genuine user swipe-to-dismiss on the reopened destA MUST fire GoBack!
        coord.sync(unguarded)
        let firstGen = coord.presented?.generation
        coord.sync(nil)
        coord.sync(unguarded)
        XCTAssertNotEqual(coord.presented?.generation, firstGen)
        XCTAssertNil(coord.beginOsDismiss(), "stale onDismiss while reopened cover is active must be ignored")
        coord.presented = nil
        XCTAssertEqual(coord.beginOsDismiss(), destId, "genuine user swipe on reopened destA must fire GoBack")
    }
}
