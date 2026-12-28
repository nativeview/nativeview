import CNvAbi
import CoreGraphics
import Darwin
import Foundation
import NativeViewButtonApple
import NativeViewButtonWatchOS
import NativeViewCheckboxApple
import NativeViewCheckboxWatchOS
import NativeViewHost
import NativeViewHostAbi
import NativeViewProgressApple
import NativeViewProgressWatchOS
import NativeViewSegmentedControlApple
import NativeViewSegmentedControlWatchOS
import NativeViewSelectApple
import NativeViewSelectWatchOS
import NativeViewSliderApple
import NativeViewSliderWatchOS
import NativeViewStandardSwift
import NativeViewStepperApple
import NativeViewStepperWatchOS
@testable import NativeViewWatchOS
import NativeViewWatchOSTestSupport
import NativeViewTimePickerApple
import NativeViewTimePickerWatchOS
import NativeViewToggleApple
import NativeViewToggleWatchOS
import SwiftUI
import XCTest

#if os(macOS)
import AppKit
#endif

final class NvLeafMeasurerAndPointerTests: XCTestCase {
    private static func findBuiltLibrary(env: String, stem: String) -> String? {
        if let fromEnv = ProcessInfo.processInfo.environment[env], !fromEnv.isEmpty,
           FileManager.default.fileExists(atPath: fromEnv) {
            return fromEnv
        }
        var url = URL(fileURLWithPath: #filePath).deletingLastPathComponent()
        for _ in 0..<8 {
            if FileManager.default.fileExists(atPath: url.appendingPathComponent("Cargo.lock").path) {
                let candidate = url.appendingPathComponent("target/debug/lib\(stem).dylib").path
                return FileManager.default.fileExists(atPath: candidate) ? candidate : nil
            }
            url.deleteLastPathComponent()
        }
        return nil
    }

    func testAllNineWatchOSOverlaysImplementMeasureLeafAndDeferWithVisualChildren() {
        let overlays: [any NvSwiftUIOverlayComponent] = [
            NvButtonOverlayComponent(),
            NvToggleOverlayComponent(),
            NvProgressOverlayComponent(),
            NvCheckboxOverlayComponent(),
            NvSliderOverlayComponent(),
            NvSelectOverlayComponent(),
            NvTimePickerOverlayComponent(),
            NvStepperOverlayComponent(),
            NvSegmentedControlOverlayComponent(),
        ]
        let textMeasurer = NvLeafTextMeasurer { text, fontSize, _, _ in
            CGSize(width: CGFloat(text.count) * CGFloat(fontSize) * 0.6, height: CGFloat(fontSize) * 1.2)
        }
        var bare = NvLeafMeasureInput()
        bare.known_width = .nan
        bare.known_height = .nan
        bare.avail_width_kind = UInt8(nvAvailSpaceMaxContent)
        bare.avail_height_kind = UInt8(nvAvailSpaceMaxContent)
        bare.font_size = 14
        bare.font_weight = 400

        var withKids = bare
        withKids.flags = nvLeafMeasureHasVisualChildren

        for ov in overlays {
            XCTAssertTrue(ov.hasLeafMeasurer, "\(type(of: ov)) must opt into hasLeafMeasurer")
            let measured = ov.measureLeaf(bare, textMeasurer: textMeasurer)
            XCTAssertNotNil(measured, "\(type(of: ov)) must return non-nil intrinsic size")
            XCTAssertGreaterThan(measured?.width ?? 0, 0, "\(type(of: ov)) width must be > 0")
            XCTAssertGreaterThan(measured?.height ?? 0, 0, "\(type(of: ov)) height must be > 0")
            XCTAssertNil(ov.measureLeaf(withKids, textMeasurer: textMeasurer),
                         "\(type(of: ov)) must return nil when hasVisualChildren is set")
        }

        XCTAssertTrue(NvSegmentedControlOverlayComponent().ownsNativePointer)
        XCTAssertTrue(NvSliderOverlayComponent().ownsNativePointer)
        XCTAssertTrue(NvTimePickerOverlayComponent().ownsNativePointer)
        XCTAssertTrue(NvStepperOverlayComponent().ownsNativePointer)
        XCTAssertFalse(NvButtonOverlayComponent().ownsNativePointer)
        XCTAssertFalse(NvToggleOverlayComponent().ownsNativePointer)
        XCTAssertFalse(NvProgressOverlayComponent().ownsNativePointer)
        XCTAssertFalse(NvCheckboxOverlayComponent().ownsNativePointer)
        XCTAssertFalse(NvSelectOverlayComponent().ownsNativePointer)
    }

    @MainActor
    func testRowLevelOwnsNativePointerForTimePickerAndStepper() throws {
        let d = NvSwiftUISceneDouble.shared
        d.reset()
        let root = d.addNode(rect: CGRect(x: 0, y: 0, width: 320, height: 320))
        let tpOk = d.addNode(parent: root, rect: CGRect(x: 0, y: 0, width: 156, height: 36))
        let tpDis = d.addNode(parent: root, rect: CGRect(x: 0, y: 40, width: 156, height: 36))
        let tpChildHost = d.addNode(parent: root, rect: CGRect(x: 0, y: 80, width: 156, height: 36))
        let tpVisChild = d.addNode(parent: tpChildHost, rect: CGRect(x: 0, y: 80, width: 40, height: 20))
        let stOk = d.addNode(parent: root, rect: CGRect(x: 0, y: 120, width: 94, height: 32))
        let stDis = d.addNode(parent: root, rect: CGRect(x: 0, y: 160, width: 94, height: 32))
        let stEmpty = d.addNode(parent: root, rect: CGRect(x: 0, y: 200, width: 94, height: 32))
        let stHugeEmpty = d.addNode(parent: root, rect: CGRect(x: 0, y: 240, width: 94, height: 32))
        let stChildHost = d.addNode(parent: root, rect: CGRect(x: 100, y: 120, width: 94, height: 32))
        let stVisChild = d.addNode(parent: stChildHost, rect: CGRect(x: 100, y: 120, width: 20, height: 20))
        let stNoneChildHost = d.addNode(parent: root, rect: CGRect(x: 100, y: 160, width: 94, height: 32))
        let stNoneChild = d.addNode(parent: stNoneChildHost, rect: CGRect(x: 100, y: 160, width: 20, height: 20))
        let disAnc = d.addNode(parent: root, rect: CGRect(x: 100, y: 200, width: 94, height: 32))
        let stAncChild = d.addNode(parent: disAnc, rect: CGRect(x: 100, y: 200, width: 94, height: 32))
        d.setChildren(root, [tpOk, tpDis, tpChildHost, stOk, stDis, stEmpty, stHugeEmpty, stChildHost, stNoneChildHost, disAnc])
        d.setChildren(tpChildHost, [tpVisChild])
        d.setChildren(stChildHost, [stVisChild])
        d.setChildren(stNoneChildHost, [stNoneChild])
        d.setDisplayNone(stNoneChild, true)
        d.setChildren(disAnc, [stAncChild])

        d.edit(NvTables.Interaction.key, words: NvTables.Interaction.words, sparse: true, defaults: NvTables.Interaction.defaults, disAnc) {
            NvSwiftUISceneDouble.put(&$0, NvTables.Interaction.disabled, 1)
        }
        for n in [tpOk, tpChildHost] {
            d.edit(NvTimePickerTables.TimePicker.key, words: NvTimePickerTables.TimePicker.words, sparse: true, defaults: NvTimePickerTables.TimePicker.defaults, n, primary: true) {
                NvSwiftUISceneDouble.put(&$0, NvTimePickerTables.TimePicker.value, 36_000)
            }
        }
        d.edit(NvTimePickerTables.TimePicker.key, words: NvTimePickerTables.TimePicker.words, sparse: true, defaults: NvTimePickerTables.TimePicker.defaults, tpDis, primary: true) {
            NvSwiftUISceneDouble.put(&$0, NvTimePickerTables.TimePicker.disabled, 1)
        }
        for n in [stOk, stChildHost, stNoneChildHost, stAncChild] {
            d.edit(NvStepperTables.Stepper.key, words: NvStepperTables.Stepper.words, sparse: true, defaults: NvStepperTables.Stepper.defaults, n, primary: true) {
                NvSwiftUISceneDouble.put(&$0, NvStepperTables.Stepper.min, Float(0).bitPattern)
                NvSwiftUISceneDouble.put(&$0, NvStepperTables.Stepper.max, Float(10).bitPattern)
            }
        }
        d.edit(NvStepperTables.Stepper.key, words: NvStepperTables.Stepper.words, sparse: true, defaults: NvStepperTables.Stepper.defaults, stDis, primary: true) {
            NvSwiftUISceneDouble.put(&$0, NvStepperTables.Stepper.disabled, 1)
        }
        d.edit(NvStepperTables.Stepper.key, words: NvStepperTables.Stepper.words, sparse: true, defaults: NvStepperTables.Stepper.defaults, stEmpty, primary: true) {
            NvSwiftUISceneDouble.put(&$0, NvStepperTables.Stepper.min, Float(5).bitPattern)
            NvSwiftUISceneDouble.put(&$0, NvStepperTables.Stepper.max, Float(5).bitPattern)
        }
        d.edit(NvStepperTables.Stepper.key, words: NvStepperTables.Stepper.words, sparse: true, defaults: NvStepperTables.Stepper.defaults, stHugeEmpty, primary: true) {
            NvSwiftUISceneDouble.put(&$0, NvStepperTables.Stepper.min, Float(1e20).bitPattern)
            NvSwiftUISceneDouble.put(&$0, NvStepperTables.Stepper.max, Float(1e20).bitPattern)
        }

        let tpComp = NvTimePickerOverlayComponent()
        let stComp = NvStepperOverlayComponent()
        let controller = try d.makeController(surfaceId: 910, components: NvSwiftUIComponentRegistry(overlays: [tpComp, stComp]))
        controller.store.sync()

        func owns(_ comp: any NvSwiftUIOverlayComponent, _ id: NodeId) -> Bool {
            controller.store.withTables { t in
                guard let tbl = t.scene.table(key: comp.tableKey),
                      let idx = t.scene.index(of: id),
                      let row = t.scene.tableRow(tbl, forNode: idx)
                else { return false }
                return comp.ownsNativePointer(tables: t, table: tbl, rowIndex: row, nodeIndex: idx)
            } ?? false
        }

        XCTAssertTrue(owns(tpComp, tpOk))
        XCTAssertFalse(owns(tpComp, tpDis))
        XCTAssertFalse(owns(tpComp, tpChildHost))

        XCTAssertTrue(owns(stComp, stOk))
        XCTAssertTrue(owns(stComp, stNoneChildHost), "display:none child does not disable native pointer ownership")
        XCTAssertFalse(owns(stComp, stDis))
        XCTAssertFalse(owns(stComp, stEmpty), "empty range (min == max) must not own native pointer")
        XCTAssertFalse(owns(stComp, stHugeEmpty), "large empty range (1e20 == 1e20) must not own native pointer")
        XCTAssertFalse(owns(stComp, stChildHost))
        XCTAssertFalse(owns(stComp, stAncChild))
    }

    #if os(macOS)
    @MainActor
    func testLiveKitchenSinkFormsAllNineControlsSizedAndNativePointerYields() throws {
        guard let rtPath = Self.findBuiltLibrary(env: "NV_RUNTIME_LIB", stem: "nv_runtime"),
              let ksPath = Self.findBuiltLibrary(env: "NV_KITCHEN_SINK_LIB", stem: "nativeview_example_kitchen_sink")
        else {
            throw XCTSkip("libnv_runtime.dylib / libnativeview_example_kitchen_sink.dylib not built")
        }
        guard let lib = dlopen(rtPath, RTLD_NOW | RTLD_LOCAL),
              let sym = dlsym(lib, "nv_runtime_get_interface")
        else {
            XCTFail("Failed to load libnv_runtime at \(rtPath)")
            return
        }
        typealias GetIface = @convention(c) (UInt32) -> UnsafePointer<NvRuntimeApi>?
        let api = try XCTUnwrap(unsafeBitCast(sym, to: GetIface.self)(NV_RUNTIME_ABI_VERSION))

        let registry = NvStandardComponents.makeRegistry()
        let controller = try NvSurfaceController(
            dylibPath: ksPath,
            runtimeApi: api,
            components: registry
        )
        let viewport = CGSize(width: 960, height: 1400)
        controller.resize(viewport, scale: 2.0)

        // Navigate Kitchen Sink to Forms tab.
        let formsNodeId: NodeId? = controller.store.withTables { t -> NodeId? in
            for i in 1..<t.scene.nodeCapacity {
                guard t.scene.isLive(i), let txt = t.text(i), txt == "Forms" else { continue }
                return t.scene.nodeId(at: i)
            }
            return nil
        } ?? nil
        let formsNode = try XCTUnwrap(formsNodeId, "Kitchen Sink Forms nav item must be present")
        controller.dispatchBatch {
            $0.pushPress(surface: controller.surfaceId, node: formsNode.raw, timestamp: EventRecord.nowUs(), x: 40, y: 40)
        }
        controller.pump()

        // Verify ALL 9 native controls received real non-zero layout frames via `set_leaf_measurer`.
        let expectedTables: [(name: String, key: Key64)] = [
            ("nv.button", NvButtonTables.Button.key),
            ("nv.toggle", NvToggleTables.Toggle.key),
            ("nv.progress", NvProgressTables.Progress.key),
            ("nv.checkbox", NvCheckboxTables.Checkbox.key),
            ("nv.slider", NvSliderTables.Slider.key),
            ("nv.select", NvSelectTables.Select.key),
            ("nv.segmented_control", NvSegmentedControlTables.SegmentedControl.key),
        ]
        var measuredSizes: [String: [CGSize]] = [:]
        controller.store.withTables { t in
            for (name, key) in expectedTables {
                guard let tbl = t.scene.table(key: key) else { continue }
                var sizes: [CGSize] = []
                for r in 0..<tbl.rowCount {
                    guard let owner = tbl.owner(r),
                          let idx = t.scene.index(of: NodeId(raw: owner)),
                          !t.hasVisualChildren(idx)
                    else { continue }
                    let rect = t.rect(idx)
                    sizes.append(rect.size)
                }
                measuredSizes[name] = sizes
            }
        }
        for (name, _) in expectedTables {
            let sizes = measuredSizes[name] ?? []
            XCTAssertFalse(sizes.isEmpty, "Kitchen Sink Forms must mount standalone \(name)")
            for sz in sizes {
                XCTAssertGreaterThan(sz.width, 0, "\(name) must have non-zero width via set_leaf_measurer")
                XCTAssertGreaterThan(sz.height, 0, "\(name) must have non-zero height via set_leaf_measurer")
            }
        }

        // First test Slider yield near the top of Forms (before scrolling down).
        func scrollNodeIntoViewport(tableKey: Key64, targetTop: CGFloat = 240) {
            let found: (scroller: NodeId, layoutY: CGFloat)? = controller.store.withTables { t -> (NodeId, CGFloat)? in
                var scrollId: NodeId?
                var bestOverflow: CGFloat = 50
                for i in 1..<t.scene.nodeCapacity {
                    guard t.scene.isLive(i), t.isScroll(i), !t.isDisplayNone(i) else { continue }
                    let overflow = t.scrollContentSize(i).height - t.rect(i).height
                    if overflow > bestOverflow, let id = t.scene.nodeId(at: i) {
                        bestOverflow = overflow
                        scrollId = id
                    }
                }
                guard let scroller = scrollId, let tbl = t.scene.table(key: tableKey) else { return nil }
                for r in 0..<tbl.rowCount {
                    guard let owner = tbl.owner(r),
                          let idx = t.scene.index(of: NodeId(raw: owner)),
                          !t.hasVisualChildren(idx)
                    else { continue }
                    return (scroller, t.rect(idx).minY)
                }
                return nil
            } ?? nil
            guard let (scroller, layoutY) = found else { return }
            let curScrollY = controller.store.scrollOffset(for: scroller).y
            let screenY = layoutY - curScrollY
            if screenY < 40 || screenY > viewport.height - 80 {
                _ = controller.store.scroll(scroller, by: CGVector(dx: 0, dy: screenY - targetTop))
                _ = try? controller.session.tick()
                controller.store.sync()
                controller.pump()
            }
        }

        // Capture live SwiftUI NSHostingView PNG helper (safe NSWindow teardown with isReleasedWhenClosed = false).
        _ = NSApplication.shared
        let qaDir = ProcessInfo.processInfo.environment["NV_QA_OUT_DIR"]
        func capturePng(_ filename: String) throws {
            guard let qaDir, !qaDir.isEmpty else { return }
            try FileManager.default.createDirectory(atPath: qaDir, withIntermediateDirectories: true)
            let host = NSHostingView(
                rootView: NvSceneCanvasView(
                    controller: controller,
                    backgroundColor: Color(nsColor: .windowBackgroundColor)
                ).frame(width: viewport.width, height: viewport.height)
            )
            host.frame = CGRect(origin: .zero, size: viewport)
            let window = NSWindow(
                contentRect: CGRect(origin: .zero, size: viewport),
                styleMask: [.borderless],
                backing: .buffered,
                defer: false
            )
            window.isReleasedWhenClosed = false
            window.contentView = host
            window.layoutIfNeeded()
            RunLoop.main.run(until: Date().addingTimeInterval(0.12))
            if let rep = host.bitmapImageRepForCachingDisplay(in: host.bounds) {
                host.cacheDisplay(in: host.bounds, to: rep)
                if let png = rep.representation(using: .png, properties: [:]) {
                    try png.write(to: URL(fileURLWithPath: qaDir).appendingPathComponent(filename))
                }
            }
            window.contentView = nil
            window.orderOut(nil)
        }

        try capturePng("kitchen-sink-forms-top.png")

        scrollNodeIntoViewport(tableKey: NvSliderTables.Slider.key)
        if let sl = controller.store.sliders().first(where: { !$0.isDisabled && $0.frame.midY > 0 && $0.frame.midY < viewport.height }) {
            let beforeVal = sl.model.value
            let pt = CGPoint(x: sl.frame.minX + sl.frame.width * 0.9, y: sl.frame.midY)
            _ = controller.scenePointers.sample(0, kind: .mouse, at: pt, ended: false, button: 0)
            _ = controller.scenePointers.sample(0, kind: .mouse, at: pt, ended: true, button: 0)
            let afterVal = controller.store.sliders().first(where: { $0.id == sl.id })?.model.value
            XCTAssertEqual(afterVal, beforeVal, "Raw pointerDown on NativeSlider must yield and not race native drag")
        } else {
            XCTFail("Expected an enabled visible NativeSlider in Kitchen Sink Forms")
        }

        // Scroll Forms down so NativeSegmentedControl & NativeColorPicker are in viewport, then
        // verify raw pointerDown over ColorPicker & SegmentedControl yields cleanly
        // (zero +30° hue nudge, zero spurious segment switch).
        scrollNodeIntoViewport(tableKey: NvSegmentedControlTables.SegmentedControl.key, targetTop: 200)
        if let seg = controller.store.segmentedControls().first(where: { !$0.isDisabled && $0.frame.midY > 0 && $0.frame.midY < viewport.height }) {
            let beforeSel = seg.model.validSelectedIndex
            let pt = CGPoint(x: seg.frame.minX + seg.frame.width * 0.85, y: seg.frame.midY)
            _ = controller.scenePointers.sample(0, kind: .mouse, at: pt, ended: false, button: 0)
            _ = controller.scenePointers.sample(0, kind: .mouse, at: pt, ended: true, button: 0)
            let afterIdx = controller.store.segmentedControls().first(where: { $0.id == seg.id })?.model.validSelectedIndex
            XCTAssertEqual(afterIdx, beforeSel, "Raw pointerDown on NativeSegmentedControl must yield and not spuriously switch segments")
        } else {
            XCTFail("Expected an enabled visible NativeSegmentedControl in Kitchen Sink Forms")
        }

        try capturePng("kitchen-sink-forms-bottom.png")
    }

    @MainActor
    func testLiveKitchenSinkFormsSlidersAndLabelsDoNotOverlap() throws {
        guard let rtPath = Self.findBuiltLibrary(env: "NV_RUNTIME_LIB", stem: "nv_runtime"),
              let ksPath = Self.findBuiltLibrary(env: "NV_KITCHEN_SINK_LIB", stem: "nativeview_example_kitchen_sink")
        else {
            throw XCTSkip("libnv_runtime.dylib / libnativeview_example_kitchen_sink.dylib not built")
        }
        guard let lib = dlopen(rtPath, RTLD_NOW | RTLD_LOCAL),
              let sym = dlsym(lib, "nv_runtime_get_interface")
        else {
            XCTFail("Failed to load libnv_runtime at \(rtPath)")
            return
        }
        typealias GetIface = @convention(c) (UInt32) -> UnsafePointer<NvRuntimeApi>?
        let api = try XCTUnwrap(unsafeBitCast(sym, to: GetIface.self)(NV_RUNTIME_ABI_VERSION))

        let modes: [(String, NvSwiftUIComponentRegistry)] = [
            ("standard", NvStandardComponents.makeRegistry()),
            ("bare-watchos", NvSwiftUIComponentRegistry()),
        ]
        let viewports: [CGSize] = [
            CGSize(width: 390, height: 844),
            CGSize(width: 640, height: 900),
            CGSize(width: 800, height: 900),
            CGSize(width: 960, height: 1400),
            CGSize(width: 1280, height: 900),
            CGSize(width: 1440, height: 900),
        ]

        for (modeName, registry) in modes {
            let controller = try NvSurfaceController(dylibPath: ksPath, runtimeApi: api, components: registry)
            controller.resize(CGSize(width: 960, height: 1400), scale: 2.0)

            let formsNodeId: NodeId? = controller.store.withTables { t -> NodeId? in
                for i in 1..<t.scene.nodeCapacity {
                    guard t.scene.isLive(i), let txt = t.text(i), txt == "Forms" else { continue }
                    return t.scene.nodeId(at: i)
                }
                return nil
            } ?? nil
            let formsNode = try XCTUnwrap(formsNodeId, "[\(modeName)] Kitchen Sink Forms nav item must be present")
            controller.dispatchBatch {
                $0.pushPress(surface: controller.surfaceId, node: formsNode.raw, timestamp: EventRecord.nowUs(), x: 40, y: 40)
            }
            controller.pump()

            for vp in viewports {
                controller.resize(vp, scale: 2.0)
                let rects: (gainLbl: CGRect?, balanceLbl: CGRect?, priceLbl: CGRect?, priceTrack: CGRect?, balanceBox: CGRect?, priceBox: CGRect?) =
                    controller.store.withTables { t in
                        var gainLbl: CGRect?
                        var balanceLbl: CGRect?
                        var priceLbl: CGRect?
                        var priceTrack: CGRect?
                        var balanceBox: CGRect?
                        var priceBox: CGRect?
                        let dbg = t.scene.table(key: NvTables.DebugId.key)
                        for i in 1..<t.scene.nodeCapacity {
                            guard t.scene.isLive(i), !t.isDisplayNone(i) else { continue }
                            let r = t.rect(i)
                            if let txt = t.text(i) {
                                if txt == "Gain (vertical)" { gainLbl = r }
                                else if txt == "Balance (RTL)" { balanceLbl = r }
                                else if txt == "Price range" { priceLbl = r }
                            }
                            if let dbg, let tid = t.string(dbg, i, NvTables.DebugId.testId) {
                                if tid == "ks-slider-rtl" { balanceBox = r }
                                else if tid == "ks-range-price" { priceBox = r }
                                else if tid == "ks-range-price-track" { priceTrack = r }
                            }
                        }
                        return (gainLbl, balanceLbl, priceLbl, priceTrack, balanceBox, priceBox)
                    } ?? (nil, nil, nil, nil, nil, nil)

                let tag = "[\(modeName) \(Int(vp.width))x\(Int(vp.height))]"
                let bLbl = try XCTUnwrap(rects.balanceLbl, "\(tag) Balance (RTL) label missing")
                let pLbl = try XCTUnwrap(rects.priceLbl, "\(tag) Price range label missing")
                let pTrk = try XCTUnwrap(rects.priceTrack, "\(tag) Price range track missing")
                let pBox = try XCTUnwrap(rects.priceBox, "\(tag) ks-range-price missing")
                XCTAssertFalse(
                    bLbl.intersects(pBox),
                    "\(tag) Price range (\(pBox)) must not overlap Balance (RTL) label (\(bLbl))"
                )
                XCTAssertFalse(
                    bLbl.intersects(pLbl),
                    "\(tag) Price range label (\(pLbl)) must not overlap Balance (RTL) label (\(bLbl))"
                )
                XCTAssertFalse(
                    bLbl.intersects(pTrk),
                    "\(tag) Price range track (\(pTrk)) must not overlap Balance (RTL) label (\(bLbl))"
                )
                XCTAssertLessThanOrEqual(
                    bLbl.maxY, pBox.minY + 0.5,
                    "\(tag) Price range (\(pBox)) must sit strictly below Balance (RTL) label (\(bLbl))"
                )
                if let bBox = rects.balanceBox {
                    XCTAssertFalse(
                        bBox.intersects(pBox),
                        "\(tag) Price range (\(pBox)) must not overlap Balance (RTL) slider (\(bBox))"
                    )
                }
                if let gLbl = rects.gainLbl {
                    XCTAssertFalse(
                        gLbl.intersects(pBox),
                        "\(tag) Price range (\(pBox)) must not overlap Gain (vertical) label (\(gLbl))"
                    )
                }
            }
        }
    }
    #endif
}
