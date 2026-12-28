import CoreGraphics
import Foundation
import NativeViewHost
import SwiftUI
import XCTest
@testable import NativeViewWatchOS

private func noApp(_ id: UInt32) -> UnsafeRawPointer? { nil }

/// `NvSceneRenderer` paints `nv.transform` with the reference matrix
/// (`T(origin) * T(t) * S(scale) * R(deg) * T(-origin)`, clockwise, Y down) over the node's box,
/// its descendants included: the `paint/transform` host-conformance scene, rendered offscreen.
final class NvTransformPaintTests: XCTestCase {
    override func setUp() {
        super.setUp()
        MockRuntime.shared.reset()
    }

    private func pixel(_ image: CGImage, _ x: Int, _ y: Int) -> (r: UInt8, g: UInt8, b: UInt8) {
        var px = [UInt8](repeating: 0, count: 4)
        let ctx = CGContext(data: &px, width: 1, height: 1, bitsPerComponent: 8, bytesPerRow: 4,
                            space: CGColorSpaceCreateDeviceRGB(),
                            bitmapInfo: CGImageAlphaInfo.premultipliedLast.rawValue | CGBitmapInfo.byteOrder32Big.rawValue)!
        ctx.draw(image, in: CGRect(x: -CGFloat(x), y: -CGFloat(image.height - 1 - y), width: CGFloat(image.width), height: CGFloat(image.height)))
        return (px[0], px[1], px[2])
    }

    private func transform(
        _ s: inout SceneBuilder, _ id: NodeId, tx: Float = 0, ty: Float = 0, sx: Float = 1, sy: Float = 1,
        deg: Float = 0, ox: Float = 0.5, oy: Float = 0.5, rx: Float = 0, ry: Float = 0, tz: Float = 0,
        perspective: Float = 0, preserve3D: Bool = false, backfaceHidden: Bool = false,
        skewX: Float = 0, skewY: Float = 0
    ) {
        typealias T = NvTables.Transform
        s.sparse(T.key, words: T.words, defaults: T.defaults, id) {
            SceneBuilder.put(&$0, T.translateX, tx); SceneBuilder.put(&$0, T.translateY, ty)
            SceneBuilder.put(&$0, T.scaleX, sx); SceneBuilder.put(&$0, T.scaleY, sy)
            SceneBuilder.put(&$0, T.rotateDeg, deg)
            SceneBuilder.put(&$0, T.originX, ox); SceneBuilder.put(&$0, T.originY, oy)
            SceneBuilder.put(&$0, T.rotateX, rx); SceneBuilder.put(&$0, T.rotateY, ry)
            SceneBuilder.put(&$0, T.translateZ, tz); SceneBuilder.put(&$0, T.perspective, perspective)
            SceneBuilder.put(&$0, T.transformStyle, preserve3D ? NvTransformStyle.preserve3d.rawValue : NvTransformStyle.flat.rawValue)
            SceneBuilder.put(&$0, T.backfaceVisibility, backfaceHidden ? NvBackfaceVisibility.hidden.rawValue : NvBackfaceVisibility.visible.rawValue)
            SceneBuilder.put(&$0, T.skewX, skewX); SceneBuilder.put(&$0, T.skewY, skewY)
        }
    }

