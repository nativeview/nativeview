import CNveAbi
import CoreGraphics
import CoreText
import Foundation
import NveHost
import SwiftUI
import XCTest
@testable import NveSwiftUI

#if os(macOS)
import AppKit
#endif

private func noApp(_ id: UInt32) -> UnsafeRawPointer? { nil }

private struct SampleParityProps: Equatable, NveDirectEncodable {
    var title: String
    var count: Int64
    var directPropCount: Int { 2 }
    func encodeDirect(into builder: inout NveDirectPropsBuilder) throws {
        builder.write("title", title)
        builder.write("count", count)
    }
}

private final class MockPaintComponent: NveSwiftUIPaintComponent, @unchecked Sendable {
    let tableKey: Key64
    let phase: NveSwiftUIPaintPhase
    let resourceKind: Key64
    let resourceField: FieldSpec

    init(tableKey: Key64, phase: NveSwiftUIPaintPhase, resourceKind: Key64) {
        self.tableKey = tableKey
        self.phase = phase
        self.resourceKind = resourceKind
        self.resourceField = try! FieldSpec(word: 0, shift: 0, bits: 32, kind: .u32, opt: .required)
    }

    func paint(_ paintContext: NveSwiftUIPaintContext, into context: inout GraphicsContext) {
        guard let resId = paintContext.table.u32(paintContext.rowIndex, resourceField),
              resId != 0,
              let bytes = paintContext.store.flatResource(resId, kind: resourceKind),
              bytes.count >= 4
        else { return }
        let color = Color(
            .sRGB,
            red: Double(bytes[0]) / 255.0,
            green: Double(bytes[1]) / 255.0,
            blue: Double(bytes[2]) / 255.0,
            opacity: Double(bytes[3]) / 255.0
        )
        context.drawLayer { layer in
            layer.clip(to: Path(paintContext.rect))
            // Paint an oversized rect to prove clipping and phase ordering.
            let oversized = CGRect(
                x: paintContext.rect.minX - 10,
                y: paintContext.rect.minY - 10,
                width: paintContext.rect.width + 20,
                height: paintContext.rect.height + 20
            )
            layer.fill(Path(oversized), with: .color(color))
        }
    }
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
        in: CGRect(x: -CGFloat(x), y: -CGFloat(image.height - 1 - y), width: CGFloat(image.width), height: CGFloat(image.height))
    )
    return (px[0], px[1], px[2], px[3])
}

final class NveAppleParityTests: XCTestCase {
    private var m: MockRuntime { MockRuntime.shared }

    override func setUp() {
        super.setUp()
        MockRuntime.shared.reset()
    }

    // MARK: 1. Model A `measure_surface` + Baselines

    func testMeasureSurfaceFlagsConstraintsAndBaselines() throws {
        let controller = try NveSurfaceController(surfaceId: 3, getInterface: noApp, runtimeApi: MockRuntime.api)
        m.measureHandler = { c, flags in
            let ideal = (flags & UInt32(NVE_MEASURE_FLAG_IDEAL)) != 0
            return NveSurfaceMeasure(
                width: ideal ? 180 : min(180, c.max_w),
                height: ideal ? 48 : min(96, c.max_h),
                first_baseline: 16.5,
                last_baseline: 38.25
            )
        }

        // Unspecified proposal sets DRY_RUN | IDEAL and returns finite baselines.
        let ideal = controller.measureSurface(proposal: .unspecified)
        XCTAssertEqual(ideal.size, CGSize(width: 180, height: 48))
        XCTAssertEqual(ideal.firstBaseline, 16.5)
        XCTAssertEqual(ideal.lastBaseline, 38.25)
        XCTAssertEqual(m.measureCalls.last?.flags, UInt32(NVE_MEASURE_FLAG_DRY_RUN | NVE_MEASURE_FLAG_IDEAL))
        XCTAssertEqual(m.measureCalls.last?.constraints.max_w, .infinity)
        XCTAssertEqual(m.measureCalls.last?.constraints.max_h, .infinity)

        // Constrained proposal sets DRY_RUN only (no IDEAL).
        let constrained = controller.measureSurface(proposal: ProposedViewSize(width: 100, height: 40))
        XCTAssertEqual(constrained.size, CGSize(width: 100, height: 40))
        XCTAssertEqual(m.measureCalls.last?.flags, UInt32(NVE_MEASURE_FLAG_DRY_RUN))
        XCTAssertEqual(m.measureCalls.last?.constraints.max_w, 100)
        XCTAssertEqual(m.measureCalls.last?.constraints.max_h, 40)

        // NaN baselines map cleanly to nil.
        m.measureHandler = { _, _ in
            NveSurfaceMeasure(width: 90, height: 30, first_baseline: .nan, last_baseline: .nan)
        }
        let noBaselines = controller.measureSurface(proposal: .unspecified)
        XCTAssertNil(noBaselines.firstBaseline)
        XCTAssertNil(noBaselines.lastBaseline)

        // Layout cache & explicitAlignment calculations.
        m.measureHandler = { _, _ in
            NveSurfaceMeasure(width: 120, height: 50, first_baseline: 14, last_baseline: 42)
        }
        m.measureCalls.removeAll()
        let layout = NveIntrinsicLayout(controller: controller, intrinsicRevision: controller.intrinsicSizeRevision)
        var cache = NveIntrinsicLayout.Cache()
        let measured = layout.measure(proposal: ProposedViewSize(width: 120, height: nil), cache: &cache)
        XCTAssertEqual(measured.size, CGSize(width: 120, height: 50))
        XCTAssertEqual(m.measureCalls.count, 1)

        // Repeated measure with same proposal & revision reuses cache without another FFI call.
        let cached = layout.measure(proposal: ProposedViewSize(width: 120, height: nil), cache: &cache)
        XCTAssertEqual(cached, measured)
        XCTAssertEqual(m.measureCalls.count, 1)

        // Bumping intrinsicRevision invalidates layout cache.
        let bumpedLayout = NveIntrinsicLayout(controller: controller, intrinsicRevision: controller.intrinsicSizeRevision + 1)
        _ = bumpedLayout.measure(proposal: ProposedViewSize(width: 120, height: nil), cache: &cache)
        XCTAssertEqual(m.measureCalls.count, 2)

        // Runtime error falls back cleanly without crashing.
        m.failNextWith = Int32(NVE_RUNTIME_BUSY.rawValue)
        let fallback = controller.measureSurface(proposal: .unspecified)
        XCTAssertEqual(fallback.size, controller.fallbackIntrinsicSize)
        XCTAssertNil(fallback.firstBaseline)
        XCTAssertNil(fallback.lastBaseline)
    }

