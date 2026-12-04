import CNveAbi
import CoreGraphics
import Foundation
import NveDateTextApple
import NveDateTextSwiftUI
import NveHost
import NveSwiftUI
import SwiftUI
import XCTest

private func noApp(_ id: UInt32) -> UnsafeRawPointer? { nil }

private func countPaintedPixels(_ image: CGImage, in rect: CGRect, matching: (UInt8, UInt8, UInt8, UInt8) -> Bool) -> Int {
    let w = image.width, h = image.height
    var px = [UInt8](repeating: 0, count: w * h * 4)
    let ctx = CGContext(
        data: &px, width: w, height: h, bitsPerComponent: 8, bytesPerRow: w * 4,
        space: CGColorSpace(name: CGColorSpace.sRGB)!,
        bitmapInfo: CGImageAlphaInfo.premultipliedLast.rawValue | CGBitmapInfo.byteOrder32Big.rawValue
    )!
    ctx.draw(image, in: CGRect(x: 0, y: 0, width: w, height: h))
    var count = 0
    for y in max(0, Int(rect.minY))..<min(h, Int(rect.maxY)) {
        for x in max(0, Int(rect.minX))..<min(w, Int(rect.maxX)) {
            let i = (y * w + x) * 4
            if matching(px[i], px[i + 1], px[i + 2], px[i + 3]) { count += 1 }
        }
    }
    return count
}

private final class DateTextSceneDouble: @unchecked Sendable {
    static let shared = DateTextSceneDouble()
    private static let pageLen = Int(nveRowIndexPageLen)

    struct Table {
        let key: Key64, slot: UInt32, words: Int, sparse: Bool
        var rows: [UInt32] = [], owners: [UInt32] = []
    }

    var rows: [NveNodeRow] = [NveNodeRow()]
    var rects: [NveLayoutRect] = [NveLayoutRect()]
    var children: [UInt32] = []
    var textSlab: [UInt8] = []
    var tables: [Table] = []
    private var pinned: [UnsafeMutableRawPointer] = []
    private var tableViews: [NveTableView] = []
    private var facts = SceneFactsTable<NveSceneFact>(nodeCapacity: 0) {
        NveSceneFact(fact_id: $0, stride: $1, count: $2, data: $3)
    }

    func reset() {
        for p in pinned { p.deallocate() }
        pinned.removeAll()
        rows = [NveNodeRow()]; rects = [NveLayoutRect()]; children = []; textSlab = []; tables = []
    }

    func intern(_ s: String) -> (off: UInt32, len: UInt32) {
        let off = UInt32(textSlab.count)
        let bytes = Array(s.utf8)
        textSlab.append(contentsOf: bytes)
        return (off, UInt32(bytes.count))
    }

    @discardableResult
    func addNode(parent: NodeId = .null, rect: CGRect) -> NodeId {
        var r = NveNodeRow(); r.parent = parent.raw; r.primary_slot = 0xFF; r.flags = 1
        rows.append(r)
        rects.append(NveLayoutRect(x: Float(rect.minX), y: Float(rect.minY), width: Float(rect.width), height: Float(rect.height)))
        return NodeId(index: UInt32(rows.count - 1), generation: 0)
    }

    func setChildren(_ parent: NodeId, _ kids: [NodeId]) {
        rows[parent.index].child_off = UInt32(children.count)
        rows[parent.index].child_len = UInt32(kids.count)
        children.append(contentsOf: kids.map(\.raw))
    }

    func edit(_ key: Key64, words: Int, sparse: Bool, defaults: [UInt32], _ id: NodeId, primary: Bool = false, _ body: (inout [UInt32]) -> Void) {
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
        var row = defaults; body(&row)
        if sparse {
            tables[ti].owners.append(id.raw); tables[ti].rows.append(contentsOf: row)
        } else {
            let need = (id.index + 1) * words
            if tables[ti].rows.count < need { tables[ti].rows.append(contentsOf: repeatElement(0, count: need - tables[ti].rows.count)) }
            tables[ti].rows.replaceSubrange(id.index * words..<(id.index + 1) * words, with: row)
        }
    }