    @MainActor
    func testPaintsRotateScaleTranslateAndNestedTransforms() throws {
        var s = SceneBuilder()
        let root = s.node(rect: CGRect(x: 0, y: 0, width: 320, height: 240))
        let spin = s.node(parent: root, rect: CGRect(x: 40, y: 40, width: 80, height: 40))
        let scaled = s.node(parent: root, rect: CGRect(x: 200, y: 40, width: 40, height: 40))
        let dot = s.node(parent: scaled, rect: CGRect(x: 220, y: 60, width: 10, height: 10))
        let moved = s.node(parent: root, rect: CGRect(x: 40, y: 150, width: 40, height: 40))
        s.setChildren(root, [spin, scaled, moved])
        s.setChildren(scaled, [dot])
        s.visual(root) { SceneBuilder.put(&$0, NvTables.Visual.background, SceneBuilder.rgba(240, 240, 240)) }
        s.visual(spin) { SceneBuilder.put(&$0, NvTables.Visual.background, SceneBuilder.rgba(220, 38, 38)) }
        s.visual(scaled) { SceneBuilder.put(&$0, NvTables.Visual.background, SceneBuilder.rgba(22, 163, 74)) }
        s.visual(dot) { SceneBuilder.put(&$0, NvTables.Visual.background, SceneBuilder.rgba(255, 255, 255)) }
        s.visual(moved) { SceneBuilder.put(&$0, NvTables.Visual.background, SceneBuilder.rgba(37, 99, 235)) }
        transform(&s, spin, deg: 90)
        transform(&s, scaled, sx: 2, sy: 2, ox: 0, oy: 0)
        transform(&s, moved, tx: 100, ty: 10, sy: 0.5, oy: 1)
        MockRuntime.shared.scenesBySurface[70] = s
        let c = try NvSurfaceController(surfaceId: 70, getInterface: noApp, runtimeApi: MockRuntime.api)
        c.store.sync()
        let v = Canvas { ctx, _ in NvSceneRenderer.draw(store: c.store, into: &ctx) }.frame(width: 320, height: 240)
        let r = ImageRenderer(content: v); r.scale = 1
        let img = try XCTUnwrap(r.cgImage)

        func isRed(_ p: (r: UInt8, g: UInt8, b: UInt8)) -> Bool { p.r > 200 && p.g < 60 }
        func isBg(_ p: (r: UInt8, g: UInt8, b: UInt8)) -> Bool { p.r > 230 && p.g > 230 && p.b > 230 && p.r < 250 }
        func isGreen(_ p: (r: UInt8, g: UInt8, b: UInt8)) -> Bool { p.g > 140 && p.r < 60 }
        func isWhite(_ p: (r: UInt8, g: UInt8, b: UInt8)) -> Bool { p.r > 250 && p.g > 250 && p.b > 250 }
        func isBlue(_ p: (r: UInt8, g: UInt8, b: UInt8)) -> Bool { p.b > 200 && p.r < 60 }
        // 90deg about (80, 60): paints 60..100 x 20..100.
        XCTAssertTrue(isRed(pixel(img, 80, 30)) && isRed(pixel(img, 80, 90)), "rotated box covers its rotated extent")
        XCTAssertTrue(isBg(pixel(img, 50, 60)) && isBg(pixel(img, 110, 60)), "rotated box leaves its layout extent")
        // scale(2) about the top-left corner carries the child too.
        XCTAssertTrue(isGreen(pixel(img, 270, 110)) && isGreen(pixel(img, 225, 65)), "scaled parent")
        XCTAssertTrue(isWhite(pixel(img, 250, 90)), "child composes the parent's scale")
        // translate(100, 10) scaleY(0.5) about the bottom edge: 140..180 x 180..200.
        XCTAssertTrue(isBlue(pixel(img, 160, 190)) && isBg(pixel(img, 160, 175)) && isBg(pixel(img, 60, 170)), "translate + bottom-anchored scaleY")
    }

    @MainActor
    func testZeroScaleCollapsesTheSubtree() throws {
        var s = SceneBuilder()
        let root = s.node(rect: CGRect(x: 0, y: 0, width: 100, height: 100))
        let gone = s.node(parent: root, rect: CGRect(x: 10, y: 10, width: 80, height: 80))
        let child = s.node(parent: gone, rect: CGRect(x: 20, y: 20, width: 60, height: 60))
        s.setChildren(root, [gone])
        s.setChildren(gone, [child])
        s.visual(root) { SceneBuilder.put(&$0, NvTables.Visual.background, SceneBuilder.rgba(240, 240, 240)) }
        s.visual(gone) { SceneBuilder.put(&$0, NvTables.Visual.background, SceneBuilder.rgba(220, 38, 38)) }
        s.visual(child) { SceneBuilder.put(&$0, NvTables.Visual.background, SceneBuilder.rgba(37, 99, 235)) }
        transform(&s, gone, sx: 0, sy: 1, deg: 30)
        MockRuntime.shared.scenesBySurface[71] = s
        let c = try NvSurfaceController(surfaceId: 71, getInterface: noApp, runtimeApi: MockRuntime.api)
        c.store.sync()
        let v = Canvas { ctx, _ in NvSceneRenderer.draw(store: c.store, into: &ctx) }.frame(width: 100, height: 100)
        let r = ImageRenderer(content: v); r.scale = 1
        let img = try XCTUnwrap(r.cgImage)
        for (x, y) in [(50, 50), (15, 15), (85, 85), (50, 20)] {
            let p = pixel(img, x, y)
            XCTAssertTrue(p.r > 230 && p.g > 230 && p.b > 230, "(\(x), \(y)) shows only the root: \(p)")
        }
    }