    // MARK: 2. Intrinsic Size Invalidation Callback + Deinit / Detach Safety

    func testIntrinsicSizeInvalidationCallbackFiresAndUnregistersOnDetachAndDeinit() throws {
        weak var weakController: NveSurfaceController?
        do {
            let controller = try NveSurfaceController(surfaceId: 9, getInterface: noApp, runtimeApi: MockRuntime.api)
            weakController = controller
            XCTAssertNotNil(m.intrinsicInvalidated.0, "slot 29 registered on init/attach")
            XCTAssertEqual(controller.intrinsicSizeRevision, 0)

            // Burst of invalidations coalesces into main-queue revision update.
            let (fn, ctx) = m.intrinsicInvalidated
            fn?(ctx)
            fn?(ctx)
            let exp = expectation(description: "intrinsic invalidation published")
            DispatchQueue.main.asyncAfter(deadline: .now() + 0.05) { exp.fulfill() }
            wait(for: [exp], timeout: 1)
            XCTAssertGreaterThanOrEqual(controller.intrinsicSizeRevision, 1)

            // Detach unregisters slot 29 cleanly; re-attach restores it.
            try controller.detach()
            XCTAssertNil(m.intrinsicInvalidated.0, "slot 29 cleared on detach")
            try controller.attach(NveResolvedInterface(getInterface: noApp, source: .explicit))
            XCTAssertNotNil(m.intrinsicInvalidated.0, "slot 29 restored on re-attach")
        }
        // Controller deallocated: slot 29 and wake callback are both unregistered (zero UAF).
        XCTAssertNil(weakController)
        XCTAssertNil(m.intrinsicInvalidated.0, "slot 29 cleared on deinit")
        XCTAssertNil(m.wake.0, "wake callback cleared on deinit")
        XCTAssertGreaterThanOrEqual(m.intrinsicInvalidatedClearCount, 2)
    }

    // MARK: 3. Deterministic PropsToken Content Equality

    func testPropsTokenDeduplicatesEqualDynamicAndDirectPropsWithoutUuidChurn() {
        let a = NveSurfaceRepresentable(componentName: "Card", props: ["title": "Hello", "count": 42])
        let b = NveSurfaceRepresentable(componentName: "Card", props: ["count": 42, "title": "Hello"])
        let c = NveSurfaceRepresentable(componentName: "Card", props: ["title": "Changed", "count": 42])
        XCTAssertEqual(a.propsToken, b.propsToken, "canonicalized props with same content produce equal tokens")
        XCTAssertNotEqual(a.propsToken, c.propsToken, "changed prop value produces unequal token")

        let d1 = NveSurfaceRepresentable(componentName: "Card", directProps: SampleParityProps(title: "A", count: 1))
        let d2 = NveSurfaceRepresentable(componentName: "Card", directProps: SampleParityProps(title: "A", count: 1))
        let d3 = NveSurfaceRepresentable(componentName: "Card", directProps: SampleParityProps(title: "A", count: 2))
        XCTAssertEqual(d1.propsToken, d2.propsToken, "equal direct props produce equal tokens")
        XCTAssertNotEqual(d1.propsToken, d3.propsToken, "changed direct props produce unequal tokens")
    }

