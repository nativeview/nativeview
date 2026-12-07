import CoreGraphics
import Foundation
import NativeViewCanvasApple
import NativeViewCanvasSwiftUI
import NativeViewHost
import NativeViewSwiftUI
import NativeViewSwiftUITestSupport
import SwiftUI
import XCTest

private struct DrawListBuilder {
    private var words: [UInt32] = [0]
    private var opCount: UInt32 = 0

    private mutating func appendU32(_ v: UInt32) { words.append(v) }
    private mutating func appendF32(_ v: Float) { words.append(v.bitPattern) }

    mutating func clear(_ rgba: UInt32) {
        appendU32(NvDrawListRenderer.opClear); appendU32(rgba); opCount += 1
    }
    mutating func fillRect(_ x: Float, _ y: Float, _ w: Float, _ h: Float, _ rgba: UInt32) {
        appendU32(NvDrawListRenderer.opFillRect)
        appendF32(x); appendF32(y); appendF32(w); appendF32(h); appendU32(rgba); opCount += 1
    }
    mutating func fillRoundedRect(_ x: Float, _ y: Float, _ w: Float, _ h: Float, _ radius: Float, _ rgba: UInt32) {
        appendU32(NvDrawListRenderer.opFillRoundedRect)
        appendF32(x); appendF32(y); appendF32(w); appendF32(h); appendF32(radius); appendU32(rgba); opCount += 1
    }
    mutating func fillCircle(_ cx: Float, _ cy: Float, _ radius: Float, _ rgba: UInt32) {
        appendU32(NvDrawListRenderer.opFillCircle)
        appendF32(cx); appendF32(cy); appendF32(radius); appendU32(rgba); opCount += 1
    }
    mutating func strokeLine(_ x0: Float, _ y0: Float, _ x1: Float, _ y1: Float, _ width: Float, _ rgba: UInt32) {
        appendU32(NvDrawListRenderer.opStrokeLine)
        appendF32(x0); appendF32(y0); appendF32(x1); appendF32(y1); appendF32(width); appendU32(rgba); opCount += 1
    }
    mutating func strokePolyline(_ points: [(Float, Float)], _ width: Float, _ rgba: UInt32) {
        appendU32(NvDrawListRenderer.opStrokePolyline)
        appendF32(width); appendU32(rgba); appendU32(UInt32(points.count))
        for (px, py) in points { appendF32(px); appendF32(py) }
        opCount += 1
    }
    mutating func clipRect(_ x: Float, _ y: Float, _ w: Float, _ h: Float) {
        appendU32(NvDrawListRenderer.opClipRect)
        appendF32(x); appendF32(y); appendF32(w); appendF32(h); opCount += 1
    }
    mutating func restoreClip() { appendU32(NvDrawListRenderer.opRestoreClip); opCount += 1 }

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

final class NvDrawListRendererTests: XCTestCase {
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

        let header = try NvDrawListRenderer.validate(drawData)
        XCTAssertEqual(header.opCount, 10)

