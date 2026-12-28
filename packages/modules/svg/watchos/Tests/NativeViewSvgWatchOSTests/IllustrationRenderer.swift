import CoreGraphics
import NativeViewHost
import NativeViewSvgApple
import NativeViewSvgWatchOS
import SwiftUI
import XCTest

/// SwiftUI `Canvas` + `ImageRenderer` pixel-verification tests for Slice S4a Figma illustration
/// features via `NvSvgPictureRenderer.draw` (backed by `NativeViewSvgAppleCore`).
final class NvSvgIllustrationRendererTests: XCTestCase {
    private typealias Rgba8 = (r: UInt8, g: UInt8, b: UInt8, a: UInt8)

    private struct Builder {
        let vb: (Float, Float, Float, Float)
        var opCount: UInt32 = 0
        var words: [UInt32] = []

        mutating func moveTo(_ x: Float, _ y: Float) {
            opCount += 1; words += [NvSvgPictureOpcode.moveTo.rawValue, x.bitPattern, y.bitPattern]
        }
        mutating func lineTo(_ x: Float, _ y: Float) {
            opCount += 1; words += [NvSvgPictureOpcode.lineTo.rawValue, x.bitPattern, y.bitPattern]
        }
        mutating func close() { opCount += 1; words.append(NvSvgPictureOpcode.close.rawValue) }
        mutating func rect(_ x: Float, _ y: Float, _ w: Float, _ h: Float) {
            moveTo(x, y); lineTo(x + w, y); lineTo(x + w, y + h); lineTo(x, y + h); close()
        }
        mutating func beginLinearGradient(
            slot: UInt32, spread: UInt32, x1: Float, y1: Float, x2: Float, y2: Float,
            m: (Float, Float, Float, Float, Float, Float) = (1, 0, 0, 1, 0, 0)
        ) {
            opCount += 1
            words += [
                NvSvgPictureOpcode.beginLinearGradient.rawValue, slot, spread,
                x1.bitPattern, y1.bitPattern, x2.bitPattern, y2.bitPattern,
                m.0.bitPattern, m.1.bitPattern, m.2.bitPattern, m.3.bitPattern, m.4.bitPattern, m.5.bitPattern,
            ]
        }
        mutating func beginRadialGradient(
            slot: UInt32, spread: UInt32, cx: Float, cy: Float, r: Float, fx: Float, fy: Float, fr: Float,
            m: (Float, Float, Float, Float, Float, Float) = (1, 0, 0, 1, 0, 0)
        ) {
            opCount += 1
            words += [
                NvSvgPictureOpcode.beginRadialGradient.rawValue, slot, spread,
                cx.bitPattern, cy.bitPattern, r.bitPattern, fx.bitPattern, fy.bitPattern, fr.bitPattern,
                m.0.bitPattern, m.1.bitPattern, m.2.bitPattern, m.3.bitPattern, m.4.bitPattern, m.5.bitPattern,
            ]
        }
        mutating func stop(_ offset: Float, _ rgba: Rgba) {
            opCount += 1; words += [NvSvgPictureOpcode.gradientStop.rawValue, offset.bitPattern, rgba.packed]
        }
        mutating func dashPair(_ on: Float, _ off: Float) {
            opCount += 1; words += [NvSvgPictureOpcode.strokeDashPair.rawValue, on.bitPattern, off.bitPattern]
        }
        mutating func paintPath(flags: UInt32, fill: Rgba = Rgba(packed: 0), stroke: Rgba = Rgba(packed: 0), strokeWidth: Float = 0) {
            opCount += 1; words += [NvSvgPictureOpcode.paintPath.rawValue, flags, fill.packed, stroke.packed, strokeWidth.bitPattern]
        }
        mutating func pushClip(evenOdd: Bool) {
            opCount += 1; words += [NvSvgPictureOpcode.pushClip.rawValue, evenOdd ? 1 : 0]
        }
        mutating func popClip() { opCount += 1; words.append(NvSvgPictureOpcode.popClip.rawValue) }
        mutating func setLayerMorphology(morphOp: UInt32, rx: Float, ry: Float, shadowSpread: Float) {
            opCount += 1
            words += [NvSvgPictureOpcode.setLayerMorphology.rawValue, morphOp, rx.bitPattern, ry.bitPattern, shadowSpread.bitPattern]
        }
        mutating func pushLayer(opacity: Float, blurSigma: Float = 0, sdx: Float = 0, sdy: Float = 0, ssigma: Float = 0, scolor: Rgba = Rgba(packed: 0)) {
            opCount += 1
            words += [
                NvSvgPictureOpcode.pushLayer.rawValue,
                opacity.bitPattern, blurSigma.bitPattern,
                sdx.bitPattern, sdy.bitPattern, ssigma.bitPattern, scolor.packed,
            ]
        }
        mutating func popLayer() { opCount += 1; words.append(NvSvgPictureOpcode.popLayer.rawValue) }
        func finish() -> [UInt8] {
            var body: [UInt32] = [vb.0.bitPattern, vb.1.bitPattern, vb.2.bitPattern, vb.3.bitPattern]
            body += words
            var hasher = Xxh64Hasher(seed: 0)
            for w in body { hasher.update(u32: w) }
            let d = hasher.digest()
            let full: [UInt32] = [opCount, UInt32(truncatingIfNeeded: d), UInt32(truncatingIfNeeded: d >> 32)] + body
            var out: [UInt8] = []
            out.reserveCapacity(full.count * 4)
            for w in full { withUnsafeBytes(of: w.littleEndian) { out.append(contentsOf: $0) } }
            return out
        }
    }

