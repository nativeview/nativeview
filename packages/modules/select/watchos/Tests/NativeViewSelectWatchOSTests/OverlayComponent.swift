import CNvAbi
import CoreGraphics
import Foundation
import NativeViewHost
import NativeViewHostAbi
import NativeViewSelectApple
import NativeViewWatchOS
import NativeViewWatchOSTestSupport
import SwiftUI
import XCTest
@testable import NativeViewSelectWatchOS

final class NvSelectOverlayComponentTests: XCTestCase {
    private var d: NvSwiftUISceneDouble { NvSwiftUISceneDouble.shared }

    override func setUp() {
        super.setUp()
        NvSwiftUISceneDouble.shared.reset()
    }

    @MainActor
    func testSelectOverlayDescriptorEventsSnapbackDisabledAndFallbackPaint() throws {
        let root = d.addNode(rect: CGRect(x: 0, y: 0, width: 240, height: 180))
        let sel = d.addNode(parent: root, rect: CGRect(x: 10, y: 12, width: 180, height: 36))
        let unsel = d.addNode(parent: root, rect: CGRect(x: 10, y: 60, width: 180, height: 36))
        let disParent = d.addNode(parent: root, rect: CGRect(x: 10, y: 108, width: 180, height: 36))
        let disChild = d.addNode(parent: disParent, rect: CGRect(x: 10, y: 108, width: 180, height: 36))
        d.setChildren(root, [sel, unsel, disParent])
        d.setChildren(disParent, [disChild])

        let options = [
            NvSelectOption(value: "us", label: "United States"),
            NvSelectOption(value: "de", label: "Germany", disabled: true),
            NvSelectOption(value: "jp", label: "Japan"),
        ]
        let optBytes = try XCTUnwrap(NvSelectOptionsCodec.encode(options))
        d.resources[11] = (NvSelectOptionsCodec.resourceKind.value, optBytes)

        let ph = d.intern("Choose country")
        let lbl = d.intern("Country")
        d.edit(NvSelectTables.Select.key, words: NvSelectTables.Select.words, sparse: true, defaults: NvSelectTables.Select.defaults, sel, primary: true) {
            NvSwiftUISceneDouble.put(&$0, NvSelectTables.Select.options, 11)
            NvSwiftUISceneDouble.put(&$0, NvSelectTables.Select.selectedIndex, UInt32(bitPattern: 0))
            NvSwiftUISceneDouble.putStr(&$0, NvSelectTables.Select.placeholder, ph)
            NvSwiftUISceneDouble.putStr(&$0, NvSelectTables.Select.label, lbl)
            NvSwiftUISceneDouble.put(&$0, NvSelectTables.Select.tint, Rgba.pack(30, 180, 90))
        }
        d.edit(NvSelectTables.Select.key, words: NvSelectTables.Select.words, sparse: true, defaults: NvSelectTables.Select.defaults, unsel, primary: true) {
            NvSwiftUISceneDouble.put(&$0, NvSelectTables.Select.options, 11)
            NvSwiftUISceneDouble.put(&$0, NvSelectTables.Select.selectedIndex, UInt32(bitPattern: -1))
            NvSwiftUISceneDouble.putStr(&$0, NvSelectTables.Select.placeholder, ph)
        }
        d.edit(NvTables.Interaction.key, words: NvTables.Interaction.words, sparse: true, defaults: NvTables.Interaction.defaults, disParent) {
            NvSwiftUISceneDouble.put(&$0, NvTables.Interaction.disabled, 1)
        }
        d.edit(NvSelectTables.Select.key, words: NvSelectTables.Select.words, sparse: true, defaults: NvSelectTables.Select.defaults, disChild, primary: true) {
            NvSwiftUISceneDouble.put(&$0, NvSelectTables.Select.options, 11)
            NvSwiftUISceneDouble.put(&$0, NvSelectTables.Select.selectedIndex, UInt32(bitPattern: -1))
            NvSwiftUISceneDouble.putStr(&$0, NvSelectTables.Select.placeholder, ph)
        }

        let comp = NvSelectOverlayComponent()
        XCTAssertTrue(comp.paintsOwnChrome)
        let controller = try d.makeController(surfaceId: 401, components: NvSwiftUIComponentRegistry(overlays: [comp]))
        controller.store.sync()

        let selects = controller.store.selects()
        XCTAssertEqual(selects.count, 3)
        XCTAssertEqual(selects[0].id, sel)
        XCTAssertEqual(selects[0].model.options, options)
        XCTAssertEqual(selects[0].model.displayText, "United States")
        XCTAssertFalse(selects[0].isDisabled)
        XCTAssertEqual(selects[1].id, unsel)
        XCTAssertEqual(selects[1].model.displayText, "Choose country")
        XCTAssertEqual(selects[2].id, disChild)
        XCTAssertTrue(selects[2].isDisabled, "ancestor Interaction::disabled must propagate to child select")

        let a11y = Dictionary(uniqueKeysWithValues: controller.store.accessibilityElements().map { ($0.id, $0) })
        XCTAssertEqual(a11y[sel]?.label, "Country")
        XCTAssertEqual(a11y[sel]?.value, "United States")
        XCTAssertEqual(a11y[unsel]?.value, "Choose country")

        // Dispatch selects valid index, blocks disabled option, and blocks ancestor-disabled node (zero @State warnings).
        d.dispatchedBatches.removeAll()
        let view0 = NvSwiftUISelectView(descriptor: selects[0], controller: controller)
        view0.dispatchSelection(1) // disabled option -> blocked
        view0.dispatchSelection(2) // valid option -> dispatched
        NvSwiftUISelectView(descriptor: selects[2], controller: controller).dispatchSelection(2)

        let emitted = d.dispatchedBatches.flatMap { $0 }.filter { $0.record.table == NvSelectTables.Select.key }
        XCTAssertEqual(emitted.count, 1)
        if emitted.count == 1 {
            XCTAssertEqual(emitted[0].record.node, sel.raw)
            XCTAssertEqual(emitted[0].record.tableWords, NvTableWords(
                table: NvSelectTables.Select.key,
                event: NvSelectTables.Select.Event.change.rawValue,
                p0: 2
            ))
        }

        // In-place `nv.res.select_options` mutation (`dirtyResources` + `frameId += 1` + `store.sync()`).
        let updatedOptions = [
            NvSelectOption(value: "fr", label: "France"),
            NvSelectOption(value: "br", label: "Brazil"),
        ]
        d.resources[11] = (NvSelectOptionsCodec.resourceKind.value, try XCTUnwrap(NvSelectOptionsCodec.encode(updatedOptions)))
        d.dirtyResources = [11]
        d.frameId += 1
        controller.store.sync()
        let updatedSelects = controller.store.selects()
        XCTAssertEqual(updatedSelects[0].model.options, updatedOptions)
        XCTAssertEqual(updatedSelects[0].model.displayText, "France")
        d.dirtyResources = []

        // Passive fallback draws white fill + green tinted border/chevron.
        let passive = try XCTUnwrap(nvRenderScene(controller.store, width: 240, height: 140))
        let greenBorder = nvCountPixels(passive, in: CGRect(x: 10, y: 12, width: 180, height: 36)) { r, g, b, _ in
            g > 130 && r < 100 && b < 130
        }
        XCTAssertGreaterThan(greenBorder, 40)

        // Mounted overlay skips canvas fallback cleanly.
        let canvas = Canvas { ctx, _ in
            NvSceneRenderer.draw(store: controller.store, into: &ctx, skipOverlayIds: [sel])
        }.frame(width: 240, height: 140)
        let r = ImageRenderer(content: canvas)
        r.scale = 1
        let skipped = try XCTUnwrap(r.cgImage)
        XCTAssertEqual(nvCountPixels(skipped, in: CGRect(x: 10, y: 12, width: 180, height: 36)) { _, _, _, a in a > 0 }, 0)

        // Render SwiftUI overlay views cleanly.
        for desc in selects {
            let vr = ImageRenderer(content: NvSwiftUISelectView(descriptor: desc, controller: controller))
            vr.scale = 1
            let img = try XCTUnwrap(vr.cgImage)
            XCTAssertGreaterThan(img.width, 0)
            XCTAssertGreaterThan(img.height, 0)
        }
    }

