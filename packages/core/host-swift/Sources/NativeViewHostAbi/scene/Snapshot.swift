import CNvAbi
import Foundation
import NativeViewHost

/// One immutable published frame of a `SceneWriter`: owns the pinned copies of every slab, table,
/// row index, resource payload and the fact table its `view` points into, until the last reference
/// (the published slot or a live `scene_acquire` borrow) drops.
public final class PublishedScene: @unchecked Sendable {
    public let view: NvSceneView
    public var frameId: UInt64 { view.frame_id }
    private let facts: SceneFactsTable<NvSceneFact>
    private let resources: [UInt32: (kind: UInt64, slice: NvBufferSlice)]
    private let pinned: [UnsafeMutableRawPointer]

    init(_ w: SceneWriter) {
        var pinned: [UnsafeMutableRawPointer] = []
        func pin<T>(_ values: [T]) -> UnsafePointer<T>? {
            guard !values.isEmpty else { return nil }
            let p = UnsafeMutablePointer<T>.allocate(capacity: values.count)
            p.initialize(from: values, count: values.count)
            pinned.append(UnsafeMutableRawPointer(p))
            return UnsafePointer(p)
        }

        let pageLen = Int(nvRowIndexPageLen)
        let nodeCount = w.rows.count
        let tableViews = w.tables.map { t in
            // The store's paged node index -> `row + 1` over sparse owners.
            var dir: [UInt32] = []
            var pages: [UInt32] = []
            if t.sparse {
                dir = [UInt32](repeating: .max, count: (nodeCount + pageLen - 1) / pageLen)
                for (r, owner) in t.owners.enumerated() {
                    let idx = NodeId(raw: owner).index
                    if dir[idx / pageLen] == .max {
                        dir[idx / pageLen] = UInt32(pages.count / pageLen)
                        pages.append(contentsOf: repeatElement(0, count: pageLen))
                    }
                    pages[Int(dir[idx / pageLen]) * pageLen + idx % pageLen] = UInt32(r + 1)
                }
            }
            return NvTableView(
                key_lo: t.key.lo, key_hi: t.key.hi, slot: t.slot, words: UInt32(t.words),
                row_count: UInt32(t.rows.count / t.words), dirty_count: 0, detached_count: 0,
                row_index_dir_len: UInt32(dir.count), row_index_page_count: UInt32(pages.count / pageLen), _pad0: 0,
                rows: pin(t.rows), owners: pin(t.owners), dirty_owners: nil, detached_owners: nil,
                row_index_dir: pin(dir), row_index_pages: pin(pages)
            )
        }

        let facts = SceneFactsTable(nodeCapacity: nodeCount) {
            NvSceneFact(fact_id: $0, stride: $1, count: $2, data: $3)
        }
        for (slot, kind) in w.boxKinds where slot < nodeCount { facts.boxKinds[slot] = kind }
        for (slot, dir) in w.layoutDirections where slot < nodeCount { facts.layoutDirection[slot] = dir }
        for id in w.focusable {
            let idx = NodeId(raw: id).index
            if idx < nodeCount { facts.focusable[idx] = 1 }
        }

        var resources: [UInt32: (kind: UInt64, slice: NvBufferSlice)] = [:]
        for (id, res) in w.resources {
            resources[id] = (res.kind, NvBufferSlice(ptr: pin(res.bytes), len: res.bytes.count))
        }

        // Field by field from the zero view: what a writer leaves empty (paragraphs, compositor
        // animations, ...) stays zero / nil as the ABI grows.
        var v = NvSceneView()
        v.schema_hash = NV_RUNTIME_SCHEMA_HASH
        v.frame_id = w.frameId
        v.node_capacity = UInt32(nodeCount)
        v.text_slab_len = UInt32(w.textSlab.count)
        v.children_slab_len = UInt32(w.children.count)
        v.table_count = UInt32(tableViews.count)
        v.scene_epoch = w.sceneEpoch
        v.dirty_resource_count = UInt32(w.dirtyResources.count)
        v.rows = pin(w.rows)
        v.rects = pin(w.rects)
        v.text_slab = pin(w.textSlab)
        v.children_slab = pin(w.children)
        v.tables = pin(tableViews)
        v.dirty_resources = pin(w.dirtyResources)
        v.facts = UnsafePointer(facts.entries.baseAddress)
        v.fact_count = facts.count
        self.view = v
        self.facts = facts
        self.resources = resources
        self.pinned = pinned
    }

    deinit {
        for p in pinned { p.deallocate() }
    }

    /// Resource `id`'s payload pinned in this frame.
    public func resource(_ id: UInt32) -> (kind: UInt64, slice: NvBufferSlice)? {
        resources[id]
    }
}
