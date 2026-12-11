import CNvAbi
import CoreGraphics
import Foundation
import NativeViewHost
import NativeViewSwiftUI
import SwiftUI

/// Null app-interface callback for in-memory SwiftUI paint-component tests.
public func nvTestNoAppInterface(_ id: UInt32) -> UnsafeRawPointer? { nil }

/// Little-endian packs `[UInt32]` into `[UInt8]` (for flat resource payloads like chart specs, draw lists, SVG).
public func nvPackU32Words(_ words: [UInt32]) -> [UInt8] {
    var out: [UInt8] = []
    out.reserveCapacity(words.count * 4)
    for w in words {
        withUnsafeBytes(of: w.littleEndian) { out.append(contentsOf: $0) }
    }
    return out
}

/// Appends a length-prefixed, 4-byte-padded UTF-8 string to a `[UInt32]` op word stream.
public func nvEncodeStrWords(_ words: inout [UInt32], _ s: String) {
    let bytes = Array(s.utf8)
    words.append(UInt32(bytes.count))
    var i = 0
    while i < bytes.count {
        let b0 = UInt32(bytes[i])
        let b1 = i + 1 < bytes.count ? UInt32(bytes[i + 1]) : 0
        let b2 = i + 2 < bytes.count ? UInt32(bytes[i + 2]) : 0
        let b3 = i + 3 < bytes.count ? UInt32(bytes[i + 3]) : 0
        words.append(b0 | (b1 << 8) | (b2 << 16) | (b3 << 24))
        i += 4
    }
}

/// Samples a single sRGB premultiplied RGBA8 pixel at `(x, y)` (top-left origin) from `image`.
public func nvPixelAt(_ image: CGImage, x: Int, y: Int) -> (UInt8, UInt8, UInt8, UInt8) {
    var px = [UInt8](repeating: 0, count: 4)
    let ctx = CGContext(
        data: &px, width: 1, height: 1, bitsPerComponent: 8, bytesPerRow: 4,
        space: CGColorSpace(name: CGColorSpace.sRGB)!,
        bitmapInfo: CGImageAlphaInfo.premultipliedLast.rawValue | CGBitmapInfo.byteOrder32Big.rawValue
    )!
    ctx.draw(
        image,
        in: CGRect(
            x: -CGFloat(x), y: -CGFloat(image.height - 1 - y),
            width: CGFloat(image.width), height: CGFloat(image.height)
        )
    )
    return (px[0], px[1], px[2], px[3])
}

/// Counts sRGB RGBA8 pixels inside `rect` (or the entire image when `rect == nil`) matching `predicate`.
public func nvCountPixels(
    _ image: CGImage,
    in rect: CGRect? = nil,
    matching predicate: (UInt8, UInt8, UInt8, UInt8) -> Bool
) -> Int {
    let w = image.width, h = image.height
    var px = [UInt8](repeating: 0, count: w * h * 4)
    let ctx = CGContext(
        data: &px, width: w, height: h, bitsPerComponent: 8, bytesPerRow: w * 4,
        space: CGColorSpace(name: CGColorSpace.sRGB)!,
        bitmapInfo: CGImageAlphaInfo.premultipliedLast.rawValue | CGBitmapInfo.byteOrder32Big.rawValue
    )!
    ctx.draw(image, in: CGRect(x: 0, y: 0, width: w, height: h))
    let minX = rect.map { max(0, Int($0.minX)) } ?? 0
    let maxX = rect.map { min(w, Int($0.maxX)) } ?? w
    let minY = rect.map { max(0, Int($0.minY)) } ?? 0
    let maxY = rect.map { min(h, Int($0.maxY)) } ?? h
    var count = 0
    for y in minY..<maxY {
        for x in minX..<maxX {
            let i = (y * w + x) * 4
            if predicate(px[i], px[i + 1], px[i + 2], px[i + 3]) { count += 1 }
        }
    }
    return count
}

/// Renders `store` via `NvSceneRenderer.draw` into a `CGImage` at `scale` (default `1`).
@MainActor
public func nvRenderScene(_ store: NvSceneStore, width: CGFloat, height: CGFloat, scale: CGFloat = 1) -> CGImage? {
    let view = Canvas { ctx, _ in NvSceneRenderer.draw(store: store, into: &ctx, displayScale: scale) }
        .frame(width: width, height: height)
    let renderer = ImageRenderer(content: view)
    renderer.scale = scale
    return renderer.cgImage
}

