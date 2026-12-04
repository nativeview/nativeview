import CNveAbi
import CoreGraphics
import Foundation
import NveGaugeApple
import NveGaugeSwiftUI
import NveHost
import NveSwiftUI
import NveSwiftUITestSupport
import SwiftUI
import XCTest

final class NveGaugePaintComponentTests: XCTestCase {
    override func setUp() {
        super.setUp()
        NveSwiftUISceneDouble.shared.reset()
    }

    @MainActor
    func testGaugeRendersCircularValueTextLinearAndAncestorTypography() throws {
        let d = NveSwiftUISceneDouble.shared
        let root = d.addNode(rect: CGRect(x: 0, y: 0, width: 200, height: 80))
        let circular = d.addNode(parent: root, rect: CGRect(x: 10, y: 10, width: 60, height: 60))
        let linear = d.addNode(parent: root, rect: CGRect(x: 80, y: 30, width: 70, height: 20))
        let narrow = d.addNode(parent: root, rect: CGRect(x: 160, y: 30, width: 4, height: 10))
        d.setChildren(root, [circular, linear, narrow])

        // Ancestor sets magenta typography color -> circular valueText & untinted narrow gauge inherit it.
        d.edit(NveTables.Typography.key, words: NveTables.Typography.words, sparse: true, defaults: NveTables.Typography.defaults, root) {
            $0[0] |= NveTables.Typography.color.explicitMask
            NveSwiftUISceneDouble.put(&$0, NveTables.Typography.color, Rgba.pack(220, 40, 200))
        }
        let label = d.intern("50%")
        d.edit(NveGaugeTables.Gauge.key, words: NveGaugeTables.Gauge.words, sparse: true, defaults: NveGaugeTables.Gauge.defaults, circular, primary: true) {
            NveSwiftUISceneDouble.put(&$0, NveGaugeTables.Gauge.value, Float(0.5).bitPattern)
            NveSwiftUISceneDouble.put(&$0, NveGaugeTables.Gauge.min, Float(0.0).bitPattern)
            NveSwiftUISceneDouble.put(&$0, NveGaugeTables.Gauge.max, Float(1.0).bitPattern)
            NveSwiftUISceneDouble.put(&$0, NveGaugeTables.Gauge.style, NveGaugeTables.Values.GaugeStyle.circular.rawValue)
            NveSwiftUISceneDouble.put(&$0, NveGaugeTables.Gauge.tint, Rgba.pack(230, 50, 40))
            NveSwiftUISceneDouble.putStr(&$0, NveGaugeTables.Gauge.valueText, label)
        }
        d.edit(NveGaugeTables.Gauge.key, words: NveGaugeTables.Gauge.words, sparse: true, defaults: NveGaugeTables.Gauge.defaults, linear, primary: true) {
            NveSwiftUISceneDouble.put(&$0, NveGaugeTables.Gauge.value, Float(0.5).bitPattern)
            NveSwiftUISceneDouble.put(&$0, NveGaugeTables.Gauge.min, Float(0.0).bitPattern)
            NveSwiftUISceneDouble.put(&$0, NveGaugeTables.Gauge.max, Float(1.0).bitPattern)
            NveSwiftUISceneDouble.put(&$0, NveGaugeTables.Gauge.style, NveGaugeTables.Values.GaugeStyle.linear.rawValue)
            NveSwiftUISceneDouble.put(&$0, NveGaugeTables.Gauge.tint, Rgba.pack(20, 140, 240))
        }
        d.edit(NveGaugeTables.Gauge.key, words: NveGaugeTables.Gauge.words, sparse: true, defaults: NveGaugeTables.Gauge.defaults, narrow, primary: true) {
            NveSwiftUISceneDouble.put(&$0, NveGaugeTables.Gauge.value, Float(1.0).bitPattern)
            NveSwiftUISceneDouble.put(&$0, NveGaugeTables.Gauge.min, Float(0.0).bitPattern)
            NveSwiftUISceneDouble.put(&$0, NveGaugeTables.Gauge.max, Float(1.0).bitPattern)
            NveSwiftUISceneDouble.put(&$0, NveGaugeTables.Gauge.style, NveGaugeTables.Values.GaugeStyle.linear.rawValue)
        }

        let controller = try d.makeController(surfaceId: 201, components: NveSwiftUIComponentRegistry([NveGaugePaintComponent()]))
        controller.store.sync()
        let cg = try XCTUnwrap(nveRenderScene(controller.store, width: 200, height: 80))

        let rightArc = nvePixelAt(cg, x: 66, y: 40)
        XCTAssertGreaterThan(rightArc.3, 200)
        XCTAssertGreaterThan(rightArc.0, 180)
        let leftTrack = nvePixelAt(cg, x: 14, y: 40)
        XCTAssertGreaterThan(leftTrack.3, 15)
        XCTAssertLessThan(leftTrack.3, 120)

        // Centered magenta valueText glyphs inside circular ring
        let centerGlyphs = nveCountPixels(cg, in: CGRect(x: 24, y: 28, width: 32, height: 24)) { r, g, b, a in
            a > 100 && r > 120 && b > 100 && g < 90
        }
        XCTAssertGreaterThan(centerGlyphs, 10, "circular gauge must render inherited-color valueText")

        // Linear gauge
        let filled = nvePixelAt(cg, x: 95, y: 40)
        XCTAssertGreaterThan(filled.3, 220)
        XCTAssertGreaterThan(filled.2, 200)
        let unfilled = nvePixelAt(cg, x: 135, y: 40)
        XCTAssertGreaterThan(unfilled.3, 15)
        XCTAssertLessThan(unfilled.3, 100)

        // Narrow 4x10 untinted bar inherits ancestor magenta
        let narrowPx = nvePixelAt(cg, x: 162, y: 35)
        XCTAssertGreaterThan(narrowPx.0, 150)
        XCTAssertGreaterThan(narrowPx.2, 130)
    }

    @MainActor
    func testGaugeHandlesInvalidBoundsSafely() throws {
        let model = NveGaugeModel(value: .nan, min: 10, max: 5, style: .linear, tint: Rgba(r: 255, g: 0, b: 0, a: 255))
        let r = ImageRenderer(content: Canvas { ctx, size in
            NveGaugePaintComponent.draw(model, in: CGRect(origin: .zero, size: size), into: &ctx)
        }.frame(width: 40, height: 12))
        r.scale = 1
        let cg = try XCTUnwrap(r.cgImage)
        XCTAssertLessThan(nvePixelAt(cg, x: 5, y: 6).3, 100)
    }
}
