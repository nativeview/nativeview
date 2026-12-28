import CNvAbi
import CoreGraphics
import Foundation
import NativeViewHost
import NativeViewHostAbi
import NativeViewSliderApple
import NativeViewWatchOS
import NativeViewWatchOSTestSupport
import SwiftUI
import XCTest
@testable import NativeViewSliderWatchOS

final class NvSliderOverlayComponentTests: XCTestCase {
    private var d: NvSwiftUISceneDouble { NvSwiftUISceneDouble.shared }

    override func setUp() {
        super.setUp()
        NvSwiftUISceneDouble.shared.reset()
    }

    @MainActor
    func testSliderOverlayDescriptorEventsFallbackChromeSkipAndVertical() throws {
        let root = d.addNode(rect: CGRect(x: 0, y: 0, width: 220, height: 140))
        let horiz = d.addNode(parent: root, rect: CGRect(x: 10, y: 20, width: 160, height: 28))
        let vert = d.addNode(parent: root, rect: CGRect(x: 180, y: 10, width: 28, height: 120))
        d.setChildren(root, [horiz, vert])

        let lblVol = d.intern("Volume")
        let lblGain = d.intern("Gain")
        d.edit(NvSliderTables.Slider.key, words: NvSliderTables.Slider.words, sparse: true, defaults: NvSliderTables.Slider.defaults, horiz, primary: true) {
            NvSwiftUISceneDouble.put(&$0, NvSliderTables.Slider.value, Float(50).bitPattern)
            NvSwiftUISceneDouble.put(&$0, NvSliderTables.Slider.min, Float(0).bitPattern)
            NvSwiftUISceneDouble.put(&$0, NvSliderTables.Slider.max, Float(100).bitPattern)
            NvSwiftUISceneDouble.put(&$0, NvSliderTables.Slider.step, Float(5).bitPattern)
            NvSwiftUISceneDouble.putStr(&$0, NvSliderTables.Slider.label, lblVol)
            NvSwiftUISceneDouble.put(&$0, NvSliderTables.Slider.tint, Rgba.pack(30, 200, 90))
        }
        d.edit(NvSliderTables.Slider.key, words: NvSliderTables.Slider.words, sparse: true, defaults: NvSliderTables.Slider.defaults, vert, primary: true) {
            NvSwiftUISceneDouble.put(&$0, NvSliderTables.Slider.value, Float(75).bitPattern)
            NvSwiftUISceneDouble.put(&$0, NvSliderTables.Slider.vertical, 1)
            NvSwiftUISceneDouble.put(&$0, NvSliderTables.Slider.disabled, 1)
            NvSwiftUISceneDouble.putStr(&$0, NvSliderTables.Slider.label, lblGain)
        }

        let comp = NvSliderOverlayComponent()
        XCTAssertTrue(comp.paintsOwnChrome)
        let controller = try d.makeController(surfaceId: 301, components: NvSwiftUIComponentRegistry(overlays: [comp]))
        controller.store.sync()

        let sliders = controller.store.sliders()
        XCTAssertEqual(sliders.count, 2)
        XCTAssertEqual(sliders[0].id, horiz)
        XCTAssertEqual(sliders[0].model.value, 50)
        XCTAssertEqual(sliders[0].model.step, 5)
        XCTAssertFalse(sliders[0].isDisabled)
        XCTAssertEqual(sliders[1].id, vert)
        XCTAssertTrue(sliders[1].model.vertical)
        XCTAssertTrue(sliders[1].isDisabled)

        let a11y = Dictionary(uniqueKeysWithValues: controller.store.accessibilityElements().map { ($0.id, $0) })
        XCTAssertEqual(a11y[horiz]?.label, "Volume")
        XCTAssertEqual(a11y[horiz]?.value, "50")

        // Passive fallback draws green active fill on left half and white thumb at midpoint.
        let passive = try XCTUnwrap(nvRenderScene(controller.store, width: 220, height: 140))
        let fillPx = nvPixelAt(passive, x: 40, y: 34)
        XCTAssertGreaterThan(fillPx.1, 140)
        let thumbPx = nvPixelAt(passive, x: 90, y: 34)
        XCTAssertGreaterThan(thumbPx.0, 200)
        XCTAssertGreaterThan(thumbPx.1, 200)
        XCTAssertGreaterThan(thumbPx.2, 200)

        // Dispatch Change + Commit on enabled slider; disabled slider is blocked.
        d.dispatchedBatches.removeAll()
        let hView = NvSwiftUISliderView(descriptor: sliders[0], controller: controller)
        let vView = NvSwiftUISliderView(descriptor: sliders[1], controller: controller)
        hView.dispatchSliderEvent(.change, rawValue: 63.1)
        hView.dispatchSliderEvent(.commit, rawValue: 63.1)
        vView.dispatchSliderEvent(.change, rawValue: 20.0)

        let emitted = d.dispatchedBatches.flatMap { $0 }.filter { $0.record.table == NvSliderTables.Slider.key }
        XCTAssertEqual(emitted.count, 2)
        if emitted.count == 2 {
            XCTAssertEqual(emitted[0].record.node, horiz.raw)
            XCTAssertEqual(emitted[0].record.tableWords, NvTableWords(
                table: NvSliderTables.Slider.key,
                event: NvSliderTables.Slider.Event.change.rawValue,
                p0: Float(65.0).bitPattern
            ))
            XCTAssertEqual(emitted[1].record.node, horiz.raw)
            XCTAssertEqual(emitted[1].record.tableWords, NvTableWords(
                table: NvSliderTables.Slider.key,
                event: NvSliderTables.Slider.Event.commit.rawValue,
                p0: Float(65.0).bitPattern
            ))
        }

        // Mounted overlay skips canvas fallback cleanly.
        let canvas = Canvas { ctx, _ in
            NvSceneRenderer.draw(store: controller.store, into: &ctx, skipOverlayIds: [horiz])
        }.frame(width: 220, height: 140)
        let r = ImageRenderer(content: canvas)
        r.scale = 1
        let skipped = try XCTUnwrap(r.cgImage)
        XCTAssertEqual(nvCountPixels(skipped, in: CGRect(x: 10, y: 20, width: 160, height: 28)) { _, _, _, a in a > 0 }, 0)

        // Render SwiftUI overlay views (both horizontal and vertical) cleanly.
        for desc in sliders {
            let vr = ImageRenderer(content: NvSwiftUISliderView(descriptor: desc, controller: controller))
            vr.scale = 1
            let img = try XCTUnwrap(vr.cgImage)
            XCTAssertGreaterThan(img.width, 0)
            XCTAssertGreaterThan(img.height, 0)
        }
    }

