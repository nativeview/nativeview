import CNvAbi
import Foundation
import NativeViewHost

/// Immutable published `NvSceneView` snapshot owning all pinned slab allocations and
/// `SceneFactsTable` storage until every overlapping `scene_acquire` borrow releases.
internal final class PublishedBlurSnapshot: @unchecked Sendable {
    let view: NvSceneView
    let frameId: UInt64
    private let facts: SceneFactsTable<NvSceneFact>
    private let pinned: [UnsafeMutableRawPointer]

    init(
        view: NvSceneView,
        frameId: UInt64,
        facts: SceneFactsTable<NvSceneFact>,
        pinned: [UnsafeMutableRawPointer]
    ) {
        self.view = view
        self.frameId = frameId
        self.facts = facts
        self.pinned = pinned
    }

    deinit {
        for ptr in pinned { ptr.deallocate() }
    }
}