    // MARK: 4. 128-Slot `NveSwiftUIComponentRegistry` Dispatch + Phase Ordering + `flatResource` Validation

    @MainActor
    func testSceneRendererDispatchesPaintComponentWithPhaseClipAndFlatResourceValidation() throws {
        let beforeKey = Key64.of("nve.test.paint_before")
        let fgKey = Key64.of("nve.test.paint_fg")
        let blobKind = Key64.of("nve.test.paint_blob")

        var s = SceneBuilder()
        let root = s.node(rect: CGRect(x: 0, y: 0, width: 100, height: 100))
        let beforeNode = s.node(parent: root, rect: CGRect(x: 10, y: 10, width: 40, height: 40))
        let beforeChild = s.node(parent: beforeNode, rect: CGRect(x: 20, y: 20, width: 20, height: 20))
        let badNode = s.node(parent: root, rect: CGRect(x: 60, y: 10, width: 20, height: 20))
        let fgNode = s.node(parent: root, rect: CGRect(x: 10, y: 55, width: 40, height: 35))
        let fgChild = s.node(parent: fgNode, rect: CGRect(x: 15, y: 60, width: 30, height: 25))
        s.setChildren(root, [beforeNode, badNode, fgNode])
        s.setChildren(beforeNode, [beforeChild])
        s.setChildren(fgNode, [fgChild])

        s.visual(root) { SceneBuilder.put(&$0, NveTables.Visual.background, SceneBuilder.rgba(0, 0, 0)) }
        s.visual(beforeChild) { SceneBuilder.put(&$0, NveTables.Visual.background, SceneBuilder.rgba(20, 80, 240)) }
        s.visual(fgChild) { SceneBuilder.put(&$0, NveTables.Visual.background, SceneBuilder.rgba(20, 80, 240)) }

        s.sparse(beforeKey, words: 1, defaults: [0], beforeNode, primary: true) { $0[0] = 7 }
        s.sparse(beforeKey, words: 1, defaults: [0], badNode, primary: true) { $0[0] = 8 }
        s.sparse(fgKey, words: 1, defaults: [0], fgNode, primary: true) { $0[0] = 9 }
        m.scene = s

        let greenBlob: [UInt8] = [16, 200, 64, 255]
        let redBlob: [UInt8] = [240, 30, 30, 255]
        m.resources[7] = greenBlob
        m.resourceKinds[7] = blobKind.value
        m.resources[8] = greenBlob
        m.resourceKinds[8] = Key64.of("nve.res.image_src").value // wrong kind -> rejected
        m.resources[9] = redBlob
        m.resourceKinds[9] = blobKind.value

        let registry = NveSwiftUIComponentRegistry([
            MockPaintComponent(tableKey: beforeKey, phase: .beforeBorders, resourceKind: blobKind),
            MockPaintComponent(tableKey: fgKey, phase: .foreground, resourceKind: blobKind),
        ])
        let controller = try NveSurfaceController(getInterface: noApp, runtimeApi: MockRuntime.api, components: registry)
        controller.store.sync()

        XCTAssertEqual(controller.store.flatResource(7, kind: blobKind), greenBlob)
        XCTAssertNil(controller.store.flatResource(8, kind: blobKind), "wrong FlatResource kind must be rejected")

        let view = Canvas { ctx, _ in NveSceneRenderer.draw(store: controller.store, into: &ctx) }
            .frame(width: 100, height: 100)
        let renderer = ImageRenderer(content: view)
        renderer.scale = 1
        let cg = try XCTUnwrap(renderer.cgImage)

        // beforeBorders paints green inside (10,10)-(50,50) behind blue child at (20,20)-(40,40).
        XCTAssertEqual(pixelAt(cg, x: 14, y: 14).1, 200, accuracy: 3)
        XCTAssertEqual(pixelAt(cg, x: 30, y: 30).2, 240, accuracy: 3)
        // Clipped outside (10,10)-(50,50): stays black root background.
        XCTAssertEqual(pixelAt(cg, x: 54, y: 30).1, 0, accuracy: 2)
        // Bad-kind resource stays black.
        XCTAssertEqual(pixelAt(cg, x: 70, y: 20).1, 0, accuracy: 2)
        // foreground paints red OVER the blue child at (25,70).
        let fgPx = pixelAt(cg, x: 25, y: 70)
        XCTAssertEqual(fgPx.0, 240, accuracy: 3)
        XCTAssertLessThan(fgPx.2, 60)

        // In-place resource rewrite listed in `dirtyResources` invalidates cached blob.
        m.resources[7] = redBlob
        m.frameId = 2
        m.dirtyResources = [7]
        controller.store.sync()
        XCTAssertEqual(controller.store.flatResource(7, kind: blobKind), redBlob)
    }