/// Shared in-memory `NvRuntimeApi` scene double for SwiftUI paint-component and pack tests.
public final class NvSwiftUISceneDouble: @unchecked Sendable {
    public static let shared = NvSwiftUISceneDouble()
    private static let pageLen = Int(nvRowIndexPageLen)

    public struct Table {
        public let key: Key64, slot: UInt32, words: Int, sparse: Bool
        public var rows: [UInt32] = [], owners: [UInt32] = []
    }

    public var rows: [NvNodeRow] = [NvNodeRow()]
    public var rects: [NvLayoutRect] = [NvLayoutRect()]
    public var children: [UInt32] = []
    public var textSlab: [UInt8] = []
    public var tables: [Table] = []
    public var resources: [UInt32: (kind: UInt64, bytes: [UInt8])] = [:]
    public var boxKinds: [Int: UInt8] = [:]
    public var layoutDirections: [Int: UInt8] = [:]
    public var focusable: Set<UInt32> = []
    public var dirtyResources: [UInt32] = []
    public var frameId: UInt64 = 1
    public var sceneEpoch: UInt32 = 1
    public var dispatchedBatches: [[NativeViewSwiftUI.NvEvent]] = []
    public var dispatchedRecords: [[EventRecord]] = []
    public var onDispatchEvents: (([NativeViewSwiftUI.NvEvent]) -> Void)?

    private var pinned: [UnsafeMutableRawPointer] = []
    private var tableViews: [NvTableView] = []
    private var facts = SceneFactsTable<NvSceneFact>(nodeCapacity: 0) {
        NvSceneFact(fact_id: $0, stride: $1, count: $2, data: $3)
    }

    public init() {}

    public func reset() {
        for p in pinned { p.deallocate() }
        pinned.removeAll()
        rows = [NvNodeRow()]
        rects = [NvLayoutRect()]
        children = []
        textSlab = []
        tables = []
        resources = [:]
        boxKinds = [:]
        layoutDirections = [:]
        focusable = []
        dirtyResources = []
        frameId = 1
        sceneEpoch = 1
        dispatchedBatches = []
        dispatchedRecords = []
        onDispatchEvents = nil
    }

    public func intern(_ s: String) -> (off: UInt32, len: UInt32) {
        let off = UInt32(textSlab.count)
        let bytes = Array(s.utf8)
        textSlab.append(contentsOf: bytes)
        return (off, UInt32(bytes.count))
    }

    @discardableResult
    public func addNode(parent: NodeId = .null, rect: CGRect) -> NodeId {
        var r = NvNodeRow()
        r.parent = parent.raw
        r.primary_slot = 0xFF
        r.flags = 1
        rows.append(r)
        rects.append(NvLayoutRect(
            x: Float(rect.minX), y: Float(rect.minY),
            width: Float(rect.width), height: Float(rect.height)
        ))
        return NodeId(index: UInt32(rows.count - 1), generation: 0)
    }

    public func setChildren(_ parent: NodeId, _ kids: [NodeId]) {
        rows[parent.index].child_off = UInt32(children.count)
        rows[parent.index].child_len = UInt32(kids.count)
        children.append(contentsOf: kids.map(\.raw))
    }

    public func setDisplayNone(_ id: NodeId, _ hidden: Bool = true) {
        if hidden {
            boxKinds[id.index] = UInt8(nvBoxKindNone)
        } else {
            boxKinds.removeValue(forKey: id.index)
        }
    }

    public func setLayoutDirection(_ id: NodeId, _ dir: UInt8) {
        layoutDirections[id.index] = dir
    }

