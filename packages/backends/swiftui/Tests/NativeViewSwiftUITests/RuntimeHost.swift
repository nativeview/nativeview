import CNvAbi
import CoreText
import NativeViewHost
import SwiftUI
import XCTest
@testable import NativeViewSwiftUI

private func noApp(_ id: UInt32) -> UnsafeRawPointer? { nil }

private final class RecordingMeasurer: NvTextMeasuring {
    var calls: [(String, CGFloat, UInt16, CGFloat, String)] = []
    func measure(paragraph: NvTextParagraphView, maxWidth: CGFloat) -> CGSize {
        let text = paragraph.text.ptr.map {
            String(decoding: UnsafeBufferPointer(start: $0, count: paragraph.text.len), as: UTF8.self)
        } ?? ""
        let run = paragraph.run_count > 0 ? paragraph.runs?.pointee : nil
        let family: String
        if let run, run.font_family_len > 0, let fp = paragraph.font_families_slab.ptr,
           Int(run.font_family_off + run.font_family_len) <= paragraph.font_families_slab.len {
            family = String(
                decoding: UnsafeBufferPointer(start: fp.advanced(by: Int(run.font_family_off)), count: Int(run.font_family_len)),
                as: UTF8.self)
        } else {
            family = ""
        }
        calls.append((text, CGFloat(run?.font_size ?? 16), run?.font_weight ?? 400, maxWidth, family))
        return CGSize(width: 12.5, height: 30)
    }
}

final class NvRuntimeHostTests: XCTestCase {
    private var m: MockRuntime { MockRuntime.shared }

    override func setUp() {
        super.setUp()
        MockRuntime.shared.reset()
    }

    /// root(0,0,200,300) → [card(bg red, radius 8, z 1), title(text "Hello", inherits typography),
    ///   scroll(0,100,200,100) → [row(0,100,200,400)], input(role=textBox), badge(role=img)]
    private func buildScene() -> (root: NodeId, card: NodeId, title: NodeId, scroll: NodeId, input: NodeId, badge: NodeId) {
        var s = SceneBuilder()
        let root = s.node(rect: CGRect(x: 0, y: 0, width: 200, height: 300))
        let card = s.node(parent: root, rect: CGRect(x: 10, y: 10, width: 50, height: 50))
        let title = s.node(parent: root, rect: CGRect(x: 0, y: 60, width: 200, height: 30), generation: 3)
        let scroll = s.node(parent: root, rect: CGRect(x: 0, y: 100, width: 200, height: 100))
        let row = s.node(parent: scroll, rect: CGRect(x: 0, y: 100, width: 200, height: 400))
        let input = s.node(parent: root, rect: CGRect(x: 0, y: 210, width: 200, height: 40))
        let badge = s.node(parent: root, rect: CGRect(x: 0, y: 250, width: 50, height: 50))
        s.setChildren(root, [card, title, scroll, input, badge])
        s.setChildren(scroll, [row])
        s.visual(root) { SceneBuilder.put(&$0, NvTables.Visual.background, SceneBuilder.rgba(255, 255, 255)) }
        s.visual(card) {
            SceneBuilder.put(&$0, NvTables.Visual.background, SceneBuilder.rgba(255, 0, 0))
            SceneBuilder.put(&$0, NvTables.Visual.borderRadius, Float(8))
            SceneBuilder.put(&$0, NvTables.Visual.zIndex, UInt32(1))
        }
        s.visual(row) { SceneBuilder.put(&$0, NvTables.Visual.opacity, Float(0.5)) }
        s.typography(root) {
            SceneBuilder.setExplicit(&$0, NvTables.Typography.color, NvTables.Typography.fontSize, NvTables.Typography.maxLines)
            SceneBuilder.put(&$0, NvTables.Typography.color, SceneBuilder.rgba(0, 0, 255))
            SceneBuilder.put(&$0, NvTables.Typography.fontSize, Float(24))
            SceneBuilder.put(&$0, NvTables.Typography.maxLines, UInt32(2))
        }
        s.typography(title) {
            SceneBuilder.setExplicit(&$0, NvTables.Typography.fontWeight, NvTables.Typography.textAlign)
            SceneBuilder.put(&$0, NvTables.Typography.fontWeight, UInt32(700))
            SceneBuilder.put(&$0, NvTables.Typography.textAlign, NvTextAlign.center.rawValue)
            // Not in `__explicit`: must NOT override the inherited 24pt.
            SceneBuilder.put(&$0, NvTables.Typography.fontSize, Float(9))
        }
        s.text(title, "Hello")
        s.sparse(NvTables.Scroll.key, words: NvTables.Scroll.words, defaults: NvTables.Scroll.defaults, scroll)
        let inputLabel = s.str("Password")
        let inputValue = s.str("•••••••")
        s.sparse(NvTables.Accessibility.key, words: NvTables.Accessibility.words, defaults: NvTables.Accessibility.defaults, input) {
            SceneBuilder.put(&$0, NvTables.Accessibility.role, NvAriaRole.textBox.rawValue)
            SceneBuilder.put(&$0, NvTables.Accessibility.label, inputLabel)
            SceneBuilder.put(&$0, NvTables.Accessibility.valueText, inputValue)
        }
        let label = s.str("Brand logo")
        s.sparse(NvTables.Accessibility.key, words: NvTables.Accessibility.words, defaults: NvTables.Accessibility.defaults, badge) {
            SceneBuilder.put(&$0, NvTables.Accessibility.role, NvAriaRole.image.rawValue)
            SceneBuilder.put(&$0, NvTables.Accessibility.label, label)
            SceneBuilder.put(&$0, NvTables.Accessibility.current, NvAriaCurrent.page.rawValue)
        }
        s.sparse(NvTables.Interaction.key, words: NvTables.Interaction.words, defaults: NvTables.Interaction.defaults, card) {
            SceneBuilder.setEvents(&$0, eventsWord: NvTables.Interaction.eventsWord, NvInteractionEventSet.press)
        }
        m.scene = s
        return (root, card, title, scroll, input, badge)
    }