    // MARK: 5. Typography Parity (`font_family`, `letter_spacing`, `line_height`, `max_lines`, wrapping, decorations)

    @MainActor
    func testTypographyMeasurementAndPaintingParity() throws {
        let measurer = NveCoreTextMeasurer()

        // CSS font-family fallback skips nonexistent family and resolves Menlo.
        let font = try XCTUnwrap(measurer.font(size: 16, weight: 400, italic: false, family: "NonexistentNveFont, Menlo, monospace"))
        let familyName = CTFontCopyFamilyName(font) as String
        XCTAssertEqual(familyName, "Menlo")

        func measureOne(
            _ text: String,
            size: Float,
            maxWidth: CGFloat,
            configure: (inout NveTextParagraphView, inout NveTextRun) -> Void = { _, _ in }
        ) -> CGSize {
            var s = text
            return s.withUTF8 { tb in
                var run = NveTextRun.sized(textLen: UInt32(tb.count), size: size)
                run.line_height_unit = UInt8(NVE_LINE_HEIGHT_AUTO)
                var pv = NveTextParagraphView()
                pv.text = NveStrSlice(ptr: tb.baseAddress, len: tb.count)
                pv.run_count = 1
                configure(&pv, &run)
                return withUnsafePointer(to: &run) { rptr in
                    pv.runs = rptr
                    return measurer.measure(paragraph: pv, maxWidth: maxWidth)
                }
            }
        }

        // Positive letter_spacing widens measured text monotonically.
        let tightSize = measureOne("Typography", size: 16, maxWidth: .infinity)
        let wideSize = measureOne("Typography", size: 16, maxWidth: .infinity) { _, r in
            r.letter_spacing = 6.0
        }
        XCTAssertGreaterThan(wideSize.width, tightSize.width + 30)

        // Explicit line_height increases multi-line height.
        let multiText = "Line one\nLine two\nLine three"
        let normalSize = measureOne(multiText, size: 14, maxWidth: .infinity)
        let tallSize = measureOne(multiText, size: 14, maxWidth: .infinity) { _, r in
            r.line_height_unit = UInt8(NVE_LINE_HEIGHT_POINTS)
            r.line_height = 40.0
        }
        XCTAssertGreaterThan(tallSize.height, normalSize.height + 40)

        // max_lines caps multi-line height cleanly.
        let cappedSize = measureOne(multiText, size: 14, maxWidth: .infinity) { pv, _ in
            pv.max_lines = 1
        }
        XCTAssertLessThan(cappedSize.height, normalSize.height)

        // white_space: nowrap never wraps even at narrow maxWidth; word_break: breakAll min-content < longest word.
        let phrase = "considerably long"
        let fullW = measureOne(phrase, size: 14, maxWidth: .infinity)
        let nwNarrow = measureOne(phrase, size: 14, maxWidth: 30) { pv, _ in
            pv.white_space = UInt8(NVE_WHITE_SPACE_NO_WRAP)
        }
        XCTAssertEqual(nwNarrow.width, fullW.width, accuracy: 1.0)
        XCTAssertEqual(nwNarrow.height, fullW.height, accuracy: 1.0)

        let wordMin = measureOne(phrase, size: 14, maxWidth: 0)
        let charMin = measureOne(phrase, size: 14, maxWidth: 0) { pv, _ in
            pv.word_break = UInt8(NVE_WORD_BREAK_BREAK_ALL)
        }
        XCTAssertGreaterThan(wordMin.width, charMin.width)
        XCTAssertLessThan(wordMin.width, fullW.width)

        // Scene typography inheritance & painting with underline + strikethrough + fontFamily renders non-empty ink.
        var s = SceneBuilder()
        let root = s.node(rect: CGRect(x: 0, y: 0, width: 160, height: 60))
        let label = s.node(parent: root, rect: CGRect(x: 4, y: 4, width: 150, height: 50))
        s.setChildren(root, [label])
        s.visual(root) { SceneBuilder.put(&$0, NveTables.Visual.background, SceneBuilder.rgba(255, 255, 255)) }
        let famSpan = s.str("Menlo, monospace")
        s.typography(root) {
            SceneBuilder.setExplicit(
                &$0,
                NveTables.Typography.fontFamily,
                NveTables.Typography.letterSpacing,
                NveTables.Typography.lineHeight,
                NveTables.Typography.textDecoration,
                NveTables.Typography.whiteSpace,
                NveTables.Typography.wordBreak,
                NveTables.Typography.overflowWrap
            )
            SceneBuilder.put(&$0, NveTables.Typography.fontFamily, famSpan)
            SceneBuilder.put(&$0, NveTables.Typography.letterSpacing, Float(2.0))
            SceneBuilder.put(&$0, NveTables.Typography.lineHeight, Float(28.0).bitPattern & ~3) // points
            SceneBuilder.put(&$0, NveTables.Typography.textDecoration, NveTextDecoration.underline | NveTextDecoration.lineThrough)
            SceneBuilder.put(&$0, NveTables.Typography.whiteSpace, NveWhiteSpace.preWrap.rawValue)
            SceneBuilder.put(&$0, NveTables.Typography.wordBreak, NveWordBreak.breakWord.rawValue)
            SceneBuilder.put(&$0, NveTables.Typography.overflowWrap, NveOverflowWrap.anywhere.rawValue)
        }
        s.text(label, "Decorated")
        m.scene = s

        let controller = try NveSurfaceController(getInterface: noApp, runtimeApi: MockRuntime.api)
        controller.store.sync()
        let resolved = try XCTUnwrap(controller.store.withTables { $0.textStyle(label.index) })
        XCTAssertEqual(resolved.fontFamily, "Menlo, monospace")
        XCTAssertEqual(resolved.letterSpacing, 2.0, accuracy: 0.01)
        XCTAssertEqual(resolved.lineHeight.unit, .points)
        XCTAssertEqual(resolved.lineHeight.value, 28.0, accuracy: 0.1)
        XCTAssertEqual(resolved.decoration, NveTextDecoration.underline | NveTextDecoration.lineThrough)
        XCTAssertEqual(resolved.whiteSpace, .preWrap)
        XCTAssertEqual(resolved.wordBreak, .breakWord)
        XCTAssertEqual(resolved.overflowWrap, .anywhere)

        let canvas = Canvas { ctx, _ in NveSceneRenderer.draw(store: controller.store, into: &ctx) }
            .frame(width: 160, height: 60)
        let renderer = ImageRenderer(content: canvas)
        renderer.scale = 1
        let cg = try XCTUnwrap(renderer.cgImage)
        var darkPixels = 0
        for y in 4..<40 {
            for x in 4..<140 {
                let p = pixelAt(cg, x: x, y: y)
                if p.0 < 120 && p.1 < 120 && p.2 < 120 { darkPixels += 1 }
            }
        }
        XCTAssertGreaterThan(darkPixels, 40, "CoreText painted visible decorated glyphs")
    }