    public func edit(
        _ key: Key64,
        words: Int,
        sparse: Bool,
        defaults: [UInt32],
        _ id: NodeId,
        primary: Bool = false,
        _ body: (inout [UInt32]) -> Void
    ) {
        let ti = tables.firstIndex(where: { $0.key == key }) ?? {
            tables.append(Table(key: key, slot: UInt32(tables.count), words: words, sparse: sparse))
            return tables.count - 1
        }()
        let slot = tables[ti].slot
        let bit = UInt32(1) << (slot & 31)
        switch slot >> 5 {
        case 0: rows[id.index].table_set.0 |= bit
        case 1: rows[id.index].table_set.1 |= bit
        case 2: rows[id.index].table_set.2 |= bit
        default: rows[id.index].table_set.3 |= bit
        }
        if primary && slot < 128 { rows[id.index].primary_slot = UInt8(slot) }
        var row = defaults
        body(&row)
        if sparse {
            if let existing = tables[ti].owners.firstIndex(of: id.raw) {
                tables[ti].rows.replaceSubrange(existing * words..<(existing + 1) * words, with: row)
            } else {
                tables[ti].owners.append(id.raw)
                tables[ti].rows.append(contentsOf: row)
            }
        } else {
            let need = (id.index + 1) * words
            if tables[ti].rows.count < need {
                tables[ti].rows.append(contentsOf: repeatElement(0, count: need - tables[ti].rows.count))
            }
            tables[ti].rows.replaceSubrange(id.index * words..<(id.index + 1) * words, with: row)
        }
    }

    public static func put(_ row: inout [UInt32], _ f: FieldSpec, _ v: UInt32) {
        let mask: UInt32 = f.bits >= 32 ? .max : ((1 << UInt32(f.bits)) - 1) << UInt32(f.shift)
        let enc: UInt32
        switch f.opt {
        case .required, .zeroNiche: enc = v
        case .plusOne: enc = v &+ 1
        case .bit0Present: enc = (v << 1) | 1
        case .tagXor: enc = v ^ (f.kind == .length ? 0b11 : 0xC000)
        case .wideBit:
            row[Int(f.valWord)] = v
            enc = 1
        }
        row[Int(f.word)] = (row[Int(f.word)] & ~mask) | ((enc << UInt32(f.shift)) & mask)
    }

    public static func putI64(_ row: inout [UInt32], _ f: FieldSpec, _ v: Int64) {
        let u = UInt64(bitPattern: v)
        row[Int(f.word)] = UInt32(truncatingIfNeeded: u)
        row[Int(f.word) + 1] = UInt32(truncatingIfNeeded: u >> 32)
    }

    public static func putStr(_ row: inout [UInt32], _ f: FieldSpec, _ span: (off: UInt32, len: UInt32)) {
        row[Int(f.word)] = span.off
        row[Int(f.word) + 1] = span.len
    }

    public func makeController(
        surfaceId: UInt32 = 1,
        components: NvSwiftUIComponentRegistry = NvSwiftUIComponentRegistry()
    ) throws -> NvSurfaceController {
        try NvSurfaceController(
            surfaceId: surfaceId,
            getInterface: nvTestNoAppInterface,
            runtimeApi: Self.api,
            components: components
        )
    }

    private func pin<T>(_ values: [T]) -> UnsafePointer<T>? {
        guard !values.isEmpty else { return nil }
        let p = UnsafeMutablePointer<T>.allocate(capacity: values.count)
        p.initialize(from: values, count: values.count)
        pinned.append(UnsafeMutableRawPointer(p))
        return UnsafePointer(p)
    }