    private func makeSession() throws -> NvRuntimeSession {
        try NvRuntimeSession(api: MockRuntime.api, size: CGSize(width: 200, height: 300))
    }

    // MARK: Session

    func testSessionValidatesTheVtableAndOwnsTheHandle() throws {
        XCTAssertThrowsError(try NvRuntimeSession(api: nil)) { XCTAssertEqual($0 as? NvRuntimeError, .runtimeUnavailable) }
        for corrupt in [
            { (a: inout NvRuntimeApi) in a.abi_version += 1 },
            { (a: inout NvRuntimeApi) in a.schema_hash ^= 1 },
            { (a: inout NvRuntimeApi) in a.struct_size -= 8 },
            { (a: inout NvRuntimeApi) in a.resource_payload = nil },
            { (a: inout NvRuntimeApi) in a.set_paragraph_measurer = nil },
            { (a: inout NvRuntimeApi) in a.last_error = nil },
        ] {
            var copy = MockRuntime.api.pointee
            corrupt(&copy)
            try withUnsafePointer(to: copy) { p in
                XCTAssertFalse(NvRuntimeSession.isCompatible(p))
                XCTAssertThrowsError(try NvRuntimeSession(api: p)) { XCTAssertEqual($0 as? NvRuntimeError, .abiMismatch) }
            }
        }
        XCTAssertEqual(m.creates, 0)
        do {
            let session = try makeSession()
            XCTAssertTrue(try session.tick(dt: 0.016))
            m.tickChanged = false
            XCTAssertFalse(try session.tick())
        }
        XCTAssertEqual([m.creates, m.destroys], [1, 1])
    }

    func testDispatchExReturnsChangedDispositionAndPropagatesErrors() throws {
        let session = try makeSession()
        let empty = NvEventBatch(events: nil, bytes: nil, event_count: 0, bytes_len: 0)

        m.dispatchExChanged = 0
        m.dispatchExDisposition = UInt32(NV_INPUT_DISPOSITION_PASS_THROUGH)
        let r0 = try session.dispatchEx(empty)
        XCTAssertFalse(r0.changed)
        XCTAssertEqual(r0.disposition, UInt32(NV_INPUT_DISPOSITION_PASS_THROUGH))

        m.dispatchExChanged = 1
        m.dispatchExDisposition = UInt32(NV_INPUT_DISPOSITION_CONSUMED)
        let r1 = try session.dispatchEx(empty)
        XCTAssertTrue(r1.changed)
        XCTAssertEqual(r1.disposition, UInt32(NV_INPUT_DISPOSITION_CONSUMED))

        m.dispatchExChanged = 1
        m.dispatchExDisposition = UInt32(NV_INPUT_DISPOSITION_CONSUMED_PREVENT_DEFAULT)
            | UInt32(NV_POINTER_OUTCOME_TARGETED) | UInt32(NV_POINTER_OUTCOME_MODAL_BARRIER)
        let r2 = try session.dispatchEx(empty)
        XCTAssertTrue(r2.changed)
        XCTAssertEqual(r2.disposition, UInt32(NV_INPUT_DISPOSITION_CONSUMED_PREVENT_DEFAULT))
        XCTAssertEqual(r2.pointerOutcome, UInt32(NV_POINTER_OUTCOME_TARGETED) | UInt32(NV_POINTER_OUTCOME_MODAL_BARRIER))

        try session.setGestureSettings(NvGestureSettings(
            touch_slop_dp: 9, mouse_drag_slop_px: 0, long_press_ms: 0, double_tap_ms: 0, min_fling_dp_s: 0, max_pointers: 2
        ))
        XCTAssertEqual(m.gestureSettings?.max_pointers, 2)
        try session.setGestureSettings(nil)
        XCTAssertNil(m.gestureSettings)
        XCTAssertEqual(m.gestureSettingsCalls, 2)

        m.failNextWith = Int32(NV_RUNTIME_INVALID_ARG.rawValue)
        m.lastError = "bad batch"
        XCTAssertThrowsError(try session.dispatchEx(empty)) {
            XCTAssertEqual(
                $0 as? NvRuntimeError,
                .status(code: Int32(NV_RUNTIME_INVALID_ARG.rawValue), message: "bad batch")
            )
        }
    }

    func testTickEx() throws {
        let session = try makeSession()

        m.tickExOutcome = NvTickOutcome(changed: 0, demand: UInt32(NV_TICK_DEMAND_IDLE), next_tick_ms: 0, flags: 0)
        let r0 = try session.tickEx(dt: 0.016, nowMs: 1000)
        XCTAssertFalse(r0.changed)
        XCTAssertEqual(r0.demand, UInt32(NV_TICK_DEMAND_IDLE))
        XCTAssertEqual(r0.nextTickMs, 0)

        m.tickExOutcome = NvTickOutcome(changed: 1, demand: UInt32(NV_TICK_DEMAND_AFTER_MS), next_tick_ms: 450, flags: 0)
        let r1 = try session.tickEx(dt: 0.016, nowMs: 1016)
        XCTAssertTrue(r1.changed)
        XCTAssertEqual(r1.demand, UInt32(NV_TICK_DEMAND_AFTER_MS))
        XCTAssertEqual(r1.nextTickMs, 450)
        XCTAssertEqual(m.tickExCalls.count, 2)
        XCTAssertEqual(m.tickExCalls[1].1, 1016)

        m.failNextWith = Int32(NV_RUNTIME_BUSY.rawValue)
        m.lastError = "scene busy"
        XCTAssertThrowsError(try session.tickEx(dt: 0.016, nowMs: 1032)) {
            XCTAssertEqual(
                $0 as? NvRuntimeError,
                .status(code: Int32(NV_RUNTIME_BUSY.rawValue), message: "scene busy")
            )
        }
    }

