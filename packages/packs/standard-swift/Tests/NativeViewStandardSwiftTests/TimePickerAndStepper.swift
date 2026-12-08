import CNvAbi
import CoreGraphics
import Foundation
import NativeViewHost
import NativeViewStandardSwift
import NativeViewStepperApple
import NativeViewStepperSwiftUI
import NativeViewSwiftUI
import NativeViewSwiftUITestSupport
import NativeViewTimePickerApple
import NativeViewTimePickerSwiftUI
import SwiftUI
import XCTest

#if os(macOS)
import AppKit
#endif

final class NvStandardTimePickerAndStepperTests: XCTestCase {
    override func setUp() {
        super.setUp()
        NvSwiftUISceneDouble.shared.reset()
    }

    @MainActor
    func testStandardComponentsMountsAndPaintsTimePickerAndStepperEndToEnd() throws {
        let d = NvSwiftUISceneDouble.shared
        let root = d.addNode(rect: CGRect(x: 0, y: 0, width: 320, height: 60))
        let tp = d.addNode(parent: root, rect: CGRect(x: 10, y: 12, width: 156, height: 36))
        let st = d.addNode(parent: root, rect: CGRect(x: 180, y: 14, width: 94, height: 32))
        d.setChildren(root, [tp, st])

        d.edit(
            NvTimePickerTables.TimePicker.key,
            words: NvTimePickerTables.TimePicker.words,
            sparse: true,
            defaults: NvTimePickerTables.TimePicker.defaults,
            tp,
            primary: true
        ) {
            NvSwiftUISceneDouble.put(&$0, NvTimePickerTables.TimePicker.value, 52_200)
            NvSwiftUISceneDouble.put(&$0, NvTimePickerTables.TimePicker.use24h, 1)
            NvSwiftUISceneDouble.put(&$0, NvTimePickerTables.TimePicker.tint, Rgba.pack(30, 190, 90))
        }
        d.edit(
            NvStepperTables.Stepper.key,
            words: NvStepperTables.Stepper.words,
            sparse: true,
            defaults: NvStepperTables.Stepper.defaults,
            st,
            primary: true
        ) {
            NvSwiftUISceneDouble.put(&$0, NvStepperTables.Stepper.value, Float(5).bitPattern)
            NvSwiftUISceneDouble.put(&$0, NvStepperTables.Stepper.min, Float(0).bitPattern)
            NvSwiftUISceneDouble.put(&$0, NvStepperTables.Stepper.max, Float(10).bitPattern)
            NvSwiftUISceneDouble.put(&$0, NvStepperTables.Stepper.tint, Rgba.pack(30, 120, 240))
        }

        let controller = try d.makeController(surfaceId: 75, components: NvStandardComponents.makeRegistry())
        controller.store.sync()
        XCTAssertEqual(controller.store.timePickers().count, 1)
        XCTAssertEqual(controller.store.timePickers()[0].model.displayText, "14:30")
        XCTAssertEqual(controller.store.steppers().count, 1)
        XCTAssertEqual(controller.store.steppers()[0].model.clampedValue, 5)

        let cg = try XCTUnwrap(nvRenderScene(controller.store, width: 320, height: 60))
        let greenPx = nvCountPixels(cg, in: CGRect(x: 10, y: 12, width: 156, height: 36)) { r, g, b, _ in
            g > 130 && r < 100 && b < 130
        }
        let bluePx = nvCountPixels(cg, in: CGRect(x: 180, y: 14, width: 94, height: 32)) { r, _, b, _ in
            b > 170 && r < 100
        }
        XCTAssertGreaterThan(greenPx, 30)
        XCTAssertGreaterThan(bluePx, 30)
    }