    private func publish() -> NvSceneView {
        tableViews = tables.map { t in
            var dir: [UInt32] = []
            var pages: [UInt32] = []
            if t.sparse {
                dir = [UInt32](repeating: .max, count: (rows.count + Self.pageLen - 1) / Self.pageLen)
                for (r, owner) in t.owners.enumerated() {
                    let idx = NodeId(raw: owner).index
                    if dir[idx / Self.pageLen] == .max {
                        dir[idx / Self.pageLen] = UInt32(pages.count / Self.pageLen)
                        pages.append(contentsOf: repeatElement(0, count: Self.pageLen))
                    }
                    pages[Int(dir[idx / Self.pageLen]) * Self.pageLen + idx % Self.pageLen] = UInt32(r + 1)
                }
            }
            return NvTableView(
                key_lo: t.key.lo, key_hi: t.key.hi, slot: t.slot, words: UInt32(t.words),
                row_count: UInt32(t.rows.count / t.words), dirty_count: 0, detached_count: 0,
                row_index_dir_len: UInt32(dir.count), row_index_page_count: UInt32(pages.count / Self.pageLen), _pad0: 0,
                rows: pin(t.rows), owners: pin(t.owners), dirty_owners: nil, detached_owners: nil,
                row_index_dir: pin(dir), row_index_pages: pin(pages)
            )
        }
        facts = SceneFactsTable(nodeCapacity: rows.count) {
            NvSceneFact(fact_id: $0, stride: $1, count: $2, data: $3)
        }
        for (slot, kind) in boxKinds where slot < rows.count {
            facts.boxKinds[slot] = kind
        }
        for (slot, dir) in layoutDirections where slot < rows.count {
            facts.layoutDirection[slot] = dir
        }
        for id in focusable {
            let idx = NodeId(raw: id).index
            if idx < rows.count { facts.focusable[idx] = 1 }
        }
        return NvSceneView(
            schema_hash: NV_RUNTIME_SCHEMA_HASH, frame_id: frameId, node_capacity: UInt32(rows.count),
            dirty_count: 0, removed_count: 0, text_slab_len: UInt32(textSlab.count),
            children_slab_len: UInt32(children.count), table_count: UInt32(tableViews.count),
            scroll_count: 0, scene_epoch: sceneEpoch, dirty_resource_count: UInt32(dirtyResources.count),
            moved_count: 0, paragraph_count: 0, paragraph_run_count: 0, paragraph_text_len: 0,
            overlay_count: 0, text_slab_epoch: 0, paragraph_epoch: 0,
            rows: pin(rows), rects: pin(rects), text_slab: pin(textSlab),
            children_slab: pin(children), dirty_indices: nil, removed_ids: nil,
            tables: pin(tableViews), scroll_offsets: nil, dirty_resources: pin(dirtyResources),
            moved_indices: nil, node_to_paragraph: nil, paragraphs: nil, paragraph_runs: nil,
            paragraph_text: nil, overlays: nil, facts: UnsafePointer(facts.entries.baseAddress),
            fact_count: facts.count
        )
    }