    func testStatusErrorsCarryLastErrorAndSceneBorrowsAreBalanced() throws {
        let session = try makeSession()
        m.failNextWith = Int32(NvRuntimeError.busy)
        m.lastError = "scene busy"
        XCTAssertThrowsError(try session.tick()) {
            XCTAssertEqual($0 as? NvRuntimeError, .status(code: Int32(NvRuntimeError.busy), message: "scene busy"))
        }
        _ = buildScene()
        let count = try session.withScene { $0.nodeCapacity }
        XCTAssertEqual(count, 8)
        m.schema ^= 1
        XCTAssertThrowsError(try session.withScene { _ in }) {
            guard case .scene(.schemaMismatch)? = $0 as? NvRuntimeError else { return XCTFail("\($0)") }
        }
        XCTAssertEqual(m.acquires, m.releases, "every acquire is released, also on validation failure")
    }

    func testComponentDevAndResourceSlotsRoundTrip() throws {
        let session = try makeSession()
        m.state = [1, 2, 3]
        XCTAssertEqual(try session.snapshotState(), Data([1, 2, 3]))
        try session.restoreState(Data([9, 8]))
        XCTAssertEqual(m.restored, [9, 8])
        XCTAssertTrue(try session.applyHotPatch(Data("NV_HOT_PATCH\0\0\0\0".utf8)))
        XCTAssertEqual(m.patches, [16])
        let flatPayload: [UInt8] = [0, 0, 0, 0, 3, 0, 0, 0, 0x61, 0x2E, 0x62, 0]
        m.resources[5] = flatPayload
        m.resourceKinds[5] = 0x1234
        let res = try session.withScene { try session.resource(5, in: $0) }
        XCTAssertEqual(res.bytes, flatPayload)
        XCTAssertEqual(res.kind, Key64(0x1234))
        XCTAssertThrowsError(try session.withScene { try session.resource(6, in: $0) }) {
            XCTAssertTrue(($0 as? NvRuntimeError)?.isMissingCapability == true, "stale id: NOT_FOUND")
        }
        XCTAssertEqual(m.acquires, m.releases)
        try session.pairConnect(uri: "nv://pair?host=127.0.0.1&ws=8092", token: "t")
        XCTAssertEqual(m.pairedUri, "nv://pair?host=127.0.0.1&ws=8092")
        XCTAssertTrue(session.isPaired)
        try session.pairDisconnect()
        XCTAssertFalse(session.isPaired)
    }

    func testWakeAndTextMeasurerTrampolinesReachSwift() throws {
        let session = try makeSession()
        let woke = expectation(description: "wake")
        try session.setWakeHandler { woke.fulfill() }
        let (fn, ctx) = m.wake
        fn?(ctx)
        wait(for: [woke], timeout: 1)
        try session.setWakeHandler(nil)
        XCTAssertNil(m.wake.0)

        let measurer = RecordingMeasurer()
        try session.setParagraphMeasurer(measurer)
        let size = try XCTUnwrap(m.measureText("héllo 🚀", size: 17, weight: 600, maxWidth: .infinity, family: "Menlo"))
        XCTAssertEqual([size.width, size.height], [12.5, 30])
        XCTAssertEqual(measurer.calls.first?.0, "héllo 🚀")
        XCTAssertEqual(measurer.calls.first?.1, 17)
        XCTAssertEqual(measurer.calls.first?.2, 600)
        XCTAssertEqual(measurer.calls.first?.3, .infinity)
        XCTAssertEqual(measurer.calls.first?.4, "Menlo", "the resolved style reaches the measurer")
        // A refused swap keeps the installed box alive (the runtime still calls it) and frees the new one.
        let rejected = RecordingMeasurer()
        m.failNextWith = Int32(NV_RUNTIME_INVALID_ARG.rawValue)
        XCTAssertThrowsError(try session.setParagraphMeasurer(rejected))
        XCTAssertNotNil(try XCTUnwrap(m.measureText("again", size: 12, weight: 400, maxWidth: 50)))
        XCTAssertEqual(measurer.calls.count, 2)
        XCTAssertTrue(rejected.calls.isEmpty)
        m.failNextWith = Int32(NV_RUNTIME_INVALID_ARG.rawValue)
        XCTAssertThrowsError(try session.setWakeHandler { XCTFail("never installed") })
        XCTAssertNil(m.wake.0)
        try session.setParagraphMeasurer(nil)
        XCTAssertNil(m.measurer.0)
        let core = NvCoreTextMeasurer()
        func measureCore(_ s: String, size: Float = 16, italic: Bool = false, maxWidth: CGFloat) -> CGSize {
            var s = s
            return s.withUTF8 { tb in
                var run = NvTextRun.sized(textLen: UInt32(tb.count), size: size, italic: italic)
                run.line_height_unit = UInt8(NV_LINE_HEIGHT_AUTO)
                return withUnsafePointer(to: &run) { runPtr in
                    var pv = NvTextParagraphView()
                    pv.text = NvStrSlice(ptr: tb.baseAddress, len: tb.count)
                    pv.runs = runPtr
                    pv.run_count = 1
                    return core.measure(paragraph: pv, maxWidth: maxWidth)
                }
            }
        }
        let real = measureCore("Hello world", maxWidth: 30)
        let wide = measureCore("Hello world", maxWidth: .infinity)
        XCTAssertGreaterThan(real.height, wide.height, "constrained width wraps onto more lines")
        XCTAssertEqual(measureCore("", maxWidth: 10), .zero)
        // Italic is painted, so it is measured with the slanted face.
        let traits = { (italic: Bool) in CTFontGetSymbolicTraits(try XCTUnwrap(core.font(size: 16, weight: 400, italic: italic))) }
        XCTAssertTrue(try traits(true).contains(.traitItalic))
        XCTAssertFalse(try traits(false).contains(.traitItalic))
        XCTAssertGreaterThan(measureCore("Hello world", italic: true, maxWidth: .infinity).width, 0)

        // Multi-run CoreText hit-testing resolves per-run NodeIds, skips HIDDEN runs, and misses trailing whitespace.
        var multi = "Hello hidden World"
        multi.withUTF8 { tb in
            var r0 = NvTextRun.sized(textLen: 6, size: 16); r0.text_off = 0; r0.node_id = 10
            var r1 = NvTextRun.sized(textLen: 7, size: 16); r1.text_off = 6; r1.node_id = 11; r1.run_flags = UInt8(NV_TEXT_RUN_FLAG_HIDDEN)
            var r2 = NvTextRun.sized(textLen: 5, size: 16, weight: 700); r2.text_off = 13; r2.node_id = 12
            var runs = [r0, r1, r2]
            runs.withUnsafeMutableBufferPointer { rp in
                var pv = NvTextParagraphView()
                pv.text = NvStrSlice(ptr: tb.baseAddress, len: tb.count)
                pv.runs = UnsafePointer(rp.baseAddress)
                pv.run_count = 3
                let sz = core.measure(paragraph: pv, maxWidth: 400)
                let midY = sz.height * 0.5
                XCTAssertEqual(core.hitTest(paragraph: pv, boxWidth: 400, point: CGPoint(x: 4, y: midY)), 10)
                XCTAssertEqual(core.hitTest(paragraph: pv, boxWidth: 400, point: CGPoint(x: sz.width * 0.5, y: midY)), 0)
                XCTAssertEqual(core.hitTest(paragraph: pv, boxWidth: 400, point: CGPoint(x: sz.width - 4, y: midY)), 12)
                XCTAssertEqual(core.hitTest(paragraph: pv, boxWidth: 400, point: CGPoint(x: sz.width + 40, y: midY)), 0)
            }
        }
    }