        var executedOps = 0
        let canvas = Canvas { ctx, size in
            executedOps = (try? NvDrawListRenderer.draw(drawData, into: &ctx, in: CGRect(origin: .zero, size: size))) ?? -1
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

        // Zero-copy `UnsafeBufferPointer<UInt8>` rendering.
        var ptrExecutedOps = 0
        let ptrCanvas = Canvas { ctx, size in
            drawData.withUnsafeBytes { raw in
                let bytes = raw.bindMemory(to: UInt8.self)
                ptrExecutedOps = (try? NvDrawListRenderer.draw(
                    bytes, into: &ctx, in: CGRect(origin: .zero, size: size)
                )) ?? -1
            }
        }.frame(width: 96, height: 96)
        let ptrRenderer = ImageRenderer(content: ptrCanvas)
        ptrRenderer.scale = 1.0
        let ptrCg = try XCTUnwrap(ptrRenderer.cgImage)
        XCTAssertEqual(ptrExecutedOps, 10)
        XCTAssertEqual(rgbaPixel(in: ptrCg, x: 16, y: 16).0, 220, accuracy: 3)

        // 1-pt polyline dot + non-finite bounds guard.
        var dotBuilder = DrawListBuilder()
        dotBuilder.clear(Rgba.pack(255, 255, 255))
        dotBuilder.strokePolyline([(20, 20)], 8, Rgba.pack(220, 20, 220))
        let dotData = dotBuilder.finish()
        let dotView = Canvas { ctx, _ in
            _ = try? NvDrawListRenderer.draw(dotData, into: &ctx, in: CGRect(x: 0, y: 0, width: CGFloat.nan, height: 40))
            _ = try? NvDrawListRenderer.draw(dotData, into: &ctx, in: CGRect(x: 0, y: 0, width: 40, height: 40))
        }.frame(width: 40, height: 40)
        let dotRenderer = ImageRenderer(content: dotView)
        dotRenderer.scale = 1.0
        let dotCg = try XCTUnwrap(dotRenderer.cgImage)
        XCTAssertGreaterThan(rgbaPixel(in: dotCg, x: 20, y: 20).0, 180)
        XCTAssertGreaterThan(rgbaPixel(in: dotCg, x: 20, y: 20).2, 180)

        let retiredAttr = Data(("nv-draw1;b64," + drawData.base64EncodedString()).utf8)
        XCTAssertThrowsError(try NvDrawListRenderer.validate(retiredAttr))

        // Empty flat draw list (single zero word = 4 bytes) and unbalanced clip balancing.
        let emptyFlat = DrawListBuilder().finish()
        XCTAssertEqual(emptyFlat, Data([0, 0, 0, 0]))
        XCTAssertEqual(try NvDrawListRenderer.validate(emptyFlat), NvDrawListHeader(opCount: 0))

        var clipTest = DrawListBuilder()
        clipTest.restoreClip()
        clipTest.clipRect(0, 0, 16, 16)
        clipTest.fillRect(0, 0, 32, 32, Rgba.pack(255, 0, 0))
        let clipData = clipTest.finish()
        var clipOps = 0
        let clipCanvas = Canvas { ctx, size in
            clipOps = (try? NvDrawListRenderer.draw(clipData, into: &ctx, in: CGRect(origin: .zero, size: size))) ?? -1
        }.frame(width: 32, height: 32)
        let clipRenderer = ImageRenderer(content: clipCanvas)
        clipRenderer.scale = 1.0
        _ = try XCTUnwrap(clipRenderer.cgImage)
        XCTAssertEqual(clipOps, 3)
    }