    @MainActor
    func testSliderDefersToVisualChildButMountsWithDisplayNoneChild() throws {
        let root = d.addNode(rect: CGRect(x: 0, y: 0, width: 200, height: 80))
        let deferSlider = d.addNode(parent: root, rect: CGRect(x: 0, y: 0, width: 160, height: 28))
        let visChild = d.addNode(parent: deferSlider, rect: CGRect(x: 0, y: 0, width: 160, height: 28))
        let noneSlider = d.addNode(parent: root, rect: CGRect(x: 0, y: 40, width: 160, height: 28))
        let noneChild = d.addNode(parent: noneSlider, rect: CGRect(x: 0, y: 40, width: 160, height: 28))
        d.setChildren(root, [deferSlider, noneSlider])
        d.setChildren(deferSlider, [visChild])
        d.setChildren(noneSlider, [noneChild])
        d.setDisplayNone(noneChild, true)

        for n in [deferSlider, noneSlider] {
            d.edit(NvSliderTables.Slider.key, words: NvSliderTables.Slider.words, sparse: true, defaults: NvSliderTables.Slider.defaults, n, primary: true) {
                NvSwiftUISceneDouble.put(&$0, NvSliderTables.Slider.value, Float(50).bitPattern)
            }
        }
        let controller = try d.makeController(surfaceId: 302, components: NvSwiftUIComponentRegistry(overlays: [NvSliderOverlayComponent()]))
        controller.store.sync()

        XCTAssertEqual(controller.store.sliders().map(\.id), [noneSlider])
    }