    // MARK: Scene tables

    func testTablesResolveStylesInheritanceOrderAndContent() throws {
        let ids = buildScene()
        let session = try makeSession()
        try session.withScene { scene in
            let t = NvRuntimeTables(scene: scene)
            XCTAssertEqual(t.background(ids.card.index), NvColor(Rgba(packed: SceneBuilder.rgba(255, 0, 0))))
            XCTAssertNil(t.background(ids.title.index), "no `nv.visual` attached: nothing painted")
            XCTAssertEqual(t.opacity(ids.title.index), 1, "unattached dense row reads as defaults, not zeros")
            XCTAssertEqual(t.borderRadius(ids.card.index), 8)
            XCTAssertEqual(t.opacity(ids.root.index), 1, "dense default opacity is 1")
            XCTAssertEqual(t.zIndex(ids.card.index), 1)
            XCTAssertEqual(t.text(ids.title.index), "Hello")
            XCTAssertNil(t.text(ids.card.index))
            let style = t.textStyle(ids.title.index)
            XCTAssertEqual(style.fontSize, 24, "inherited from root; unset local field ignored")
            XCTAssertEqual(style.color, NvColor(Rgba(packed: SceneBuilder.rgba(0, 0, 255))))
            XCTAssertEqual(style.maxLines, 2, "optional zeroNiche maxLines inherited from root")
            XCTAssertEqual(style.fontWeight, 700)
            XCTAssertEqual(style.align, .center)
            XCTAssertEqual(t.textStyle(ids.card.index).fontWeight, 400, "default weight")
            XCTAssertTrue(t.isScroll(ids.scroll.index) && t.clipsChildren(ids.scroll.index))
            XCTAssertFalse(t.clipsChildren(ids.card.index))
            XCTAssertTrue(t.isInteractive(ids.card.index))
            XCTAssertTrue(t.hasInteractionEvent(ids.card.index, bit: NvInteractionEventSet.press))
            XCTAssertFalse(t.hasInteractionEvent(ids.card.index, bit: NvInteractionEventSet.contextMenu))
            XCTAssertEqual(t.interactionEvents(ids.card.index), NvInteractionEventSet.press)
            XCTAssertEqual(t.interactionEvents(ids.title.index), 0)
            // Paint order: z_index 1 card moves after the z 0 siblings, which keep source order.
            XCTAssertEqual(t.paintOrderedChildren(ids.root.index), [ids.title, ids.scroll, ids.input, ids.badge, ids.card].map(\.index))
            // Stale generations never resolve rows.
            XCTAssertNil(t.row(t.text, 99))
        }
    }

    // MARK: Store + controller