    // MARK: 6. Editable `TextInput` IME + Echo Suppression + Mounted Overlay Skipping

    @MainActor
    func testControlledTextImeGuardEchoSuppressionAndMountedOverlaySkip() throws {
        let state = NveControlledTextState()

        // Initial app publish writes into control.
        XCTAssertTrue(state.shouldApplyAppValue("hello", currentShownText: "", hasMarkedText: false))

        // Start CJK IME composition: emits CompositionStart, NEVER TextChange.
        let start = state.handleUserEdit(newText: "helloni", hasMarkedText: true, markedText: "ni")
        XCTAssertEqual(start, [.compositionStart("ni")])
        XCTAssertTrue(state.isComposing)

        // While marked text is active, app re-render MUST NOT clobber active preedit.
        XCTAssertFalse(state.shouldApplyAppValue("server-reset", currentShownText: "helloni", hasMarkedText: true))

        // Preedit update emits CompositionUpdate only.
        let update = state.handleUserEdit(newText: "hellonihao", hasMarkedText: true, markedText: "nihao")
        XCTAssertEqual(update, [.compositionUpdate("nihao")])

        // Submit (Return) during active composition is suppressed so IME can commit candidate.
        XCTAssertNil(state.handleSubmit(currentText: "hellonihao", hasMarkedText: true))

        // Candidate commit clears marked text -> emits CompositionEnd("你好") + TextChange("hello你好").
        let commit = state.handleUserEdit(newText: "hello你好", hasMarkedText: false, markedText: nil)
        XCTAssertEqual(commit, [.compositionEnd("你好"), .textChange("hello你好")])
        XCTAssertFalse(state.isComposing)

        // Async echo of in-flight edit is absorbed without overwriting caret/typing.
        let typingMore = state.handleUserEdit(newText: "hello你好!", hasMarkedText: false, markedText: nil)
        XCTAssertEqual(typingMore, [.textChange("hello你好!")])
        XCTAssertFalse(state.shouldApplyAppValue("hello你好", currentShownText: "hello你好!", hasMarkedText: false),
                       "stale echo of earlier in-flight edit must not clobber newer typing")
        XCTAssertFalse(state.shouldApplyAppValue("hello你好!", currentShownText: "hello你好!", hasMarkedText: false),
                       "latest in-flight echo absorbed")

        // Genuine app transform (not in-flight) overwrites control.
        XCTAssertTrue(state.shouldApplyAppValue("HELLO", currentShownText: "hello你好!", hasMarkedText: false))

        // Host programmatic writes never emit user edit events.
        let ignored = state.withHostWrite {
            state.handleUserEdit(newText: "HELLO", hasMarkedText: false, markedText: nil)
        }
        XCTAssertTrue(ignored.isEmpty)

        // Synchronous local app answer snaps back rejected/transformed edit.
        _ = state.handleUserEdit(newText: "HELLO9", hasMarkedText: false, markedText: nil)
        XCTAssertEqual(state.reconcileSynchronousAnswer(appValue: "HELLO", hasMarkedText: false), "HELLO")

        // Blur mid-composition emits balanced CompositionEnd("") + Blur.
        XCTAssertEqual(state.handleFocusChange(true), [.focus])
        XCTAssertEqual(state.handleUserEdit(newText: "HELLOz", hasMarkedText: true, markedText: "z"), [.compositionStart("z")])
        XCTAssertEqual(state.handleFocusChange(false), [.compositionEnd(""), .blur])
        XCTAssertFalse(state.isComposing)

        // Submit outside composition emits .submit.
        XCTAssertEqual(state.handleSubmit(currentText: "HELLO", hasMarkedText: false), .submit("HELLO"))

        // Verify `NveSceneStore.textInputs()` and `skipTextInputIds` passive paint skipping.
        var s = SceneBuilder()
        let root = s.node(rect: CGRect(x: 0, y: 0, width: 200, height: 80))
        let input = s.node(parent: root, rect: CGRect(x: 10, y: 10, width: 180, height: 40))
        s.setChildren(root, [input])
        s.visual(root) { SceneBuilder.put(&$0, NveTables.Visual.background, SceneBuilder.rgba(255, 255, 255)) }
        s.visual(input) { SceneBuilder.put(&$0, NveTables.Visual.background, SceneBuilder.rgba(255, 255, 255)) }
        let val = s.str("VISIBLE_TEXT")
        let ph = s.str("Enter...")
        s.sparse(NveTables.TextInput.key, words: NveTables.TextInput.words, defaults: NveTables.TextInput.defaults, input) {
            SceneBuilder.put(&$0, NveTables.TextInput.value, val)
            SceneBuilder.put(&$0, NveTables.TextInput.placeholder, ph)
            SceneBuilder.put(&$0, NveTables.TextInput.readOnly, UInt32(1))
            SceneBuilder.put(&$0, NveTables.TextInput.inputKind, NveInputKind.email.rawValue)
        }
        m.scene = s
        let controller = try NveSurfaceController(getInterface: noApp, runtimeApi: MockRuntime.api)
        controller.store.sync()

        let inputs = controller.store.textInputs()
        XCTAssertEqual(inputs.count, 1)
        XCTAssertEqual(inputs[0].id, input)
        XCTAssertEqual(inputs[0].props.value, "VISIBLE_TEXT")
        XCTAssertEqual(inputs[0].props.placeholder, "Enter...")
        XCTAssertTrue(inputs[0].props.readOnly)
        XCTAssertEqual(inputs[0].props.inputKind, .email)

        func countDarkPixels(skip: Set<NodeId>) throws -> Int {
            let canvas = Canvas { ctx, _ in
                NveSceneRenderer.draw(store: controller.store, into: &ctx, skipTextInputIds: skip)
            }.frame(width: 200, height: 80)
            let r = ImageRenderer(content: canvas)
            r.scale = 1
            let cg = try XCTUnwrap(r.cgImage)
            var count = 0
            for y in 12..<48 {
                for x in 12..<188 {
                    let p = pixelAt(cg, x: x, y: y)
                    if p.0 < 150 && p.1 < 150 && p.2 < 150 { count += 1 }
                }
            }
            return count
        }

        XCTAssertGreaterThan(try countDarkPixels(skip: []), 30, "passive drawTextInput paints when not mounted")
        XCTAssertEqual(try countDarkPixels(skip: [input]), 0, "mounted input skips passive canvas drawTextInput")
    }

