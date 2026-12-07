#if canImport(SwiftUI) && canImport(CoreGraphics)
import CoreGraphics
import Foundation
import NativeViewHost
import SwiftUI
import XCTest
@testable import NativeViewSvgApple

/// Honest `@MainActor` SwiftUI `ImageRenderer` pixel-verification tests for `NvSvgPathView`,
/// including the shared cross-host fixture (`packages/modules/svg/tests/fixtures/native_paint.*`).
final class NvSvgPathViewRendererTests: XCTestCase {
    private static let fixtures = URL(fileURLWithPath: #filePath)
        .deletingLastPathComponent() // NativeViewSvgAppleTests
        .deletingLastPathComponent() // Tests
        .deletingLastPathComponent() // apple
        .deletingLastPathComponent() // svg
        .appendingPathComponent("tests/fixtures")

    private typealias Rgba8 = (UInt8, UInt8, UInt8, UInt8)
    private struct Expect { let x, y: Int; let untinted, tinted: Rgba8 }

    private func fixturePictureBytes() throws -> [UInt8] {
        [UInt8](try Data(contentsOf: Self.fixtures.appendingPathComponent("native_paint.svgpic")))
    }

    private func fixtureExpectations() throws -> (tint: Rgba, pixels: [Expect]) {
        let text = try String(
            contentsOf: Self.fixtures.appendingPathComponent("native_paint.expect"),
            encoding: .utf8
        )
        let parseRgba = { (hex: Substring) -> Rgba8? in
            guard let v = UInt32(hex, radix: 16) else { return nil }
            return (UInt8(v >> 24), UInt8((v >> 16) & 0xFF), UInt8((v >> 8) & 0xFF), UInt8(v & 0xFF))
        }
        var tint: Rgba?
        var pixels: [Expect] = []
        for line in text.split(separator: "\n") where !line.hasPrefix("#") {
            let f = line.split(separator: " ")
            if f.count == 2, f[0] == "tint", let c = parseRgba(f[1]) {
                tint = Rgba(r: c.0, g: c.1, b: c.2, a: c.3)
            } else if f.first == "round" {
                continue
            } else {
                let x = try XCTUnwrap(Int(f[0]))
                let y = try XCTUnwrap(Int(f[1]))
                XCTAssertEqual(f.count, 4, "x y UNTINTED TINTED")
                pixels.append(Expect(
                    x: x,
                    y: y,
                    untinted: try XCTUnwrap(parseRgba(f[2])),
                    tinted: try XCTUnwrap(parseRgba(f[3]))
                ))
            }
        }
        return (try XCTUnwrap(tint), pixels)
    }

    @MainActor
    private func renderPixels<V: View>(
        _ view: V,
        width: Int,
        height: Int
    ) throws -> (Int, Int) -> Rgba8 {
        let renderer = ImageRenderer(content: view.frame(width: CGFloat(width), height: CGFloat(height)))
        renderer.scale = 1
        let image = try XCTUnwrap(renderer.cgImage)
        var px = [UInt8](repeating: 0, count: width * height * 4)
        let ctx = try XCTUnwrap(CGContext(
            data: &px,
            width: width,
            height: height,
            bitsPerComponent: 8,
            bytesPerRow: width * 4,
            space: CGColorSpace(name: CGColorSpace.sRGB)!,
            bitmapInfo: CGImageAlphaInfo.premultipliedLast.rawValue | CGBitmapInfo.byteOrder32Big.rawValue
        ))
        ctx.draw(image, in: CGRect(x: 0, y: 0, width: width, height: height))
        return { x, y in
            let i = (y * width + x) * 4
            let a = px[i + 3]
            let unpremultiply = { (c: UInt8) -> UInt8 in
                a == 0 ? 0 : UInt8(min(255, Int(c) * 255 / Int(a)))
            }
            return (unpremultiply(px[i]), unpremultiply(px[i + 1]), unpremultiply(px[i + 2]), a)
        }
    }

    private func checkFixturePixels(
        _ sample: (Int, Int) -> Rgba8,
        offsetX: Int,
        tinted: Bool,
        _ label: String
    ) throws {
        let near = { (a: UInt8, b: UInt8) in abs(Int(a) - Int(b)) <= 3 }
        for e in try fixtureExpectations().pixels {
            let got = sample(e.x + offsetX, e.y)
            let want = tinted ? e.tinted : e.untinted
            if want.3 == 0 {
                XCTAssertLessThanOrEqual(
                    got.3,
                    3,
                    "\(label) (\(e.x + offsetX),\(e.y)) must stay untouched: \(got)"
                )
            } else {
                XCTAssertTrue(
                    near(got.0, want.0) && near(got.1, want.1) && near(got.2, want.2) && near(got.3, want.3),
                    "\(label) (\(e.x + offsetX),\(e.y)) = \(got), want \(want)"
                )
            }
        }
    }

    private static func makeHashedPictureBytes(
        opCount: UInt32,
        viewBox: (Float, Float, Float, Float),
        opWords: [UInt32]
    ) -> [UInt8] {
        var body: [UInt32] = [
            viewBox.0.bitPattern,
            viewBox.1.bitPattern,
            viewBox.2.bitPattern,
            viewBox.3.bitPattern,
        ]
        body.append(contentsOf: opWords)
        var hasher = Xxh64Hasher(seed: 0)
        for w in body { hasher.update(u32: w) }
        let digest = hasher.digest()
        var words: [UInt32] = [
            opCount,
            UInt32(truncatingIfNeeded: digest),
            UInt32(truncatingIfNeeded: digest >> 32),
        ]
        words.append(contentsOf: body)
        var out: [UInt8] = []
        out.reserveCapacity(words.count * 4)
        for w in words {
            withUnsafeBytes(of: w.littleEndian) { out.append(contentsOf: $0) }
        }
        return out
    }

    @MainActor
    func testSharedNativePaintFixtureUntintedMeetAspectAndTinted() throws {
        let bytes = try fixturePictureBytes()
        let untintedModel = try XCTUnwrap(NvSvgModel.decode(pictureBytes: bytes))
        let square = try renderPixels(NvSvgPathView(model: untintedModel), width: 100, height: 100)
        try checkFixturePixels(square, offsetX: 0, tinted: false, "NvSvgPathView 100x100")

        let wide = try renderPixels(NvSvgPathView(model: untintedModel), width: 200, height: 100)
        try checkFixturePixels(wide, offsetX: 50, tinted: false, "NvSvgPathView 200x100")
        XCTAssertEqual(wide(20, 20).3, 0, "left letterbox must stay transparent")
        XCTAssertEqual(wide(180, 20).3, 0, "right letterbox must stay transparent")

        let tint = try fixtureExpectations().tint
        let tintedModel = try XCTUnwrap(NvSvgModel.decode(pictureBytes: bytes, tint: tint))
        let tinted = try renderPixels(NvSvgPathView(model: tintedModel), width: 100, height: 100)
        try checkFixturePixels(tinted, offsetX: 0, tinted: true, "NvSvgPathView tinted")
    }

    @MainActor
    func testImplicitSubpathsAtStartAfterCloseAndBareClose() throws {
        // Mirrors NvSvgPictureRendererTests.testImplicitFiguresStartAtTheCurrentPoint:
        // LineTo at path start and LineTo after Close each open an implicit figure at (0, 0),
        // covering the full 10x10 square in opaque red; a bare Close paints nothing.
        let ops: [UInt32] = [
            NvSvgPictureOpcode.lineTo.rawValue, Float(10).bitPattern, Float(0).bitPattern,
            NvSvgPictureOpcode.lineTo.rawValue, Float(10).bitPattern, Float(10).bitPattern,
            NvSvgPictureOpcode.close.rawValue,
            NvSvgPictureOpcode.lineTo.rawValue, Float(10).bitPattern, Float(10).bitPattern,
            NvSvgPictureOpcode.lineTo.rawValue, Float(0).bitPattern, Float(10).bitPattern,
            NvSvgPictureOpcode.paintPath.rawValue,
            NvSvgModel.paintFillFlag,
            Rgba(r: 255, g: 0, b: 0, a: 255).packed,
            0,
            Float(0).bitPattern,
            // Second shape: bare Close only -> must paint nothing (not green).
            NvSvgPictureOpcode.close.rawValue,
            NvSvgPictureOpcode.paintPath.rawValue,
            NvSvgModel.paintFillFlag,
            Rgba(r: 0, g: 255, b: 0, a: 255).packed,
            0,
            Float(0).bitPattern,
        ]
        let bytes = Self.makeHashedPictureBytes(opCount: 8, viewBox: (0, 0, 10, 10), opWords: ops)
        let model = try XCTUnwrap(NvSvgModel.decode(pictureBytes: bytes))
        let px = try renderPixels(NvSvgPathView(model: model), width: 100, height: 100)
        for (x, y) in [(80, 20), (20, 80), (50, 50), (95, 5), (5, 95)] {
            let p = px(x, y)
            XCTAssertTrue(
                p.0 >= 252 && p.1 <= 3 && p.2 <= 3 && p.3 >= 252,
                "(\(x),\(y)) = \(p), want opaque red"
            )
        }
    }

    @MainActor
    func testRtlMirrorDirectionalFlipsAsymmetricShapeHorizontally() throws {
        // Left-half red rectangle [0..5, 0..10] inside 10x10 viewBox.
        let shape = NvSvgShape(
            commands: [
                .moveTo(x: 0, y: 0),
                .lineTo(x: 5, y: 0),
                .lineTo(x: 5, y: 10),
                .lineTo(x: 0, y: 10),
                .close,
            ],
            fill: .color(Rgba(r: 255, g: 0, b: 0, a: 255)),
            stroke: nil,
            strokeWidth: 0,
            fillRule: .nonZero
        )
        let mirroredModel = NvSvgModel(
            contentHash: 1,
            viewBox: NvSvgViewBox(x: 0, y: 0, width: 10, height: 10),
            shapes: [shape],
            mirrorDirectional: true
        )
        let ltr = try renderPixels(
            NvSvgPathView(model: mirroredModel).environment(\.layoutDirection, .leftToRight),
            width: 100,
            height: 100
        )
        XCTAssertGreaterThanOrEqual(ltr(25, 50).0, 250)
        XCTAssertEqual(ltr(75, 50).3, 0)

        let rtl = try renderPixels(
            NvSvgPathView(model: mirroredModel).environment(\.layoutDirection, .rightToLeft),
            width: 100,
            height: 100
        )
        XCTAssertEqual(rtl(25, 50).3, 0, "RTL mirrored view must move left half to right half")
        XCTAssertGreaterThanOrEqual(rtl(75, 50).0, 250)

        let fixedModel = NvSvgModel(
            contentHash: 2,
            viewBox: NvSvgViewBox(x: 0, y: 0, width: 10, height: 10),
            shapes: [shape],
            mirrorDirectional: false
        )
        let rtlUnmirrored = try renderPixels(
            NvSvgPathView(model: fixedModel).environment(\.layoutDirection, .rightToLeft),
            width: 100,
            height: 100
        )
        XCTAssertGreaterThanOrEqual(rtlUnmirrored(25, 50).0, 250)
        XCTAssertEqual(rtlUnmirrored(75, 50).3, 0)
    }

    @MainActor
    func testZeroAlphaAndEmptyCommandShapesRenderCleanly() throws {
        let model = NvSvgModel(
            contentHash: 3,
            viewBox: NvSvgViewBox(x: 0, y: 0, width: 10, height: 10),
            shapes: [
                NvSvgShape(commands: [], fill: .color(Rgba(r: 255, g: 0, b: 0, a: 255)), stroke: nil, strokeWidth: 0, fillRule: .nonZero),
                NvSvgShape(
                    commands: [.moveTo(x: 0, y: 0), .lineTo(x: 10, y: 0), .lineTo(x: 10, y: 10), .close],
                    fill: .color(Rgba(r: 255, g: 0, b: 0, a: 0)),
                    stroke: .currentColor(alpha: 0),
                    strokeWidth: 2,
                    fillRule: .nonZero
                ),
            ]
        )
        let px = try renderPixels(NvSvgPathView(model: model), width: 40, height: 40)
        XCTAssertEqual(px(20, 20).3, 0)
    }
}
#endif