    func testStoreSyncMirrorsRuntimeScrollAndBuildsAccessibility() throws {
        let ids = buildScene()
        let session = try makeSession()
        let store = NvSceneStore(session: session)
        m.scroll[ids.scroll.raw] = (0, 40)
        m.removed = [NodeId(index: 77, generation: 1).raw]
        store.sync()
        XCTAssertEqual(store.frameId, 1)
        XCTAssertEqual(store.scrollOffset(for: ids.scroll), CGPoint(x: 0, y: 40))
        XCTAssertEqual(store.lastRemovedCount, 1)
        XCTAssertEqual(store.scroll(ids.scroll, by: CGVector(dx: 0, dy: 10)), CGPoint(x: 0, y: 50))
        XCTAssertEqual(store.scrollOffset(for: ids.scroll), CGPoint(x: 0, y: 40), "drawn offsets wait for the frame")
        m.frameId = 2
        store.sync()
        XCTAssertEqual(store.scrollOffset(for: ids.scroll), CGPoint(x: 0, y: 50), "the published frame moves them")
        XCTAssertEqual(store.scrollTarget(at: CGPoint(x: 20, y: 150)), ids.scroll)
        XCTAssertNil(store.scrollTarget(at: CGPoint(x: 20, y: 20)))
        m.hitResult = ids.card.raw
        XCTAssertEqual(try session.hitTest(CGPoint(x: 20, y: 20)), ids.card)
        m.hitResult = 0
        XCTAssertTrue(try session.hitTest(CGPoint(x: 1, y: 1)).isNull)

        let elements = store.accessibilityElements()
        let byId = Dictionary(uniqueKeysWithValues: elements.map { ($0.id, $0) })
        XCTAssertEqual(byId[ids.card]?.role, .button)
        XCTAssertEqual(byId[ids.title]?.role, .header, "24pt inherited text is announced as a heading")
        XCTAssertEqual(byId[ids.title]?.label, "Hello")
        XCTAssertEqual(byId[ids.input]?.role, .textField)
        XCTAssertEqual(byId[ids.input]?.value, "•••••••")
        XCTAssertEqual(byId[ids.input]?.label, "Password")
        XCTAssertEqual(byId[ids.badge]?.label, "Brand logo")
        XCTAssertEqual(byId[ids.badge]?.role, .image)
        XCTAssertEqual(byId[ids.badge]?.current, .page)
        XCTAssertEqual(byId[ids.badge]?.isSelected, true)

        // Multi-frame clear-back: node with ONLY `current = .page` (no label, no role) is exposed
        // with `isSelected == true`, and clearing `current` on frame 3 clears both `current` and `isSelected`.
        func sceneWithCurrent(_ current: NvAriaCurrent?, selected: NvAriaTriState?) -> (NodeId, NodeId) {
            var s = SceneBuilder()
            let r = s.node(rect: CGRect(x: 0, y: 0, width: 200, height: 300))
            let bareCurrent = s.node(parent: r, rect: CGRect(x: 10, y: 10, width: 80, height: 30))
            let labelled = s.node(parent: r, rect: CGRect(x: 10, y: 50, width: 80, height: 30))
            s.setChildren(r, [bareCurrent, labelled])
            if let current {
                s.sparse(NvTables.Accessibility.key, words: NvTables.Accessibility.words, defaults: NvTables.Accessibility.defaults, bareCurrent) {
                    SceneBuilder.put(&$0, NvTables.Accessibility.current, current.rawValue)
                }
            }
            let lbl = s.str("Nav")
            s.sparse(NvTables.Accessibility.key, words: NvTables.Accessibility.words, defaults: NvTables.Accessibility.defaults, labelled) {
                SceneBuilder.put(&$0, NvTables.Accessibility.label, lbl)
                if let current { SceneBuilder.put(&$0, NvTables.Accessibility.current, current.rawValue) }
                if let selected { SceneBuilder.put(&$0, NvTables.Accessibility.selected, selected.rawValue) }
            }
            m.scene = s
            return (bareCurrent, labelled)
        }
        let (bare1, lbl1) = sceneWithCurrent(.page, selected: nil)
        m.frameId = 3
        store.sync()
        let f3 = Dictionary(uniqueKeysWithValues: store.accessibilityElements().map { ($0.id, $0) })
        XCTAssertEqual(f3[bare1]?.current, .page)
        XCTAssertEqual(f3[bare1]?.isSelected, true)
        XCTAssertEqual(f3[lbl1]?.current, .page)
        XCTAssertEqual(f3[lbl1]?.isSelected, true)

        let (bare2, lbl2) = sceneWithCurrent(nil, selected: nil)
        m.frameId = 4
        store.sync()
        let f4 = Dictionary(uniqueKeysWithValues: store.accessibilityElements().map { ($0.id, $0) })
        XCTAssertNil(f4[bare2], "clearing sole aria-current removes bare container from a11y elements")
        XCTAssertNil(f4[lbl2]?.current)
        XCTAssertEqual(f4[lbl2]?.isSelected, false)

        let (_, lbl3) = sceneWithCurrent(nil, selected: .true_)
        m.frameId = 5
        store.sync()
        let f5 = Dictionary(uniqueKeysWithValues: store.accessibilityElements().map { ($0.id, $0) })
        XCTAssertNil(f5[lbl3]?.current)
        XCTAssertEqual(f5[lbl3]?.isSelected, true)

        let expectedKind = Key64.of("nv.res.test_blob")
        let wrongKind = Key64.of("nv.res.other_blob")
        m.resources[9] = [0x01, 0x02, 0x03]
        m.resourceKinds[9] = expectedKind.value
        XCTAssertEqual(store.flatResource(9, kind: expectedKind), [0x01, 0x02, 0x03])
        XCTAssertNil(store.flatResource(9, kind: wrongKind), "wrong FlatResource kind must be rejected")
    }