    #if canImport(AppKit)
    func testProjectionTransformMatchesCoreAnimation() {
        let mat = NvMat4.perspectiveAbout(400, cx: 30, cy: 20) * .rotateY(35) * .rotateX(-20) * .translation(3, 5, 7) * .scale(2, 0.5)
        let m = mat.m
        let ca = CATransform3D(
            m11: CGFloat(m.0), m12: CGFloat(m.1), m13: CGFloat(m.2), m14: CGFloat(m.3),
            m21: CGFloat(m.4), m22: CGFloat(m.5), m23: CGFloat(m.6), m24: CGFloat(m.7),
            m31: CGFloat(m.8), m32: CGFloat(m.9), m33: CGFloat(m.10), m34: CGFloat(m.11),
            m41: CGFloat(m.12), m42: CGFloat(m.13), m43: CGFloat(m.14), m44: CGFloat(m.15))
        XCTAssertNotEqual(m.3, 0, "the sample has perspective")
        XCTAssertEqual(NvSceneRenderer.projectionTransform(of: mat), ProjectionTransform(ca))
    }
    #endif

    @MainActor
    func test3DCardFlipPerspectiveAndBackfaceCulling() throws {
        func render(angle: Float) throws -> (red: Int, blue: Int, leftH: Int, rightH: Int) {
            var s = SceneBuilder()
            let root = s.node(rect: CGRect(x: 0, y: 0, width: 200, height: 160))
            let stage = s.node(parent: root, rect: CGRect(x: 40, y: 30, width: 120, height: 100))
            let card = s.node(parent: stage, rect: CGRect(x: 40, y: 30, width: 120, height: 100))
            let front = s.node(parent: card, rect: CGRect(x: 40, y: 30, width: 120, height: 100))
            let back = s.node(parent: card, rect: CGRect(x: 40, y: 30, width: 120, height: 100))
            s.setChildren(root, [stage]); s.setChildren(stage, [card]); s.setChildren(card, [front, back])
            s.visual(root) { SceneBuilder.put(&$0, NvTables.Visual.background, SceneBuilder.rgba(255, 255, 255)) }
            s.visual(front) { SceneBuilder.put(&$0, NvTables.Visual.background, SceneBuilder.rgba(220, 30, 30)) }
            s.visual(back) { SceneBuilder.put(&$0, NvTables.Visual.background, SceneBuilder.rgba(30, 80, 220)) }
            transform(&s, stage, perspective: 400)
            transform(&s, card, ry: angle, preserve3D: true)
            transform(&s, front, backfaceHidden: true)
            transform(&s, back, ry: 180, backfaceHidden: true)
            MockRuntime.shared.scenesBySurface[72] = s
            let c = try NvSurfaceController(surfaceId: 72, getInterface: noApp, runtimeApi: MockRuntime.api)
            c.store.sync()
            let v = Canvas { ctx, _ in NvSceneRenderer.draw(store: c.store, into: &ctx) }.frame(width: 200, height: 160)
            let r = ImageRenderer(content: v); r.scale = 1
            let img = try XCTUnwrap(r.cgImage)
            var red = 0, blue = 0, leftH = 0, rightH = 0
            for y in 0..<160 {
                for x in 0..<200 {
                    let p = pixel(img, x, y)
                    let isRed = p.r > 180 && p.g < 80 && p.b < 80
                    let isBlue = p.b > 180 && p.r < 80 && p.g < 120
                    if isRed { red += 1 }
                    if isBlue { blue += 1 }
                    if x == 65 && (isRed || isBlue) { leftH += 1 }
                    if x == 135 && (isRed || isBlue) { rightH += 1 }
                }
            }
            return (red, blue, leftH, rightH)
        }
        let at0 = try render(angle: 0)
        XCTAssertTrue(at0.red > 2000 && at0.blue == 0, "0deg shows front only: \(at0)")
        let at45 = try render(angle: 45)
        XCTAssertTrue(at45.red > 2000 && at45.blue == 0, "45deg shows front only: \(at45)")
        XCTAssertTrue(at45.leftH > at45.rightH + 10, "45deg perspective foreshortens left > right: \(at45)")
        let at180 = try render(angle: 180)
        XCTAssertTrue(at180.blue > 2000 && at180.red == 0, "180deg shows back only: \(at180)")
    }