    func testDrawListValidatorRejectsTruncatedCorruptNonFiniteAndOversizedBuffers() throws {
        let black = Rgba.pack(0, 0, 0)
        let white = Rgba.pack(255, 255, 255)
        var parity = DrawListBuilder()
        parity.clear(black)
        parity.fillRect(1.0, 2.0, 3.0, 4.0, white)
        parity.strokePolyline([(5.0, 6.0)], 2.5, white)
        parity.restoreClip()
        XCTAssertEqual(try NvDrawListRenderer.validate(parity.finish()), NvDrawListHeader(opCount: 4))

        // Truncated header (< 4 bytes)
        XCTAssertThrowsError(try NvDrawListRenderer.validate(Data())) { XCTAssertEqual($0 as? NvDrawListError, .truncated) }
        XCTAssertThrowsError(try NvDrawListRenderer.validate(Data([1, 2, 3]))) { XCTAssertEqual($0 as? NvDrawListError, .truncated) }

        // Retired legacy `NV_DRAW1` 15-byte header (`"NV_D"` LE = 0x445F_564E)
        var legacy = Data("NV_DRAW1".utf8)
        legacy.append(contentsOf: [1, 0, 0, 0, 0, 0])
        XCTAssertThrowsError(try NvDrawListRenderer.validate(legacy)) {
            XCTAssertEqual($0 as? NvDrawListError, .opCountExceedsLimit(0x445F_564E))
        }

        // Op count exceeds limit (maxOps + 1 and UInt32.max)
        let tooMany = UInt32(NvDrawListConstants.maxOps + 1)
        XCTAssertThrowsError(try NvDrawListRenderer.validate(encodeWords([tooMany]))) {
            XCTAssertEqual($0 as? NvDrawListError, .opCountExceedsLimit(tooMany))
        }
        XCTAssertThrowsError(try NvDrawListRenderer.validate(encodeWords([UInt32.max]))) {
            XCTAssertEqual($0 as? NvDrawListError, .opCountExceedsLimit(UInt32.max))
        }

        // Truncated opcode word and truncated op payloads
        XCTAssertThrowsError(try NvDrawListRenderer.validate(Data([1, 0, 0, 0, 1, 0]))) {
            XCTAssertEqual($0 as? NvDrawListError, .truncated)
        }
        XCTAssertThrowsError(try NvDrawListRenderer.validate(Data([1, 0, 0, 0, 1, 0, 0, 0, 0xFF, 0x00]))) {
            XCTAssertEqual($0 as? NvDrawListError, .truncated)
        }
        XCTAssertThrowsError(try NvDrawListRenderer.validate(encodeWords([1, 2, 0, 0, 0, 0]))) {
            XCTAssertEqual($0 as? NvDrawListError, .truncated)
        }
        XCTAssertThrowsError(try NvDrawListRenderer.validate(encodeWords([1, 6, Float(1.0).bitPattern, white, 2, 0, 0]))) {
            XCTAssertEqual($0 as? NvDrawListError, .truncated)
        }

        // Unknown UInt32 opcodes
        for badOp: UInt32 in [0, 9, 0x7F, 0x0001_0001] {
            XCTAssertThrowsError(try NvDrawListRenderer.validate(encodeWords([1, badOp]))) {
                XCTAssertEqual($0 as? NvDrawListError, .unknownOpcode(badOp))
            }
        }

        // Non-finite floats (NaN & +/-Infinity across ops)
        var nanBuilder = DrawListBuilder()
        nanBuilder.fillRect(.nan, 0, 10, 10, Rgba.pack(255, 0, 0))
        XCTAssertThrowsError(try NvDrawListRenderer.validate(nanBuilder.finish())) {
            XCTAssertEqual($0 as? NvDrawListError, .nonFiniteFloat)
        }
        var infBuilder = DrawListBuilder()
        infBuilder.fillCircle(0, .infinity, 5, Rgba.pack(255, 0, 0))
        XCTAssertThrowsError(try NvDrawListRenderer.validate(infBuilder.finish())) {
            XCTAssertEqual($0 as? NvDrawListError, .nonFiniteFloat)
        }
        var badPolyFloat = DrawListBuilder()
        badPolyFloat.strokePolyline([(1, .nan)], 2, white)
        XCTAssertThrowsError(try NvDrawListRenderer.validate(badPolyFloat.finish())) {
            XCTAssertEqual($0 as? NvDrawListError, .nonFiniteFloat)
        }
        var badClipFloat = DrawListBuilder()
        badClipFloat.clipRect(0, 0, -.infinity, 10)
        XCTAssertThrowsError(try NvDrawListRenderer.validate(badClipFloat.finish())) {
            XCTAssertEqual($0 as? NvDrawListError, .nonFiniteFloat)
        }

        // Oversized polyline vertex count (maxPolylinePoints + 1 and UInt32.max overflow)
        let overPts = UInt32(NvDrawListConstants.maxPolylinePoints + 1)
        let badPoly = encodeWords([1, NvDrawListRenderer.opStrokePolyline, Float(2.0).bitPattern, white, overPts])
        XCTAssertThrowsError(try NvDrawListRenderer.validate(badPoly)) {
            XCTAssertEqual($0 as? NvDrawListError, .sliceLenExceedsLimit(overPts))
        }
        let maxPoly = encodeWords([1, NvDrawListRenderer.opStrokePolyline, Float(2.0).bitPattern, white, UInt32.max])
        XCTAssertThrowsError(try NvDrawListRenderer.validate(maxPoly)) {
            XCTAssertEqual($0 as? NvDrawListError, .sliceLenExceedsLimit(UInt32.max))
        }

        // Trailing bytes (1, 2, and 4 bytes)
        var b = DrawListBuilder()
        b.clear(black)
        var trailing2 = b.finish(); trailing2.append(contentsOf: [0xDE, 0xAD])
        XCTAssertThrowsError(try NvDrawListRenderer.validate(trailing2)) {
            XCTAssertEqual($0 as? NvDrawListError, .trailingBytes(2))
        }
        var trailing4 = b.finish(); trailing4.append(contentsOf: [0xDE, 0xAD, 0xBE, 0xEF])
        XCTAssertThrowsError(try NvDrawListRenderer.validate(trailing4)) {
            XCTAssertEqual($0 as? NvDrawListError, .trailingBytes(4))
        }
        XCTAssertThrowsError(try NvDrawListRenderer.validate(Data([0, 0, 0, 0, 0xAA]))) {
            XCTAssertEqual($0 as? NvDrawListError, .trailingBytes(1))
        }

        // Negative radii and stroke widths rejected; `-0.0` accepted
        var negRRect = DrawListBuilder()
        negRRect.fillRoundedRect(0, 0, 10, 10, -0.5, white)
        XCTAssertThrowsError(try NvDrawListRenderer.validate(negRRect.finish())) {
            XCTAssertEqual($0 as? NvDrawListError, .negativeFloat)
        }
        var negCircle = DrawListBuilder()
        negCircle.fillCircle(0, 0, -1, white)
        XCTAssertThrowsError(try NvDrawListRenderer.validate(negCircle.finish())) {
            XCTAssertEqual($0 as? NvDrawListError, .negativeFloat)
        }
        var negLine = DrawListBuilder()
        negLine.strokeLine(0, 0, 5, 5, -0.25, white)
        XCTAssertThrowsError(try NvDrawListRenderer.validate(negLine.finish())) {
            XCTAssertEqual($0 as? NvDrawListError, .negativeFloat)
        }
        var negPoly = DrawListBuilder()
        negPoly.strokePolyline([(0, 0)], -2, white)
        XCTAssertThrowsError(try NvDrawListRenderer.validate(negPoly.finish())) {
            XCTAssertEqual($0 as? NvDrawListError, .negativeFloat)
        }
        var negZero = DrawListBuilder()
        negZero.fillCircle(0, 0, -0.0, white)
        XCTAssertEqual(try NvDrawListRenderer.validate(negZero.finish()), NvDrawListHeader(opCount: 1))
    }

