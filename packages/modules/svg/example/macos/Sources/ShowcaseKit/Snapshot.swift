import CNvAbi
import Foundation
import NativeViewHost

/// Immutable published frame snapshot owning all raw scene slabs, `SceneFactsTable`,
/// and pinned SVG picture buffers until every overlapping `scene_acquire` borrow releases.
internal final class PublishedSvgSnapshot {
    let frameId: UInt64
    let view: NvSceneView
    private let facts: SceneFactsTable<NvSceneFact>
    private let buffers: [UnsafeMutableRawPointer]
    private let resources: [UInt32: (kind: UInt64, ptr: UnsafePointer<UInt8>?, len: Int)]

    init(
        frameId: UInt64,
        rows: [NvNodeRow],
        rects: [NvLayoutRect],
        children: [UInt32],
        tables: [SvgSceneState.TableBuffer],
        dirtyResources: [UInt32],
        isRtl: Bool,
        resourceEntries: [UInt32: (kind: UInt64, bytes: [UInt8])]
    ) {
        var pinned: [UnsafeMutableRawPointer] = []
        func pin<T>(_ values: [T]) -> UnsafePointer<T>? {
            guard !values.isEmpty else { return nil }
            let p = UnsafeMutablePointer<T>.allocate(capacity: values.count)
            p.initialize(from: values, count: values.count)
            pinned.append(UnsafeMutableRawPointer(p))
            return UnsafePointer(p)
        }

        let pageLen = Int(nvRowIndexPageLen)
        let tableViews: [NvTableView] = tables.map { t in
            var dir: [UInt32] = []
            var pages: [UInt32] = []
            if t.sparse {
                dir = [UInt32](repeating: .max, count: (rows.count + pageLen - 1) / pageLen)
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
                key_lo: t.key.lo,
                key_hi: t.key.hi,
                slot: t.slot,
                words: UInt32(t.words),
                row_count: UInt32(t.rows.count / t.words),
                dirty_count: 0,
                detached_count: 0,
                row_index_dir_len: UInt32(dir.count),
                row_index_page_count: UInt32(pages.count / pageLen),
                _pad0: 0,
                rows: pin(t.rows),
                owners: pin(t.owners),
                dirty_owners: nil,
                detached_owners: nil,
                row_index_dir: pin(dir),
                row_index_pages: pin(pages)
            )
        }

        let facts = SceneFactsTable<NvSceneFact>(nodeCapacity: rows.count) {
            NvSceneFact(fact_id: $0, stride: $1, count: $2, data: $3)
        }
        let dirByte: UInt8 = isRtl ? UInt8(nvLayoutDirRtl) : 0
        for i in 0 ..< rows.count {
            facts.layoutDirection[i] = dirByte
        }

        var pinnedResources: [UInt32: (kind: UInt64, ptr: UnsafePointer<UInt8>?, len: Int)] = [:]
        pinnedResources.reserveCapacity(resourceEntries.count)
        for (id, entry) in resourceEntries {
            pinnedResources[id] = (entry.kind, pin(entry.bytes), entry.bytes.count)
        }

        self.frameId = frameId
        self.facts = facts
        self.resources = pinnedResources
        self.view = NvSceneView(
            schema_hash: NV_RUNTIME_SCHEMA_HASH,
            frame_id: frameId,
            node_capacity: UInt32(rows.count),
            dirty_count: 0,
            removed_count: 0,
            text_slab_len: 0,
            children_slab_len: UInt32(children.count),
            table_count: UInt32(tableViews.count),
            scroll_count: 0,
            scene_epoch: 1,
            dirty_resource_count: UInt32(dirtyResources.count),
            moved_count: 0,
            paragraph_count: 0,
            paragraph_run_count: 0,
            paragraph_text_len: 0,
            overlay_count: 0,
            text_slab_epoch: 0,
            paragraph_epoch: 0,
            rows: pin(rows),
            rects: pin(rects),
            text_slab: nil,
            children_slab: pin(children),
            dirty_indices: nil,
            removed_ids: nil,
            tables: pin(tableViews),
            scroll_offsets: nil,
            dirty_resources: pin(dirtyResources),
            moved_indices: nil,
            node_to_paragraph: nil,
            paragraphs: nil,
            paragraph_runs: nil,
            paragraph_text: nil,
            overlays: nil,
            facts: UnsafePointer(facts.entries.baseAddress),
            fact_count: facts.count
        )
        self.buffers = pinned
    }

    deinit {
        for ptr in buffers {
            ptr.deallocate()
        }
    }

    func resourcePayload(id: UInt32) -> (kind: UInt64, bytes: UnsafePointer<UInt8>?, len: Int)? {
        guard let res = resources[id] else { return nil }
        return (res.kind, res.ptr, res.len)
    }
}