    @MainActor
    func testSliderSnapbackNonDividingStepStaleClearDegenerateAncestorDisabledAndPadding() throws {
        let root = d.addNode(rect: CGRect(x: 0, y: 0, width: 220, height: 120))
        let nonDiv = d.addNode(parent: root, rect: CGRect(x: 10, y: 10, width: 160, height: 36))
        let degenEq = d.addNode(parent: root, rect: CGRect(x: 10, y: 50, width: 100, height: 24))
        let degenNan = d.addNode(parent: root, rect: CGRect(x: 120, y: 50, width: 80, height: 24))
        let disParent = d.addNode(parent: root, rect: CGRect(x: 10, y: 80, width: 160, height: 28))
        let disChild = d.addNode(parent: disParent, rect: CGRect(x: 10, y: 80, width: 160, height: 28))
        d.setChildren(root, [nonDiv, degenEq, degenNan, disParent])
        d.setChildren(disParent, [disChild])

        d.edit(NvTables.Layout.key, words: NvTables.Layout.words, sparse: false, defaults: NvTables.Layout.defaults, nonDiv) {
            let p20 = Float(20).bitPattern & ~nvLengthTagMask
            NvSwiftUISceneDouble.put(&$0, NvTables.Layout.paddingLeft, p20)
            NvSwiftUISceneDouble.put(&$0, NvTables.Layout.paddingRight, p20)
        }
        d.edit(NvSliderTables.Slider.key, words: NvSliderTables.Slider.words, sparse: true, defaults: NvSliderTables.Slider.defaults, nonDiv, primary: true) {
            NvSwiftUISceneDouble.put(&$0, NvSliderTables.Slider.value, Float(3).bitPattern)
            NvSwiftUISceneDouble.put(&$0, NvSliderTables.Slider.min, Float(0).bitPattern)
            NvSwiftUISceneDouble.put(&$0, NvSliderTables.Slider.max, Float(10).bitPattern)
            NvSwiftUISceneDouble.put(&$0, NvSliderTables.Slider.step, Float(3).bitPattern)
            NvSwiftUISceneDouble.put(&$0, NvSliderTables.Slider.tint, Rgba.pack(30, 190, 90))
        }
        d.edit(NvSliderTables.Slider.key, words: NvSliderTables.Slider.words, sparse: true, defaults: NvSliderTables.Slider.defaults, degenEq, primary: true) {
            NvSwiftUISceneDouble.put(&$0, NvSliderTables.Slider.min, Float(50).bitPattern)
            NvSwiftUISceneDouble.put(&$0, NvSliderTables.Slider.max, Float(50).bitPattern)
            NvSwiftUISceneDouble.put(&$0, NvSliderTables.Slider.value, Float(50).bitPattern)
        }
        d.edit(NvSliderTables.Slider.key, words: NvSliderTables.Slider.words, sparse: true, defaults: NvSliderTables.Slider.defaults, degenNan, primary: true) {
            NvSwiftUISceneDouble.put(&$0, NvSliderTables.Slider.min, Float.nan.bitPattern)
            NvSwiftUISceneDouble.put(&$0, NvSliderTables.Slider.max, Float.infinity.bitPattern)
        }
        d.edit(NvTables.Interaction.key, words: NvTables.Interaction.words, sparse: true, defaults: NvTables.Interaction.defaults, disParent) {
            NvSwiftUISceneDouble.put(&$0, NvTables.Interaction.disabled, 1)
        }
        d.edit(NvSliderTables.Slider.key, words: NvSliderTables.Slider.words, sparse: true, defaults: NvSliderTables.Slider.defaults, disChild, primary: true) {
            NvSwiftUISceneDouble.put(&$0, NvSliderTables.Slider.value, Float(40).bitPattern)
        }

        let controller = try d.makeController(surfaceId: 303, components: NvSwiftUIComponentRegistry(overlays: [NvSliderOverlayComponent()]))
        controller.store.sync()
        let sliders = controller.store.sliders()
        XCTAssertEqual(sliders.count, 4)
        XCTAssertTrue(sliders[0].hasValidSpan && !sliders[0].isDisabled)
        XCTAssertFalse(sliders[1].hasValidSpan, "min == max must mark !hasValidSpan")
        XCTAssertFalse(sliders[2].hasValidSpan, "NaN/Inf bounds must mark !hasValidSpan")
        XCTAssertTrue(sliders[3].isDisabled, "ancestor Interaction::disabled must propagate to child slider")

        // Binding set quantizes non-dividing step=3 -> max=10, controlled binding getter stays at 3 (snapback),
        // handleEditingChanged(false) commits 10 then clears stale lastInteractedValue.
        d.dispatchedBatches.removeAll()
        let view = NvSwiftUISliderView(descriptor: sliders[0], controller: controller)
        let binding = view.makeValueBinding()
        binding.wrappedValue = 10.0
        XCTAssertEqual(binding.wrappedValue, 3.0, "rejected drag keeps controlled binding getter at scene value")
        view.handleEditingChanged(false)
        // Second commit without drag must commit controlled scene value (3.0), not stale 10.0.
        view.handleEditingChanged(false)

        // Degenerate and ancestor-disabled sliders dispatch zero events.
        NvSwiftUISliderView(descriptor: sliders[1], controller: controller).makeValueBinding().wrappedValue = 50
        NvSwiftUISliderView(descriptor: sliders[2], controller: controller).makeValueBinding().wrappedValue = 0
        NvSwiftUISliderView(descriptor: sliders[3], controller: controller).makeValueBinding().wrappedValue = 80

        let emitted = d.dispatchedBatches.flatMap { $0 }.filter { $0.record.table == NvSliderTables.Slider.key }
        XCTAssertEqual(emitted.count, 3)
        if emitted.count == 3 {
            XCTAssertEqual(emitted[0].record.tableWords, NvTableWords(table: NvSliderTables.Slider.key, event: NvSliderTables.Slider.Event.change.rawValue, p0: Float(10).bitPattern))
            XCTAssertEqual(emitted[1].record.tableWords, NvTableWords(table: NvSliderTables.Slider.key, event: NvSliderTables.Slider.Event.commit.rawValue, p0: Float(10).bitPattern))
            XCTAssertEqual(emitted[2].record.tableWords, NvTableWords(table: NvSliderTables.Slider.key, event: NvSliderTables.Slider.Event.commit.rawValue, p0: Float(3).bitPattern))
        }

        // Padding=20 on left/right keeps left padding strip clear of slider fill.
        let cg = try XCTUnwrap(nvRenderScene(controller.store, width: 220, height: 120))
        let padStrip = nvPixelAt(cg, x: 15, y: 28)
        XCTAssertEqual(padStrip.3, 0, "contentRect paddingLeft=20 keeps left padding strip clear of slider rail")
    }

