import CoreGraphics
import Foundation
import NveCanvasApple
import NveCanvasSwiftUI
import NveHost
import NveSwiftUI
import SwiftUI
import XCTest

private struct DrawListBuilder {
    private var words: [UInt32] = [0]
    private var opCount: UInt32 = 0

    private mutating func appendU32(_ v: UInt32) { words.append(v) }
    private mutating func appendF32(_ v: Float) { words.append(v.bitPattern) }

    mutating func clear(_ rgba: UInt32) {
        appendU32(NveDrawListRenderer.opClear); appendU32(rgba); opCount += 1
    }
    mutating func fillRect(_ x: Float, _ y: Float, _ w: Float, _ h: Float, _ rgba: UInt32) {
        appendU32(NveDrawListRenderer.opFillRect)
        appendF32(x); appendF32(y); appendF32(w); appendF32(h); appendU32(rgba); opCount += 1
    }
    mutating func fillRoundedRect(_ x: Float, _ y: Float, _ w: Float, _ h: Float, _ radius: Float, _ rgba: UInt32) {
        appendU32(NveDrawListRenderer.opFillRoundedRect)
        appendF32(x); appendF32(y); appendF32(w); appendF32(h); appendF32(radius); appendU32(rgba); opCount += 1
    }
    mutating func fillCircle(_ cx: Float, _ cy: Float, _ radius: Float, _ rgba: UInt32) {
        appendU32(NveDrawListRenderer.opFillCircle)
        appendF32(cx); appendF32(cy); appendF32(radius); appendU32(rgba); opCount += 1
    }
    mutating func strokeLine(_ x0: Float, _ y0: Float, _ x1: Float, _ y1: Float, _ width: Float, _ rgba: UInt32) {
        appendU32(NveDrawListRenderer.opStrokeLine)
        appendF32(x0); appendF32(y0); appendF32(x1); appendF32(y1); appendF32(width); appendU32(rgba); opCount += 1
    }
    mutating func strokePolyline(_ points: [(Float, Float)], _ width: Float, _ rgba: UInt32) {
        appendU32(NveDrawListRenderer.opStrokePolyline)
        appendF32(width); appendU32(rgba); appendU32(UInt32(points.count))
        for (px, py) in points { appendF32(px); appendF32(py) }
        opCount += 1
    }
    mutating func clipRect(_ x: Float, _ y: Float, _ w: Float, _ h: Float) {
        appendU32(NveDrawListRenderer.opClipRect)
        appendF32(x); appendF32(y); appendF32(w); appendF32(h); opCount += 1
    }
    mutating func restoreClip() { appendU32(NveDrawListRenderer.opRestoreClip); opCount += 1 }

    func finish() -> Data {
        var out = words
        out[0] = opCount
        return encodeWords(out)
    }
}

private func encodeWords(_ words: [UInt32]) -> Data {
    var bytes = Data(capacity: words.count * 4)
    for w in words {
        withUnsafeBytes(of: w.littleEndian) { bytes.append(contentsOf: $0) }
    }
    return bytes
}

private func rgbaPixel(in cgImage: CGImage, x: Int, y: Int) -> (UInt8, UInt8, UInt8, UInt8) {
    var pixel = [UInt8](repeating: 0, count: 4)
    let ctx = CGContext(
        data: &pixel, width: 1, height: 1, bitsPerComponent: 8, bytesPerRow: 4,
        space: CGColorSpaceCreateDeviceRGB(),
        bitmapInfo: CGImageAlphaInfo.premultipliedLast.rawValue | CGBitmapInfo.byteOrder32Big.rawValue
    )!
    ctx.draw(
        cgImage,
        in: CGRect(x: -CGFloat(x), y: -CGFloat(cgImage.height - 1 - y),
                   width: CGFloat(cgImage.width), height: CGFloat(cgImage.height))
    )
    return (pixel[0], pixel[1], pixel[2], pixel[3])
}