    @MainActor
    func testSkewXAndConicGradientPaintAndTextDecorationStyle() throws {
        var s = SceneBuilder()
        let root = s.node(rect: CGRect(x: 0, y: 0, width: 100, height: 100))
        let skewed = s.node(parent: root, rect: CGRect(x: 30, y: 30, width: 40, height: 40))
        s.setChildren(root, [skewed])
        s.visual(root) { SceneBuilder.put(&$0, NvTables.Visual.background, SceneBuilder.rgba(255, 255, 255)) }
        s.visual(skewed) { SceneBuilder.put(&$0, NvTables.Visual.background, SceneBuilder.rgba(220, 38, 38)) }
        transform(&s, skewed, skewX: 45)
        MockRuntime.shared.scenesBySurface[72] = s
        let c = try NvSurfaceController(surfaceId: 72, getInterface: noApp, runtimeApi: MockRuntime.api)
        c.store.sync()
        let v = Canvas { ctx, _ in NvSceneRenderer.draw(store: c.store, into: &ctx) }.frame(width: 100, height: 100)
        let r = ImageRenderer(content: v); r.scale = 1
        let img = try XCTUnwrap(r.cgImage)
        let shifted = pixel(img, 78, 68)
        let vacated = pixel(img, 34, 68)
        XCTAssertTrue(shifted.r > 200 && shifted.g < 60 && shifted.b < 60, "skewX(45°) shifts bottom edge right: \(shifted)")
        XCTAssertTrue(vacated.r > 240 && vacated.g > 240 && vacated.b > 240, "skewX(45°) vacates bottom-left: \(vacated)")

        let conicBytes = NvBackgroundFillView.encodeConic(centerX: 0.5, centerY: 0.5, startAngleRad: 0, stops: [
            NvGradientStop(offset: 0, color: Rgba(r: 255, g: 0, b: 0, a: 255)),
            NvGradientStop(offset: 1, color: Rgba(r: 0, g: 0, b: 255, a: 255)),
        ])
        let decoded = conicBytes.withUnsafeBytes { NvBackgroundFillView.decode($0) }
        if case let .conic(cx, cy, angle, stops)? = decoded {
            XCTAssertEqual(cx, 0.5, accuracy: 1e-5)
            XCTAssertEqual(cy, 0.5, accuracy: 1e-5)
            XCTAssertEqual(angle, 0.0, accuracy: 1e-5)
            XCTAssertEqual(stops.count, 2)
        } else {
            XCTFail("Expected decoded .conic fill")
        }
        let spec = NvTypographySpec(decoration: NvTextDecoration.underline, decorationStyle: .wavy)
        XCTAssertEqual(spec.decorationStyle, .wavy)
    }