    @MainActor
    func testSliderMeasureLeafGeometryAndDisabledTintFallback() throws {
        let comp = NvSliderOverlayComponent()
        var bare = NvLeafMeasureInput()
        bare.known_width = .nan
        bare.known_height = .nan
        bare.avail_width_kind = UInt8(nvAvailSpaceMaxContent)
        bare.avail_height_kind = UInt8(nvAvailSpaceMaxContent)
        let tm = NvLeafTextMeasurer { _, _, _, _ in .zero }
        let measured = try XCTUnwrap(comp.measureLeaf(bare, textMeasurer: tm))
        XCTAssertEqual(measured.width, CGFloat(NvSliderModel.defaultLengthPx))
        XCTAssertGreaterThanOrEqual(measured.height, CGFloat(NvSliderModel.thicknessPx))

        var minInput = bare
        minInput.avail_width_kind = UInt8(nvAvailSpaceMinContent)
        let minMeasured = try XCTUnwrap(comp.measureLeaf(minInput, textMeasurer: tm))
        XCTAssertEqual(minMeasured.width, CGFloat(NvSliderModel.thumbDiameterPx))

        // Vertical slider preserves its intrinsic default length across MinContent/Definite
        // available height probes (preventing flex-wrap ComputeSize/PerformLayout overlap) while
        // still honoring an explicit known_height.
        var vertRow = NvSliderTables.Slider.defaults
        NvSwiftUISceneDouble.put(&vertRow, NvSliderTables.Slider.vertical, 1)
        try vertRow.withUnsafeBufferPointer { buf in
            var vertIn = bare
            vertIn.row_words = buf.baseAddress
            vertIn.row_word_count = UInt32(buf.count)
            vertIn.avail_height_kind = UInt8(nvAvailSpaceMinContent)
            let vMin = try XCTUnwrap(comp.measureLeaf(vertIn, textMeasurer: tm))
            XCTAssertEqual(vMin.height, CGFloat(NvSliderModel.defaultLengthPx))

            vertIn.avail_height_kind = UInt8(nvAvailSpaceDefinite)
            vertIn.avail_height = 40
            let vDef = try XCTUnwrap(comp.measureLeaf(vertIn, textMeasurer: tm))
            XCTAssertEqual(vDef.height, CGFloat(NvSliderModel.defaultLengthPx))

            vertIn.known_height = 96
            let vKnown = try XCTUnwrap(comp.measureLeaf(vertIn, textMeasurer: tm))
            XCTAssertEqual(vKnown.height, 96)
        }

        // Enabled slider paints vivid accent fill (#2563EB); disabled paints muted slate (#94A3B8 @ 50%).
        let enabledModel = NvSliderModel(value: 50, min: 0, max: 100, disabled: false)
        let disabledModel = NvSliderModel(value: 50, min: 0, max: 100, disabled: true)
        let enRenderer = ImageRenderer(content: Canvas { ctx, sz in
            NvSliderOverlayComponent.draw(enabledModel, in: CGRect(origin: .zero, size: sz), into: &ctx)
        }.frame(width: 160, height: 28))
        enRenderer.scale = 1
        let disRenderer = ImageRenderer(content: Canvas { ctx, sz in
            NvSliderOverlayComponent.draw(disabledModel, in: CGRect(origin: .zero, size: sz), into: &ctx)
        }.frame(width: 160, height: 28))
        disRenderer.scale = 1

        let enImg = try XCTUnwrap(enRenderer.cgImage)
        let disImg = try XCTUnwrap(disRenderer.cgImage)
        let enFill = nvPixelAt(enImg, x: 30, y: 14)
        let disFill = nvPixelAt(disImg, x: 30, y: 14)
        XCTAssertGreaterThan(enFill.2, 180, "enabled slider active rail uses vivid accent blue")
        XCTAssertLessThan(enFill.0, 80)
        XCTAssertLessThan(disFill.3, 180, "disabled slider active rail uses 50% alpha muted disabled color")
        XCTAssertNotEqual(enFill.2, disFill.2)
    }

