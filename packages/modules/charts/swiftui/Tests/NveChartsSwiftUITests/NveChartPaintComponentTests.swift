import CNveAbi
import CoreGraphics
import Foundation
import NveChartsApple
import NveChartsSwiftUI
import NveHost
import NveSwiftUI
import SwiftUI
import XCTest

private func noApp(_ id: UInt32) -> UnsafeRawPointer? { nil }

private func packU32Words(_ words: [UInt32]) -> [UInt8] {
    var out: [UInt8] = []
    out.reserveCapacity(words.count * 4)
    for w in words { withUnsafeBytes(of: w.littleEndian) { out.append(contentsOf: $0) } }
    return out
}

private func encodeStr(_ words: inout [UInt32], _ s: String) {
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

private func buildChartSpecBytes(
    kind: NveChartKind,
    flags: UInt32 = 0,
    opCount: UInt32,
    bodyBuilder: (inout [UInt32]) -> Void
) -> [UInt8] {
    var body: [UInt32] = [
        UInt32(kind.rawValue),
        flags,
        UInt32(NveAxisScale.linear.rawValue),
        UInt32(NveAxisFormat.number.rawValue),
        UInt32(NveTreemapWeighting.sqrt.rawValue),
        Float(0).bitPattern,
        Float(100).bitPattern,
    ]
    bodyBuilder(&body)
    let bodyBytes = packU32Words(body)
    var hasher = Xxh64Hasher(seed: 0)
    hasher.update(bodyBytes)
    let digest = hasher.digest()
    var words: [UInt32] = [
        opCount,
        UInt32(truncatingIfNeeded: digest),
        UInt32(truncatingIfNeeded: digest >> 32),
    ]
    words.append(contentsOf: body)
    return packU32Words(words)
}

private func countPixels(_ image: CGImage, matching: (UInt8, UInt8, UInt8, UInt8) -> Bool) -> Int {
    let w = image.width, h = image.height
    var px = [UInt8](repeating: 0, count: w * h * 4)
    let ctx = CGContext(
        data: &px, width: w, height: h, bitsPerComponent: 8, bytesPerRow: w * 4,
        space: CGColorSpace(name: CGColorSpace.sRGB)!,
        bitmapInfo: CGImageAlphaInfo.premultipliedLast.rawValue | CGBitmapInfo.byteOrder32Big.rawValue
    )!
    ctx.draw(image, in: CGRect(x: 0, y: 0, width: w, height: h))
    var n = 0
    for i in stride(from: 0, to: px.count, by: 4) {
        if matching(px[i], px[i + 1], px[i + 2], px[i + 3]) { n += 1 }
    }
    return n
}

private final class ChartSceneDouble: @unchecked Sendable {
    static let shared = ChartSceneDouble()
    private static let pageLen = Int(nveRowIndexPageLen)

    struct Table {
        let key: Key64, slot: UInt32, words: Int, sparse: Bool
        var rows: [UInt32] = [], owners: [UInt32] = []
    }

    var rows: [NveNodeRow] = [NveNodeRow()]
    var rects: [NveLayoutRect] = [NveLayoutRect()]
    var children: [UInt32] = []
    var tables: [Table] = []
    var resources: [UInt32: (kind: UInt64, bytes: [UInt8])] = [:]
    private var pinned: [UnsafeMutableRawPointer] = []
    private var tableViews: [NveTableView] = []
    private var facts = SceneFactsTable<NveSceneFact>(nodeCapacity: 0) {
        NveSceneFact(fact_id: $0, stride: $1, count: $2, data: $3)
    }

    func reset() {
        for p in pinned { p.deallocate() }
        pinned.removeAll()
        rows = [NveNodeRow()]; rects = [NveLayoutRect()]; children = []; tables = []; resources = [:]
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
        row[Int(f.word)] = (row[Int(f.word)] & ~mask) | ((v << UInt32(f.shift)) & mask)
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
            dirty_count: 0, removed_count: 0, text_slab_len: 0, children_slab_len: UInt32(children.count),
            table_count: UInt32(tableViews.count), scroll_count: 0, scene_epoch: 1,
            dirty_resource_count: 0, moved_count: 0, paragraph_count: 0, paragraph_run_count: 0,
            paragraph_text_len: 0, overlay_count: 0, rows: pin(rows), rects: pin(rects),
            text_slab: nil, children_slab: pin(children), dirty_indices: nil, removed_ids: nil,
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
        a.create = { _ in UnsafeMutableRawPointer(bitPattern: 0x4500) }
        a.destroy = { _ in }
        a.set_wake_callback = { _, _, _ in 0 }
        a.set_viewport = { _, _, _, _ in 0 }
        a.attach_app_interface = { _, _ in 0 }
        a.submit_nve2 = { _, _ in 0 }
        a.tick = { _, _, ch in ch?.pointee = 1; return 0 }
        a.dispatch_events = { _, _, ch in ch?.pointee = 0; return 0 }
        a.hit_test = { _, _, _, out in out?.pointee = 0; return 0 }
        a.scroll_by = { _, _, _, _, ox, oy in ox?.pointee = 0; oy?.pointee = 0; return 0 }
        a.scene_acquire = { _, out in out?.pointee = ChartSceneDouble.shared.publish(); return 0 }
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
        a.resource_payload = { _, id, kind, out in
            guard let res = ChartSceneDouble.shared.resources[id] else {
                return Int32(NVE_RUNTIME_NOT_FOUND.rawValue)
            }
            kind?.pointee = res.kind
            out?.pointee = NveBufferSlice(ptr: ChartSceneDouble.shared.pin(res.bytes), len: res.bytes.count)
            return 0
        }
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
        a.module_load = { _ in UnsafeMutableRawPointer(bitPattern: 0x4501) }
        a.module_from_interface = { _ in UnsafeMutableRawPointer(bitPattern: 0x4501) }
        a.module_destroy = { _ in }
        a.attach_module = { _, _, _, _ in 0 }
        a.module_reload = { _, _, _ in 0 }
        a.load_app_module_symbol = { _, _, _, _ in 0 }
        let ptr = UnsafeMutablePointer<NveRuntimeApi>.allocate(capacity: 1)
        ptr.initialize(to: a)
        return UnsafePointer(ptr)
    }()
}

final class NveChartPaintComponentTests: XCTestCase {
    override func setUp() {
        super.setUp()
        ChartSceneDouble.shared.reset()
    }

    @MainActor
    func testChartPaintComponentRendersBarChartWithCustomPaletteThroughSceneRenderer() throws {
        let d = ChartSceneDouble.shared
        let root = d.addNode(rect: CGRect(x: 0, y: 0, width: 160, height: 100))
        let chart = d.addNode(parent: root, rect: CGRect(x: 0, y: 0, width: 160, height: 100))
        d.setChildren(root, [chart])

        let specBytes = buildChartSpecBytes(
            kind: .bar,
            flags: NveChartSpecModel.flagShowAxes | NveChartSpecModel.flagShowGrid,
            opCount: 3
        ) { b in
            b.append(contentsOf: [NveChartSpecOpcode.seriesMeta.rawValue, 0, 0, 0])
            encodeStr(&b, "CPU")
            b.append(contentsOf: [NveChartSpecOpcode.dataPoint.rawValue, 0, Float(0).bitPattern, Float(80).bitPattern])
            encodeStr(&b, "A")
            b.append(contentsOf: [NveChartSpecOpcode.dataPoint.rawValue, 0, Float(1).bitPattern, Float(40).bitPattern])
            encodeStr(&b, "B")
        }
        // Custom palette with bright magenta series0 (`230, 30, 210`).
        let paletteBytes = packU32Words([
            Rgba.pack(10, 12, 16), Rgba.pack(24, 24, 28), Rgba.pack(80, 80, 90, 80), Rgba.pack(120, 120, 130),
            Rgba.pack(240, 240, 245), Rgba.pack(160, 160, 170), Rgba.pack(56, 189, 248), Rgba.pack(245, 158, 11),
            Rgba.pack(230, 30, 210), Rgba.pack(52, 211, 153), Rgba.pack(251, 191, 36), Rgba.pack(167, 139, 250),
            Rgba.pack(251, 113, 133), Rgba.pack(148, 163, 184),
        ])
        d.resources[10] = (NveChartsTables.Chart.specResourceKind.value, specBytes)
        d.resources[11] = (NveChartsTables.Chart.paletteResourceKind.value, paletteBytes)

        d.edit(NveChartsTables.Chart.key, words: NveChartsTables.Chart.words, sparse: true, defaults: NveChartsTables.Chart.defaults, chart, primary: true) {
            ChartSceneDouble.put(&$0, NveChartsTables.Chart.spec, 10)
            ChartSceneDouble.put(&$0, NveChartsTables.Chart.palette, 11)
        }

        let controller = try NveSurfaceController(
            surfaceId: 501, getInterface: noApp, runtimeApi: ChartSceneDouble.api,
            components: NveSwiftUIComponentRegistry([NveChartPaintComponent()])
        )
        controller.store.sync()
        let r = ImageRenderer(content: Canvas { ctx, _ in NveSceneRenderer.draw(store: controller.store, into: &ctx) }.frame(width: 160, height: 100))
        r.scale = 1
        let cg = try XCTUnwrap(r.cgImage)

        let magentaBars = countPixels(cg) { r, g, b, a in a > 200 && r > 180 && b > 160 && g < 70 }
        XCTAssertGreaterThan(magentaBars, 300, "Bar chart must paint magenta series0 bars")
    }

    @MainActor
    func testChartCanvasRendererHandlesLineTreemapHeatmapAndMalformedSpec() throws {
        // Treemap
        let treemapBytes = buildChartSpecBytes(kind: .treemap, opCount: 2) { b in
            b.append(contentsOf: [NveChartSpecOpcode.treemapGroup.rawValue, 0, 1, 0])
            encodeStr(&b, "Core")
            b.append(contentsOf: [NveChartSpecOpcode.treemapTile.rawValue, 0, Float(100).bitPattern, 1, NveChartSpecModel.tileFlagHatched])
            encodeStr(&b, "Engine")
            encodeStr(&b, "100KB")
        }
        let tmSpec = try XCTUnwrap(NveChartSpecModel.decode(bytes: treemapBytes))
        let tmImg = try XCTUnwrap({
            let r = ImageRenderer(content: Canvas { ctx, sz in
                NveChartCanvasRenderer.draw(NveChartModel(spec: tmSpec), in: CGRect(origin: .zero, size: sz), into: &ctx)
            }.frame(width: 120, height: 80))
            r.scale = 1
            return r.cgImage
        }())
        let greenTilePixels = countPixels(tmImg) { r, g, b, a in a > 200 && g > 70 && g > r }
        XCTAssertGreaterThan(greenTilePixels, 200)

        // Heatmap
        let hmBytes = buildChartSpecBytes(kind: .heatmap, opCount: 1) { b in
            b.append(contentsOf: [NveChartSpecOpcode.heatmapCell.rawValue, 0, 0, Float(99).bitPattern, 2, 0])
            encodeStr(&b, "99")
        }
        let hmSpec = try XCTUnwrap(NveChartSpecModel.decode(bytes: hmBytes))
        let hmImg = try XCTUnwrap({
            let r = ImageRenderer(content: Canvas { ctx, sz in
                NveChartCanvasRenderer.draw(NveChartModel(spec: hmSpec), in: CGRect(origin: .zero, size: sz), into: &ctx)
            }.frame(width: 80, height: 80))
            r.scale = 1
            return r.cgImage
        }())
        let amberPixels = countPixels(hmImg) { r, g, b, a in a > 200 && r > 150 && g > 110 && b < 80 }
        XCTAssertGreaterThan(amberPixels, 200)

        // Forged hash fails cleanly with zero painted pixels through NveChartPaintComponent
        let d = ChartSceneDouble.shared
        let root = d.addNode(rect: CGRect(x: 0, y: 0, width: 60, height: 40))
        let chart = d.addNode(parent: root, rect: CGRect(x: 0, y: 0, width: 60, height: 40))
        d.setChildren(root, [chart])
        var bad = treemapBytes
        bad[4] ^= 0xFF
        d.resources[99] = (NveChartsTables.Chart.specResourceKind.value, bad)
        d.edit(NveChartsTables.Chart.key, words: NveChartsTables.Chart.words, sparse: true, defaults: NveChartsTables.Chart.defaults, chart, primary: true) {
            ChartSceneDouble.put(&$0, NveChartsTables.Chart.spec, 99)
        }
        let controller = try NveSurfaceController(
            surfaceId: 502, getInterface: noApp, runtimeApi: ChartSceneDouble.api,
            components: NveSwiftUIComponentRegistry([NveChartPaintComponent()])
        )
        controller.store.sync()
        let badImg = try XCTUnwrap({
            let r = ImageRenderer(content: Canvas { ctx, _ in NveSceneRenderer.draw(store: controller.store, into: &ctx) }.frame(width: 60, height: 40))
            r.scale = 1
            return r.cgImage
        }())
        XCTAssertEqual(countPixels(badImg) { _, _, _, a in a > 0 }, 0, "forged chart spec must draw zero pixels")
    }
}