    static func put(_ row: inout [UInt32], _ f: FieldSpec, _ v: UInt32) {
        let mask: UInt32 = f.bits >= 32 ? .max : ((1 << UInt32(f.bits)) - 1) << UInt32(f.shift)
        let enc: UInt32
        switch f.opt {
        case .required, .zeroNiche: enc = v
        case .plusOne: enc = v &+ 1
        case .bit0Present: enc = (v << 1) | 1
        case .tagXor: enc = v ^ (f.kind == .length ? 0b11 : 0xC000)
        case .wideBit: row[Int(f.valWord)] = v; enc = 1
        }
        row[Int(f.word)] = (row[Int(f.word)] & ~mask) | ((enc << UInt32(f.shift)) & mask)
    }

    static func putI64(_ row: inout [UInt32], _ f: FieldSpec, _ v: Int64) {
        let u = UInt64(bitPattern: v)
        row[Int(f.word)] = UInt32(truncatingIfNeeded: u)
        row[Int(f.word) + 1] = UInt32(truncatingIfNeeded: u >> 32)
    }

    static func putStr(_ row: inout [UInt32], _ f: FieldSpec, _ span: (off: UInt32, len: UInt32)) {
        row[Int(f.word)] = span.off
        row[Int(f.word) + 1] = span.len
    }

    private func pin<T>(_ values: [T]) -> UnsafePointer<T>? {
        guard !values.isEmpty else { return nil }
        let p = UnsafeMutablePointer<T>.allocate(capacity: values.count)
        p.initialize(from: values, count: values.count)
        pinned.append(UnsafeMutableRawPointer(p))
        return UnsafePointer(p)
    }

    private func publish() -> NveSceneView {
        tableViews = tables.map { t in
            var dir: [UInt32] = [], pages: [UInt32] = []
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
            return NveTableView(
                key_lo: t.key.lo, key_hi: t.key.hi, slot: t.slot, words: UInt32(t.words),
                row_count: UInt32(t.rows.count / t.words), dirty_count: 0, detached_count: 0,
                row_index_dir_len: UInt32(dir.count), row_index_page_count: UInt32(pages.count / Self.pageLen), _pad0: 0,
                rows: pin(t.rows), owners: pin(t.owners), dirty_owners: nil, detached_owners: nil,
                row_index_dir: pin(dir), row_index_pages: pin(pages)
            )
        }
        facts = SceneFactsTable(nodeCapacity: rows.count) { NveSceneFact(fact_id: $0, stride: $1, count: $2, data: $3) }
        return NveSceneView(
            schema_hash: NVE_RUNTIME_SCHEMA_HASH, frame_id: 1, node_capacity: UInt32(rows.count),
            dirty_count: 0, removed_count: 0, text_slab_len: UInt32(textSlab.count), children_slab_len: UInt32(children.count),
            table_count: UInt32(tableViews.count), scroll_count: 0, scene_epoch: 1,
            dirty_resource_count: 0, moved_count: 0, paragraph_count: 0, paragraph_run_count: 0,
            paragraph_text_len: 0, overlay_count: 0, rows: pin(rows), rects: pin(rects),
            text_slab: pin(textSlab), children_slab: pin(children), dirty_indices: nil, removed_ids: nil,
            tables: pin(tableViews), scroll_offsets: nil, dirty_resources: nil, moved_indices: nil,
            node_to_paragraph: nil, paragraphs: nil, paragraph_runs: nil, paragraph_text: nil,
            overlays: nil, facts: UnsafePointer(facts.entries.baseAddress), fact_count: facts.count
        )
    }