    @MainActor
    private func renderCanvas(_ bytes: [UInt8], width: Int, height: Int, mirror: Bool = false) throws -> (Int, Int) -> Rgba8 {
        var drawn = false
        let view = Canvas { context, size in
            drawn = NvSvgPictureRenderer.draw(
                bytes, into: context, in: CGRect(origin: .zero, size: size), mirrorHorizontal: mirror
            )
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

    @MainActor
    func testRichFigmaIllustrationInSwiftUICanvas() throws {
        // Composite 200x120 illustration exercising linear gradient, elliptical radial gradient,
        // dashed stroke, even-odd clip, opacity group, Gaussian blur, and drop shadow in one Canvas.
        var b = Builder(vb: (0, 0, 200, 120))

        // Quadrant 1 (0..100, 0..60): even-odd clipped linear gradient (red -> blue) with center hole.
        b.rect(4, 4, 92, 52); b.rect(36, 18, 28, 24); b.pushClip(evenOdd: true)
        b.rect(0, 0, 100, 60)
        b.beginLinearGradient(slot: 0, spread: 0, x1: 4, y1: 0, x2: 96, y2: 0)
        b.stop(0, Rgba(r: 255, g: 0, b: 0, a: 255))
        b.stop(1, Rgba(r: 0, g: 0, b: 255, a: 255))
        b.paintPath(flags: NvSvgPicture.paintFill | NvSvgPicture.paintFillGradient)
        b.popClip()

        // Quadrant 2 (100..200, 0..60): elliptical radial gradient + dashed white stroke at y=50.
        b.rect(104, 4, 92, 40)
        b.beginRadialGradient(slot: 0, spread: 0, cx: 0, cy: 0, r: 20, fx: 0, fy: 0, fr: 0, m: (2.0, 0, 0, 0.75, 150, 24))
        b.stop(0, Rgba(r: 0, g: 255, b: 0, a: 255))
        b.stop(1, Rgba(r: 255, g: 255, b: 0, a: 255))
        b.paintPath(flags: NvSvgPicture.paintFill | NvSvgPicture.paintFillGradient)

        b.moveTo(100, 52); b.lineTo(200, 52)
        b.dashPair(20, 20)
        b.paintPath(
            flags: NvSvgPicture.paintStroke | NvSvgPicture.paintStrokeCapButt,
            stroke: Rgba(r: 255, g: 0, b: 255, a: 255),
            strokeWidth: 8
        )

        // Quadrant 3 (0..100, 60..120): isolated 0.5 opacity layer with two overlapping red squares.
        b.pushLayer(opacity: 0.5)
        b.rect(10, 68, 45, 45); b.paintPath(flags: NvSvgPicture.paintFill, fill: Rgba(r: 255, g: 0, b: 0, a: 255))
        b.rect(35, 68, 45, 45); b.paintPath(flags: NvSvgPicture.paintFill, fill: Rgba(r: 255, g: 0, b: 0, a: 255))
        b.popLayer()

        // Quadrant 4 (100..200, 60..120): blur + drop shadow layer on a red square.
        b.pushLayer(opacity: 1.0, blurSigma: 1.5, sdx: 10, sdy: 10, ssigma: 2.0, scolor: Rgba(r: 0, g: 255, b: 0, a: 255))
        b.rect(120, 72, 36, 30); b.paintPath(flags: NvSvgPicture.paintFill, fill: Rgba(r: 255, g: 0, b: 0, a: 255))
        b.popLayer()

        let px = try renderCanvas(b.finish(), width: 200, height: 120)

        // Q1: linear gradient left red, right blue, even-odd center hole transparent.
        XCTAssertGreaterThanOrEqual(px(8, 30).r, 235)
        XCTAssertGreaterThanOrEqual(px(92, 30).b, 235)
        XCTAssertEqual(px(50, 30).a, 0, "even-odd clip center hole must stay transparent")

        // Q2: elliptical radial center green, edge yellow; dashed stroke on at x=110, off at x=130.
        XCTAssertGreaterThanOrEqual(px(150, 24).g, 240); XCTAssertLessThanOrEqual(px(150, 24).r, 15)
        XCTAssertGreaterThanOrEqual(px(150, 41).r, 220); XCTAssertGreaterThanOrEqual(px(150, 41).g, 220)
        XCTAssertGreaterThanOrEqual(px(110, 52).r, 240); XCTAssertEqual(px(130, 52).a, 0)

        // Q3: isolated opacity overlap alpha ~128 (NOT ~191).
        XCTAssertTrue(abs(Int(px(45, 90).a) - 128) <= 4, "opacity overlap must be ~128: \(px(45, 90))")

        // Q4: foreground red, drop shadow green at (+dx, +dy), no shadow at (-dx, -dy).
        XCTAssertGreaterThanOrEqual(px(138, 87).r, 230)
        let sh = px(160, 106)
        XCTAssertGreaterThanOrEqual(sh.g, 180, "SwiftUI drop shadow must be green: \(sh)")
        XCTAssertGreaterThanOrEqual(sh.a, 100, "SwiftUI drop shadow must be visible: \(sh)")
        XCTAssertEqual(px(112, 65).a, 0)
    }

    @MainActor
    func testSignedShadowSpreadInSwiftUICanvas() throws {
        // Compare positive (+4) vs negative (-2) shadow spread on identical offset drop shadows.
        let renderSpread: (Float) throws -> Int = { spread in
            var b = Builder(vb: (0, 0, 80, 80))
            b.setLayerMorphology(morphOp: 0, rx: 0, ry: 0, shadowSpread: spread)
            b.pushLayer(opacity: 1.0, blurSigma: 0, sdx: 16, sdy: 0, ssigma: 0, scolor: Rgba(r: 0, g: 255, b: 0, a: 255))
            b.rect(20, 25, 20, 20)
            b.paintPath(flags: NvSvgPicture.paintFill, fill: Rgba(r: 255, g: 0, b: 0, a: 255))
            b.popLayer()
            let px = try self.renderCanvas(b.finish(), width: 80, height: 80)
            var greenCount = 0
            for y in 0..<80 { for x in 0..<80 { if px(x, y).g >= 180 && px(x, y).a >= 128 { greenCount += 1 } } }
            return greenCount
        }
        let posCount = try renderSpread(4.0)
        let negCount = try renderSpread(-2.0)
        XCTAssertGreaterThan(posCount, negCount, "positive shadow spread must cover more pixels than negative spread")
    }
}