    func testFlatResourcesFollowDirtyResourcesEpochsAndFrameGaps() throws {
        _ = buildScene()
        let store = NvSceneStore(session: try makeSession())
        let blobKind = Key64.of("nv.res.test_blob")
        let blob = { (s: String) -> [UInt8] in Array(s.utf8) }
        m.resources = [4: blob("a"), 5: blob("b")]
        m.resourceKinds = [4: blobKind.value, 5: blobKind.value]
        store.sync()
        XCTAssertEqual(store.flatResource(4, kind: blobKind), blob("a"))
        XCTAssertEqual(store.flatResource(5, kind: blobKind), blob("b"))
        // Synced again without a new frame: the cache stays (it used to read as a frame gap).
        m.resources = [4: blob("stale"), 5: blob("stale")]
        store.sync()
        XCTAssertEqual(store.flatResource(4, kind: blobKind), blob("a"))
        // Rewritten in place: only the listed id is re-read.
        m.resources = [4: blob("a2"), 5: blob("b2")]
        m.frameId = 2
        m.dirtyResources = [4]
        store.sync()
        XCTAssertEqual(store.flatResource(4, kind: blobKind), blob("a2"))
        XCTAssertEqual(store.flatResource(5, kind: blobKind), blob("b"), "ids absent from dirty_resources keep their bytes")
        // A new scene epoch reuses ids for other bytes: everything is re-read.
        m.resources = [4: blob("a3"), 5: blob("b3")]
        m.frameId = 3
        m.dirtyResources = []
        m.sceneEpoch = 1
        store.sync()
        XCTAssertEqual(store.flatResource(5, kind: blobKind), blob("b3"))
        // A skipped frame may have dirtied anything.
        m.resources = [4: blob("a4"), 5: blob("b4")]
        m.frameId = 5
        store.sync()
        XCTAssertEqual(store.flatResource(4, kind: blobKind), blob("a4"))
        XCTAssertEqual(store.flatResource(5, kind: blobKind), blob("b4"))
    }

    func testControllerDrivesPropsEventsLayoutReloadAndPairing() throws {
        _ = buildScene()
        let controller = try NvSurfaceController(
            surfaceId: 7, getInterface: noApp, runtimeApi: MockRuntime.api, textMeasurer: RecordingMeasurer())
        XCTAssertEqual(controller.resolutionSource, .explicit)
        XCTAssertEqual(m.attaches, 1)
        XCTAssertNotNil(m.measurer.0, "the native text measurer is installed")
        XCTAssertGreaterThan(m.ticks, 0)

        XCTAssertTrue(controller.setProps(["title": "A", "count": 1]))
        XCTAssertFalse(controller.setProps(["count": 1, "title": "A"]), "canonical props dedupe")
        XCTAssertEqual(m.propCounts, [2])

        var received: [NativeViewSwiftUI.NvEvent] = []
        controller.onEvent = { received.append($0) }
        m.emitted.pushPress(surface: 7, node: 3, timestamp: 10, x: 5, y: 6)
        XCTAssertTrue(controller.dispatchEvent(NativeViewSwiftUI.NvEvent(surfaceId: 7, nodeId: 2, timestampUs: 1, kind: .press, payload: .point(x: 1, y: 2))))
        XCTAssertEqual(m.dispatched.last?.first?.nodeId, 2)
        XCTAssertEqual(received.map(\.nodeId), [3], "outbound events are drained after each pump")
        XCTAssertEqual(received.first?.kind, .press)
        controller.onEvent = nil
        m.emitted.pushFocus(surface: 7, node: 3, timestamp: 11)
        controller.pump()
        XCTAssertTrue(m.emitted.isEmpty, "events are drained even without a listener")

        // A rejected app keeps the running one (the runtime swaps atomically).
        m.failNextWith = -1
        XCTAssertThrowsError(try controller.attach(NvResolvedInterface(getInterface: noApp, source: .staticTable)))
        XCTAssertEqual(controller.resolutionSource, .explicit)
        XCTAssertEqual(m.detaches, 0, "attach swaps, it never detaches first")

        // `.dylib`s go through the runtime's `load_app_module`; a reload carries the app state.
        try controller.load(dylibPath: "/apps/libnv_app.dylib")
        XCTAssertEqual(controller.resolutionSource, .dynamicLibrary)
        m.failNextWith = -1
        XCTAssertThrowsError(try controller.reload(dylibPath: "/apps/broken.dylib"))
        XCTAssertEqual(controller.resolutionSource, .dynamicLibrary, "a failed reload keeps the running module")
        try controller.reload(dylibPath: "/apps/libnv_app.dylib")
        XCTAssertEqual(m.loads.map(\.0), ["/apps/libnv_app.dylib", "/apps/broken.dylib", "/apps/libnv_app.dylib"])
        XCTAssertEqual(m.loads.map(\.1), [0, 1, 1], "only reloads carry state")
        XCTAssertEqual(m.detaches, 0)

        // Model A `measure_surface`: constrained axes pass max constraints, unspecified passes IDEAL.
        let rootRect = m.scene.rects[NodeId.root.index]
        XCTAssertEqual(controller.measure(proposal: CGSize(width: 320, height: CGFloat.infinity)),
                       CGSize(width: CGFloat(rootRect.width), height: CGFloat(rootRect.height)))
        XCTAssertEqual(m.measureCalls.last?.flags, UInt32(NV_MEASURE_FLAG_DRY_RUN))
        XCTAssertEqual(controller.measure(proposal: CGSize(width: CGFloat.infinity, height: 50)),
                       CGSize(width: CGFloat(rootRect.width), height: 50))
        XCTAssertEqual(controller.measure(proposal: CGSize(width: 10, height: 20)), CGSize(width: 10, height: 20))
        XCTAssertEqual(controller.measure(proposal: CGSize(width: CGFloat.infinity, height: CGFloat.infinity)),
                       CGSize(width: CGFloat(rootRect.width), height: CGFloat(rootRect.height)))
        XCTAssertEqual(m.measureCalls.last?.flags, UInt32(NV_MEASURE_FLAG_DRY_RUN | NV_MEASURE_FLAG_IDEAL))
        controller.resize(CGSize(width: 320, height: 480), scale: 2)
        XCTAssertEqual(m.viewports.last?.0, 320)
        XCTAssertEqual(m.viewports.last?.2, 2)

        m.failNextWith = -1
        XCTAssertThrowsError(try controller.pair(uri: "nv://pair?host=h&ws=1"))
        XCTAssertTrue(controller.isMounted, "a failed pair keeps the local app")
        try controller.pair(uri: "nv://pair?host=h&ws=1")
        XCTAssertTrue(controller.isPaired)
        XCTAssertFalse(controller.isMounted, "a successful pair replaced the local app")
        XCTAssertTrue(controller.setProps(["title": "A", "count": 1]), "props are resent to the paired app")
        try controller.unpair()
        XCTAssertFalse(controller.isPaired)
        try controller.detach()
        XCTAssertEqual(m.detaches, 1)
        XCTAssertFalse(controller.isMounted)
    }