    @MainActor
    func testFluidTicksNeutralValueStretchDispatchAndFallbackPaint() throws {
        let root = d.addNode(rect: CGRect(x: 0, y: 0, width: 200, height: 80))
        let fluid = d.addNode(parent: root, rect: CGRect(x: 10, y: 10, width: 160, height: 28))
        let disFluid = d.addNode(parent: root, rect: CGRect(x: 10, y: 44, width: 160, height: 28))
        d.setChildren(root, [fluid, disFluid])

        d.edit(NvSliderTables.Slider.key, words: NvSliderTables.Slider.words, sparse: true, defaults: NvSliderTables.Slider.defaults, fluid, primary: true) {
            NvSwiftUISceneDouble.put(&$0, NvSliderTables.Slider.value, Float(75).bitPattern)
            NvSwiftUISceneDouble.put(&$0, NvSliderTables.Slider.min, Float(0).bitPattern)
            NvSwiftUISceneDouble.put(&$0, NvSliderTables.Slider.max, Float(100).bitPattern)
            NvSwiftUISceneDouble.put(&$0, NvSliderTables.Slider.style, NvSliderTables.Values.SliderStyle.fluid.rawValue)
            NvSwiftUISceneDouble.put(&$0, NvSliderTables.Slider.neutralValue, Float(50).bitPattern)
            NvSwiftUISceneDouble.put(&$0, NvSliderTables.Slider.tickCount, 5)
            NvSwiftUISceneDouble.put(&$0, NvSliderTables.Slider.snapToTicks, 1)
            NvSwiftUISceneDouble.put(&$0, NvSliderTables.Slider.tint, Rgba.pack(30, 200, 90))
        }
        d.edit(NvSliderTables.Slider.key, words: NvSliderTables.Slider.words, sparse: true, defaults: NvSliderTables.Slider.defaults, disFluid, primary: true) {
            NvSwiftUISceneDouble.put(&$0, NvSliderTables.Slider.value, Float(50).bitPattern)
            NvSwiftUISceneDouble.put(&$0, NvSliderTables.Slider.style, NvSliderTables.Values.SliderStyle.fluid.rawValue)
            NvSwiftUISceneDouble.put(&$0, NvSliderTables.Slider.disabled, 1)
        }

        let controller = try d.makeController(surfaceId: 304, components: NvSwiftUIComponentRegistry(overlays: [NvSliderOverlayComponent()]))
        controller.store.sync()

        let sliders = controller.store.sliders()
        XCTAssertEqual(sliders.count, 2)
        XCTAssertTrue(sliders[0].model.isFluid)
        XCTAssertEqual(sliders[0].model.neutralValue, 50)
        XCTAssertEqual(sliders[0].model.tickCount, 5)
        XCTAssertTrue(sliders[0].model.snapToTicks)

        // Tick-snapping dispatch + stretch dispatch + deduplication + zero settle + disabled guard.
        d.dispatchedBatches.removeAll()
        let view = NvSwiftUISliderView(descriptor: sliders[0], controller: controller)
        let disView = NvSwiftUISliderView(descriptor: sliders[1], controller: controller)
        view.dispatchSliderEvent(.change, rawValue: 64.0)  // snaps to 75 on 5 ticks [0,25,50,75,100]
        let stretchVal = NvSliderModel.rubberBandStretch(overscrollPx: 24)
        view.dispatchStretch(stretchVal)
        view.dispatchStretch(stretchVal)  // deduplicated
        view.dispatchStretch(0)
        disView.dispatchStretch(stretchVal)  // blocked by disabled

        let emitted = d.dispatchedBatches.flatMap { $0 }.filter { $0.record.table == NvSliderTables.Slider.key }
        XCTAssertEqual(emitted.count, 3)
        if emitted.count == 3 {
            XCTAssertEqual(emitted[0].record.tableWords, NvTableWords(table: NvSliderTables.Slider.key, event: NvSliderTables.Slider.Event.change.rawValue, p0: Float(75).bitPattern))
            XCTAssertEqual(emitted[1].record.tableWords, NvTableWords(table: NvSliderTables.Slider.key, event: NvSliderTables.Slider.Event.stretch.rawValue, p0: stretchVal.bitPattern))
            XCTAssertEqual(emitted[2].record.tableWords, NvTableWords(table: NvSliderTables.Slider.key, event: NvSliderTables.Slider.Event.stretch.rawValue, p0: Float(0).bitPattern))
        }

        // Fallback paint draws bidirectional fill [50%, 75%] (green at x=110, unfilled track at x=30) without thumb.
        let passive = try XCTUnwrap(nvRenderScene(controller.store, width: 200, height: 80))
        let leftUnfilled = nvPixelAt(passive, x: 40, y: 24)
        let midFilled = nvPixelAt(passive, x: 110, y: 24)
        XCTAssertGreaterThan(midFilled.1, 140, "bidirectional fluid fill between neutral=50 and value=75 must be green")
        XCTAssertGreaterThan(leftUnfilled.0, 180, "track left of neutral=50 remains unfilled light track color")

        // Render SwiftUI fluid + ticks + neutral view cleanly.
        let vr = ImageRenderer(content: NvSwiftUISliderView(descriptor: sliders[0], controller: controller))
        vr.scale = 1
        let img = try XCTUnwrap(vr.cgImage)
        XCTAssertGreaterThan(img.width, 0)
        XCTAssertGreaterThan(img.height, 0)

        // Mid-drag disable still delivers Stretch(0) settle while blocking non-zero stretch.
        d.dispatchedBatches.removeAll()
        let activeStretch = NvSliderModel.rubberBandStretch(overscrollPx: 30)
        view.dispatchStretch(activeStretch)
        let disabledMidDrag = NvSliderDescriptor(
            id: sliders[0].id,
            frame: sliders[0].frame,
            visibleClip: sliders[0].visibleClip,
            model: sliders[0].model,
            coreDisabled: true
        )
        let midDisabledView = NvSwiftUISliderView(descriptor: disabledMidDrag, controller: controller)
        midDisabledView.interaction.lastStretch = activeStretch
        midDisabledView.dispatchStretch(activeStretch * 0.5)  // non-zero blocked when disabled
        midDisabledView.dispatchStretch(0)  // zero settle allowed even when disabled
        let settleEvents = d.dispatchedBatches.flatMap { $0 }.filter { $0.record.table == NvSliderTables.Slider.key }
        XCTAssertEqual(settleEvents.count, 2)
        if settleEvents.count == 2 {
            XCTAssertEqual(settleEvents[0].record.tableWords, NvTableWords(table: NvSliderTables.Slider.key, event: NvSliderTables.Slider.Event.stretch.rawValue, p0: activeStretch.bitPattern))
            XCTAssertEqual(settleEvents[1].record.tableWords, NvTableWords(table: NvSliderTables.Slider.key, event: NvSliderTables.Slider.Event.stretch.rawValue, p0: Float(0).bitPattern))
        }

        // RTL default/fluid fallback paint, vertical bottom-aligned fill, and bounded max tickCount=65535.
        let rtlDefault = NvSliderModel(value: 25, min: 0, max: 100, tint: Rgba(r: 30, g: 200, b: 90, a: 255), tickCount: 5)
        let rtlRenderer = ImageRenderer(content: Canvas { ctx, sz in
            NvSliderOverlayComponent.draw(rtlDefault, in: CGRect(origin: .zero, size: sz), isRtl: true, into: &ctx)
        }.frame(width: 160, height: 28))
        rtlRenderer.scale = 1
        let rtlImg = try XCTUnwrap(rtlRenderer.cgImage)
        XCTAssertGreaterThan(nvPixelAt(rtlImg, x: 148, y: 14).1, 140, "RTL default fill anchors to right edge")
        XCTAssertGreaterThan(nvPixelAt(rtlImg, x: 16, y: 14).0, 180, "RTL default left side remains unfilled track")

        let vertModel = NvSliderModel(value: 50, min: 0, max: 100, vertical: true, tint: Rgba(r: 30, g: 200, b: 90, a: 255), tickCount: 65535)
        let vertRenderer = ImageRenderer(content: Canvas { ctx, sz in
            NvSliderOverlayComponent.draw(vertModel, in: CGRect(origin: .zero, size: sz), into: &ctx)
        }.frame(width: 28, height: 120))
        vertRenderer.scale = 1
        let vertImg = try XCTUnwrap(vertRenderer.cgImage)
        XCTAssertGreaterThan(nvPixelAt(vertImg, x: 14, y: 116).1, 140, "default vertical slider fill reaches bottom edge")
    }

