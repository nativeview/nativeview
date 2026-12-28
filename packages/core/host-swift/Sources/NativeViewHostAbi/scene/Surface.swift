import CNvAbi
import Foundation
import NativeViewHost

/// A `SceneWriter` served as one runtime surface through `SceneRuntime.api`: `scene_acquire`
/// publishes the written scene when its frame changed and lends the frame to the calling thread
/// until its `scene_release`; `resource_payload` reads the calling thread's innermost borrowed frame.
/// A frame lives while it is the published one or any borrow holds it, so a writer may rebuild
/// while a reader still walks an older frame.
///
/// Subclasses write the scene inside `withLock` (the runtime callbacks take the same lock) and
/// override `dispatch(_:)` to react to input and `didReleaseScene()` to observe released frames.
open class SceneSurface: SceneWriter, @unchecked Sendable {
    /// Outcome of `resource(_:)`.
    public enum ResourceLookup {
        /// The calling thread holds no `scene_acquire` borrow.
        case notBorrowed
        case notFound
        case found(kind: UInt64, slice: NvBufferSlice)
    }

    private let lock = NSLock()
    private var published: PublishedScene?
    private var borrows: [UInt: [PublishedScene]] = [:]

    override public init() {
        super.init()
    }

    private static var threadKey: UInt { UInt(bitPattern: pthread_self()) }

    /// Runs `body` under the lock the runtime callbacks take.
    public func withLock<R>(_ body: () throws -> R) rethrows -> R {
        lock.lock()
        defer { lock.unlock() }
        return try body()
    }

    /// Whether `scene_acquire` publishes a new frame instead of lending `current`.
    open func needsPublish(_ current: PublishedScene) -> Bool {
        current.frameId != frameId
    }

    /// `scene_acquire`: lends the current frame (publishing it first if needed) to the calling thread.
    public func acquireScene() -> NvSceneView {
        var superseded: PublishedScene?
        lock.lock()
        let scene: PublishedScene
        if let current = published, !needsPublish(current) {
            scene = current
        } else {
            superseded = published
            scene = publish()
            published = scene
        }
        borrows[Self.threadKey, default: []].append(scene)
        lock.unlock()
        // A superseded frame no borrow holds is freed here, outside the lock.
        withExtendedLifetime(superseded) {}
        return scene.view
    }

    /// `scene_release`: ends the calling thread's innermost borrow.
    public func releaseScene() -> Int32 {
        let key = Self.threadKey
        lock.lock()
        guard var stack = borrows.removeValue(forKey: key), let released = stack.popLast() else {
            lock.unlock()
            return Int32(NV_RUNTIME_INVALID_ARG.rawValue)
        }
        if !stack.isEmpty { borrows[key] = stack }
        lock.unlock()
        withExtendedLifetime(released) {}
        didReleaseScene()
        return 0
    }

    /// Called after every successful `scene_release`, outside the lock.
    open func didReleaseScene() {}

    /// Resource `id` of the calling thread's innermost borrowed frame.
    public func resource(_ id: UInt32) -> ResourceLookup {
        lock.lock()
        defer { lock.unlock() }
        guard let scene = borrows[Self.threadKey]?.last else { return .notBorrowed }
        guard let res = scene.resource(id) else { return .notFound }
        return .found(kind: res.kind, slice: res.slice)
    }

    /// Handles one dispatched input batch; returns whether the scene changed.
    open func dispatch(_ events: EventBatchReader) -> Bool { false }

    open func dispatchEx(_ events: EventBatchReader) -> (changed: Bool, disposition: UInt32) {
        let didChange = dispatch(events)
        return (didChange, UInt32(didChange ? NV_INPUT_DISPOSITION_CONSUMED : NV_INPUT_DISPOSITION_PASS_THROUGH))
    }

    /// Live `scene_acquire` borrows across all threads.
    public var activeBorrowCount: Int {
        withLock { borrows.values.reduce(0) { $0 + $1.count } }
    }

    /// Superseded frames still alive because a borrow holds them.
    public var retiredSceneCount: Int {
        withLock {
            var ids = Set<ObjectIdentifier>()
            for stack in borrows.values {
                for scene in stack where scene !== published { ids.insert(ObjectIdentifier(scene)) }
            }
            return ids.count
        }
    }

    /// The frame `scene_acquire` lends next unless the scene changes.
    public var publishedScene: PublishedScene? {
        withLock { published }
    }
}