    @MainActor
    func testNonSquareConic45DegHardStopsAndStyledTextDecorationsRenderDistinctly() throws {
        // 1. SwiftUI non-square 200x100 conic gradient from 45deg with hard stops (duplicate offsets)
        var s = SceneBuilder()
        let root = s.node(rect: CGRect(x: 0, y: 0, width: 200, height: 100))
        let resId: UInt32 = 901
        let conicBytes = NvBackgroundFillView.encodeConic(centerX: 0.5, centerY: 0.5, startAngleRad: .pi / 4, stops: [
            NvGradientStop(offset: 0.0, color: Rgba(r: 255, g: 0, b: 0, a: 255)),
            NvGradientStop(offset: 0.5, color: Rgba(r: 255, g: 0, b: 0, a: 255)),
            NvGradientStop(offset: 0.5, color: Rgba(r: 0, g: 0, b: 255, a: 255)),
            NvGradientStop(offset: 1.0, color: Rgba(r: 0, g: 0, b: 255, a: 255)),
        ])
        MockRuntime.shared.resources[resId] = conicBytes
        MockRuntime.shared.resourceKinds[resId] = NvBackgroundFillView.resourceKind.value
        s.visual(root) { SceneBuilder.put(&$0, NvTables.Visual.backgroundFill, resId) }
        MockRuntime.shared.scenesBySurface[73] = s
        let c = try NvSurfaceController(surfaceId: 73, getInterface: noApp, runtimeApi: MockRuntime.api)
        c.store.sync()
        let v = Canvas { ctx, _ in NvSceneRenderer.draw(store: c.store, into: &ctx) }.frame(width: 200, height: 100)
        let r = ImageRenderer(content: v); r.scale = 1
        let img = try XCTUnwrap(r.cgImage)
        // Center (100, 50). True 45deg ray passes through (100 + d, 50 - d).
        // (140, 20) has dx=40, dy=-30 (~53deg > 45deg) -> red; (120, 10) has dx=20, dy=-40 (~26.6deg < 45deg) -> blue.
        let past45 = pixel(img, 140, 20)
        let before45 = pixel(img, 120, 10)
        XCTAssertTrue(past45.r > 200 && past45.b < 60, "non-square 200x100 conic 53deg must be red: \(past45)")
        XCTAssertTrue(before45.b > 200 && before45.r < 60, "non-square 200x100 conic 26.6deg must be blue: \(before45)")

        // 2. Single-run CoreText wavy underline & double underline render distinct pixels from solid
        func renderText(_ deco: UInt32, _ style: NvTextDecorationStyle) -> [UInt8] {
            var buf = [UInt8](repeating: 0, count: 160 * 50 * 4)
            let cg = CGContext(
                data: &buf, width: 160, height: 50, bitsPerComponent: 8, bytesPerRow: 160 * 4,
                space: CGColorSpaceCreateDeviceRGB(),
                bitmapInfo: CGImageAlphaInfo.premultipliedLast.rawValue | CGBitmapInfo.byteOrder32Big.rawValue
            )!
            cg.setFillColor(CGColor(red: 0, green: 0, blue: 0, alpha: 1))
            cg.fill(CGRect(x: 0, y: 0, width: 160, height: 50))
            let spec = NvTypographySpec(fontSize: 22, decoration: deco, decorationStyle: style)
            NvTypographyEngine.shared.draw(
                text: "MMMMMM", spec: spec, color: NvColor(Rgba(r: 255, g: 255, b: 255, a: 255))!,
                in: CGRect(x: 0, y: 0, width: 160, height: 50), into: cg
            )
            return buf
        }
        let solid = renderText(NvTextDecoration.underline, .solid)
        let wavy = renderText(NvTextDecoration.underline, .wavy)
        let dbl = renderText(NvTextDecoration.underline, .double)
        let over = renderText(NvTextDecoration.overline, .wavy)
        XCTAssertNotEqual(solid, wavy, "wavy underline must differ from solid")
        XCTAssertNotEqual(solid, dbl, "double underline must differ from solid")
        XCTAssertNotEqual(wavy, dbl, "wavy underline must differ from double")
        XCTAssertNotEqual(solid, over, "wavy overline must differ from solid underline")
    }

    @MainActor
    func testBoxBordersPerSideRingAndOutlineCoexist() throws {
        var s = SceneBuilder()
        let root = s.node(rect: CGRect(x: 0, y: 0, width: 100, height: 100))
        let box = s.node(parent: root, rect: CGRect(x: 20, y: 20, width: 60, height: 60))
        s.setChildren(root, [box])
        s.visual(root) { SceneBuilder.put(&$0, NvTables.Visual.background, SceneBuilder.rgba(255, 255, 255)) }
        let resId: UInt32 = 977
        let flags: UInt32 =
            (0x5 << nvBoxBordersSideWidthShift) |
            (0x5 << nvBoxBordersSideColorShift) |
            nvBoxBordersFlagRingWidth |
            nvBoxBordersFlagRingColor |
            nvBoxBordersFlagRingOffsetWidth |
            nvBoxBordersFlagRingOffsetColor
        let words: [UInt32] = [
            flags,
            Float(6).bitPattern, 0, Float(6).bitPattern, 0,
            SceneBuilder.rgba(255, 0, 0), 0, SceneBuilder.rgba(0, 0, 255), 0,
            Float(4).bitPattern, SceneBuilder.rgba(0, 255, 0),
            Float(3).bitPattern, SceneBuilder.rgba(255, 255, 0),
        ]
        var bytes = [UInt8]()
        bytes.reserveCapacity(words.count * 4)
        for w in words {
            var le = w.littleEndian
            withUnsafeBytes(of: &le) { bytes.append(contentsOf: $0) }
        }
        MockRuntime.shared.resources[resId] = bytes
        MockRuntime.shared.resourceKinds[resId] = NvBoxBordersView.resourceKind.value
        s.visual(box) {
            SceneBuilder.put(&$0, NvTables.Visual.background, SceneBuilder.rgba(240, 240, 240))
            SceneBuilder.put(&$0, NvTables.Visual.boxBorders, resId)
            SceneBuilder.put(&$0, NvTables.Visual.outlineWidth, Float(3))
            SceneBuilder.put(&$0, NvTables.Visual.outlineOffset, Float(10))
            SceneBuilder.put(&$0, NvTables.Visual.outlineColor, SceneBuilder.rgba(255, 0, 255))
        }
        MockRuntime.shared.scenesBySurface[74] = s
        let c = try NvSurfaceController(surfaceId: 74, getInterface: noApp, runtimeApi: MockRuntime.api)
        c.store.sync()
        let v = Canvas { ctx, _ in NvSceneRenderer.draw(store: c.store, into: &ctx) }.frame(width: 100, height: 100)
        let r = ImageRenderer(content: v); r.scale = 1
        let img = try XCTUnwrap(r.cgImage)
        let top = pixel(img, 50, 22)
        let bot = pixel(img, 50, 77)
        let left = pixel(img, 22, 50)
        let ringOff = pixel(img, 50, 18)
        let ring = pixel(img, 50, 14)
        let out = pixel(img, 50, 8)
        XCTAssertTrue(top.r > 230 && top.g < 25 && top.b < 25, "top border red: \(top)")
        XCTAssertTrue(bot.b > 230 && bot.r < 25 && bot.g < 25, "bottom border blue: \(bot)")
        XCTAssertTrue(left.r > 225 && left.g > 225 && left.b > 225, "unset left stays fill: \(left)")
        XCTAssertTrue(ringOff.r > 230 && ringOff.g > 230 && ringOff.b < 25, "ring offset yellow: \(ringOff)")
        XCTAssertTrue(ring.g > 230 && ring.r < 25 && ring.b < 25, "focus ring green: \(ring)")
        XCTAssertTrue(out.r > 230 && out.b > 230 && out.g < 25, "outline magenta coexists: \(out)")
    }