    @MainActor
    func testRendererPaintsBackgroundsFromTheRuntimeScene() throws {
        _ = buildScene()
        let controller = try NvSurfaceController(getInterface: noApp, runtimeApi: MockRuntime.api)
        controller.store.sync()
        let view = Canvas { context, _ in NvSceneRenderer.draw(store: controller.store, into: &context) }
            .frame(width: 200, height: 300)
        let renderer = ImageRenderer(content: view)
        renderer.scale = 1
        let image = try XCTUnwrap(renderer.cgImage)
        func pixel(_ x: Int, _ y: Int) -> (UInt8, UInt8, UInt8) {
            var px = [UInt8](repeating: 0, count: 4)
            let ctx = CGContext(data: &px, width: 1, height: 1, bitsPerComponent: 8, bytesPerRow: 4,
                                space: CGColorSpaceCreateDeviceRGB(), bitmapInfo: CGImageAlphaInfo.premultipliedLast.rawValue)!
            ctx.draw(image, in: CGRect(x: -x, y: y - image.height + 1, width: image.width, height: image.height))
            return (px[0], px[1], px[2])
        }
        let card = pixel(35, 35)
        XCTAssertGreaterThan(card.0, 200)
        XCTAssertLessThan(card.1, 60)
        let root = pixel(150, 40)
        XCTAssertGreaterThan(root.1, 200, "white root background")
    }

    func testOptionalAccessibilityRoleDecodesViaOptEncoding() throws {
        var s = SceneBuilder()
        let root = s.node(rect: CGRect(x: 0, y: 0, width: 100, height: 100))
        let unlabeled = s.node(parent: root, rect: CGRect(x: 50, y: 0, width: 50, height: 50))
        s.setChildren(root, [unlabeled])
        let hint = s.str("Details")
        s.sparse(NvTables.Accessibility.key, words: NvTables.Accessibility.words, defaults: NvTables.Accessibility.defaults, unlabeled) {
            SceneBuilder.put(&$0, NvTables.Accessibility.hint, hint)
        }
        m.scene = s
        let session = try makeSession()
        try session.withScene { scene in
            let t = NvRuntimeTables(scene: scene)
            let a11y = try XCTUnwrap(t.accessibility(unlabeled.index))
            XCTAssertNil(a11y.role, "absent plusOne Accessibility.role decodes to nil")
            XCTAssertEqual(a11y.hint, "Details")
        }
    }

    func testClosedOverlayAndDisplayNoneAreHiddenInTablesAndAccessibility() throws {
        var s = SceneBuilder()
        let root = s.node(rect: CGRect(x: 0, y: 0, width: 200, height: 200))
        let hiddenLayout = s.node(parent: root, rect: CGRect(x: 0, y: 0, width: 50, height: 20))
        let hiddenLayoutChild = s.node(parent: hiddenLayout, rect: CGRect(x: 0, y: 0, width: 50, height: 20))
        let closedOverlay = s.node(parent: root, rect: CGRect(x: 0, y: 30, width: 100, height: 40))
        let closedOverlayChild = s.node(parent: closedOverlay, rect: CGRect(x: 0, y: 30, width: 100, height: 20))
        let openOverlay = s.node(parent: root, rect: CGRect(x: 0, y: 80, width: 100, height: 40))
        let openOverlayChild = s.node(parent: openOverlay, rect: CGRect(x: 0, y: 80, width: 100, height: 20))
        s.setChildren(root, [hiddenLayout, closedOverlay, openOverlay])
        s.setChildren(hiddenLayout, [hiddenLayoutChild])
        s.setChildren(closedOverlay, [closedOverlayChild])
        s.setChildren(openOverlay, [openOverlayChild])
        s.edit(NvTables.Layout.key, words: NvTables.Layout.words, sparse: false, defaults: NvTables.Layout.defaults, hiddenLayout) {
            SceneBuilder.put(&$0, NvTables.Layout.display, NvDisplay.none_.rawValue)
        }
        s.sparse(NvTables.Overlay.key, words: NvTables.Overlay.words, defaults: NvTables.Overlay.defaults, closedOverlay) {
            SceneBuilder.put(&$0, NvTables.Overlay.options, UInt32(0))
        }
        s.sparse(NvTables.Overlay.key, words: NvTables.Overlay.words, defaults: NvTables.Overlay.defaults, openOverlay) {
            SceneBuilder.put(&$0, NvTables.Overlay.options, NvOverlayFlags.open)
        }
        // The runtime's effective display (a raw `display: none` row, a closed overlay): hosts
        // hide on the `box_kinds` fact, never on the raw column.
        s.boxKind(hiddenLayout, nvBoxKindNone)
        s.boxKind(closedOverlay, nvBoxKindNone)
        s.text(hiddenLayoutChild, "Hidden Layout")
        s.text(closedOverlayChild, "Closed Modal")
        s.text(openOverlayChild, "Open Modal")
        s.addOverlay(openOverlay, rect: CGRect(x: 0, y: 80, width: 100, height: 40))
        m.scene = s

        let session = try makeSession()
        try session.withScene { scene in
            let t = NvRuntimeTables(scene: scene)
            XCTAssertTrue(t.isDisplayNone(hiddenLayout.index))
            XCTAssertEqual(t.visibility(hiddenLayout.index), .hidden)
            XCTAssertTrue(t.isDisplayNone(closedOverlay.index))
            XCTAssertEqual(t.visibility(closedOverlay.index), .hidden)
            // Only the hoisted overlay leaves its parent's children (the portal paints it); the
            // closed overlay root stays nested, hidden through `box_kinds`.
            XCTAssertTrue(t.isHoisted(openOverlay.index))
            XCTAssertFalse(t.isHoisted(closedOverlay.index))
            XCTAssertEqual(t.paintOrderedChildren(root.index), [hiddenLayout.index, closedOverlay.index])
            XCTAssertFalse(t.isDisplayNone(openOverlay.index))
            XCTAssertNotEqual(t.visibility(openOverlay.index), .hidden)
        }
        let store = NvSceneStore(session: session)
        store.sync()
        let ids = Set(store.accessibilityElements().map(\.id))
        XCTAssertFalse(ids.contains(hiddenLayoutChild), "display:none subtree excluded from accessibility")
        XCTAssertFalse(ids.contains(closedOverlayChild), "closed overlay (!OPEN) subtree excluded from accessibility")
        XCTAssertTrue(ids.contains(openOverlayChild), "open overlay child remains accessible")
    }

