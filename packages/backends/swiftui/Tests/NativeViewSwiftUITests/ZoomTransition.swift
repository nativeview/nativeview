import CNvAbi
import CoreGraphics
import Foundation
import NativeViewHost
import NativeViewHostAbi
@testable import NativeViewSwiftUI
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
            XCTAssertEqual(layered.zoomDestinationIds, [dest])
        } else {
            XCTAssertNil(layered.zoomDestination)
            XCTAssertTrue(layered.zoomDestinationIds.isEmpty)
        }
    }
}