    @MainActor
    func testDrawListRendererEnforcesMaxClipDepth66Clips2RestoresAndTransparentClear() throws {
        // 1. Transparent Clear(0) uses .copy blend mode.
        let clearBytes = encodeWords([1, NvDrawListOpcode.clear.rawValue, Rgba.pack(0, 0, 0, 0)])
        let clearView = Canvas { ctx, size in
            ctx.fill(Path(CGRect(origin: .zero, size: size)), with: .color(.red))
            _ = try? NvDrawListRenderer.draw(clearBytes, into: &ctx, in: CGRect(x: 5, y: 5, width: 20, height: 20))
        }.frame(width: 30, height: 30)
        let rClear = ImageRenderer(content: clearView)
        rClear.scale = 1
        let clearCg = try XCTUnwrap(rClear.cgImage)
        XCTAssertEqual(rgbaPixel(in: clearCg, x: 15, y: 15).3, 0)
        XCTAssertGreaterThan(rgbaPixel(in: clearCg, x: 2, y: 2).0, 200)

        // 2. 66 clips + 2 restores keeps clip #64 active.
        var b = DrawListBuilder()
        b.clear(Rgba.pack(0, 0, 0))
        for _ in 0 ..< (NvDrawListConstants.maxClipDepth - 1) { b.clipRect(0, 0, 96, 96) }
        b.clipRect(0, 0, 20, 20)
        b.clipRect(0, 0, 8, 8)
        b.clipRect(0, 0, 4, 4)
        b.restoreClip(); b.restoreClip()
        b.fillRect(0, 0, 96, 96, Rgba.pack(255, 0, 0))
        b.restoreClip()
        b.fillRect(30, 30, 20, 20, Rgba.pack(0, 0, 255))
        let data = b.finish()

        let canvas = Canvas { ctx, size in
            _ = try? NvDrawListRenderer.draw(data, into: &ctx, in: CGRect(origin: .zero, size: size))
        }.frame(width: 96, height: 96)
        let renderer = ImageRenderer(content: canvas)
        renderer.scale = 1.0
        let cg = try XCTUnwrap(renderer.cgImage)
        XCTAssertEqual(rgbaPixel(in: cg, x: 12, y: 12).0, 255, accuracy: 3)
        XCTAssertEqual(rgbaPixel(in: cg, x: 70, y: 70).0, 0, accuracy: 3)
        XCTAssertEqual(rgbaPixel(in: cg, x: 40, y: 40).2, 255, accuracy: 3)
    }