    nonisolated(unsafe) static let api: UnsafePointer<NveRuntimeApi> = {
        var a = NveRuntimeApi()
        a.abi_version = NVE_RUNTIME_ABI_VERSION
        a.struct_size = UInt32(MemoryLayout<NveRuntimeApi>.size)
        a.schema_hash = NVE_RUNTIME_SCHEMA_HASH
        a.create = { _ in UnsafeMutableRawPointer(bitPattern: 0x4400) }
        a.destroy = { _ in }
        a.set_wake_callback = { _, _, _ in 0 }
        a.set_viewport = { _, _, _, _ in 0 }
        a.attach_app_interface = { _, _ in 0 }
        a.submit_nve2 = { _, _ in 0 }
        a.tick = { _, _, ch in ch?.pointee = 1; return 0 }
        a.dispatch_events = { _, _, ch in ch?.pointee = 0; return 0 }
        a.hit_test = { _, _, _, out in out?.pointee = 0; return 0 }
        a.scroll_by = { _, _, _, _, ox, oy in ox?.pointee = 0; oy?.pointee = 0; return 0 }
        a.scene_acquire = { _, out in out?.pointee = DateTextSceneDouble.shared.publish(); return 0 }
        a.scene_release = { _ in 0 }
        a.get_metrics = { _, _ in 0 }
        a.pair_connect = { _, _, _ in 0 }
        a.pair_disconnect = { _ in 0 }
        a.pair_is_connected = { _ in 0 }
        a.set_props = { _, _, _, ch in ch?.pointee = 0; return 0 }
        a.drain_emitted_events = { _, out in out?.pointee = NveEventBatch(); return 0 }
        a.apply_hot_patch = { _, _, ch in ch?.pointee = 0; return 0 }
        a.snapshot_state = { _, _ in 0 }
        a.restore_state = { _, _ in 0 }
        a.set_paragraph_measurer = { _, _, _, _ in 0 }
        a.resource_payload = { _, _, _, _ in Int32(NVE_RUNTIME_NOT_FOUND.rawValue) }
        a.load_app_module = { _, _, _ in 0 }
        a.save_state_file = { _, _, _ in Int32(NVE_RUNTIME_NOT_FOUND.rawValue) }
        a.restore_state_file = { _, _, _ in Int32(NVE_RUNTIME_NOT_FOUND.rawValue) }
        a.clear_state_file = { _, _ in 0 }
        a.last_error = { _, _ in 0 }
        a.measure_surface = { _, _, _, _ in 0 }
        a.set_intrinsic_size_invalidated_callback = { _, _, _ in 0 }
        a.save_frame0_file = { _, _, _, _ in 0 }
        a.boot_frame0_file = { _, _, _, _ in Int32(NVE_RUNTIME_NOT_FOUND.rawValue) }
        a.boot_frame0_bytes = { _, _, _, _ in Int32(NVE_RUNTIME_NOT_FOUND.rawValue) }
        a.set_host_callbacks = { _, _ in 0 }
        a.complete_host_request = { _, _, _, _ in 0 }
        a.push_host_event = { _, _, _, _ in 0 }
        a.publish_host_channel = { _, _, _, _ in 0 }
        a.register_host_ops = { _, _, _, _ in 0 }
        a.unregister_host_ops = { _, _, _ in 1 }
        a.get_host_ops = { _, _, _ in nil }
        a.direct_async_done = { _, _, _, _, _ in }
        a.direct_event_emit = { _, _, _, _, _, _, _ in 0 }
        a.direct_surface_token = { _, out in out?.pointee = NveSurfaceToken(surface_id: 1, reload_gen: 1); return 0 }
        a.hit_test_painted = { _, _, _, out in out?.pointee = 0; return 0 }
        a.module_load = { _ in UnsafeMutableRawPointer(bitPattern: 0x4401) }
        a.module_from_interface = { _ in UnsafeMutableRawPointer(bitPattern: 0x4401) }
        a.module_destroy = { _ in }
        a.attach_module = { _, _, _, _ in 0 }
        a.module_reload = { _, _, _ in 0 }
        a.load_app_module_symbol = { _, _, _, _ in 0 }
        let ptr = UnsafeMutablePointer<NveRuntimeApi>.allocate(capacity: 1)
        ptr.initialize(to: a)
        return UnsafePointer(ptr)
    }()
}

final class NveDateTextPaintComponentTests: XCTestCase {
    override func setUp() {
        super.setUp()
        DateTextSceneDouble.shared.reset()
    }

