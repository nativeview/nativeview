import CNvAbi
import CoreGraphics
import Foundation
import NativeViewHost
import NativeViewHostAbi
import XCTest

extension NvSceneFact: SceneFactABI {}

/// A surface that counts dispatched batches and reports a change for every non-empty one.
private final class CountingSurface: SceneSurface, @unchecked Sendable {
    var batches = 0
    var releases = 0

    override func dispatch(_ events: EventBatchReader) -> Bool {
        batches += 1
        return events.count > 0
    }

    override func didReleaseScene() { releases += 1 }

    /// Rebuilds a root with one child of `width` and an `nv.res` payload, as a new frame.
    func rebuild(width: CGFloat, payload: [UInt8]) {
        withLock {
            clearNodes()
            nextFrame()
            let root = addNode(rect: CGRect(x: 0, y: 0, width: 200, height: 100))
            let child = addNode(parent: root, rect: CGRect(x: 0, y: 0, width: width, height: 10))
            setChildren(root, [child])
            resources = [7: (kind: 42, bytes: payload)]
        }
    }
}

final class HostSceneTests: XCTestCase {
    func testPutEncodesEveryOptEncoding() throws {
        var row = [UInt32](repeating: 0, count: 4)
        SceneWriter.put(&row, try FieldSpec(word: 0, shift: 8, bits: 8, kind: .u32), 0x1FF)
        XCTAssertEqual(row[0], 0xFF00, "the value is masked to the field")
        SceneWriter.put(&row, try FieldSpec(word: 1, shift: 0, bits: 8, kind: .u32, opt: .plusOne), 4)
        XCTAssertEqual(row[1], 5)
        SceneWriter.put(&row, try FieldSpec(word: 1, shift: 8, bits: 8, kind: .u32, opt: .bit0Present), 3)
        XCTAssertEqual(row[1] >> 8, 0b111)
        SceneWriter.put(&row, try FieldSpec(word: 2, shift: 0, bits: 32, kind: .length, opt: .tagXor), 0b100)
        XCTAssertEqual(row[2], 0b111)
        SceneWriter.put(&row, try FieldSpec(word: 3, shift: 0, bits: 1, kind: .color, opt: .wideBit, valWord: 2), 0xABCD)
        XCTAssertEqual(row[3], 1)
        XCTAssertEqual(row[2], 0xABCD)

        var wide = [UInt32](repeating: 0, count: 2)
        SceneWriter.putI64(&wide, try FieldSpec(word: 0, kind: .i64), -2)
        XCTAssertEqual(wide, [0xFFFF_FFFE, 0xFFFF_FFFF])
    }

    func testEditKeepsOneSparseRowPerOwnerAndZeroFillsDenseRows() throws {
        let w = SceneWriter()
        let a = w.addNode(rect: .zero)
        let b = w.addNode(parent: a, rect: .zero)
        let key = Key64(lo: 1, hi: 2)
        w.edit(key, words: 2, sparse: true, defaults: [9, 9], b, primary: true) { $0[0] = 1 }
        w.edit(key, words: 2, sparse: true, defaults: [9, 9], b) { $0[0] = 2 }
        XCTAssertEqual(w.tables[0].rows, [2, 9], "a second edit replaces the owner's row")
        XCTAssertEqual(w.tables[0].owners, [b.raw])
        XCTAssertEqual(w.rows[b.index].primary_slot, 0)
        XCTAssertEqual(w.rows[b.index].table_set.0, 1)

        w.visual(b) { SceneWriter.put(&$0, NvTables.Visual.opacity, Float(0.5).bitPattern) }
        let visual = w.tables[1]
        XCTAssertFalse(visual.sparse)
        XCTAssertEqual(visual.rows.count, (b.index + 1) * NvTables.Visual.words)
        XCTAssertTrue(visual.rows[0..<(b.index * NvTables.Visual.words)].allSatisfy { $0 == 0 }, "unattached dense rows are zero")
        XCTAssertEqual(w.rows[b.index].table_set.0, 0b11)
    }