    @MainActor
    func testDrawListRendererMatchesCanonical96x96CrossHostParityMatrix() throws {
        var b = DrawListBuilder()
        b.clear(Rgba.pack(10, 20, 30))
        b.fillRect(4, 4, 24, 24, Rgba.pack(220, 38, 38))
        b.fillRoundedRect(34, 4, 24, 24, 6, Rgba.pack(16, 185, 129))
        b.fillCircle(76, 16, 10, Rgba.pack(37, 99, 235))
        b.fillRect(4, 30, 24, 8, Rgba.pack(255, 255, 255, 128))
        b.strokeLine(4, 42, 92, 42, 4, Rgba.pack(245, 158, 11))
        b.strokePolyline([(6, 62), (48, 52), (90, 62)], 4, Rgba.pack(236, 72, 153))
        b.strokePolyline([(84, 80)], 6, Rgba.pack(251, 146, 60))
        b.clipRect(10, 70, 30, 20)
        b.fillRect(0, 70, 70, 20, Rgba.pack(255, 255, 255))
        b.restoreClip()
        b.fillRect(52, 74, 16, 12, Rgba.pack(56, 189, 248))
        let drawData = b.finish()
        XCTAssertEqual(drawData.count, 68 * 4)

        let header = try NvDrawListRenderer.validate(drawData)
        XCTAssertEqual(header.opCount, 12)

        let d = NvSwiftUISceneDouble.shared
        d.reset()
        let root = d.addNode(rect: CGRect(x: 0, y: 0, width: 96, height: 96))
        let canvasNode = d.addNode(parent: root, rect: CGRect(x: 0, y: 0, width: 96, height: 96))
        d.setChildren(root, [canvasNode])
        d.resources[10] = (NvDrawList.kind.value, Array(drawData))
        d.edit(
            NvCanvasTables.Canvas.key,
            words: NvCanvasTables.Canvas.words,
            sparse: true,
            defaults: NvCanvasTables.Canvas.defaults,
            canvasNode,
            primary: true
        ) {
            NvSwiftUISceneDouble.put(&$0, NvCanvasTables.Canvas.drawList, 10)
            NvSwiftUISceneDouble.put(&$0, NvCanvasTables.Canvas.generation, 1)
        }

        let controller = try d.makeController(
            surfaceId: 601,
            components: NvSwiftUIComponentRegistry([NvCanvasPaintComponent()])
        )
        controller.store.sync()
        let cg = try XCTUnwrap(nvRenderScene(controller.store, width: 96, height: 96))

        func checkRgb(_ x: Int, _ y: Int, _ r: UInt8, _ g: UInt8, _ b: UInt8, tol: Int = 2) {
            let px = rgbaPixel(in: cg, x: x, y: y)
            XCTAssertLessThanOrEqual(abs(Int(px.0) - Int(r)), tol, "r at (\(x),\(y)) got \(px)")
            XCTAssertLessThanOrEqual(abs(Int(px.1) - Int(g)), tol, "g at (\(x),\(y)) got \(px)")
            XCTAssertLessThanOrEqual(abs(Int(px.2) - Int(b)), tol, "b at (\(x),\(y)) got \(px)")
            XCTAssertEqual(px.3, 255, "a at (\(x),\(y))")
        }
        checkRgb(2, 2, 10, 20, 30)
        checkRgb(16, 16, 220, 38, 38)
        checkRgb(46, 16, 16, 185, 129)
        checkRgb(34, 4, 10, 20, 30)
        checkRgb(76, 16, 37, 99, 235)
        checkRgb(16, 34, 133, 138, 143)
        checkRgb(48, 42, 245, 158, 11)
        let apex = rgbaPixel(in: cg, x: 48, y: 52)
        XCTAssertGreaterThan(apex.0, 200)
        XCTAssertGreaterThan(apex.2, 120)
        XCTAssertEqual(apex.3, 255)
        checkRgb(84, 80, 251, 146, 60)
        checkRgb(25, 80, 255, 255, 255)
        checkRgb(50, 80, 10, 20, 30)
        checkRgb(60, 80, 56, 189, 248)
    }

    func testCanvasPaintComponentRegistersTableKeyAndPhase() {
        let comp = NvCanvasPaintComponent()
        XCTAssertEqual(comp.tableKey, NvCanvasTables.Canvas.key)
        XCTAssertEqual(comp.phase, .beforeBorders)
        let registry = NvSwiftUIComponentRegistry([comp])
        XCTAssertEqual(registry.count, 1)
    }
}