final class NveDrawListRendererTests: XCTestCase {
    @MainActor
    func testDrawListRendererPaintsAll8OpcodesAndRejectsLegacyBase64() throws {
        var b = DrawListBuilder()
        b.clear(Rgba.pack(10, 20, 30))
        b.fillRect(4, 4, 24, 24, Rgba.pack(220, 38, 38))
        b.fillRoundedRect(34, 4, 24, 24, 6, Rgba.pack(16, 185, 129))
        b.fillCircle(76, 16, 10, Rgba.pack(37, 99, 235))
        b.strokeLine(4, 42, 92, 42, 4, Rgba.pack(245, 158, 11))
        b.strokePolyline([(6, 62), (48, 52), (90, 62)], 4, Rgba.pack(236, 72, 153))
        b.clipRect(10, 70, 30, 20)
        b.fillRect(0, 70, 96, 20, Rgba.pack(255, 255, 255))
        b.restoreClip()
        b.fillRect(70, 74, 16, 12, Rgba.pack(56, 189, 248))
        let drawData = b.finish()
        XCTAssertEqual(drawData.count, 56 * 4)

        let header = try NveDrawListRenderer.validate(drawData)
        XCTAssertEqual(header.opCount, 10)

        var executedOps = 0
        let canvas = Canvas { ctx, size in
            executedOps = (try? NveDrawListRenderer.draw(drawData, into: &ctx, in: CGRect(origin: .zero, size: size))) ?? -1
        }.frame(width: 96, height: 96)
        let renderer = ImageRenderer(content: canvas)
        renderer.scale = 1.0
        let cg = try XCTUnwrap(renderer.cgImage)
        XCTAssertEqual(executedOps, 10)

        XCTAssertEqual(rgbaPixel(in: cg, x: 2, y: 2).0, 10, accuracy: 2)
        XCTAssertEqual(rgbaPixel(in: cg, x: 16, y: 16).0, 220, accuracy: 3)
        XCTAssertEqual(rgbaPixel(in: cg, x: 46, y: 16).1, 185, accuracy: 3)
        XCTAssertEqual(rgbaPixel(in: cg, x: 76, y: 16).2, 235, accuracy: 3)
        XCTAssertEqual(rgbaPixel(in: cg, x: 48, y: 42).0, 245, accuracy: 3)
        XCTAssertGreaterThan(rgbaPixel(in: cg, x: 48, y: 52).0, 180)
        XCTAssertEqual(rgbaPixel(in: cg, x: 25, y: 80).0, 255, accuracy: 2)
        XCTAssertEqual(rgbaPixel(in: cg, x: 55, y: 80).0, 10, accuracy: 2)
        XCTAssertEqual(rgbaPixel(in: cg, x: 78, y: 80).2, 248, accuracy: 3)

        let retiredAttr = Data(("nve-draw1;b64," + drawData.base64EncodedString()).utf8)
        XCTAssertThrowsError(try NveDrawListRenderer.validate(retiredAttr))
    }

    func testDrawListValidatorRejectsTruncatedCorruptNonFiniteAndOversizedBuffers() throws {
        let black = Rgba.pack(0, 0, 0)
        let white = Rgba.pack(255, 255, 255)
        var parity = DrawListBuilder()
        parity.clear(black)
        parity.fillRect(1.0, 2.0, 3.0, 4.0, white)
        parity.strokePolyline([(5.0, 6.0)], 2.5, white)
        parity.restoreClip()
        XCTAssertEqual(try NveDrawListRenderer.validate(parity.finish()), NveDrawListHeader(opCount: 4))

        XCTAssertThrowsError(try NveDrawListRenderer.validate(Data())) { XCTAssertEqual($0 as? NveDrawListError, .truncated) }
        XCTAssertThrowsError(try NveDrawListRenderer.validate(Data([1, 2, 3]))) { XCTAssertEqual($0 as? NveDrawListError, .truncated) }
        let tooMany = UInt32(NveDrawListConstants.maxOps + 1)
        XCTAssertThrowsError(try NveDrawListRenderer.validate(encodeWords([tooMany]))) {
            XCTAssertEqual($0 as? NveDrawListError, .opCountExceedsLimit(tooMany))
        }
        for badOp: UInt32 in [0, 9, 0x7F, 0x0001_0001] {
            XCTAssertThrowsError(try NveDrawListRenderer.validate(encodeWords([1, badOp]))) {
                XCTAssertEqual($0 as? NveDrawListError, .unknownOpcode(badOp))
            }
        }
        var nanBuilder = DrawListBuilder()
        nanBuilder.fillRect(.nan, 0, 10, 10, Rgba.pack(255, 0, 0))
        XCTAssertThrowsError(try NveDrawListRenderer.validate(nanBuilder.finish())) {
            XCTAssertEqual($0 as? NveDrawListError, .nonFiniteFloat)
        }
        var negCircle = DrawListBuilder()
        negCircle.fillCircle(0, 0, -1, white)
        XCTAssertThrowsError(try NveDrawListRenderer.validate(negCircle.finish())) {
            XCTAssertEqual($0 as? NveDrawListError, .negativeFloat)
        }
        var negZero = DrawListBuilder()
        negZero.fillCircle(0, 0, -0.0, white)
        XCTAssertEqual(try NveDrawListRenderer.validate(negZero.finish()), NveDrawListHeader(opCount: 1))
    }

