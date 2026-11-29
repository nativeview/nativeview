import CoreGraphics
import NveHost
import SwiftUI
import XCTest
@testable import NveSwiftUI

/// `nve.svg` on SwiftUI: the shared cross-host fixture (`packages/modules/svg/tests/fixtures`)
/// painted through `GraphicsContext` paths and checked pixel by pixel.
final class NveSvgPictureRendererTests: XCTestCase {
    private static let fixtures = URL(fileURLWithPath: #filePath)
        .deletingLastPathComponent().deletingLastPathComponent().deletingLastPathComponent()
        .deletingLastPathComponent().deletingLastPathComponent()
        .appendingPathComponent("packages/modules/svg/tests/fixtures")

    private struct Expect { let x, y: Int; let rgba: (UInt8, UInt8, UInt8, UInt8) }

    private func picture() throws -> [UInt8] {
        [UInt8](try Data(contentsOf: Self.fixtures.appendingPathComponent("native_paint.svgpic")))
    }

    private func expectations() throws -> [Expect] {
        let text = try String(contentsOf: Self.fixtures.appendingPathComponent("native_paint.expect"), encoding: .utf8)
        return text.split(separator: "\n").compactMap { line in
            guard !line.hasPrefix("#") else { return nil }
            let f = line.split(separator: " ")
            guard f.count == 3, let x = Int(f[0]), let y = Int(f[1]), let v = UInt32(f[2], radix: 16) else { return nil }
            return Expect(x: x, y: y, rgba: (UInt8(v >> 24), UInt8((v >> 16) & 0xFF), UInt8((v >> 8) & 0xFF), UInt8(v & 0xFF)))
        }
    }

    /// Straight sRGB RGBA8 pixels of `bytes` drawn into a `width x height` SwiftUI `Canvas`.
    @MainActor
    private func render(_ bytes: [UInt8], width: Int, height: Int, tint: UInt32? = nil) throws -> (Int, Int) -> (UInt8, UInt8, UInt8, UInt8) {
        var drawn = false
        let view = Canvas { context, size in
            drawn = NveSvgPictureRenderer.draw(bytes, into: context, in: CGRect(origin: .zero, size: size), tint: tint)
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
        offsetX: Int, tint: (UInt8, UInt8, UInt8, UInt8)?, _ label: String
    ) throws {
        let near = { (a: UInt8, b: UInt8) in abs(Int(a) - Int(b)) <= 3 }
        for e in try expectations() {
            let got = sample(e.x + offsetX, e.y)
            let want = e.rgba.3 != 0 ? (tint ?? e.rgba) : e.rgba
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
        try check(try render(bytes, width: 100, height: 100), offsetX: 0, tint: nil, "swiftui 100x100")
        let wide = try render(bytes, width: 200, height: 100)
        try check(wide, offsetX: 50, tint: nil, "swiftui 200x100")
        XCTAssertEqual(wide(20, 20).3, 0, "letterbox stays empty")
        XCTAssertEqual(wide(180, 20).3, 0, "letterbox stays empty")
    }

    @MainActor
    func testTintRecolorsOnlyExistingPaints() throws {
        let tint: (UInt8, UInt8, UInt8, UInt8) = (10, 120, 200, 255)
        let packed = UInt32(tint.0) | UInt32(tint.1) << 8 | UInt32(tint.2) << 16 | UInt32(tint.3) << 24
        try check(try render(try picture(), width: 100, height: 100, tint: packed), offsetX: 0, tint: tint, "swiftui tint")
    }

    func testViewBoxTransformMatchesRust() {
        // `nve_svg::view_box_transform((10, -4, 20, 10), 0, 0, w, h)`.
        let vb: (Float, Float, Float, Float) = (10, -4, 20, 10)
        let wide = NveSvgPictureRenderer.viewBoxTransform(viewBox: vb, width: 100, height: 30)
        XCTAssertEqual(wide?.scale, 3)
        XCTAssertEqual(wide?.offsetX, -10)
        XCTAssertEqual(wide?.offsetY, 12)
        let tall = NveSvgPictureRenderer.viewBoxTransform(viewBox: vb, width: 40, height: 400)
        XCTAssertEqual(tall?.scale, 2)
        XCTAssertEqual(tall?.offsetY, 198)
        XCTAssertNil(NveSvgPictureRenderer.viewBoxTransform(viewBox: vb, width: 0, height: 10))
        XCTAssertNil(NveSvgPictureRenderer.viewBoxTransform(viewBox: vb, width: .nan, height: 10))
    }

    /// Hand-built (validator-legal, never parser-produced) stream in a `0 0 10 10` viewBox: a
    /// segment at path start and one after `Close` each start an implicit figure at the figure start
    /// `(0, 0)`, so the two triangles cover the whole square; a bare `Close` paints nothing.
    @MainActor
    func testImplicitFiguresStartAtTheCurrentPoint() throws {
        var b: [UInt8] = []
        func u32(_ v: UInt32) { b += withUnsafeBytes(of: v.littleEndian, Array.init) }
        func f32(_ v: Float) { u32(v.bitPattern) }
        u32(8); u32(0); u32(0); [0, 0, 10, 10].forEach(f32)
        u32(2); f32(10); f32(0)   // LineTo at path start: implicit MoveTo (0, 0)
        u32(2); f32(10); f32(10)
        u32(5)                    // Close: current point back to (0, 0)
        u32(2); f32(10); f32(10)  // LineTo after Close: implicit MoveTo (0, 0), not (10, 10)
        u32(2); f32(0); f32(10)
        u32(6); u32(1); u32(0xFF00_00FF); u32(0); f32(0)
        u32(5)                    // bare Close
        u32(6); u32(1); u32(0xFF00_FF00); u32(0); f32(0)
        XCTAssertNil(NveSvgPicture.validate(b))
        let px = try render(b, width: 100, height: 100)
        for (x, y) in [(80, 20), (20, 80), (50, 50), (95, 5), (5, 95)] {
            let p = px(x, y)
            XCTAssertTrue(p.0 >= 252 && p.1 <= 3 && p.2 <= 3 && p.3 >= 252, "(\(x),\(y)) = \(p), want opaque red")
        }
    }

    func testZeroViewBoxExtentIsRejected() throws {
        var zeroWidth = try picture()
        zeroWidth.replaceSubrange(20 ..< 24, with: [0, 0, 0, 0])
        XCTAssertEqual(NveSvgPicture.validate(zeroWidth), .nonPositiveFloat)
        var negZeroHeight = try picture()
        negZeroHeight.replaceSubrange(24 ..< 28, with: [0, 0, 0, 0x80])
        XCTAssertEqual(NveSvgPicture.validate(negZeroHeight), .nonPositiveFloat)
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
                drawn = NveSvgPictureRenderer.draw(bad, into: context, in: CGRect(origin: .zero, size: size))
            }.frame(width: 20, height: 20)
            let renderer = ImageRenderer(content: view)
            renderer.scale = 1
            _ = renderer.cgImage
            XCTAssertFalse(drawn, "\(bad.count)-byte hostile payload must draw nothing")
        }
    }
}