    // MARK: 7. Deferred Silent IME Snap-Back & Unmount Race

    #if os(macOS)
    @MainActor
    func testDeferredSilentImeSnapBackAndUnmountedSyncPropsRaceGuard() throws {
        // 1. Silent IME end during update defers dispatch AND snaps back rejected commit via processNativeEdit.
        var s = SceneBuilder()
        let root = s.node(rect: CGRect(x: 0, y: 0, width: 200, height: 80))
        let input = s.node(parent: root, rect: CGRect(x: 0, y: 0, width: 160, height: 40))
        s.setChildren(root, [input])
        let val = s.str("hello")
        s.sparse(NveTables.TextInput.key, words: NveTables.TextInput.words, defaults: NveTables.TextInput.defaults, input) {
            SceneBuilder.put(&$0, NveTables.TextInput.value, val)
            SceneBuilder.put(&$0, NveTables.TextInput.multiline, UInt32(1))
        }
        m.scene = s
        let controller = try NveSurfaceController(surfaceId: 52, getInterface: noApp, runtimeApi: MockRuntime.api)
        controller.store.sync()
        let desc = try XCTUnwrap(controller.store.textInputs().first)
        let coord = NveMacTextInputRepresentable.Coordinator(descriptor: desc, controller: controller)
        let tv = NvePlatformNSTextView(frame: NSRect(x: 0, y: 0, width: 160, height: 40))
        coord.textView = tv
        tv.string = "hello"
        _ = coord.state.shouldApplyAppValue("hello", currentShownText: "hello", hasMarkedText: false)
        _ = coord.state.handleUserEdit(newText: "helloX", hasMarkedText: true, markedText: "X")
        tv.string = "helloX" // Native IME silently ended without callback; app still publishes "hello".
        m.dispatched.removeAll()

        coord.state.deferAppValue("hello")
        coord.scheduleSilentCompositionReconcile()
        XCTAssertTrue(m.dispatched.isEmpty, "silent composition reconcile must not dispatch synchronously")
        RunLoop.main.run(until: Date().addingTimeInterval(0.03))
        XCTAssertEqual(m.dispatched.last?.map(\.kind), [.compositionEnd, .textChange])
        XCTAssertEqual(tv.string, "hello", "rejected silent IME commit snaps back to appValue")

        // 2. Unmounting before queued syncProps runs prevents stale prop push and onEvent restoration.
        let ctrl2 = try NveSurfaceController(surfaceId: 53, getInterface: noApp, runtimeApi: MockRuntime.api)
        m.propCounts.removeAll()
        let win = NSWindow(contentRect: NSRect(x: 0, y: 0, width: 120, height: 60), styleMask: [.borderless], backing: .buffered, defer: false)
        let host = NSHostingView(rootView: NveSurfaceRepresentable(componentName: "Card", props: ["k": 1], controller: ctrl2, onEvent: { _ in }))
        host.frame = NSRect(x: 0, y: 0, width: 120, height: 60)
        win.contentView = host
        host.layoutSubtreeIfNeeded()
        // Immediately unmount BEFORE main queue drains queued syncProps.
        win.contentView = nil
        RunLoop.main.run(until: Date().addingTimeInterval(0.05))
        XCTAssertNil(ctrl2.onEvent, "queued syncProps after onDisappear must not restore controller.onEvent")
        XCTAssertTrue(m.propCounts.isEmpty, "queued syncProps after onDisappear must not push stale props")
    }
    #endif