    @MainActor
    func testDrawListRendererEnforcesMaxClipDepth66Clips2RestoresAndTransparentClear() throws {
        // 1. Transparent Clear(0) uses .copy blend mode.
        let clearBytes = encodeWords([1, NveDrawListOpcode.clear.rawValue, Rgba.pack(0, 0, 0, 0)])
        let clearView = Canvas { ctx, size in
            ctx.fill(Path(CGRect(origin: .zero, size: size)), with: .color(.red))
            _ = try? NveDrawListRenderer.draw(clearBytes, into: &ctx, in: CGRect(x: 5, y: 5, width: 20, height: 20))
        }.frame(width: 30, height: 30)
        let rClear = ImageRenderer(content: clearView)
        rClear.scale = 1
        let clearCg = try XCTUnwrap(rClear.cgImage)
        XCTAssertEqual(rgbaPixel(in: clearCg, x: 15, y: 15).3, 0)
        XCTAssertGreaterThan(rgbaPixel(in: clearCg, x: 2, y: 2).0, 200)

        // 2. 66 clips + 2 restores keeps clip #64 active.
        var b = DrawListBuilder()
        b.clear(Rgba.pack(0, 0, 0))
        for _ in 0 ..< (NveDrawListConstants.maxClipDepth - 1) { b.clipRect(0, 0, 96, 96) }
        b.clipRect(0, 0, 20, 20)
        b.clipRect(0, 0, 8, 8)
        b.clipRect(0, 0, 4, 4)
        b.restoreClip(); b.restoreClip()
        b.fillRect(0, 0, 96, 96, Rgba.pack(255, 0, 0))
        b.restoreClip()
        b.fillRect(30, 30, 20, 20, Rgba.pack(0, 0, 255))
        let data = b.finish()

        let canvas = Canvas { ctx, size in
            _ = try? NveDrawListRenderer.draw(data, into: &ctx, in: CGRect(origin: .zero, size: size))
        }.frame(width: 96, height: 96)
        let renderer = ImageRenderer(content: canvas)
        renderer.scale = 1.0
        let cg = try XCTUnwrap(renderer.cgImage)
        XCTAssertEqual(rgbaPixel(in: cg, x: 12, y: 12).0, 255, accuracy: 3)
        XCTAssertEqual(rgbaPixel(in: cg, x: 70, y: 70).0, 0, accuracy: 3)
        XCTAssertEqual(rgbaPixel(in: cg, x: 40, y: 40).2, 255, accuracy: 3)
    }

    func testCanvasPaintComponentRegistersTableKeyAndPhase() {
        let comp = NveCanvasPaintComponent()
        XCTAssertEqual(comp.tableKey, NveCanvasTables.Canvas.key)
        XCTAssertEqual(comp.phase, .beforeBorders)
        let registry = NveSwiftUIComponentRegistry([comp])
        XCTAssertEqual(registry.count, 1)
    }
}