    @MainActor
    func testDescriptorCapturesEffectiveRtlDirection() throws {
        let root = d.addNode(rect: CGRect(x: 0, y: 0, width: 220, height: 100))
        let ltr = d.addNode(parent: root, rect: CGRect(x: 10, y: 10, width: 160, height: 28))
        let rtl = d.addNode(parent: root, rect: CGRect(x: 10, y: 50, width: 160, height: 28))
        d.setChildren(root, [ltr, rtl])
        d.edit(NvTables.Layout.key, words: NvTables.Layout.words, sparse: false, defaults: NvTables.Layout.defaults, rtl) {
            NvSwiftUISceneDouble.put(&$0, NvTables.Layout.direction, UInt32(NV_DIRECTION_RTL))
        }
        for n in [ltr, rtl] {
            d.edit(NvSliderTables.Slider.key, words: NvSliderTables.Slider.words, sparse: true, defaults: NvSliderTables.Slider.defaults, n, primary: true) {
                NvSwiftUISceneDouble.put(&$0, NvSliderTables.Slider.value, Float(30).bitPattern)
            }
        }
        let controller = try d.makeController(surfaceId: 305, components: NvSwiftUIComponentRegistry(overlays: [NvSliderOverlayComponent()]))
        controller.store.sync()
        let sliders = controller.store.sliders()
        XCTAssertEqual(sliders.count, 2)
        XCTAssertFalse(sliders[0].isRtl)
        XCTAssertTrue(sliders[1].isRtl)
    }
}
