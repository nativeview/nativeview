import CNvAbi
import CoreGraphics
import Foundation
import NativeViewColorPickerApple
import NativeViewColorPickerSwiftUI
import NativeViewHost
import NativeViewSegmentedControlApple
import NativeViewSegmentedControlSwiftUI
import NativeViewStandardSwift
import NativeViewSwiftUI
import NativeViewSwiftUITestSupport
import SwiftUI
import XCTest

#if os(macOS)
import AppKit
#endif

final class NvStandardSegmentedAndColorPickerTests: XCTestCase {
    override func setUp() {
        super.setUp()
        NvSwiftUISceneDouble.shared.reset()
    }

    @MainActor
    func testStandardComponentsMountsAndPaintsSegmentedControlAndColorPickerEndToEnd() throws {
        let d = NvSwiftUISceneDouble.shared
        let root = d.addNode(rect: CGRect(x: 0, y: 0, width: 380, height: 60))
        let seg = d.addNode(parent: root, rect: CGRect(x: 10, y: 14, width: 220, height: 32))
        let cp = d.addNode(parent: root, rect: CGRect(x: 244, y: 14, width: 120, height: 32))
        d.setChildren(root, [seg, cp])

        let optBytes = try XCTUnwrap(NvSegmentedOptionsCodec.encode([
            NvSegmentOption(value: "day", label: "Day"),
            NvSegmentOption(value: "week", label: "Week", disabled: true),
            NvSegmentOption(value: "month", label: "Month"),
        ]))
        d.resources[61] = (NvSegmentedOptionsCodec.resourceKind.value, optBytes)
        d.edit(
            NvSegmentedControlTables.SegmentedControl.key,
            words: NvSegmentedControlTables.SegmentedControl.words,
            sparse: true,
            defaults: NvSegmentedControlTables.SegmentedControl.defaults,
            seg,
            primary: true
        ) {
            NvSwiftUISceneDouble.put(&$0, NvSegmentedControlTables.SegmentedControl.options, 61)
            NvSwiftUISceneDouble.put(&$0, NvSegmentedControlTables.SegmentedControl.selectedIndex, UInt32(bitPattern: 0))
            NvSwiftUISceneDouble.put(&$0, NvSegmentedControlTables.SegmentedControl.tint, Rgba.pack(30, 190, 90))
        }
        d.edit(
            NvColorPickerTables.ColorPicker.key,
            words: NvColorPickerTables.ColorPicker.words,
            sparse: true,
            defaults: NvColorPickerTables.ColorPicker.defaults,
            cp,
            primary: true
        ) {
            NvSwiftUISceneDouble.put(&$0, NvColorPickerTables.ColorPicker.value, Rgba.pack(30, 120, 240))
            NvSwiftUISceneDouble.put(&$0, NvColorPickerTables.ColorPicker.supportsAlpha, 0)
        }

        let controller = try d.makeController(surfaceId: 65, components: NvStandardComponents.makeRegistry())
        controller.store.sync()
        XCTAssertEqual(controller.store.segmentedControls().count, 1)
        XCTAssertEqual(controller.store.segmentedControls()[0].model.displayText, "Day")
        XCTAssertEqual(controller.store.colorPickers().count, 1)
        XCTAssertEqual(controller.store.colorPickers()[0].model.hexString, "#1e78f0")

        let cg = try XCTUnwrap(nvRenderScene(controller.store, width: 380, height: 60))
        let greenPx = nvCountPixels(cg, in: CGRect(x: 10, y: 14, width: 220, height: 32)) { r, g, b, _ in
            g > 130 && r < 100 && b < 130
        }
        let bluePx = nvCountPixels(cg, in: CGRect(x: 244, y: 14, width: 120, height: 32)) { r, _, b, _ in
            b > 170 && r < 100
        }
        XCTAssertGreaterThan(greenPx, 100)
        XCTAssertGreaterThan(bluePx, 100)
    }

