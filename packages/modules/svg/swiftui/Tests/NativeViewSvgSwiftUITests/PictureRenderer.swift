import CoreGraphics
import NativeViewHost
import NativeViewSvgApple
import NativeViewSvgSwiftUI
import NativeViewSwiftUI
import SwiftUI
import XCTest

/// `nv.svg` on SwiftUI (`NativeViewSvgSwiftUI`): the shared cross-host fixture
/// (`packages/modules/svg/tests/fixtures`) painted through `NvSvgPictureRenderer` and
/// `NvSvgPaintComponent` (`NvSwiftUIComponentRegistry`).
final class NvSvgPictureRendererTests: XCTestCase {
    private static let fixtures = URL(fileURLWithPath: #filePath)
        .deletingLastPathComponent() // NativeViewSvgSwiftUITests
        .deletingLastPathComponent() // Tests
        .deletingLastPathComponent() // swiftui
        .deletingLastPathComponent() // svg
        .appendingPathComponent("tests/fixtures")

    private typealias Rgba8 = (UInt8, UInt8, UInt8, UInt8)
    private struct Expect { let x, y: Int; let untinted, tinted: Rgba8 }

    private func picture() throws -> [UInt8] {
        [UInt8](try Data(contentsOf: Self.fixtures.appendingPathComponent("native_paint.svgpic")))
    }

    private func expectations() throws -> (tint: UInt32, pixels: [Expect], rounding: [(UInt32, UInt32, UInt32)]) {
        let text = try String(contentsOf: Self.fixtures.appendingPathComponent("native_paint.expect"), encoding: .utf8)
        let rgba = { (hex: Substring) -> Rgba8? in
            guard let v = UInt32(hex, radix: 16) else { return nil }
            return (UInt8(v >> 24), UInt8((v >> 16) & 0xFF), UInt8((v >> 8) & 0xFF), UInt8(v & 0xFF))
        }
        var tint: UInt32?
        var pixels: [Expect] = []
        var rounding: [(UInt32, UInt32, UInt32)] = []
        for line in text.split(separator: "\n") where !line.hasPrefix("#") {
            let f = line.split(separator: " ")
            if f.count == 2, f[0] == "tint", let c = rgba(f[1]) {
                tint = UInt32(c.0) | UInt32(c.1) << 8 | UInt32(c.2) << 16 | UInt32(c.3) << 24
            } else if f.count == 4, f[0] == "round" {
                rounding.append((try XCTUnwrap(UInt32(f[1])), try XCTUnwrap(UInt32(f[2])), try XCTUnwrap(UInt32(f[3]))))
            } else {
                let x = try XCTUnwrap(Int(f[0])), y = try XCTUnwrap(Int(f[1]))
                XCTAssertEqual(f.count, 4, "x y UNTINTED TINTED")
                pixels.append(Expect(x: x, y: y, untinted: try XCTUnwrap(rgba(f[2])), tinted: try XCTUnwrap(rgba(f[3]))))
            }
        }
        return (try XCTUnwrap(tint), pixels, rounding)
    }

    @MainActor
    private func render(_ bytes: [UInt8], width: Int, height: Int, tint: UInt32? = nil) throws -> (Int, Int) -> (UInt8, UInt8, UInt8, UInt8) {
        var drawn = false
        let view = Canvas { context, size in
            drawn = NvSvgPictureRenderer.draw(bytes, into: context, in: CGRect(origin: .zero, size: size), tint: tint)
        }
        .frame(width: CGFloat(width), height: CGFloat(height))
        let renderer = ImageRenderer(content: view)
        renderer.scale = 1
        let image = try XCTUnwrap(renderer.cgImage)
        XCTAssertTrue(drawn)
        var px = [UInt8](repeating: 0, count: width * height * 4)
        let ctx = try XCTUnwrap(CGContext(
            data: &px, width: width, height: height, bitsPerComponent: 8, bytesPerRow: width * 4,
            space: CGColorSpace(name: CGColorSpace.sRGB)!,
            bitmapInfo: CGImageAlphaInfo.premultipliedLast.rawValue | CGBitmapInfo.byteOrder32Big.rawValue
        ))
        ctx.draw(image, in: CGRect(x: 0, y: 0, width: width, height: height))
        return { x, y in
            let i = (y * width + x) * 4
            let a = px[i + 3]
            let un = { (c: UInt8) -> UInt8 in a == 0 ? 0 : UInt8(min(255, Int(c) * 255 / Int(a))) }
            return (un(px[i]), un(px[i + 1]), un(px[i + 2]), a)
        }
    }

    private func check(
        _ sample: (Int, Int) -> (UInt8, UInt8, UInt8, UInt8),
        offsetX: Int, tinted: Bool, _ label: String
    ) throws {
        let near = { (a: UInt8, b: UInt8) in abs(Int(a) - Int(b)) <= 3 }
        for e in try expectations().pixels {
            let got = sample(e.x + offsetX, e.y)
            let want = tinted ? e.tinted : e.untinted
            if want.3 == 0 {
                XCTAssertLessThanOrEqual(got.3, 3, "\(label) (\(e.x + offsetX),\(e.y)) must stay untouched: \(got)")
            } else {
                XCTAssertTrue(
                    near(got.0, want.0) && near(got.1, want.1) && near(got.2, want.2) && near(got.3, want.3),
                    "\(label) (\(e.x + offsetX),\(e.y)) = \(got), want \(want)"
                )
            }
        }
    }

    @MainActor
    func testFixturePaintsFillRulesCurvesStrokesAndMeetAspect() throws {
        let bytes = try picture()
        try check(try render(bytes, width: 100, height: 100), offsetX: 0, tinted: false, "swiftui 100x100")
        let wide = try render(bytes, width: 200, height: 100)
        try check(wide, offsetX: 50, tinted: false, "swiftui 200x100")
        XCTAssertEqual(wide(20, 20).3, 0, "letterbox stays empty")
        XCTAssertEqual(wide(180, 20).3, 0, "letterbox stays empty")
    }

    @MainActor
    func testTintReachesOnlyCurrentColorPaints() throws {
        let tint = try expectations().tint
        try check(try render(try picture(), width: 100, height: 100, tint: tint), offsetX: 0, tinted: true, "swiftui tint")
    }

    func testResolvePaintMatchesRust() throws {
        let vectors = try expectations().rounding
        XCTAssertGreaterThanOrEqual(vectors.count, 9)
        for (tintA, alpha, want) in vectors {
            let tint = 0x00C0_6020 | tintA << 24
            XCTAssertEqual(NvSvgPictureRenderer.resolvePaint(alpha << 24, currentColor: true, tint: tint), 0x00C0_6020 | want << 24)
            XCTAssertEqual(NvSvgPictureRenderer.resolvePaint(0x0000_00FF | alpha << 24, currentColor: false, tint: tint), 0x0000_00FF | alpha << 24)
        }
        XCTAssertEqual(NvSvgPictureRenderer.resolvePaint(77 << 24, currentColor: true, tint: nil), 77 << 24)
    }

    func testViewBoxTransformMatchesRust() {
        let vb: (Float, Float, Float, Float) = (10, -4, 20, 10)
        let wide = NvSvgPictureRenderer.viewBoxTransform(viewBox: vb, width: 100, height: 30)
        XCTAssertEqual(wide?.scale, 3)
        XCTAssertEqual(wide?.offsetX, -10)
        XCTAssertEqual(wide?.offsetY, 12)
        let tall = NvSvgPictureRenderer.viewBoxTransform(viewBox: vb, width: 40, height: 400)
        XCTAssertEqual(tall?.scale, 2)
        XCTAssertEqual(tall?.offsetY, 198)
        XCTAssertNil(NvSvgPictureRenderer.viewBoxTransform(viewBox: vb, width: 0, height: 10))
        XCTAssertNil(NvSvgPictureRenderer.viewBoxTransform(viewBox: vb, width: .nan, height: 10))
    }

    @MainActor
    func testImplicitFiguresStartAtTheCurrentPoint() throws {
        var b: [UInt8] = []
        func u32(_ v: UInt32) { b += withUnsafeBytes(of: v.littleEndian, Array.init) }
        func f32(_ v: Float) { u32(v.bitPattern) }
        u32(8); u32(0); u32(0); [0, 0, 10, 10].forEach(f32)
        u32(2); f32(10); f32(0)
        u32(2); f32(10); f32(10)
        u32(5)
        u32(2); f32(10); f32(10)
        u32(2); f32(0); f32(10)
        u32(6); u32(1); u32(0xFF00_00FF); u32(0); f32(0)
        u32(5)
        u32(6); u32(1); u32(0xFF00_FF00); u32(0); f32(0)
        XCTAssertNil(NvSvgPicture.validate(b))
        let px = try render(b, width: 100, height: 100)
        for (x, y) in [(80, 20), (20, 80), (50, 50), (95, 5), (5, 95)] {
            let p = px(x, y)
            XCTAssertTrue(p.0 >= 252 && p.1 <= 3 && p.2 <= 3 && p.3 >= 252, "(\(x),\(y)) = \(p), want opaque red")
        }
    }

    func testZeroViewBoxExtentIsRejected() throws {
        var zeroWidth = try picture()
        zeroWidth.replaceSubrange(20 ..< 24, with: [0, 0, 0, 0])
        XCTAssertEqual(NvSvgPicture.validate(zeroWidth), .nonPositiveFloat)
        var negZeroHeight = try picture()
        negZeroHeight.replaceSubrange(24 ..< 28, with: [0, 0, 0, 0x80])
        XCTAssertEqual(NvSvgPicture.validate(negZeroHeight), .nonPositiveFloat)
    }

    @MainActor
    func testHostilePayloadsDrawNothing() throws {
        let bytes = try picture()
        var unknownOp = bytes
        unknownOp[28] = 77
        var nanCoord = bytes
        nanCoord.replaceSubrange(32 ..< 36, with: [0, 0, 0xC0, 0x7F])
        for bad in [[], Array(bytes.dropLast(4)), unknownOp, nanCoord, bytes + [0, 0, 0, 0]] {
            var drawn = true
            let view = Canvas { context, size in
                drawn = NvSvgPictureRenderer.draw(bad, into: context, in: CGRect(origin: .zero, size: size))
            }.frame(width: 20, height: 20)
            let renderer = ImageRenderer(content: view)
            renderer.scale = 1
            _ = renderer.cgImage
            XCTAssertFalse(drawn, "\(bad.count)-byte hostile payload must draw nothing")
        }
    }

    func testSvgPaintComponentRegistersTableKeyAndPhase() {
        let comp = NvSvgPaintComponent()
        XCTAssertEqual(comp.tableKey, NvSvgTables.Svg.key)
        XCTAssertEqual(comp.phase, .beforeBorders)
        let registry = NvSwiftUIComponentRegistry([comp])
        XCTAssertEqual(registry.count, 1)
    }

    @MainActor
    func testMirrorHorizontalReflectsAboutNodeBox() throws {
        var b: [UInt8] = []
        func u32(_ v: UInt32) { b += withUnsafeBytes(of: v.littleEndian, Array.init) }
        func f32(_ v: Float) { u32(v.bitPattern) }
        // 24x24 viewBox with a red bar on the left (x in 0..6).
        u32(6); u32(0); u32(0); [0, 0, 24, 24].forEach(f32)
        u32(1); f32(0); f32(0)
        u32(2); f32(6); f32(0)
        u32(2); f32(6); f32(24)
        u32(2); f32(0); f32(24)
        u32(5)
        u32(6); u32(1); u32(0xFF00_00FF); u32(0); f32(0)
        XCTAssertNil(NvSvgPicture.validate(b))

        func sample(mirror: Bool) throws -> (Int, Int) -> (UInt8, UInt8, UInt8, UInt8) {
            let view = Canvas { context, size in
                XCTAssertTrue(NvSvgPictureRenderer.draw(
                    b, into: context, in: CGRect(origin: .zero, size: size), mirrorHorizontal: mirror
                ))
            }.frame(width: 48, height: 24)
            let renderer = ImageRenderer(content: view)
            renderer.scale = 1
            let img = try XCTUnwrap(renderer.cgImage)
            let w = img.width, h = img.height
            var rgba = [UInt8](repeating: 0, count: w * h * 4)
            let cs = CGColorSpace(name: CGColorSpace.sRGB)!
            let ctx = CGContext(
                data: &rgba, width: w, height: h, bitsPerComponent: 8, bytesPerRow: w * 4, space: cs,
                bitmapInfo: CGImageAlphaInfo.premultipliedLast.rawValue
            )!
            ctx.draw(img, in: CGRect(x: 0, y: 0, width: w, height: h))
            return { x, y in
                let i = (y * w + x) * 4
                return (rgba[i], rgba[i + 1], rgba[i + 2], rgba[i + 3])
            }
        }

        // 48x24 box: viewBox sits at x 12..36 -> left bar is 12..18 (LTR) or 30..36 (RTL mirrored).
        let ltr = try sample(mirror: false)
        XCTAssertGreaterThanOrEqual(ltr(14, 12).0, 250)
        XCTAssertEqual(ltr(33, 12).3, 0)

        let rtl = try sample(mirror: true)
        XCTAssertGreaterThanOrEqual(rtl(33, 12).0, 250)
        XCTAssertEqual(rtl(14, 12).3, 0)
    }
}