    @MainActor
    func testDottedBorderHasGapsAndBorderShapePerSideBorders() throws {
        // 1. Dotted border renders distinct dots with background gaps (not a solid line)
        var s = SceneBuilder()
        let root = s.node(rect: CGRect(x: 0, y: 0, width: 120, height: 80))
        let box = s.node(parent: root, rect: CGRect(x: 10, y: 10, width: 100, height: 60))
        s.setChildren(root, [box])
        s.visual(root) { SceneBuilder.put(&$0, NvTables.Visual.background, SceneBuilder.rgba(255, 255, 255)) }
        s.visual(box) {
            SceneBuilder.put(&$0, NvTables.Visual.background, SceneBuilder.rgba(255, 255, 255))
            SceneBuilder.put(&$0, NvTables.Visual.borderWidth, Float(4))
            SceneBuilder.put(&$0, NvTables.Visual.borderColor, SceneBuilder.rgba(255, 0, 0))
            SceneBuilder.put(&$0, NvTables.Visual.borderStyle, NvBorderStyle.dotted.rawValue)
        }
        MockRuntime.shared.scenesBySurface[75] = s
        let c = try NvSurfaceController(surfaceId: 75, getInterface: noApp, runtimeApi: MockRuntime.api)
        c.store.sync()
        let v = Canvas { ctx, _ in NvSceneRenderer.draw(store: c.store, into: &ctx) }.frame(width: 120, height: 80)
        let r = ImageRenderer(content: v); r.scale = 1
        let img = try XCTUnwrap(r.cgImage)
        var redPx = 0, whitePx = 0
        for x in 18..<102 {
            let p = pixel(img, x, 12)
            if p.r > 200 && p.g < 80 && p.b < 80 { redPx += 1 }
            else if p.r > 230 && p.g > 230 && p.b > 230 { whitePx += 1 }
        }
        XCTAssertGreaterThan(redPx, 8, "dotted border must paint visible red dots")
        XCTAssertGreaterThan(whitePx, 8, "dotted border must leave visible white gaps between dots")

        // 2. Per-side borders on a rounded box (`border_radius: 20`) clip cleanly to rounded corners
        var s2 = SceneBuilder()
        let root2 = s2.node(rect: CGRect(x: 0, y: 0, width: 100, height: 100))
        let rounded = s2.node(parent: root2, rect: CGRect(x: 10, y: 10, width: 80, height: 80))
        s2.setChildren(root2, [rounded])
        s2.visual(root2) { SceneBuilder.put(&$0, NvTables.Visual.background, SceneBuilder.rgba(255, 255, 255)) }
        let bbId: UInt32 = 979
        let bbFlags: UInt32 = (0x5 << nvBoxBordersSideWidthShift) | (0x5 << nvBoxBordersSideColorShift)
        let bbWords: [UInt32] = [
            bbFlags,
            Float(6).bitPattern, 0, Float(6).bitPattern, 0,
            SceneBuilder.rgba(255, 0, 0), 0, SceneBuilder.rgba(0, 0, 255), 0,
        ]
        var bbBytes = [UInt8]()
        for w in bbWords {
            var le = w.littleEndian
            withUnsafeBytes(of: &le) { bbBytes.append(contentsOf: $0) }
        }
        MockRuntime.shared.resources[bbId] = bbBytes
        MockRuntime.shared.resourceKinds[bbId] = NvBoxBordersView.resourceKind.value
        s2.visual(rounded) {
            SceneBuilder.put(&$0, NvTables.Visual.background, SceneBuilder.rgba(230, 230, 230))
            SceneBuilder.put(&$0, NvTables.Visual.borderRadius, Float(20))
            SceneBuilder.put(&$0, NvTables.Visual.boxBorders, bbId)
        }
        MockRuntime.shared.scenesBySurface[76] = s2
        let c2 = try NvSurfaceController(surfaceId: 76, getInterface: noApp, runtimeApi: MockRuntime.api)
        c2.store.sync()
        let v2 = Canvas { ctx, _ in NvSceneRenderer.draw(store: c2.store, into: &ctx) }.frame(width: 100, height: 100)
        let r2 = ImageRenderer(content: v2); r2.scale = 1
        let img2 = try XCTUnwrap(r2.cgImage)
        let topMid = pixel(img2, 50, 12)
        let botMid = pixel(img2, 50, 87)
        let cornerOut = pixel(img2, 11, 11) // outside 20px top-left corner curve -> white!
        XCTAssertTrue(topMid.r > 220 && topMid.g < 30 && topMid.b < 30, "rounded top red: \(topMid)")
        XCTAssertTrue(botMid.b > 220 && botMid.r < 30 && botMid.g < 30, "rounded bottom blue: \(botMid)")
        XCTAssertTrue(cornerOut.r > 235 && cornerOut.g > 235 && cornerOut.b > 235, "per-side border clipped to rounded top corner: \(cornerOut)")
    }