    func testPublishLaysOutViewTablesStringsAndFacts() throws {
        let w = SceneWriter()
        let root = w.addNode(rect: CGRect(x: 1, y: 2, width: 3, height: 4))
        let kid = w.addNode(parent: root, rect: .zero)
        w.setChildren(root, [kid])
        let span = w.intern("héllo")
        let key = Key64(lo: 5, hi: 6)
        w.edit(key, words: 2, sparse: true, defaults: [0, 0], kid) { SceneWriter.putStr(&$0, try! FieldSpec(word: 0, kind: .str), span) }
        w.setDisplayNone(kid)
        w.focusable = [root.raw]
        w.resources[3] = (kind: 11, bytes: [1, 2, 3])
        w.dirtyResources = [3]

        let scene = w.publish()
        let v = scene.view
        XCTAssertEqual(v.schema_hash, NV_RUNTIME_SCHEMA_HASH)
        XCTAssertEqual(v.node_capacity, 3)
        XCTAssertEqual(v.rects[1].width, 3)
        XCTAssertEqual(v.children_slab_len, 1)
        XCTAssertEqual(v.children_slab[0], kid.raw)
        XCTAssertEqual(String(decoding: UnsafeBufferPointer(start: v.text_slab, count: Int(v.text_slab_len)), as: UTF8.self), "héllo")
        XCTAssertEqual(v.dirty_resource_count, 1)

        let table = v.tables[0]
        XCTAssertEqual(table.row_count, 1)
        XCTAssertEqual(table.row_index_dir_len, 1)
        XCTAssertEqual(table.row_index_pages[kid.index], 1, "node -> row + 1")
        XCTAssertEqual(table.row_index_pages[root.index], 0)

        let facts = try SceneFacts.resolve(v.facts, count: v.fact_count, nodeCapacity: v.node_capacity) { _ in true }
        XCTAssertEqual(facts.boxKindsAt(UInt32(kid.index)), UInt8(nvBoxKindNone))
        XCTAssertEqual(facts.boxKindsAt(UInt32(root.index)), 0)
        XCTAssertEqual(facts.focusableAt(UInt32(root.index)), 1)

        guard let res = scene.resource(3) else { return XCTFail("resource 3 is pinned") }
        XCTAssertEqual(res.kind, 11)
        XCTAssertEqual(Array(UnsafeBufferPointer(start: res.slice.ptr, count: Int(res.slice.len))), [1, 2, 3])
        XCTAssertNil(scene.resource(4))
    }

    func testBorrowedFrameOutlivesRebuildsAndSupersededFramesAreFreed() {
        let s = CountingSurface()
        s.rebuild(width: 10, payload: [1])
        XCTAssertEqual(s.releaseScene(), Int32(NV_RUNTIME_INVALID_ARG.rawValue), "release without a borrow")
        guard case .notBorrowed = s.resource(7) else { return XCTFail("no borrow yet") }

        let first = s.acquireScene()
        XCTAssertEqual(s.activeBorrowCount, 1)
        weak var intermediate: PublishedScene?
        s.rebuild(width: 20, payload: [2])
        _ = s.acquireScene()
        intermediate = s.publishedScene
        XCTAssertEqual(s.releaseScene(), 0)
        s.rebuild(width: 30, payload: [3])
        _ = s.acquireScene()
        XCTAssertEqual(s.releaseScene(), 0)
        XCTAssertEqual(s.activeBorrowCount, 1)
        XCTAssertNil(intermediate, "a superseded frame no borrow holds is freed")
        XCTAssertEqual(s.retiredSceneCount, 1, "the first frame stays alive for its borrow")
        XCTAssertEqual(first.rects[2].width, 10)
        guard case let .found(kind, slice) = s.resource(7) else { return XCTFail("borrowed resource") }
        XCTAssertEqual(kind, 42)
        XCTAssertEqual(slice.ptr?.pointee, 1, "the borrow reads its own frame's payload")
        guard case .notFound = s.resource(8) else { return XCTFail("unknown id") }

        XCTAssertEqual(s.releaseScene(), 0)
        XCTAssertEqual(s.activeBorrowCount, 0)
        XCTAssertEqual(s.retiredSceneCount, 0)
        XCTAssertEqual(s.releases, 3)
        XCTAssertEqual(s.acquireScene().rects[2].width, 30, "the next acquire lends the latest frame")
        XCTAssertEqual(s.releaseScene(), 0)
    }