    @MainActor
    func testSelectDefersToVisualChildAndHonorsExplicitZeroRadiusAndRtlChevron() throws {
        let root = d.addNode(rect: CGRect(x: 0, y: 0, width: 220, height: 120))
        let deferSel = d.addNode(parent: root, rect: CGRect(x: 10, y: 10, width: 180, height: 36))
        let visChild = d.addNode(parent: deferSel, rect: CGRect(x: 10, y: 10, width: 180, height: 36))
        let rtlSel = d.addNode(parent: root, rect: CGRect(x: 10, y: 60, width: 180, height: 36))
        let noneChild = d.addNode(parent: rtlSel, rect: CGRect(x: 10, y: 60, width: 180, height: 36))
        d.setChildren(root, [deferSel, rtlSel])
        d.setChildren(deferSel, [visChild])
        d.setChildren(rtlSel, [noneChild])
        d.setDisplayNone(noneChild, true)
        d.setLayoutDirection(rtlSel, UInt8(nvLayoutDirRtl))

        d.edit(NvTables.Visual.key, words: NvTables.Visual.words, sparse: false, defaults: NvTables.Visual.defaults, rtlSel) {
            NvSwiftUISceneDouble.put(&$0, NvTables.Visual.borderRadius, Float(0).bitPattern)
        }
        for n in [deferSel, rtlSel] {
            d.edit(NvSelectTables.Select.key, words: NvSelectTables.Select.words, sparse: true, defaults: NvSelectTables.Select.defaults, n, primary: true) {
                NvSwiftUISceneDouble.put(&$0, NvSelectTables.Select.tint, Rgba.pack(220, 40, 40))
            }
        }
        let controller = try d.makeController(surfaceId: 402, components: NvSwiftUIComponentRegistry(overlays: [NvSelectOverlayComponent()]))
        controller.store.sync()

        let mounted = controller.store.selects()
        XCTAssertEqual(mounted.map(\.id), [rtlSel])
        XCTAssertTrue(mounted[0].isRtl)

        // Verify `hasExplicitZeroBorderRadius` is true for bare `borderRadius == 0`, and RTL mirrors red chevron left.
        XCTAssertEqual(controller.store.withTables { $0.hasExplicitZeroBorderRadius(rtlSel.index) }, true)
        let cg = try XCTUnwrap(nvRenderScene(controller.store, width: 220, height: 120))
        let leftChevron = nvCountPixels(cg, in: CGRect(x: 14, y: 70, width: 24, height: 16)) { r, g, b, _ in r > 160 && g < 100 && b < 100 }
        let rightInterior = nvCountPixels(cg, in: CGRect(x: 160, y: 70, width: 24, height: 16)) { r, g, b, _ in r > 160 && g < 100 && b < 100 }
        XCTAssertGreaterThan(leftChevron, 4, "RTL select must paint chevron on the left")
        XCTAssertEqual(rightInterior, 0, "RTL select must not paint chevron on the right")

        // Setting any other Visual field (e.g. `borderColor`) must flip `hasExplicitZeroBorderRadius` to false,
        // and `Visual::background_fill` resource must paint in `paintFallback` and resolve on descriptor.
        d.resources[41] = (NvBackgroundFillView.resourceKind.value, nvPackU32Words([0, Rgba.pack(20, 40, 230)]))
        d.edit(NvTables.Visual.key, words: NvTables.Visual.words, sparse: false, defaults: NvTables.Visual.defaults, rtlSel) {
            NvSwiftUISceneDouble.put(&$0, NvTables.Visual.borderRadius, Float(0).bitPattern)
            NvSwiftUISceneDouble.put(&$0, NvTables.Visual.borderColor, Rgba.pack(10, 20, 30))
            NvSwiftUISceneDouble.put(&$0, NvTables.Visual.backgroundFill, 41)
        }
        d.frameId += 1
        controller.store.sync()
        XCTAssertEqual(controller.store.withTables { $0.hasExplicitZeroBorderRadius(rtlSel.index) }, false)
        XCTAssertNotNil(controller.store.selects().first?.resolvedBackground)
        let filled = try XCTUnwrap(nvRenderScene(controller.store, width: 220, height: 120))
        let blueInterior = nvPixelAt(filled, x: 100, y: 78)
        XCTAssertGreaterThan(blueInterior.2, 180, "Visual::background_fill must paint blue trigger background")
    }