    private final class TestNativeOverlay: NvSwiftUIOverlayComponent, @unchecked Sendable {
        let tableKey: Key64
        init(tableKey: Key64) { self.tableKey = tableKey }
        func makeDescriptor(
            tables: NvRuntimeTables, table: TableReader, rowIndex: Int, nodeIndex: Int,
            nodeId: NodeId, borderBox: CGRect, visibleClip: CGRect?, opacity: Double
        ) -> NvAnyOverlayDescriptor? {
            NvAnyOverlayDescriptor(
                id: nodeId, tableKey: tableKey, frame: borderBox, visibleClip: visibleClip,
                opacity: opacity, payload: nodeId.raw
            )
        }
        @MainActor func makeView(descriptor: NvAnyOverlayDescriptor, controller: NvSurfaceController) -> AnyView {
            AnyView(Color(red: 0.1, green: 0.75, blue: 0.25))
        }
    }

    @MainActor
    func testNonTextNativeOverlayFollowsAncestorTransform() throws {
        let compKey = Key64.of("nv.test.swiftui_transformed_overlay")
        var s = SceneBuilder()
        let root = s.node(rect: CGRect(x: 0, y: 0, width: 240, height: 180))
        // Parent at (20, 20, 80, 40), rotated 90deg + translated (+100, +20):
        // parent center (60, 40) -> (160, 60); rotated extent covers x=[140..180], y=[20..100].
        let ancestor = s.node(parent: root, rect: CGRect(x: 20, y: 20, width: 80, height: 40))
        let ctrl = s.node(parent: ancestor, rect: CGRect(x: 20, y: 20, width: 80, height: 40))
        // Zero-scaled ancestor must omit its native overlay completely.
        let collapsed = s.node(parent: root, rect: CGRect(x: 10, y: 120, width: 40, height: 40))
        let hiddenCtrl = s.node(parent: collapsed, rect: CGRect(x: 10, y: 120, width: 40, height: 40))
        // Overflow-clipped ancestor clips a rotated/translated native overlay to (10..70, 110..170).
        let clipBox = s.node(parent: root, rect: CGRect(x: 10, y: 110, width: 60, height: 60))
        let clipRot = s.node(parent: clipBox, rect: CGRect(x: 10, y: 110, width: 100, height: 40))
        let clippedCtrl = s.node(parent: clipRot, rect: CGRect(x: 10, y: 110, width: 100, height: 40))
        s.setChildren(root, [ancestor, collapsed, clipBox])
        s.setChildren(ancestor, [ctrl])
        s.setChildren(collapsed, [hiddenCtrl])
        s.setChildren(clipBox, [clipRot])
        s.setChildren(clipRot, [clippedCtrl])
        s.sparse(compKey, words: 1, defaults: [0], ctrl) { $0[0] = 1 }
        s.sparse(compKey, words: 1, defaults: [0], hiddenCtrl) { $0[0] = 1 }
        s.sparse(compKey, words: 1, defaults: [0], clippedCtrl) { $0[0] = 1 }
        s.visual(clipBox) {
            SceneBuilder.put(&$0, NvTables.Visual.overflowX, NvOverflow.hidden.rawValue)
            SceneBuilder.put(&$0, NvTables.Visual.overflowY, NvOverflow.hidden.rawValue)
        }
        transform(&s, ancestor, tx: 100, ty: 20, deg: 90)
        transform(&s, collapsed, sx: 0, sy: 1)
        transform(&s, clipRot, tx: 10, ty: 0, deg: 90)

        MockRuntime.shared.scenesBySurface[77] = s
        let registry = NvSwiftUIComponentRegistry([], overlays: [TestNativeOverlay(tableKey: compKey)])
        let c = try NvSurfaceController(surfaceId: 77, getInterface: noApp, runtimeApi: MockRuntime.api, components: registry)
        c.store.sync()
        let overlays = c.store.sceneOverlays(includeOverlays: true).overlays
        XCTAssertEqual(overlays.count, 2, "zero-scaled overlay omitted; unclipped + clipped rotated overlays collected")
        let desc = try XCTUnwrap(overlays.first(where: { $0.id == ctrl }))
        let clippedDesc = try XCTUnwrap(overlays.first(where: { $0.id == clippedCtrl }))
        let tf = try XCTUnwrap(desc.transform, "non-translation ancestor transform attached")
        XCTAssertEqual(clippedDesc.visibleClip, CGRect(x: 10, y: 110, width: 60, height: 60))

        // Hit-test / coordinate inverse projection: painted points map into local bounds, stale layout misses.
        let proj = NvSceneRenderer.projectionTransform(of: tf)
        XCTAssertTrue(proj.isAffine)
        let inv = CGAffineTransform(
            a: proj.m11, b: proj.m12, c: proj.m21, d: proj.m22, tx: proj.m31, ty: proj.m32
        ).inverted()
        let localBounds = CGRect(origin: .zero, size: desc.frame.size)
        func localPoint(_ x: CGFloat, _ y: CGFloat) -> CGPoint {
            CGPoint(x: x - desc.frame.minX, y: y - desc.frame.minY).applying(inv)
        }
        XCTAssertTrue(localBounds.contains(localPoint(160, 60)))
        XCTAssertTrue(localBounds.contains(localPoint(160, 30)))
        XCTAssertFalse(localBounds.contains(localPoint(60, 40)))

        let stage = ZStack(alignment: .topLeading) {
            Color.white
            NvOverlayComponentLayer(controller: c, descriptors: overlays, components: registry)
        }.frame(width: 240, height: 180)
        let r = ImageRenderer(content: stage); r.scale = 1
        let img = try XCTUnwrap(r.cgImage)
        // Painted center (160, 60) and top wing (160, 30) are green; stale layout box (60, 40) is white.
        let paintedCenter = pixel(img, 160, 60)
        let paintedTop = pixel(img, 160, 30)
        let staleLayout = pixel(img, 60, 40)
        XCTAssertTrue(paintedCenter.g > 150 && paintedCenter.r < 60, "painted center green: \(paintedCenter)")
        XCTAssertTrue(paintedTop.g > 150 && paintedTop.r < 60, "painted rotated wing green: \(paintedTop)")
        XCTAssertTrue(staleLayout.r > 235 && staleLayout.g > 235 && staleLayout.b > 235, "stale layout box vacated: \(staleLayout)")
        // Clipped overlay paints inside (60, 130) (within clip 10..70, 110..170) and is clipped outside at (60, 95).
        let clippedInside = pixel(img, 60, 130)
        let clippedOutside = pixel(img, 60, 95)
        XCTAssertTrue(clippedInside.g > 150 && clippedInside.r < 60, "clipped overlay visible inside clip: \(clippedInside)")
        XCTAssertTrue(clippedOutside.r > 235 && clippedOutside.g > 235 && clippedOutside.b > 235, "overflow-hidden clips rotated wing: \(clippedOutside)")
    }
}
