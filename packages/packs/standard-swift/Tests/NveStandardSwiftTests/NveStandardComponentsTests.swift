import CNveAbi
import CoreGraphics
import Foundation
import NveCanvasApple
import NveCanvasSwiftUI
import NveChartsApple
import NveChartsSwiftUI
import NveDateTextApple
import NveDateTextSwiftUI
import NveGaugeApple
import NveGaugeSwiftUI
import NveHost
import NveProgressApple
import NveProgressSwiftUI
import NveStandardSwift
import NveSvgApple
import NveSvgSwiftUI
import NveSwiftUI
import NveToggleApple
import NveToggleSwiftUI
import SwiftUI
import XCTest

private func noApp(_ id: UInt32) -> UnsafeRawPointer? { nil }

private func packU32Words(_ words: [UInt32]) -> [UInt8] {
    var out: [UInt8] = []
    out.reserveCapacity(words.count * 4)
    for w in words {
        withUnsafeBytes(of: w.littleEndian) { out.append(contentsOf: $0) }
    }
    return out
}

private func pixelAt(_ image: CGImage, x: Int, y: Int) -> (UInt8, UInt8, UInt8, UInt8) {
    var px = [UInt8](repeating: 0, count: 4)
    let ctx = CGContext(
        data: &px, width: 1, height: 1, bitsPerComponent: 8, bytesPerRow: 4,
        space: CGColorSpaceCreateDeviceRGB(),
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

/// Minimal in-memory `NveRuntimeApi` double serving real `NveSceneView` slabs for end-to-end
/// `NveStandardComponents` + `NveSceneRenderer.draw` pixel tests.
private final class StandardSceneDouble: @unchecked Sendable {
    static let shared = StandardSceneDouble()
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
    var resources: [UInt32: (kind: UInt64, bytes: [UInt8])] = [:]
    var frameId: UInt64 = 1
    private var pinned: [UnsafeMutableRawPointer] = []
    private var tableViews: [NveTableView] = []
    private var facts = SceneFactsTable<NveSceneFact>(nodeCapacity: 0) {
        NveSceneFact(fact_id: $0, stride: $1, count: $2, data: $3)
    }

    func reset() {
        for p in pinned { p.deallocate() }
        pinned.removeAll()
        rows = [NveNodeRow()]
        rects = [NveLayoutRect()]
        children = []
        textSlab = []
        tables = []
        resources = [:]
        frameId = 1
    }

    func intern(_ s: String) -> (off: UInt32, len: UInt32) {
        let off = UInt32(textSlab.count)
        let bytes = Array(s.utf8)
        textSlab.append(contentsOf: bytes)
        return (off, UInt32(bytes.count))
    }

    @discardableResult
    func addNode(parent: NodeId = .null, rect: CGRect) -> NodeId {
        var r = NveNodeRow()
        r.parent = parent.raw
        r.primary_slot = 0xFF
        r.flags = 1
        rows.append(r)
        rects.append(NveLayoutRect(
            x: Float(rect.minX), y: Float(rect.minY),
            width: Float(rect.width), height: Float(rect.height)
        ))
        return NodeId(index: UInt32(rows.count - 1), generation: 0)
    }

    func setChildren(_ parent: NodeId, _ kids: [NodeId]) {
        rows[parent.index].child_off = UInt32(children.count)
        rows[parent.index].child_len = UInt32(kids.count)
        children.append(contentsOf: kids.map(\.raw))
    }

    func edit(_ key: Key64, words: Int, sparse: Bool, defaults: [UInt32], _ id: NodeId, primary: Bool = false, _ body: (inout [UInt32]) -> Void) {
        let ti: Int
        if let existing = tables.firstIndex(where: { $0.key == key }) {
            ti = existing
        } else {
            tables.append(Table(key: key, slot: UInt32(tables.count), words: words, sparse: sparse))
            ti = tables.count - 1
        }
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
            tables[ti].owners.append(id.raw)
            tables[ti].rows.append(contentsOf: row)
        } else {
            let need = (id.index + 1) * words
            if tables[ti].rows.count < need {
                tables[ti].rows.append(contentsOf: repeatElement(0, count: need - tables[ti].rows.count))
            }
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
        case .wideBit:
            row[Int(f.valWord)] = v
            enc = 1
        }
        row[Int(f.word)] = (row[Int(f.word)] & ~mask) | ((enc << UInt32(f.shift)) & mask)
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
            return NveTableView(
                key_lo: t.key.lo, key_hi: t.key.hi, slot: t.slot, words: UInt32(t.words),
                row_count: UInt32(t.rows.count / t.words), dirty_count: 0, detached_count: 0,
                row_index_dir_len: UInt32(dir.count), row_index_page_count: UInt32(pages.count / Self.pageLen), _pad0: 0,
                rows: pin(t.rows), owners: pin(t.owners), dirty_owners: nil, detached_owners: nil,
                row_index_dir: pin(dir), row_index_pages: pin(pages)
            )
        }
        facts = SceneFactsTable(nodeCapacity: rows.count) {
            NveSceneFact(fact_id: $0, stride: $1, count: $2, data: $3)
        }
        return NveSceneView(
            schema_hash: NVE_RUNTIME_SCHEMA_HASH, frame_id: frameId, node_capacity: UInt32(rows.count),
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

    static let api: UnsafePointer<NveRuntimeApi> = {
        var a = PackMockRuntime.api.pointee
        a.create = { _ in UnsafeMutableRawPointer(bitPattern: 0x3000) }
        a.destroy = { _ in }
        a.set_wake_callback = { _, _, _ in 0 }
        a.set_intrinsic_size_invalidated_callback = { _, _, _ in 0 }
        a.set_paragraph_measurer = { _, _, _, _ in 0 }
        a.attach_app_interface = { _, _ in 0 }
        a.tick = { _, _, ch in ch?.pointee = 1; return 0 }
        a.scene_acquire = { _, out in out?.pointee = StandardSceneDouble.shared.publish(); return 0 }
        a.scene_release = { _ in 0 }
        a.drain_emitted_events = { _, out in out?.pointee = NveEventBatch(); return 0 }
        a.resource_payload = { _, id, kind, out in
            guard let res = StandardSceneDouble.shared.resources[id] else {
                return Int32(NVE_RUNTIME_NOT_FOUND.rawValue)
            }
            kind?.pointee = res.kind
            out?.pointee = NveBufferSlice(ptr: StandardSceneDouble.shared.pin(res.bytes), len: res.bytes.count)
            return 0
        }
        let ptr = UnsafeMutablePointer<NveRuntimeApi>.allocate(capacity: 1)
        ptr.initialize(to: a)
        return UnsafePointer(ptr)
    }()
}

final class NveStandardComponentsTests: XCTestCase {
    override func setUp() {
        super.setUp()
        StandardSceneDouble.shared.reset()
    }

    func testStandardComponentsRegistersAllSevenPainters() {
        let registry = NveStandardComponents.makeRegistry()
        XCTAssertEqual(registry.count, 7)
        // Re-registering replaces by tableKey without growing the registry.
        NveStandardComponents.register(on: registry)
        XCTAssertEqual(registry.count, 7)
    }

    @MainActor
    func testSceneRendererCanvasTransparentClearPreservesVisualBackgroundAndParentScene() throws {
        let d = StandardSceneDouble.shared
        let root = d.addNode(rect: CGRect(x: 0, y: 0, width: 80, height: 80))
        let canvasNode = d.addNode(parent: root, rect: CGRect(x: 10, y: 10, width: 60, height: 60))
        d.setChildren(root, [canvasNode])
        d.edit(NveTables.Visual.key, words: NveTables.Visual.words, sparse: false, defaults: NveTables.Visual.defaults, root) {
            StandardSceneDouble.put(&$0, NveTables.Visual.background, Rgba.pack(20, 200, 40))
        }
        d.edit(NveTables.Visual.key, words: NveTables.Visual.words, sparse: false, defaults: NveTables.Visual.defaults, canvasNode) {
            StandardSceneDouble.put(&$0, NveTables.Visual.background, Rgba.pack(240, 220, 20))
        }
        d.edit(NveCanvasTables.Canvas.key, words: NveCanvasTables.Canvas.words, sparse: true, defaults: NveCanvasTables.Canvas.defaults, canvasNode, primary: true) {
            StandardSceneDouble.put(&$0, NveCanvasTables.Canvas.drawList, 19)
            StandardSceneDouble.put(&$0, NveCanvasTables.Canvas.generation, 1)
        }
        let blue = Rgba.pack(20, 60, 240)
        d.resources[19] = (
            NveDrawList.kind.value,
            packU32Words([
                2,
                NveDrawListOpcode.clear.rawValue, Rgba.pack(0, 0, 0, 0),
                NveDrawListOpcode.fillRect.rawValue,
                Float(20).bitPattern, Float(20).bitPattern, Float(20).bitPattern, Float(20).bitPattern, blue,
            ])
        )

        let controller = try NveSurfaceController(
            surfaceId: 51, getInterface: noApp, runtimeApi: StandardSceneDouble.api,
            components: NveStandardComponents.makeRegistry()
        )
        controller.store.sync()
        let view = Canvas { ctx, _ in NveSceneRenderer.draw(store: controller.store, into: &ctx) }
            .frame(width: 80, height: 80)
        let r = ImageRenderer(content: view)
        r.scale = 1
        let cg = try XCTUnwrap(r.cgImage)

        // Cleared transparent area inside canvas preserves yellow visual.background (layer isolated!).
        let clearedBg = pixelAt(cg, x: 15, y: 15)
        XCTAssertEqual(clearedBg.3, 255, "transparent canvas Clear(0) must not punch a hole through visual.background")
        XCTAssertGreaterThan(clearedBg.0, 200)
        XCTAssertGreaterThan(clearedBg.1, 180)
        XCTAssertLessThan(clearedBg.2, 50)
        // Blue fillRect at canvas-local (20,20)-(40,40) -> global (30,30)-(50,50) renders cleanly over background.
        let rectPx = pixelAt(cg, x: 40, y: 40)
        XCTAssertGreaterThan(rectPx.2, 200)
        XCTAssertLessThan(rectPx.0, 50)
        // Parent root outside canvas remains green.
        let rootPx = pixelAt(cg, x: 4, y: 4)
        XCTAssertGreaterThan(rootPx.1, 180)
    }

    @MainActor
    func testStandardComponentsEndToEndSvgAndCanvasRenderingAndPostInitRegistration() throws {
        let d = StandardSceneDouble.shared
        let root = d.addNode(rect: CGRect(x: 0, y: 0, width: 100, height: 50))
        let canvasNode = d.addNode(parent: root, rect: CGRect(x: 0, y: 0, width: 50, height: 50))
        let svgNode = d.addNode(parent: root, rect: CGRect(x: 50, y: 0, width: 50, height: 50))
        d.setChildren(root, [canvasNode, svgNode])
        d.edit(NveTables.Visual.key, words: NveTables.Visual.words, sparse: false, defaults: NveTables.Visual.defaults, root) {
            StandardSceneDouble.put(&$0, NveTables.Visual.background, Rgba.pack(0, 0, 0))
        }
        d.edit(NveCanvasTables.Canvas.key, words: NveCanvasTables.Canvas.words, sparse: true, defaults: NveCanvasTables.Canvas.defaults, canvasNode, primary: true) {
            StandardSceneDouble.put(&$0, NveCanvasTables.Canvas.drawList, 7)
            StandardSceneDouble.put(&$0, NveCanvasTables.Canvas.generation, 1)
        }
        d.edit(NveSvgTables.Svg.key, words: NveSvgTables.Svg.words, sparse: true, defaults: NveSvgTables.Svg.defaults, svgNode, primary: true) {
            StandardSceneDouble.put(&$0, NveSvgTables.Svg.picture, 8)
            StandardSceneDouble.put(&$0, NveSvgTables.Svg.tint, Rgba.pack(220, 40, 200))
        }
        // Canvas resource: solid red fillRect covering (0,0)-(50,50).
        d.resources[7] = (
            NveDrawList.kind.value,
            packU32Words([
                1,
                NveDrawListOpcode.fillRect.rawValue,
                Float(0).bitPattern, Float(0).bitPattern, Float(50).bitPattern, Float(50).bitPattern,
                Rgba.pack(230, 30, 30),
            ])
        )
        // SVG resource: full viewBox (0,0,24,24) square painted with currentColor so tint applies.
        let svgBody: [UInt32] = [
            Float(0).bitPattern, Float(0).bitPattern, Float(24).bitPattern, Float(24).bitPattern,
            NveSvgPictureOpcode.moveTo.rawValue, Float(0).bitPattern, Float(0).bitPattern,
            NveSvgPictureOpcode.lineTo.rawValue, Float(24).bitPattern, Float(0).bitPattern,
            NveSvgPictureOpcode.lineTo.rawValue, Float(24).bitPattern, Float(24).bitPattern,
            NveSvgPictureOpcode.lineTo.rawValue, Float(0).bitPattern, Float(24).bitPattern,
            NveSvgPictureOpcode.close.rawValue,
            NveSvgPictureOpcode.paintPath.rawValue,
            NveSvgPictureRenderer.paintFill | NveSvgPictureRenderer.paintFillCurrentColor,
            Rgba.pack(0, 0, 0), 0, Float(0).bitPattern,
        ]
        var hasher = Xxh64Hasher(seed: 0)
        for w in svgBody { hasher.update(u32: w) }
        let digest = hasher.digest()
        var svgWords: [UInt32] = [6, UInt32(truncatingIfNeeded: digest), UInt32(truncatingIfNeeded: digest >> 32)]
        svgWords.append(contentsOf: svgBody)
        d.resources[8] = (NveSvgPicture.kind.value, packU32Words(svgWords))

        // Start with an empty registry, verify unpainted, then call post-init `registerStandardComponents()`.
        let controller = try NveSurfaceController(surfaceId: 52, getInterface: noApp, runtimeApi: StandardSceneDouble.api)
        controller.store.sync()
        XCTAssertEqual(controller.store.componentRevision, 0)

        func renderScene() throws -> CGImage {
            let v = Canvas { ctx, _ in NveSceneRenderer.draw(store: controller.store, into: &ctx) }
                .frame(width: 100, height: 50)
            let r = ImageRenderer(content: v); r.scale = 1
            return try XCTUnwrap(r.cgImage)
        }

        let before = try renderScene()
        XCTAssertLessThan(pixelAt(before, x: 25, y: 25).0, 10, "canvas unpainted before registration")
        XCTAssertLessThan(pixelAt(before, x: 75, y: 25).0, 10, "svg unpainted before registration")

        controller.registerStandardComponents()
        XCTAssertGreaterThan(controller.store.componentRevision, 0, "post-init registerStandardComponents() must bump componentRevision")

        let after = try renderScene()
        let canvasPx = pixelAt(after, x: 25, y: 25)
        XCTAssertGreaterThan(canvasPx.0, 200, "NveCanvasPaintComponent painted red")
        XCTAssertLessThan(canvasPx.1, 50)

        let svgPx = pixelAt(after, x: 75, y: 25)
        XCTAssertGreaterThan(svgPx.0, 180, "NveSvgPaintComponent painted magenta-tinted currentColor fill")
        XCTAssertGreaterThan(svgPx.2, 160)
        XCTAssertLessThan(svgPx.1, 60)
    }

    @MainActor
    func testStandardComponentsRendersAllSevenVisualComponentsEndToEnd() throws {
        let d = StandardSceneDouble.shared
        // 7 tiles of 60x60 side-by-side: canvas, svg, toggle, gauge, progress, date-text, chart
        let root = d.addNode(rect: CGRect(x: 0, y: 0, width: 420, height: 60))
        let canvasNode = d.addNode(parent: root, rect: CGRect(x: 0, y: 0, width: 60, height: 60))
        let svgNode = d.addNode(parent: root, rect: CGRect(x: 60, y: 0, width: 60, height: 60))
        let toggleNode = d.addNode(parent: root, rect: CGRect(x: 120, y: 14, width: 60, height: 32))
        let gaugeNode = d.addNode(parent: root, rect: CGRect(x: 180, y: 24, width: 60, height: 12))
        let progressNode = d.addNode(parent: root, rect: CGRect(x: 240, y: 24, width: 60, height: 12))
        let dateNode = d.addNode(parent: root, rect: CGRect(x: 300, y: 10, width: 60, height: 40))
        let chartNode = d.addNode(parent: root, rect: CGRect(x: 360, y: 0, width: 60, height: 60))
        d.setChildren(root, [canvasNode, svgNode, toggleNode, gaugeNode, progressNode, dateNode, chartNode])

        d.edit(NveTables.Visual.key, words: NveTables.Visual.words, sparse: false, defaults: NveTables.Visual.defaults, root) {
            StandardSceneDouble.put(&$0, NveTables.Visual.background, Rgba.pack(0, 0, 0))
        }
        d.edit(NveCanvasTables.Canvas.key, words: NveCanvasTables.Canvas.words, sparse: true, defaults: NveCanvasTables.Canvas.defaults, canvasNode, primary: true) {
            StandardSceneDouble.put(&$0, NveCanvasTables.Canvas.drawList, 21)
            StandardSceneDouble.put(&$0, NveCanvasTables.Canvas.generation, 1)
        }
        d.resources[21] = (NveDrawList.kind.value, packU32Words([
            1, NveDrawListOpcode.fillRect.rawValue,
            Float(0).bitPattern, Float(0).bitPattern, Float(60).bitPattern, Float(60).bitPattern,
            Rgba.pack(240, 20, 20),
        ]))
        d.edit(NveSvgTables.Svg.key, words: NveSvgTables.Svg.words, sparse: true, defaults: NveSvgTables.Svg.defaults, svgNode, primary: true) {
            StandardSceneDouble.put(&$0, NveSvgTables.Svg.picture, 22)
            StandardSceneDouble.put(&$0, NveSvgTables.Svg.tint, Rgba.pack(20, 230, 40))
        }
        let svgBody: [UInt32] = [
            Float(0).bitPattern, Float(0).bitPattern, Float(10).bitPattern, Float(10).bitPattern,
            NveSvgPictureOpcode.moveTo.rawValue, Float(0).bitPattern, Float(0).bitPattern,
            NveSvgPictureOpcode.lineTo.rawValue, Float(10).bitPattern, Float(0).bitPattern,
            NveSvgPictureOpcode.lineTo.rawValue, Float(10).bitPattern, Float(10).bitPattern,
            NveSvgPictureOpcode.lineTo.rawValue, Float(0).bitPattern, Float(10).bitPattern,
            NveSvgPictureOpcode.close.rawValue,
            NveSvgPictureOpcode.paintPath.rawValue,
            NveSvgPictureRenderer.paintFill | NveSvgPictureRenderer.paintFillCurrentColor,
            Rgba.pack(0, 0, 0), 0, Float(0).bitPattern,
        ]
        var svgH = Xxh64Hasher(seed: 0); for w in svgBody { svgH.update(u32: w) }; let svgD = svgH.digest()
        d.resources[22] = (NveSvgPicture.kind.value, packU32Words([6, UInt32(truncatingIfNeeded: svgD), UInt32(truncatingIfNeeded: svgD >> 32)] + svgBody))

        d.edit(NveToggleTables.Toggle.key, words: NveToggleTables.Toggle.words, sparse: true, defaults: NveToggleTables.Toggle.defaults, toggleNode, primary: true) {
            StandardSceneDouble.put(&$0, NveToggleTables.Toggle.checked, 1)
            StandardSceneDouble.put(&$0, NveToggleTables.Toggle.tint, Rgba.pack(30, 120, 245))
        }
        d.edit(NveGaugeTables.Gauge.key, words: NveGaugeTables.Gauge.words, sparse: true, defaults: NveGaugeTables.Gauge.defaults, gaugeNode, primary: true) {
            StandardSceneDouble.put(&$0, NveGaugeTables.Gauge.value, Float(0.8).bitPattern)
            StandardSceneDouble.put(&$0, NveGaugeTables.Gauge.min, Float(0).bitPattern)
            StandardSceneDouble.put(&$0, NveGaugeTables.Gauge.max, Float(1).bitPattern)
            StandardSceneDouble.put(&$0, NveGaugeTables.Gauge.style, NveGaugeTables.Values.GaugeStyle.linear.rawValue)
            StandardSceneDouble.put(&$0, NveGaugeTables.Gauge.tint, Rgba.pack(240, 180, 20))
        }
        d.edit(NveProgressTables.Progress.key, words: NveProgressTables.Progress.words, sparse: true, defaults: NveProgressTables.Progress.defaults, progressNode, primary: true) {
            StandardSceneDouble.put(&$0, NveProgressTables.Progress.value, Float(0.75).bitPattern)
            StandardSceneDouble.put(&$0, NveProgressTables.Progress.total, Float(1).bitPattern)
            StandardSceneDouble.put(&$0, NveProgressTables.Progress.tint, Rgba.pack(20, 220, 220))
        }
        d.edit(NveTables.Typography.key, words: NveTables.Typography.words, sparse: true, defaults: NveTables.Typography.defaults, dateNode) {
            $0[0] |= NveTables.Typography.color.explicitMask | NveTables.Typography.fontSize.explicitMask
            StandardSceneDouble.put(&$0, NveTables.Typography.color, Rgba.pack(245, 245, 245))
            StandardSceneDouble.put(&$0, NveTables.Typography.fontSize, Float(16).bitPattern)
        }
        let fb = d.intern("12:34")
        d.edit(NveDateTextTables.DateText.key, words: NveDateTextTables.DateText.words, sparse: true, defaults: NveDateTextTables.DateText.defaults, dateNode, primary: true) {
            StandardSceneDouble.put(&$0, NveDateTextTables.DateText.mode, NveDateTextTables.Values.DateTextMode.timer.rawValue)
            $0[Int(NveDateTextTables.DateText.fallback.word)] = fb.off
            $0[Int(NveDateTextTables.DateText.fallback.word) + 1] = fb.len
        }
        // Heatmap single cell filling chartNode with amber series2
        let chartBody: [UInt32] = [
            UInt32(NveChartKind.heatmap.rawValue), 0, 0, 0, 0, Float(0).bitPattern, Float(1).bitPattern,
            NveChartSpecOpcode.heatmapCell.rawValue, 0, 0, Float(1).bitPattern, 2, 0, 0,
        ]
        var chH = Xxh64Hasher(seed: 0); chH.update(packU32Words(chartBody)); let chD = chH.digest()
        d.resources[23] = (NveChartsTables.Chart.specResourceKind.value, packU32Words([1, UInt32(truncatingIfNeeded: chD), UInt32(truncatingIfNeeded: chD >> 32)] + chartBody))
        d.edit(NveChartsTables.Chart.key, words: NveChartsTables.Chart.words, sparse: true, defaults: NveChartsTables.Chart.defaults, chartNode, primary: true) {
            StandardSceneDouble.put(&$0, NveChartsTables.Chart.spec, 23)
        }

        let controller = try NveSurfaceController(
            surfaceId: 53, getInterface: noApp, runtimeApi: StandardSceneDouble.api,
            components: NveStandardComponents.makeRegistry()
        )
        controller.store.sync()
        let r = ImageRenderer(content: Canvas { ctx, _ in NveSceneRenderer.draw(store: controller.store, into: &ctx) }.frame(width: 420, height: 60))
        r.scale = 1
        let cg = try XCTUnwrap(r.cgImage)

        // 1. Canvas: red
        XCTAssertGreaterThan(pixelAt(cg, x: 30, y: 30).0, 200)
        // 2. SVG: green
        XCTAssertGreaterThan(pixelAt(cg, x: 90, y: 30).1, 200)
        // 3. Toggle: blue track on left half of centered capsule
        XCTAssertGreaterThan(pixelAt(cg, x: 136, y: 30).2, 180)
        // 4. Gauge: yellow bar at 20% width
        XCTAssertGreaterThan(pixelAt(cg, x: 195, y: 30).0, 180)
        XCTAssertGreaterThan(pixelAt(cg, x: 195, y: 30).1, 140)
        // 5. Progress: cyan bar at 30% width
        XCTAssertGreaterThan(pixelAt(cg, x: 260, y: 30).1, 180)
        XCTAssertGreaterThan(pixelAt(cg, x: 260, y: 30).2, 180)
        // 6. DateText: at least 15 bright white glyph pixels inside x=300..<360
        var whiteGlyphs = 0
        for y in 10..<50 {
            for x in 300..<360 {
                let p = pixelAt(cg, x: x, y: y)
                if p.0 > 120 && p.1 > 120 && p.2 > 120 { whiteGlyphs += 1 }
            }
        }
        XCTAssertGreaterThan(whiteGlyphs, 15, "NveDateTextPaintComponent must render visible glyph pixels")
        // 7. Chart: warm amber heatmap cell in x=360..<420
        let chPx = pixelAt(cg, x: 390, y: 30)
        XCTAssertGreaterThan(chPx.0, 150)
        XCTAssertGreaterThan(chPx.1, 110)
    }
}