    func testBorrowsArePerThread() {
        let s = CountingSurface()
        s.rebuild(width: 10, payload: [1])
        _ = s.acquireScene()
        let other = DispatchSemaphore(value: 0)
        nonisolated(unsafe) var otherSaw: UInt8 = 0
        nonisolated(unsafe) var otherRelease: Int32 = -1
        s.rebuild(width: 20, payload: [2])
        Thread {
            _ = s.acquireScene()
            if case let .found(_, slice) = s.resource(7) { otherSaw = slice.ptr?.pointee ?? 0 }
            otherRelease = s.releaseScene()
            other.signal()
        }.start()
        other.wait()
        XCTAssertEqual(otherSaw, 2, "the other thread borrows the frame current when it acquired")
        XCTAssertEqual(otherRelease, 0)
        guard case let .found(_, slice) = s.resource(7) else { return XCTFail("still borrowed here") }
        XCTAssertEqual(slice.ptr?.pointee, 1)
        XCTAssertEqual(s.releaseScene(), 0)
    }

    func testRuntimeRoutesSessionsByRefCountedSurfaceId() throws {
        let api = SceneRuntime.api.pointee
        let s = CountingSurface()
        s.rebuild(width: 10, payload: [5])
        let id = SceneRuntime.shared.register(s)
        XCTAssertGreaterThanOrEqual(id, 0x0001_0000, "auto ids stay clear of caller-chosen ones")
        XCTAssertEqual(SceneRuntime.shared.register(s, surfaceId: id), id)

        var cfg = NvRuntimeConfig()
        cfg.surface_id = id
        let handle = try XCTUnwrap(withUnsafePointer(to: &cfg) { api.create($0) })
        XCTAssertEqual(handle, SceneRuntime.handle(surfaceId: id))

        var view = NvSceneView()
        XCTAssertEqual(api.scene_acquire(handle, &view), 0)
        XCTAssertEqual(view.rects[2].width, 10)
        XCTAssertEqual(SceneRuntime.resourcePayloadStatus(surfaceId: id, id: 7), 0)
        XCTAssertEqual(SceneRuntime.resourcePayloadStatus(surfaceId: id, id: 9), Int32(NV_RUNTIME_NOT_FOUND.rawValue))
        XCTAssertEqual(SceneRuntime.resourcePayloadStatus(surfaceId: id, id: 7, withOut: false), Int32(NV_RUNTIME_INVALID_ARG.rawValue))
        XCTAssertEqual(api.scene_release(handle), 0)
        XCTAssertEqual(SceneRuntime.resourcePayloadStatus(surfaceId: id, id: 7), Int32(NV_RUNTIME_INVALID_ARG.rawValue))

        var batch = EventBatchBuilder()
        batch.pushFocus(surface: id, node: 1, timestamp: 0)
        var changed: UInt32 = 9
        var disposition: UInt32 = 0
        batch.withRawBatch { _ = api.dispatch_events_ex(handle, $0, &changed, &disposition) }
        XCTAssertEqual(changed, 1)
        XCTAssertEqual(disposition, UInt32(NV_INPUT_DISPOSITION_CONSUMED))
        EventBatchBuilder().withRawBatch { _ = api.dispatch_events_ex(handle, $0, &changed, &disposition) }
        XCTAssertEqual(changed, 0)
        XCTAssertEqual(disposition, UInt32(NV_INPUT_DISPOSITION_PASS_THROUGH))
        XCTAssertEqual(s.batches, 2)

        api.destroy(handle)
        XCTAssertTrue(SceneRuntime.shared.surface(forId: id) === s, "one of two registrations remains")
        SceneRuntime.shared.unregister(surfaceId: id)
        XCTAssertNil(SceneRuntime.shared.surface(forId: id))
        XCTAssertEqual(api.scene_acquire(handle, &view), Int32(NV_RUNTIME_NOT_FOUND.rawValue))
    }
}