    func testDeterministicFormattingMatchesRustAllModes() {
        XCTAssertEqual(NveDateTextModel(startEpochS: 1000, targetEpochS: 1095, mode: .boundedCountdown).formattedText(at: 1030), "1:05")
        XCTAssertEqual(NveDateTextModel(startEpochS: 1000, targetEpochS: 1095, mode: .boundedCountdown).formattedText(at: 2000), "0:00")
        XCTAssertEqual(NveDateTextModel(startEpochS: 1000, targetEpochS: 0, mode: .timer).formattedText(at: 4665), "1:01:05")
        XCTAssertEqual(NveDateTextModel(targetEpochS: 1300, mode: .relative).formattedText(at: 1000), "5m")
        XCTAssertEqual(NveDateTextModel(targetEpochS: 1300, mode: .offset).formattedText(at: 1000), "+5m")
        XCTAssertEqual(NveDateTextModel(targetEpochS: 700, mode: .offset).formattedText(at: 1000), "-5m")
        XCTAssertEqual(NveDateTextModel(targetEpochS: 1000, mode: .offset).formattedText(at: 1000), "now")
        XCTAssertEqual(NveDateTextModel(targetEpochS: 1_709_215_509, mode: .time).formattedText(at: 0), "14:05")
        XCTAssertEqual(NveDateTextModel(targetEpochS: 1_709_215_509, mode: .date).formattedText(at: 0), "2024-02-29")
        XCTAssertEqual(NveDateTextModel(mode: .timer, fallback: "Idle").formattedText(at: 1000), "Idle")
    }

    @MainActor
    func testDateTextRendersGlyphPixelsWithInheritedTypographyThroughSceneRenderer() throws {
        let d = DateTextSceneDouble.shared
        let root = d.addNode(rect: CGRect(x: 0, y: 0, width: 120, height: 40))
        let node = d.addNode(parent: root, rect: CGRect(x: 4, y: 4, width: 112, height: 32))
        d.setChildren(root, [node])

        d.edit(NveTables.Typography.key, words: NveTables.Typography.words, sparse: true, defaults: NveTables.Typography.defaults, node) {
            $0[0] |= NveTables.Typography.color.explicitMask | NveTables.Typography.fontSize.explicitMask
            DateTextSceneDouble.put(&$0, NveTables.Typography.color, Rgba.pack(220, 40, 200))
            DateTextSceneDouble.put(&$0, NveTables.Typography.fontSize, Float(20).bitPattern)
        }
        d.edit(NveDateTextTables.DateText.key, words: NveDateTextTables.DateText.words, sparse: true, defaults: NveDateTextTables.DateText.defaults, node, primary: true) {
            DateTextSceneDouble.putI64(&$0, NveDateTextTables.DateText.startEpochS, 1000)
            DateTextSceneDouble.putI64(&$0, NveDateTextTables.DateText.targetEpochS, 1095)
            DateTextSceneDouble.put(&$0, NveDateTextTables.DateText.mode, NveDateTextTables.Values.DateTextMode.boundedCountdown.rawValue)
            DateTextSceneDouble.putStr(&$0, NveDateTextTables.DateText.fallback, d.intern("0:00"))
        }

        let controller = try NveSurfaceController(
            surfaceId: 401, getInterface: noApp, runtimeApi: DateTextSceneDouble.api,
            components: NveSwiftUIComponentRegistry([NveDateTextPaintComponent(fixedNowEpochS: 1030)])
        )
        controller.store.sync()
        let r = ImageRenderer(content: Canvas { ctx, _ in NveSceneRenderer.draw(store: controller.store, into: &ctx) }.frame(width: 120, height: 40))
        r.scale = 1
        let cg = try XCTUnwrap(r.cgImage)

        let glyphPixels = countPaintedPixels(cg, in: CGRect(x: 4, y: 4, width: 112, height: 32)) { r, g, b, a in
            a > 120 && r > 120 && b > 100 && g < 80
        }
        XCTAssertGreaterThan(glyphPixels, 25, "DateTextPaintComponent must render visible magenta glyph pixels")
    }
}