    func testV6MeasureFrame0AndHostServicesWrappers() throws {
        let session = try makeSession()

        // 1. `measureSurface` forwards constraints & flags and decodes baselines.
        let c = NvSizeConstraints(min_w: 20, min_h: 10, max_w: 320, max_h: 240)
        let measured = try session.measureSurface(constraints: c, flags: NV_MEASURE_FLAG_DRY_RUN | NV_MEASURE_FLAG_IDEAL)
        XCTAssertEqual([measured.width, measured.height, measured.first_baseline, measured.last_baseline], [120, 40, 28, 36])
        XCTAssertEqual(m.measuredConstraints.count, 1)
        XCTAssertEqual(m.measuredConstraints[0].1, NV_MEASURE_FLAG_DRY_RUN | NV_MEASURE_FLAG_IDEAL)

        // 2. `setIntrinsicSizeInvalidatedHandler`: fires, preserves old box on failed swap, clears on nil.
        let fired = expectation(description: "intrinsic invalidated")
        try session.setIntrinsicSizeInvalidatedHandler { fired.fulfill() }
        m.intrinsicSize.0?(m.intrinsicSize.1)
        wait(for: [fired], timeout: 1)
        m.failNextWith = Int32(NV_RUNTIME_INVALID_ARG.rawValue)
        XCTAssertThrowsError(try session.setIntrinsicSizeInvalidatedHandler { XCTFail("must not replace") })
        XCTAssertNotNil(m.intrinsicSize.0, "failed swap keeps prior handler installed")
        try session.setIntrinsicSizeInvalidatedHandler(nil)
        XCTAssertNil(m.intrinsicSize.0)

        // 3. Frame-0 `saveFrame0File` / `bootFrame0File` / `bootFrame0Bytes`: NOT_FOUND -> false, OK -> true, other -> throws.
        XCTAssertTrue(try session.saveFrame0File(path: "/tmp/f0.nv02", appBuildId: 11, envHash: 22))
        m.failNextWith = Int32(NV_RUNTIME_NOT_FOUND.rawValue)
        XCTAssertFalse(try session.saveFrame0File(path: "/tmp/empty.nv02", appBuildId: 11, envHash: 22))
        m.failNextWith = Int32(NV_RUNTIME_IO.rawValue)
        XCTAssertThrowsError(try session.saveFrame0File(path: "/tmp/io.nv02"))

        XCTAssertFalse(try session.bootFrame0File(path: "/tmp/miss.nv02", appBuildId: 11, envHash: 22))
        XCTAssertFalse(try session.bootFrame0Bytes(Data([1, 2, 3]), appBuildId: 11, envHash: 22))
        m.frame0DefaultStatus = Int32(NV_RUNTIME_OK.rawValue)
        XCTAssertTrue(try session.bootFrame0File(path: "/tmp/hit.nv02", appBuildId: 11, envHash: 22))
        XCTAssertTrue(try session.bootFrame0Bytes(Data([4, 5, 6, 7]), appBuildId: 11, envHash: 22))
        m.failNextWith = Int32(NV_RUNTIME_INVALID_ARG.rawValue)
        XCTAssertThrowsError(try session.bootFrame0File(path: "/tmp/attached.nv02"))
        m.failNextWith = Int32(NV_RUNTIME_INVALID_ARG.rawValue)
        XCTAssertThrowsError(try session.bootFrame0Bytes(Data([4, 5])))
        XCTAssertEqual(m.frame0Saves.count, 3)
        XCTAssertEqual(m.frame0FileBoots.count, 3)
        XCTAssertEqual(m.frame0BytesBoots.count, 3)

        // 4. Host services callbacks & cross-thread ingress wrappers.
        try session.setHostCallbacks(NvHostCallbacks())
        try session.setHostCallbacks(nil)
        try session.completeHostRequest(requestId: 77, status: 0, payload: Data([9, 8]))
        try session.pushHostEvent(serviceId: 0x2001, eventId: 4, payload: Data([1, 2]))
        try session.publishHostChannel(channelId: 5, flags: 1, payload: Data([3]))
        XCTAssertEqual(m.hostCallbackSets, [true, false])
        XCTAssertEqual(m.completedRequests.first?.0, 77)
        XCTAssertEqual(m.completedRequests.first?.2, [9, 8])
        XCTAssertEqual(m.pushedEvents.first?.0, 0x2001)
        XCTAssertEqual(m.pushedEvents.first?.1, 4)
        XCTAssertEqual(m.pushedEvents.first?.2, [1, 2])
        XCTAssertEqual(m.publishedChannels.first?.0, 5)
        XCTAssertEqual(m.publishedChannels.first?.1, 1)
        XCTAssertEqual(m.publishedChannels.first?.2, [3])
    }
}