    // MARK: 8. Shared Component Registry Isolation, Post-Init Repaint, and Representable Forwarding

    @MainActor
    func testSharedComponentRegistryBindsIndependentlyAcrossSurfacesAndNotifiesPostInit() throws {
        let keyA = Key64.of("nve.test.shared_a")
        let keyB = Key64.of("nve.test.shared_b")
        let blobKind = Key64.of("nve.test.shared_blob")
        let compA = MockPaintComponent(tableKey: keyA, phase: .beforeBorders, resourceKind: blobKind)
        let compB = MockPaintComponent(tableKey: keyB, phase: .beforeBorders, resourceKind: blobKind)
        let sharedRegistry = NveSwiftUIComponentRegistry([compA, compB])

        let greenBlob: [UInt8] = [20, 220, 40, 255]
        let blueBlob: [UInt8] = [20, 60, 240, 255]
        m.resources[101] = greenBlob
        m.resourceKinds[101] = blobKind.value
        m.resources[102] = blueBlob
        m.resourceKinds[102] = blobKind.value

        // Surface 60: Visual=slot 0, keyA=slot 1, keyB=slot 2 (tableCount=3, sceneEpoch=0).
        var s1 = SceneBuilder()
        let r1 = s1.node(rect: CGRect(x: 0, y: 0, width: 60, height: 40))
        let n1a = s1.node(parent: r1, rect: CGRect(x: 0, y: 0, width: 30, height: 40))
        let n1b = s1.node(parent: r1, rect: CGRect(x: 30, y: 0, width: 30, height: 40))
        s1.setChildren(r1, [n1a, n1b])
        s1.visual(r1) { SceneBuilder.put(&$0, NveTables.Visual.background, SceneBuilder.rgba(0, 0, 0)) }
        s1.sparse(keyA, words: 1, defaults: [0], n1a, primary: true) { $0[0] = 101 }
        s1.sparse(keyB, words: 1, defaults: [0], n1b, primary: true) { $0[0] = 102 }

        // Surface 61: Visual=slot 0, keyB=slot 1, keyA=slot 2 (SAME tableCount=3, SAME sceneEpoch=0, SWAPPED slots!).
        var s2 = SceneBuilder()
        let r2 = s2.node(rect: CGRect(x: 0, y: 0, width: 60, height: 40))
        let n2b = s2.node(parent: r2, rect: CGRect(x: 0, y: 0, width: 30, height: 40))
        let n2a = s2.node(parent: r2, rect: CGRect(x: 30, y: 0, width: 30, height: 40))
        s2.setChildren(r2, [n2b, n2a])
        s2.visual(r2) { SceneBuilder.put(&$0, NveTables.Visual.background, SceneBuilder.rgba(0, 0, 0)) }
        s2.sparse(keyB, words: 1, defaults: [0], n2b, primary: true) { $0[0] = 102 }
        s2.sparse(keyA, words: 1, defaults: [0], n2a, primary: true) { $0[0] = 101 }

        m.scenesBySurface[60] = s1
        m.scenesBySurface[61] = s2
        let c1 = try NveSurfaceController(surfaceId: 60, getInterface: noApp, runtimeApi: MockRuntime.api, components: sharedRegistry)
        let c2 = try NveSurfaceController(surfaceId: 61, getInterface: noApp, runtimeApi: MockRuntime.api, components: sharedRegistry)
        c1.store.sync()
        c2.store.sync()

        func render(_ store: NveSceneStore) throws -> CGImage {
            let v = Canvas { ctx, _ in NveSceneRenderer.draw(store: store, into: &ctx) }.frame(width: 60, height: 40)
            let r = ImageRenderer(content: v); r.scale = 1
            return try XCTUnwrap(r.cgImage)
        }

        // Draw c1, then c2, then c1 again: neither surface corrupts the other's bound slot LUT.
        let cg1a = try render(c1.store)
        XCTAssertGreaterThan(pixelAt(cg1a, x: 15, y: 20).1, 180, "surface 1 left is green (slot 1 = keyA)")
        XCTAssertGreaterThan(pixelAt(cg1a, x: 45, y: 20).2, 180, "surface 1 right is blue (slot 2 = keyB)")

        let cg2 = try render(c2.store)
        XCTAssertGreaterThan(pixelAt(cg2, x: 15, y: 20).2, 180, "surface 2 left is blue (slot 1 = keyB)")
        XCTAssertGreaterThan(pixelAt(cg2, x: 45, y: 20).1, 180, "surface 2 right is green (slot 2 = keyA)")

        let cg1b = try render(c1.store)
        XCTAssertGreaterThan(pixelAt(cg1b, x: 15, y: 20).1, 180, "surface 1 remains uncorrupted after surface 2 bound")
        XCTAssertGreaterThan(pixelAt(cg1b, x: 45, y: 20).2, 180)

        // Post-init registration bumps @Published componentRevision, invalidates layeredCache, and repaints immediately.
        let lateRegistry = NveSwiftUIComponentRegistry()
        let c3 = try NveSurfaceController(surfaceId: 60, getInterface: noApp, runtimeApi: MockRuntime.api, components: lateRegistry)
        c3.store.sync()
        _ = c3.store.layeredSceneOverlays(includeTextInputs: false, includeSelectableText: false)
        XCTAssertNotNil(c3.store.layeredCache)
        XCTAssertEqual(c3.store.componentRevision, 0)
        let cgBefore = try render(c3.store)
        XCTAssertLessThan(pixelAt(cgBefore, x: 15, y: 20).1, 10, "unregistered component paints black background")

        lateRegistry.register(compA)
        XCTAssertEqual(c3.store.componentRevision, 1, "post-init register must bump componentRevision")
        XCTAssertNil(c3.store.layeredCache, "post-init register must invalidate layeredCache")
        let cgAfter = try render(c3.store)
        XCTAssertGreaterThan(pixelAt(cgAfter, x: 15, y: 20).1, 180, "post-init registered component renders immediately")

        lateRegistry.unregister(tableKey: keyA)
        XCTAssertEqual(c3.store.componentRevision, 2, "unregister must bump componentRevision")
        let cgRemoved = try render(c3.store)
        XCTAssertLessThan(pixelAt(cgRemoved, x: 15, y: 20).1, 10, "unregistered component stops rendering")

        // Both NveSurfaceRepresentable overloads accept and forward `components:`.
        _ = NveSurfaceRepresentable(componentName: "Dyn", props: ["k": 1], components: sharedRegistry)
        _ = NveSurfaceRepresentable(componentName: "Dir", directProps: SampleParityProps(title: "ok", count: 1), components: sharedRegistry)
    }
}
