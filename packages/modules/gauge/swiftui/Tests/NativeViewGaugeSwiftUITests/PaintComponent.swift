import CNvAbi
import CoreGraphics
import Foundation
import NativeViewGaugeApple
import NativeViewGaugeSwiftUI
import NativeViewHost
import NativeViewSwiftUI
import NativeViewSwiftUITestSupport
import SwiftUI
import XCTest

final class NvGaugePaintComponentTests: XCTestCase {
    override func setUp() {
        super.setUp()
        NvSwiftUISceneDouble.shared.reset()
    }

    @MainActor
    func testGaugeRendersCircularValueTextLinearAndAncestorTypography() throws {
        let d = NvSwiftUISceneDouble.shared
        let root = d.addNode(rect: CGRect(x: 0, y: 0, width: 200, height: 80))
        let circular = d.addNode(parent: root, rect: CGRect(x: 10, y: 10, width: 60, height: 60))
        let linear = d.addNode(parent: root, rect: CGRect(x: 80, y: 30, width: 70, height: 20))
        let narrow = d.addNode(parent: root, rect: CGRect(x: 160, y: 30, width: 4, height: 10))
        d.setChildren(root, [circular, linear, narrow])

        // Ancestor sets magenta typography color -> circular valueText & untinted narrow gauge inherit it.
        d.edit(NvTables.Typography.key, words: NvTables.Typography.words, sparse: true, defaults: NvTables.Typography.defaults, root) {
            $0[0] |= NvTables.Typography.color.explicitMask
            NvSwiftUISceneDouble.put(&$0, NvTables.Typography.color, Rgba.pack(220, 40, 200))
        }
        let label = d.intern("50%")
        d.edit(NvGaugeTables.Gauge.key, words: NvGaugeTables.Gauge.words, sparse: true, defaults: NvGaugeTables.Gauge.defaults, circular, primary: true) {
            NvSwiftUISceneDouble.put(&$0, NvGaugeTables.Gauge.value, Float(0.5).bitPattern)
            NvSwiftUISceneDouble.put(&$0, NvGaugeTables.Gauge.min, Float(0.0).bitPattern)
            NvSwiftUISceneDouble.put(&$0, NvGaugeTables.Gauge.max, Float(1.0).bitPattern)
            NvSwiftUISceneDouble.put(&$0, NvGaugeTables.Gauge.style, NvGaugeTables.Values.GaugeStyle.circular.rawValue)
            NvSwiftUISceneDouble.put(&$0, NvGaugeTables.Gauge.tint, Rgba.pack(230, 50, 40))
            NvSwiftUISceneDouble.putStr(&$0, NvGaugeTables.Gauge.valueText, label)
        }
        d.edit(NvGaugeTables.Gauge.key, words: NvGaugeTables.Gauge.words, sparse: true, defaults: NvGaugeTables.Gauge.defaults, linear, primary: true) {
            NvSwiftUISceneDouble.put(&$0, NvGaugeTables.Gauge.value, Float(0.5).bitPattern)
            NvSwiftUISceneDouble.put(&$0, NvGaugeTables.Gauge.min, Float(0.0).bitPattern)
            NvSwiftUISceneDouble.put(&$0, NvGaugeTables.Gauge.max, Float(1.0).bitPattern)
            NvSwiftUISceneDouble.put(&$0, NvGaugeTables.Gauge.style, NvGaugeTables.Values.GaugeStyle.linear.rawValue)
            NvSwiftUISceneDouble.put(&$0, NvGaugeTables.Gauge.tint, Rgba.pack(20, 140, 240))
        }
        d.edit(NvGaugeTables.Gauge.key, words: NvGaugeTables.Gauge.words, sparse: true, defaults: NvGaugeTables.Gauge.defaults, narrow, primary: true) {
            NvSwiftUISceneDouble.put(&$0, NvGaugeTables.Gauge.value, Float(1.0).bitPattern)
            NvSwiftUISceneDouble.put(&$0, NvGaugeTables.Gauge.min, Float(0.0).bitPattern)
            NvSwiftUISceneDouble.put(&$0, NvGaugeTables.Gauge.max, Float(1.0).bitPattern)
            NvSwiftUISceneDouble.put(&$0, NvGaugeTables.Gauge.style, NvGaugeTables.Values.GaugeStyle.linear.rawValue)
        }

        let controller = try d.makeController(surfaceId: 201, components: NvSwiftUIComponentRegistry([NvGaugePaintComponent()]))
        controller.store.sync()
        let cg = try XCTUnwrap(nvRenderScene(controller.store, width: 200, height: 80))

        let rightArc = nvPixelAt(cg, x: 66, y: 40)
        XCTAssertGreaterThan(rightArc.3, 200)
        XCTAssertGreaterThan(rightArc.0, 180)
        let leftTrack = nvPixelAt(cg, x: 14, y: 40)
        XCTAssertGreaterThan(leftTrack.3, 15)
        XCTAssertLessThan(leftTrack.3, 120)

        // Centered magenta valueText glyphs inside circular ring
        let centerGlyphs = nvCountPixels(cg, in: CGRect(x: 24, y: 28, width: 32, height: 24)) { r, g, b, a in
            a > 100 && r > 120 && b > 100 && g < 90
        }
        XCTAssertGreaterThan(centerGlyphs, 10, "circular gauge must render inherited-color valueText")

        // Linear gauge
        let filled = nvPixelAt(cg, x: 95, y: 40)
        XCTAssertGreaterThan(filled.3, 220)
        XCTAssertGreaterThan(filled.2, 200)
        let unfilled = nvPixelAt(cg, x: 135, y: 40)
        XCTAssertGreaterThan(unfilled.3, 15)
        XCTAssertLessThan(unfilled.3, 100)

        // Narrow 4x10 untinted bar inherits ancestor magenta
        let narrowPx = nvPixelAt(cg, x: 162, y: 35)
        XCTAssertGreaterThan(narrowPx.0, 150)
        XCTAssertGreaterThan(narrowPx.2, 130)
    }

    @MainActor
    func testGaugeHandlesInvalidBoundsSafely() throws {
        let model = NvGaugeModel(value: .nan, min: 10, max: 5, style: .linear, tint: Rgba(r: 255, g: 0, b: 0, a: 255))
        let r = ImageRenderer(content: Canvas { ctx, size in
            NvGaugePaintComponent.draw(model, in: CGRect(origin: .zero, size: size), into: &ctx)
        }.frame(width: 40, height: 12))
        r.scale = 1
        let cg = try XCTUnwrap(r.cgImage)
        XCTAssertLessThan(nvPixelAt(cg, x: 5, y: 6).3, 100)
    }
}