    @MainActor
    func testSelectMeasureLeafPopupRadiusClampAndLightDarkFallbackColors() throws {
        let comp = NvSelectOverlayComponent()
        var bare = NvLeafMeasureInput()
        bare.known_width = .nan
        bare.known_height = .nan
        bare.avail_width_kind = UInt8(nvAvailSpaceMaxContent)
        bare.avail_height_kind = UInt8(nvAvailSpaceMaxContent)
        let tm = NvLeafTextMeasurer { _, _, _, _ in .zero }
        let measured = try XCTUnwrap(comp.measureLeaf(bare, textMeasurer: tm))
        // No labels: the chrome alone is under the floor, so the trigger is the minimum width.
        XCTAssertEqual(measured.width, CGFloat(NvSelectModel.minWidthPx))
        let chrome = NvSelectModel.paddingXPx * 2 + NvSelectModel.chevronSizePx + NvSelectModel.chevronGapPx
        XCTAssertEqual(NvSelectModel.preferredTriggerWidth(textWidth: 100, paddingX: 0, borderWidth: 0), 100 + chrome)
        // Explicit padding replaces the default padding; the border adds on both sides.
        XCTAssertEqual(
            NvSelectModel.preferredTriggerWidth(textWidth: 100, paddingX: 32, borderWidth: 2),
            100 + NvSelectModel.chevronSizePx + NvSelectModel.chevronGapPx + 32 + 4)
        // The height is the native trigger's own (see `testSelectMeasureLeafSizesToTheNativeMenuTrigger`).
        XCTAssertEqual(measured.height, try XCTUnwrap(NvNativeLeafProbe.idealSize(of: Self.trigger(""))).height)

        var minInput = bare
        minInput.avail_width_kind = UInt8(nvAvailSpaceMinContent)
        let minMeasured = try XCTUnwrap(comp.measureLeaf(minInput, textMeasurer: tm))
        XCTAssertEqual(minMeasured.width, CGFloat(NvSelectModel.minWidthPx))

        // Pill trigger (`borderRadius = 999`) clamps `popupCornerRadius` to `popupMaxRadiusPx` (12).
        let pillDesc = NvSelectDescriptor(
            id: NodeId(index: 1, generation: 0),
            frame: CGRect(x: 0, y: 0, width: 180, height: 48),
            visibleClip: nil,
            model: NvSelectModel(placeholder: "Pick"),
            coreDisabled: false,
            borderRadius: 999
        )
        XCTAssertEqual(pillDesc.popupCornerRadius, CGFloat(NvSelectModel.popupMaxRadiusPx))
        let smallDesc = NvSelectDescriptor(
            id: NodeId(index: 2, generation: 0),
            frame: CGRect(x: 0, y: 0, width: 180, height: 36),
            visibleClip: nil,
            model: NvSelectModel(placeholder: "Pick"),
            coreDisabled: false,
            borderRadius: 4
        )
        XCTAssertEqual(smallDesc.popupCornerRadius, 4)

        let model = NvSelectModel(placeholder: "Pick one")
        let lightRenderer = ImageRenderer(content: Canvas { ctx, sz in
            NvSelectOverlayComponent.draw(model, in: CGRect(origin: .zero, size: sz), isDark: false, into: &ctx)
        }.frame(width: 180, height: 36))
        lightRenderer.scale = 1
        let darkRenderer = ImageRenderer(content: Canvas { ctx, sz in
            NvSelectOverlayComponent.draw(model, in: CGRect(origin: .zero, size: sz), isDark: true, into: &ctx)
        }.frame(width: 180, height: 36))
        darkRenderer.scale = 1

        let lightImg = try XCTUnwrap(lightRenderer.cgImage)
        let darkImg = try XCTUnwrap(darkRenderer.cgImage)
        let lightBg = nvPixelAt(lightImg, x: 120, y: 18)
        let darkBg = nvPixelAt(darkImg, x: 120, y: 18)
        XCTAssertGreaterThan(lightBg.0, 230, "light-mode select background must be white")
        XCTAssertLessThan(darkBg.0, 60, "dark-mode select background must use dark slate (#1E293B)")
        XCTAssertGreaterThan(darkBg.2, darkBg.0, "dark-mode slate background has blue channel > red channel")
    }