    public static let api: UnsafePointer<NvRuntimeApi> = {
        var a = NvRuntimeApi()
        a.abi_version = NV_RUNTIME_ABI_VERSION
        a.struct_size = UInt32(MemoryLayout<NvRuntimeApi>.size)
        a.schema_hash = NV_RUNTIME_SCHEMA_HASH
        a.create = { _ in UnsafeMutableRawPointer(bitPattern: 0x4100) }
        a.destroy = { _ in }
        a.set_wake_callback = { _, _, _ in 0 }
        a.set_viewport = { _, _, _, _ in 0 }
        a.attach_app_interface = { _, _ in 0 }
        a.submit_nv02 = { _, _ in 0 }
        a.tick = { _, _, ch in ch?.pointee = 1; return 0 }
        a.dispatch_events = { _, batch, ch in
            ch?.pointee = 0
            if let reader = try? EventBatchReader.validate(batch: batch) {
                var recs: [EventRecord] = []
                recs.reserveCapacity(reader.count)
                for i in 0..<reader.count {
                    if let rec = reader.record(at: i) { recs.append(rec) }
                }
                NvSwiftUISceneDouble.shared.dispatchedRecords.append(recs)
                let events = reader.decodeEvents()
                NvSwiftUISceneDouble.shared.dispatchedBatches.append(events)
                NvSwiftUISceneDouble.shared.onDispatchEvents?(events)
            }
            return 0
        }
        a.hit_test = { _, _, _, out in out?.pointee = 0; return 0 }
        a.scroll_by = { _, _, _, _, ox, oy in ox?.pointee = 0; oy?.pointee = 0; return 0 }
        a.scene_acquire = { _, out in out?.pointee = NvSwiftUISceneDouble.shared.publish(); return 0 }
        a.scene_release = { _ in 0 }
        a.get_metrics = { _, _ in 0 }
        a.pair_connect = { _, _, _ in 0 }
        a.pair_disconnect = { _ in 0 }
        a.pair_is_connected = { _ in 0 }
        a.set_props = { _, _, _, ch in ch?.pointee = 0; return 0 }
        a.drain_emitted_events = { _, out in out?.pointee = NvEventBatch(); return 0 }
        a.apply_hot_patch = { _, _, ch in ch?.pointee = 0; return 0 }
        a.snapshot_state = { _, _ in 0 }
        a.restore_state = { _, _ in 0 }
        a.set_paragraph_measurer = { _, _, _, _ in 0 }
        a.resource_payload = { _, id, kind, out in
            guard let res = NvSwiftUISceneDouble.shared.resources[id] else {
                return Int32(NV_RUNTIME_NOT_FOUND.rawValue)
            }
            kind?.pointee = res.kind
            out?.pointee = NvBufferSlice(ptr: NvSwiftUISceneDouble.shared.pin(res.bytes), len: res.bytes.count)
            return 0
        }
        a.load_app_module = { _, _, _ in 0 }
        a.save_state_file = { _, _, _ in Int32(NV_RUNTIME_NOT_FOUND.rawValue) }
        a.restore_state_file = { _, _, _ in Int32(NV_RUNTIME_NOT_FOUND.rawValue) }
        a.clear_state_file = { _, _ in 0 }
        a.last_error = { _, _ in 0 }
        a.measure_surface = { _, _, _, _ in 0 }
        a.set_intrinsic_size_invalidated_callback = { _, _, _ in 0 }
        a.save_frame0_file = { _, _, _, _ in 0 }
        a.boot_frame0_file = { _, _, _, _ in Int32(NV_RUNTIME_NOT_FOUND.rawValue) }
        a.boot_frame0_bytes = { _, _, _, _ in Int32(NV_RUNTIME_NOT_FOUND.rawValue) }
        a.set_host_callbacks = { _, _ in 0 }
        a.complete_host_request = { _, _, _, _ in 0 }
        a.push_host_event = { _, _, _, _ in 0 }
        a.publish_host_channel = { _, _, _, _ in 0 }
        a.register_host_ops = { _, _, _, _ in 0 }
        a.unregister_host_ops = { _, _, _ in 1 }
        a.get_host_ops = { _, _, _ in nil }
        a.direct_async_done = { _, _, _, _, _ in }
        a.direct_event_emit = { _, _, _, _, _, _, _ in 0 }
        a.direct_surface_token = { _, out in out?.pointee = NvSurfaceToken(surface_id: 1, reload_gen: 1); return 0 }
        a.hit_test_painted = { _, _, _, out in out?.pointee = 0; return 0 }
        a.module_load = { _ in UnsafeMutableRawPointer(bitPattern: 0x4101) }
        a.module_from_interface = { _ in UnsafeMutableRawPointer(bitPattern: 0x4101) }
        a.module_destroy = { _ in }
        a.attach_module = { _, _, _, _ in 0 }
        a.module_reload = { _, _, _ in 0 }
        a.load_app_module_symbol = { _, _, _, _ in 0 }
        a.focus_traverse = { _, _, _, _, outTarget, outFlags in
            outTarget?.pointee = 0
            outFlags?.pointee = 0
            return 0
        }
        a.dispatch_events_ex = { _, _, changed, disposition in
            changed?.pointee = 0
            disposition?.pointee = UInt32(NV_INPUT_DISPOSITION_PASS_THROUGH)
            return 0
        }
        a.tick_ex = { _, _, _, outOutcome in
            outOutcome?.pointee = NvTickOutcome(changed: 0, demand: UInt32(NV_TICK_DEMAND_IDLE), next_tick_ms: 0, flags: 0)
            return 0
        }
        a.set_gesture_settings = { _, _ in 0 }
        a.set_reduced_motion = { _, _ in 0 }
        a.add_tick_hook = { _, _, _, outId in outId?.pointee = 1; return 0 }
        a.remove_tick_hook = { _, _ in 0 }
        a.set_leaf_measurer = { _, _, _, _ in 0 }
        a.notify_memory_pressure = { _, _, outReport in
            outReport?.pointee = NvMemoryTrimReport()
            return 0
        }
        let ptr = UnsafeMutablePointer<NvRuntimeApi>.allocate(capacity: 1)
        ptr.initialize(to: a)
        return UnsafePointer(ptr)
    }()
}