    #if os(macOS)
    @MainActor
    func testStandardComponentsMountsTimePickerAndStepperLiveInHostingView() throws {
        let _ = NSApplication.shared
        let d = NvSwiftUISceneDouble.shared

        let root = d.addNode(rect: CGRect(x: 0, y: 0, width: 420, height: 280))
        let tp24 = d.addNode(parent: root, rect: CGRect(x: 20, y: 20, width: 156, height: 36))
        let tp12 = d.addNode(parent: root, rect: CGRect(x: 200, y: 20, width: 156, height: 36))
        let tpSec = d.addNode(parent: root, rect: CGRect(x: 20, y: 72, width: 156, height: 36))
        let tpDis = d.addNode(parent: root, rect: CGRect(x: 200, y: 72, width: 156, height: 36))
        let stMid = d.addNode(parent: root, rect: CGRect(x: 20, y: 136, width: 48, height: 32))
        let stMin = d.addNode(parent: root, rect: CGRect(x: 90, y: 136, width: 48, height: 32))
        let stWrap = d.addNode(parent: root, rect: CGRect(x: 160, y: 136, width: 48, height: 32))
        let stDis = d.addNode(parent: root, rect: CGRect(x: 230, y: 136, width: 48, height: 32))
        d.setChildren(root, [tp24, tp12, tpSec, tpDis, stMid, stMin, stWrap, stDis])

        let alarmLbl = d.intern("Alarm")
        d.edit(NvTimePickerTables.TimePicker.key, words: NvTimePickerTables.TimePicker.words, sparse: true, defaults: NvTimePickerTables.TimePicker.defaults, tp24, primary: true) {
            NvSwiftUISceneDouble.put(&$0, NvTimePickerTables.TimePicker.value, 52_200)
            NvSwiftUISceneDouble.put(&$0, NvTimePickerTables.TimePicker.min, 32_400)
            NvSwiftUISceneDouble.put(&$0, NvTimePickerTables.TimePicker.max, 61_200)
            NvSwiftUISceneDouble.put(&$0, NvTimePickerTables.TimePicker.use24h, 1)
            NvSwiftUISceneDouble.putStr(&$0, NvTimePickerTables.TimePicker.label, alarmLbl)
        }
        d.edit(NvTimePickerTables.TimePicker.key, words: NvTimePickerTables.TimePicker.words, sparse: true, defaults: NvTimePickerTables.TimePicker.defaults, tp12, primary: true) {
            NvSwiftUISceneDouble.put(&$0, NvTimePickerTables.TimePicker.value, 52_200)
            NvSwiftUISceneDouble.put(&$0, NvTimePickerTables.TimePicker.use24h, 0)
        }
        d.edit(NvTimePickerTables.TimePicker.key, words: NvTimePickerTables.TimePicker.words, sparse: true, defaults: NvTimePickerTables.TimePicker.defaults, tpSec, primary: true) {
            NvSwiftUISceneDouble.put(&$0, NvTimePickerTables.TimePicker.value, 52_245)
            NvSwiftUISceneDouble.put(&$0, NvTimePickerTables.TimePicker.stepSeconds, 15)
            NvSwiftUISceneDouble.put(&$0, NvTimePickerTables.TimePicker.use24h, 1)
        }
        d.edit(NvTimePickerTables.TimePicker.key, words: NvTimePickerTables.TimePicker.words, sparse: true, defaults: NvTimePickerTables.TimePicker.defaults, tpDis, primary: true) {
            NvSwiftUISceneDouble.put(&$0, NvTimePickerTables.TimePicker.value, 32_400)
            NvSwiftUISceneDouble.put(&$0, NvTimePickerTables.TimePicker.disabled, 1)
        }

        let copiesLbl = d.intern("Copies")
        d.edit(NvStepperTables.Stepper.key, words: NvStepperTables.Stepper.words, sparse: true, defaults: NvStepperTables.Stepper.defaults, stMid, primary: true) {
            NvSwiftUISceneDouble.put(&$0, NvStepperTables.Stepper.value, Float(5).bitPattern)
            NvSwiftUISceneDouble.put(&$0, NvStepperTables.Stepper.min, Float(0).bitPattern)
            NvSwiftUISceneDouble.put(&$0, NvStepperTables.Stepper.max, Float(10).bitPattern)
            NvSwiftUISceneDouble.putStr(&$0, NvStepperTables.Stepper.label, copiesLbl)
        }
        d.edit(NvStepperTables.Stepper.key, words: NvStepperTables.Stepper.words, sparse: true, defaults: NvStepperTables.Stepper.defaults, stMin, primary: true) {
            NvSwiftUISceneDouble.put(&$0, NvStepperTables.Stepper.value, Float(0).bitPattern)
            NvSwiftUISceneDouble.put(&$0, NvStepperTables.Stepper.min, Float(0).bitPattern)
            NvSwiftUISceneDouble.put(&$0, NvStepperTables.Stepper.max, Float(10).bitPattern)
        }
        d.edit(NvStepperTables.Stepper.key, words: NvStepperTables.Stepper.words, sparse: true, defaults: NvStepperTables.Stepper.defaults, stWrap, primary: true) {
            NvSwiftUISceneDouble.put(&$0, NvStepperTables.Stepper.value, Float(10).bitPattern)
            NvSwiftUISceneDouble.put(&$0, NvStepperTables.Stepper.min, Float(0).bitPattern)
            NvSwiftUISceneDouble.put(&$0, NvStepperTables.Stepper.max, Float(10).bitPattern)
            NvSwiftUISceneDouble.put(&$0, NvStepperTables.Stepper.wraps, 1)
        }
        d.edit(NvStepperTables.Stepper.key, words: NvStepperTables.Stepper.words, sparse: true, defaults: NvStepperTables.Stepper.defaults, stDis, primary: true) {
            NvSwiftUISceneDouble.put(&$0, NvStepperTables.Stepper.value, Float(5).bitPattern)
            NvSwiftUISceneDouble.put(&$0, NvStepperTables.Stepper.disabled, 1)
        }

        let controller = try d.makeController(surfaceId: 76, components: NvStandardComponents.makeRegistry())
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

            XCTAssertEqual(controller.store.timePickers().count, 4)
            XCTAssertEqual(controller.store.steppers().count, 4)

            let hosting = NSHostingView(rootView: NvSceneCanvasView(controller: controller))
            hosting.frame = CGRect(x: 0, y: 0, width: 420, height: 280)
            let window = NSWindow(
                contentRect: NSRect(x: 0, y: 0, width: 420, height: 280),
                styleMask: [.titled], backing: .buffered, defer: false
            )
            window.isReleasedWhenClosed = false
            window.appearance = NSAppearance(named: appearanceName)
            window.contentView = hosting
            hosting.layoutSubtreeIfNeeded()
            nvPumpRunLoop(0.1)

            let datePickers = nvFindViews(NSDatePicker.self, in: hosting)
            let steppers = nvFindViews(NSStepper.self, in: hosting)
            XCTAssertEqual(datePickers.count, 4, "\(mode): expected 4 live NSDatePicker views")
            XCTAssertEqual(steppers.count, 4, "\(mode): expected 4 live NSStepper views")
            for v in (datePickers as [NSView]) + steppers {
                XCTAssertGreaterThan(v.bounds.width, 0, "\(mode): mounted \(type(of: v)) width > 0")
                XCTAssertGreaterThan(v.bounds.height, 0, "\(mode): mounted \(type(of: v)) height > 0")
            }

            let rep = try XCTUnwrap(hosting.bitmapImageRepForCachingDisplay(in: hosting.bounds))
            hosting.cacheDisplay(in: hosting.bounds, to: rep)
            let cg = try XCTUnwrap(rep.cgImage)
            let sx = CGFloat(cg.width) / hosting.bounds.width
            let sy = CGFloat(cg.height) / hosting.bounds.height
            let bgR = Int(bgColor & 0xFF)
            let bgG = Int((bgColor >> 8) & 0xFF)
            let bgB = Int((bgColor >> 16) & 0xFF)
            let rects: [(String, CGRect)] = [
                ("tp24", CGRect(x: 20, y: 20, width: 156, height: 36)),
                ("tp12", CGRect(x: 200, y: 20, width: 156, height: 36)),
                ("tpSec", CGRect(x: 20, y: 72, width: 156, height: 36)),
                ("tpDis", CGRect(x: 200, y: 72, width: 156, height: 36)),
                ("stMid", CGRect(x: 20, y: 136, width: 48, height: 32)),
                ("stMin", CGRect(x: 90, y: 136, width: 48, height: 32)),
                ("stWrap", CGRect(x: 160, y: 136, width: 48, height: 32)),
                ("stDis", CGRect(x: 230, y: 136, width: 48, height: 32)),
            ]
            for (name, r) in rects {
                let scaled = CGRect(x: r.minX * sx, y: r.minY * sy, width: r.width * sx, height: r.height * sy)
                let painted = nvCountPixels(cg, in: scaled) { pr, pg, pb, _ in
                    abs(Int(pr) - bgR) + abs(Int(pg) - bgG) + abs(Int(pb) - bgB) > 12
                }
                XCTAssertGreaterThan(painted, 10, "\(mode): \(name) must paint visible pixels")
            }

            if let qaDir, !qaDir.isEmpty {
                try FileManager.default.createDirectory(atPath: qaDir, withIntermediateDirectories: true)
                let png = try XCTUnwrap(rep.representation(using: .png, properties: [:]))
                let outUrl = URL(fileURLWithPath: qaDir).appendingPathComponent("nv-slice22a-\(mode).png")
                try png.write(to: outUrl)
            }
            window.contentView = nil
            window.orderOut(nil)
        }
    }
    #endif
}