    #if os(macOS)
    @MainActor
    func testStandardComponentsMountsSegmentedControlAndColorPickerLiveInHostingView() throws {
        let _ = NSApplication.shared
        let d = NvSwiftUISceneDouble.shared

        let root = d.addNode(rect: CGRect(x: 0, y: 0, width: 420, height: 220))
        let segLtr = d.addNode(parent: root, rect: CGRect(x: 20, y: 20, width: 260, height: 32))
        let segRtl = d.addNode(parent: root, rect: CGRect(x: 20, y: 68, width: 260, height: 32))
        let cpOpaque = d.addNode(parent: root, rect: CGRect(x: 20, y: 118, width: 64, height: 32))
        let cpAlpha = d.addNode(parent: root, rect: CGRect(x: 104, y: 118, width: 64, height: 32))
        let cpDisabled = d.addNode(parent: root, rect: CGRect(x: 188, y: 118, width: 64, height: 32))
        d.setChildren(root, [segLtr, segRtl, cpOpaque, cpAlpha, cpDisabled])
        d.setLayoutDirection(segRtl, UInt8(nvLayoutDirRtl))

        let optBytes = try XCTUnwrap(NvSegmentedOptionsCodec.encode([
            NvSegmentOption(value: "day", label: "Day"),
            NvSegmentOption(value: "week", label: "Week", disabled: true),
            NvSegmentOption(value: "month", label: "Month"),
        ]))
        d.resources[62] = (NvSegmentedOptionsCodec.resourceKind.value, optBytes)

        let segLabel = d.intern("Period")
        for (node, selIdx) in [(segLtr, 0), (segRtl, 2)] {
            d.edit(
                NvSegmentedControlTables.SegmentedControl.key,
                words: NvSegmentedControlTables.SegmentedControl.words,
                sparse: true,
                defaults: NvSegmentedControlTables.SegmentedControl.defaults,
                node,
                primary: true
            ) {
                NvSwiftUISceneDouble.put(&$0, NvSegmentedControlTables.SegmentedControl.options, 62)
                NvSwiftUISceneDouble.put(&$0, NvSegmentedControlTables.SegmentedControl.selectedIndex, UInt32(bitPattern: Int32(selIdx)))
                NvSwiftUISceneDouble.putStr(&$0, NvSegmentedControlTables.SegmentedControl.label, segLabel)
                NvSwiftUISceneDouble.put(&$0, NvSegmentedControlTables.SegmentedControl.tint, Rgba.pack(37, 99, 235))
            }
        }

        let cpLabel = d.intern("Accent")
        d.edit(
            NvColorPickerTables.ColorPicker.key,
            words: NvColorPickerTables.ColorPicker.words,
            sparse: true,
            defaults: NvColorPickerTables.ColorPicker.defaults,
            cpOpaque,
            primary: true
        ) {
            NvSwiftUISceneDouble.put(&$0, NvColorPickerTables.ColorPicker.value, Rgba.pack(239, 68, 68))
            NvSwiftUISceneDouble.put(&$0, NvColorPickerTables.ColorPicker.supportsAlpha, 0)
            NvSwiftUISceneDouble.putStr(&$0, NvColorPickerTables.ColorPicker.label, cpLabel)
        }
        d.edit(
            NvColorPickerTables.ColorPicker.key,
            words: NvColorPickerTables.ColorPicker.words,
            sparse: true,
            defaults: NvColorPickerTables.ColorPicker.defaults,
            cpAlpha,
            primary: true
        ) {
            NvSwiftUISceneDouble.put(&$0, NvColorPickerTables.ColorPicker.value, Rgba.pack(16, 185, 129, 160))
            NvSwiftUISceneDouble.put(&$0, NvColorPickerTables.ColorPicker.supportsAlpha, 1)
            NvSwiftUISceneDouble.putStr(&$0, NvColorPickerTables.ColorPicker.label, cpLabel)
        }
        d.edit(
            NvColorPickerTables.ColorPicker.key,
            words: NvColorPickerTables.ColorPicker.words,
            sparse: true,
            defaults: NvColorPickerTables.ColorPicker.defaults,
            cpDisabled,
            primary: true
        ) {
            NvSwiftUISceneDouble.put(&$0, NvColorPickerTables.ColorPicker.value, Rgba.pack(37, 99, 235))
            NvSwiftUISceneDouble.put(&$0, NvColorPickerTables.ColorPicker.disabled, 1)
        }

        let controller = try d.makeController(surfaceId: 66, components: NvStandardComponents.makeRegistry())
        let qaDir = ProcessInfo.processInfo.environment["NV_QA_SNAPSHOT_DIR"]

        for (mode, appearanceName, bgColor) in [
            ("light", NSAppearance.Name.aqua, Rgba.pack(248, 250, 252)),
            ("dark", NSAppearance.Name.darkAqua, Rgba.pack(18, 22, 30)),
        ] {
            d.edit(NvTables.Visual.key, words: NvTables.Visual.words, sparse: false, defaults: NvTables.Visual.defaults, root) {
                NvSwiftUISceneDouble.put(&$0, NvTables.Visual.background, bgColor)
            }
            d.frameId += 1
            controller.store.sync()

            XCTAssertEqual(controller.store.segmentedControls().count, 2)
            XCTAssertEqual(controller.store.colorPickers().count, 3)

            let hosting = NSHostingView(rootView: NvSceneCanvasView(controller: controller))
            hosting.frame = CGRect(x: 0, y: 0, width: 420, height: 220)
            let window = NSWindow(
                contentRect: NSRect(x: 0, y: 0, width: 420, height: 220),
                styleMask: [.titled], backing: .buffered, defer: false
            )
            window.appearance = NSAppearance(named: appearanceName)
            window.contentView = hosting
            hosting.layoutSubtreeIfNeeded()
            nvPumpRunLoop(0.1)

            // Verify real AppKit controls mounted inside NSHostingView with non-zero frames,
            // per-segment disabled state, and LTR/RTL layout direction.
            let segControls = nvFindViews(NSSegmentedControl.self, in: hosting)
            let colorWells = nvFindViews(NSColorWell.self, in: hosting)
            XCTAssertEqual(segControls.count, 2, "\(mode): expected 2 live NSSegmentedControl views")
            XCTAssertEqual(colorWells.count, 3, "\(mode): expected 3 live NSColorWell views")
            for seg in segControls {
                XCTAssertEqual(seg.segmentCount, 3, "\(mode): expected 3 segments")
                XCTAssertTrue(seg.isEnabled(forSegment: 0), "\(mode): segment 0 must be enabled")
                XCTAssertFalse(seg.isEnabled(forSegment: 1), "\(mode): segment 1 must be disabled")
                XCTAssertTrue(seg.isEnabled(forSegment: 2), "\(mode): segment 2 must be enabled")
            }
            let ltrSeg = try XCTUnwrap(segControls.first { $0.selectedSegment == 0 })
            let rtlSeg = try XCTUnwrap(segControls.first { $0.selectedSegment == 2 })
            XCTAssertEqual(ltrSeg.userInterfaceLayoutDirection, .leftToRight, "\(mode): LTR segmented control direction")
            XCTAssertEqual(rtlSeg.userInterfaceLayoutDirection, .rightToLeft, "\(mode): RTL segmented control direction")
            for v in (segControls as [NSView]) + colorWells {
                XCTAssertGreaterThan(v.bounds.width, 0, "\(mode): mounted \(type(of: v)) width > 0")
                XCTAssertGreaterThan(v.bounds.height, 0, "\(mode): mounted \(type(of: v)) height > 0")
            }

            // Capture live bitmap and verify every control paints non-background pixels.
            let rep = try XCTUnwrap(hosting.bitmapImageRepForCachingDisplay(in: hosting.bounds))
            hosting.cacheDisplay(in: hosting.bounds, to: rep)
            let cg = try XCTUnwrap(rep.cgImage)
            let sx = CGFloat(cg.width) / hosting.bounds.width
            let sy = CGFloat(cg.height) / hosting.bounds.height
            let bgR = Int(bgColor & 0xFF)
            let bgG = Int((bgColor >> 8) & 0xFF)
            let bgB = Int((bgColor >> 16) & 0xFF)
            let rects: [(String, CGRect)] = [
                ("segLtr", CGRect(x: 20, y: 20, width: 260, height: 32)),
                ("segRtl", CGRect(x: 20, y: 68, width: 260, height: 32)),
                ("cpOpaque", CGRect(x: 20, y: 118, width: 64, height: 32)),
                ("cpAlpha", CGRect(x: 104, y: 118, width: 64, height: 32)),
                ("cpDisabled", CGRect(x: 188, y: 118, width: 64, height: 32)),
            ]
            for (name, r) in rects {
                let scaled = CGRect(x: r.minX * sx, y: r.minY * sy, width: r.width * sx, height: r.height * sy)
                let painted = nvCountPixels(cg, in: scaled) { pr, pg, pb, _ in
                    abs(Int(pr) - bgR) + abs(Int(pg) - bgG) + abs(Int(pb) - bgB) > 18
                }
                XCTAssertGreaterThan(painted, 10, "\(mode): \(name) must paint visible pixels in live hosting view")
            }

            if let qaDir, !qaDir.isEmpty {
                try FileManager.default.createDirectory(atPath: qaDir, withIntermediateDirectories: true)
                let png = try XCTUnwrap(rep.representation(using: .png, properties: [:]))
                let outUrl = URL(fileURLWithPath: qaDir).appendingPathComponent("swiftui-c2a-\(mode).png")
                try png.write(to: outUrl)
            }
            window.contentView = nil
        }
    }
    #endif
}