    private typealias Row = NvSelectTables.Select

    /// The overlay's own native trigger showing `label`.
    @MainActor
    private static func trigger(_ label: String) -> NvSwiftUISelectMenu {
        NvSwiftUISelectMenu(
            model: NvSelectModel(placeholder: label), cornerRadius: CGFloat(NvSelectModel.cornerRadiusPx),
            onSelect: { _ in })
    }

    /// Measures a trigger over `labels` (`sizing_labels`), `placeholder` and `selected` with a
    /// fixed-width fake text measurer.
    private static func measure(
        _ comp: NvSelectOverlayComponent,
        labels: String,
        placeholder: String = "",
        selected: Int32 = -1,
        _ input: NvLeafMeasureInput = .nvMaxContent
    ) -> CGSize? {
        let tm = NvLeafTextMeasurer { text, _, _, _ in CGSize(width: CGFloat(text.count) * 7, height: 16) }
        return input.nvWithRow(
            words: Int(Row.words),
            strings: [(Row.sizingLabels, labels), (Row.placeholder, placeholder)],
            bits: [(Row.selectedIndex, UInt32(bitPattern: selected))]
        ) { comp.measureLeaf($0, textMeasurer: tm) }
    }

    @MainActor
    func testSelectMeasureLeafSizesToTheNativeMenuTrigger() throws {
        let comp = NvSelectOverlayComponent()
        let longest = "Banana split sundae with extra toppings"
        let labels = "Apple\n\(longest)\nKiwi"
        let native = try XCTUnwrap(NvNativeLeafProbe.idealSize(of: Self.trigger(longest)))
        let minWidth = CGFloat(NvSelectModel.minWidthPx)
        XCTAssertGreaterThan(native.width, minWidth, "the long label must outgrow the minimum width")

        // Selected or not, the trigger fits the longest option label at the native control size.
        let measured = try XCTUnwrap(Self.measure(comp, labels: labels, selected: 0))
        XCTAssertEqual(measured, native)
        #if os(macOS)
        // AppKit's own control height, not the 36 px policy height the measurer used to report.
        XCTAssertLessThan(measured.height, CGFloat(NvSelectModel.defaultHeightPx))
        #endif

        // The placeholder sizes the trigger only while no option is selected.
        let wide = "Choose one of the available fruit options, please"
        let unselected = try XCTUnwrap(Self.measure(comp, labels: labels, placeholder: wide))
        XCTAssertEqual(unselected, try XCTUnwrap(NvNativeLeafProbe.idealSize(of: Self.trigger(wide))))
        XCTAssertGreaterThan(unselected.width, measured.width)
        XCTAssertEqual(try XCTUnwrap(Self.measure(comp, labels: labels, placeholder: wide, selected: 2)), measured)

        // Short labels floor at the minimum width.
        XCTAssertEqual(try XCTUnwrap(Self.measure(comp, labels: "A\nB", selected: 0)).width, minWidth)

        // Explicit padding and border come out of the border box.
        var padded = NvLeafMeasureInput.nvMaxContent
        padded.padding_x = 10
        padded.padding_y = 4
        padded.border_width = 1
        let inset = try XCTUnwrap(Self.measure(comp, labels: labels, selected: 0, padded))
        XCTAssertEqual(inset, CGSize(width: native.width - 12, height: native.height - 6))

        // Min-content shrinks to the minimum width; visual children size the node (fail closed).
        var minInput = NvLeafMeasureInput.nvMaxContent
        minInput.avail_width_kind = UInt8(nvAvailSpaceMinContent)
        XCTAssertEqual(try XCTUnwrap(Self.measure(comp, labels: labels, selected: 0, minInput)).width, minWidth)
        var withChildren = NvLeafMeasureInput.nvMaxContent
        withChildren.flags = nvLeafMeasureHasVisualChildren
        XCTAssertNil(Self.measure(comp, labels: labels, selected: 0, withChildren))

        // Off the main thread SwiftUI cannot lay out: the content rule runs at the last native
        // height this component probed, and at the policy height before any probe.
        let offMain = nvRunOffMainThread {
            (Self.measure(comp, labels: labels, selected: 0),
             Self.measure(NvSelectOverlayComponent(), labels: labels, selected: 0))
        }
        let contentW = CGFloat(NvSelectModel.preferredTriggerWidth(
            textWidth: Double(longest.count * 7), paddingX: 0, borderWidth: 0))
        XCTAssertEqual(offMain.0, CGSize(width: contentW, height: native.height))
        XCTAssertEqual(offMain.1, CGSize(width: contentW, height: CGFloat(NvSelectModel.defaultHeightPx)))
    }
}
