#if canImport(CoreGraphics)
import CoreGraphics
import Foundation
import NativeViewHost
import NativeViewSvgApple
import NativeViewSvgAppleCore
import XCTest

/// Real CoreGraphics bitmap pixel tests for Slice S4a Figma illustration features
/// (`nv_apple_cg_svg_render_bytes`): linear & elliptical radial gradients, spread modes,
/// gradient strokes, dashed strokes, even-odd clip scopes, isolated opacity layers,
/// CoreImage Gaussian blur, and drop shadows.
final class CoreGraphicsIllustrationTests: XCTestCase {
    private typealias Rgba8 = (r: UInt8, g: UInt8, b: UInt8, a: UInt8)

    private struct Builder {
        let vb: (Float, Float, Float, Float)
        var opCount: UInt32 = 0
        var words: [UInt32] = []

        mutating func moveTo(_ x: Float, _ y: Float) {
            opCount += 1
            words += [NvSvgPictureOpcode.moveTo.rawValue, x.bitPattern, y.bitPattern]
        }
        mutating func lineTo(_ x: Float, _ y: Float) {
            opCount += 1
            words += [NvSvgPictureOpcode.lineTo.rawValue, x.bitPattern, y.bitPattern]
        }
        mutating func close() {
            opCount += 1
            words.append(NvSvgPictureOpcode.close.rawValue)
        }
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
            opCount += 1
            words += [NvSvgPictureOpcode.gradientStop.rawValue, offset.bitPattern, rgba.packed]
        }
        mutating func dashPair(_ on: Float, _ off: Float) {
            opCount += 1
            words += [NvSvgPictureOpcode.strokeDashPair.rawValue, on.bitPattern, off.bitPattern]
        }
        mutating func dashOffset(_ offset: Float) {
            opCount += 1
            words += [NvSvgPictureOpcode.strokeDashOffset.rawValue, offset.bitPattern]
        }
        mutating func paintPath(flags: UInt32, fill: Rgba = Rgba(packed: 0), stroke: Rgba = Rgba(packed: 0), strokeWidth: Float = 0) {
            opCount += 1
            words += [NvSvgPictureOpcode.paintPath.rawValue, flags, fill.packed, stroke.packed, strokeWidth.bitPattern]
        }
        mutating func pushClip(evenOdd: Bool) {
            opCount += 1
            words += [NvSvgPictureOpcode.pushClip.rawValue, evenOdd ? 1 : 0]
        }
        mutating func popClip() {
            opCount += 1
            words.append(NvSvgPictureOpcode.popClip.rawValue)
        }
        mutating func pushLayer(opacity: Float, blurSigma: Float = 0, sdx: Float = 0, sdy: Float = 0, ssigma: Float = 0, scolor: Rgba = Rgba(packed: 0)) {
            opCount += 1
            words += [
                NvSvgPictureOpcode.pushLayer.rawValue,
                opacity.bitPattern, blurSigma.bitPattern,
                sdx.bitPattern, sdy.bitPattern, ssigma.bitPattern, scolor.packed,
            ]
        }
        mutating func popLayer() {
            opCount += 1
            words.append(NvSvgPictureOpcode.popLayer.rawValue)
        }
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

    /// Renders flat picture bytes into a top-down (flipped) CoreGraphics sRGB bitmap.
    private func renderBitmap(_ bytes: [UInt8], width: Int, height: Int, mirror: Bool = false) throws -> (Int, Int) -> Rgba8 {
        XCTAssertNil(NvSvgPicture.validate(bytes))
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
        // Flip to top-down user coordinates (matching AppKit flipped views / UIKit / SwiftUI Canvas).
        ctx.translateBy(x: 0, y: CGFloat(height))
        ctx.scaleBy(x: 1, y: -1)
        let ok = bytes.withUnsafeBytes { raw -> Bool in
            nv_apple_cg_svg_render_bytes(
                ctx,
                CGRect(x: 0, y: 0, width: width, height: height),
                raw.baseAddress?.assumingMemoryBound(to: UInt8.self),
                raw.count,
                false,
                0,
                mirror
            )
        }
        XCTAssertTrue(ok)
        return { x, y in
            let i = (y * width + x) * 4
            let a = px[i + 3]
            let un = { (c: UInt8) -> UInt8 in a == 0 ? 0 : UInt8(min(255, Int(c) * 255 / Int(a))) }
            return (un(px[i]), un(px[i + 1]), un(px[i + 2]), a)
        }
    }

    func testLinearAndEllipticalRadialGradientsAndGradientStroke() throws {
        var b = Builder(vb: (0, 0, 100, 100))
        // Top: linear gradient red (x=0) -> blue (x=100), Pad.
        b.rect(0, 0, 100, 40)
        b.beginLinearGradient(slot: 0, spread: 0, x1: 0, y1: 0, x2: 100, y2: 0)
        b.stop(0, Rgba(r: 255, g: 0, b: 0, a: 255))
        b.stop(1, Rgba(r: 0, g: 0, b: 255, a: 255))
        b.paintPath(flags: NvSvgPicture.paintFill | NvSvgPicture.paintFillGradient)

        // Bottom: elliptical radial gradient (scale 2x wide, 0.5x tall) green -> yellow + linear gradient stroke.
        b.rect(10, 50, 80, 40)
        b.beginRadialGradient(slot: 0, spread: 0, cx: 0, cy: 0, r: 20, fx: 0, fy: 0, fr: 0, m: (2.0, 0, 0, 0.5, 50, 70))
        b.stop(0, Rgba(r: 0, g: 255, b: 0, a: 255))
        b.stop(1, Rgba(r: 255, g: 255, b: 0, a: 255))
        b.beginLinearGradient(slot: 1, spread: 0, x1: 10, y1: 50, x2: 90, y2: 50)
        b.stop(0, Rgba(r: 255, g: 0, b: 255, a: 255))
        b.stop(1, Rgba(r: 0, g: 255, b: 255, a: 255))
        b.paintPath(
            flags: NvSvgPicture.paintFill | NvSvgPicture.paintFillGradient | NvSvgPicture.paintStroke | NvSvgPicture.paintStrokeGradient,
            strokeWidth: 6
        )

        let px = try renderBitmap(b.finish(), width: 100, height: 100)
        let left = px(2, 20)
        XCTAssertGreaterThanOrEqual(left.r, 240); XCTAssertLessThanOrEqual(left.b, 15); XCTAssertEqual(left.a, 255)
        let mid = px(50, 20)
        XCTAssertTrue(abs(Int(mid.r) - 128) <= 8 && abs(Int(mid.b) - 128) <= 8 && mid.g <= 5, "mid=\(mid)")
        let right = px(98, 20)
        XCTAssertLessThanOrEqual(right.r, 15); XCTAssertGreaterThanOrEqual(right.b, 240); XCTAssertEqual(right.a, 255)

        // Radial center (50, 70) is green; horizontally at (70, 70) is halfway (r=20*2=40 -> t=0.5),
        // vertically at (50, 80) is at full radius (r=20*0.5=10 -> t=1.0, yellow!).
        let center = px(50, 70)
        XCTAssertLessThanOrEqual(center.r, 15); XCTAssertGreaterThanOrEqual(center.g, 240)
        let horizMid = px(70, 70)
        XCTAssertTrue(abs(Int(horizMid.r) - 128) <= 15 && horizMid.g >= 240, "horizMid=\(horizMid)")
        let vertEdge = px(50, 82)
        XCTAssertGreaterThanOrEqual(vertEdge.r, 235); XCTAssertGreaterThanOrEqual(vertEdge.g, 235)

        // Gradient stroke along left edge (10, 70) is magenta, right edge (90, 70) is cyan.
        let sLeft = px(10, 70)
        XCTAssertGreaterThanOrEqual(sLeft.r, 230); XCTAssertLessThanOrEqual(sLeft.g, 20); XCTAssertGreaterThanOrEqual(sLeft.b, 230)
        let sRight = px(90, 70)
        XCTAssertLessThanOrEqual(sRight.r, 20); XCTAssertGreaterThanOrEqual(sRight.g, 230); XCTAssertGreaterThanOrEqual(sRight.b, 230)
    }

    func testLinearGradientReflectAndRepeatSpread() throws {
        var b = Builder(vb: (0, 0, 100, 100))
        // Top half: Reflect over [0..25] red -> blue: x=12 is mid, x=25 is blue, x=50 is red again!
        b.rect(0, 0, 100, 45)
        b.beginLinearGradient(slot: 0, spread: 1, x1: 0, y1: 0, x2: 25, y2: 0)
        b.stop(0, Rgba(r: 255, g: 0, b: 0, a: 255))
        b.stop(1, Rgba(r: 0, g: 0, b: 255, a: 255))
        b.paintPath(flags: NvSvgPicture.paintFill | NvSvgPicture.paintFillGradient)

        // Bottom half: Repeat over [0..25] red -> blue: x=26 jumps back to red!
        b.rect(0, 55, 100, 45)
        b.beginLinearGradient(slot: 0, spread: 2, x1: 0, y1: 0, x2: 25, y2: 0)
        b.stop(0, Rgba(r: 255, g: 0, b: 0, a: 255))
        b.stop(1, Rgba(r: 0, g: 0, b: 255, a: 255))
        b.paintPath(flags: NvSvgPicture.paintFill | NvSvgPicture.paintFillGradient)

        let px = try renderBitmap(b.finish(), width: 100, height: 100)
        XCTAssertGreaterThanOrEqual(px(25, 20).b, 230, "reflect peak at x=25 must be blue: \(px(25, 20))")
        XCTAssertGreaterThanOrEqual(px(50, 20).r, 230, "reflect return at x=50 must be red: \(px(50, 20))")
        XCTAssertGreaterThanOrEqual(px(27, 75).r, 200, "repeat wrap at x=27 must restart red: \(px(27, 75))")
        XCTAssertGreaterThanOrEqual(px(48, 75).b, 200, "repeat end at x=48 must be blue: \(px(48, 75))")
    }

    func testDashedStrokesEvenOddClipAndIsolatedLayers() throws {
        // 1. Dashed strokes + reset check.
        var bd = Builder(vb: (0, 0, 100, 100))
        bd.moveTo(0, 20); bd.lineTo(100, 20)
        bd.dashPair(20, 20)
        bd.paintPath(flags: NvSvgPicture.paintStroke | NvSvgPicture.paintStrokeCapButt, stroke: Rgba(r: 255, g: 0, b: 0, a: 255), strokeWidth: 10)
        bd.moveTo(0, 50); bd.lineTo(100, 50)
        bd.dashPair(20, 20); bd.dashOffset(20)
        bd.paintPath(flags: NvSvgPicture.paintStroke | NvSvgPicture.paintStrokeCapButt, stroke: Rgba(r: 0, g: 255, b: 0, a: 255), strokeWidth: 10)
        bd.moveTo(0, 80); bd.lineTo(100, 80)
        bd.paintPath(flags: NvSvgPicture.paintStroke | NvSvgPicture.paintStrokeCapButt, stroke: Rgba(r: 0, g: 0, b: 255, a: 255), strokeWidth: 10)

        let pd = try renderBitmap(bd.finish(), width: 100, height: 100)
        XCTAssertGreaterThanOrEqual(pd(10, 20).r, 250); XCTAssertEqual(pd(30, 20).a, 0); XCTAssertGreaterThanOrEqual(pd(50, 20).r, 250)
        XCTAssertEqual(pd(10, 50).a, 0); XCTAssertGreaterThanOrEqual(pd(30, 50).g, 250)
        XCTAssertGreaterThanOrEqual(pd(10, 80).b, 250); XCTAssertGreaterThanOrEqual(pd(30, 80).b, 250)

        // 2. Even-odd clip ring + post-PopClip shape.
        var bc = Builder(vb: (0, 0, 100, 100))
        bc.rect(10, 10, 80, 80); bc.rect(30, 30, 40, 40); bc.pushClip(evenOdd: true)
        bc.rect(0, 0, 100, 100); bc.paintPath(flags: NvSvgPicture.paintFill, fill: Rgba(r: 255, g: 0, b: 0, a: 255))
        bc.popClip()
        bc.rect(0, 0, 8, 8); bc.paintPath(flags: NvSvgPicture.paintFill, fill: Rgba(r: 0, g: 0, b: 255, a: 255))

        let pc = try renderBitmap(bc.finish(), width: 100, height: 100)
        XCTAssertGreaterThanOrEqual(pc(20, 20).r, 250, "inside ring must be red")
        XCTAssertEqual(pc(50, 50).a, 0, "even-odd center hole must stay transparent")
        XCTAssertEqual(pc(95, 95).a, 0, "outside ring must stay clipped")
        XCTAssertGreaterThanOrEqual(pc(4, 4).b, 250, "post-PopClip blue corner must draw")

        // 3. Isolated opacity layer (0.5): two overlapping opaque red squares -> overlap alpha ~128, NOT ~191!
        var bo = Builder(vb: (0, 0, 100, 100))
        bo.pushLayer(opacity: 0.5)
        bo.rect(10, 10, 60, 60); bo.paintPath(flags: NvSvgPicture.paintFill, fill: Rgba(r: 255, g: 0, b: 0, a: 255))
        bo.rect(30, 30, 60, 60); bo.paintPath(flags: NvSvgPicture.paintFill, fill: Rgba(r: 255, g: 0, b: 0, a: 255))
        bo.popLayer()

        let po = try renderBitmap(bo.finish(), width: 100, height: 100)
        XCTAssertTrue(abs(Int(po(50, 50).a) - 128) <= 4, "isolated overlap alpha must be ~128, got \(po(50, 50))")
        XCTAssertTrue(abs(Int(po(20, 20).a) - 128) <= 4, "non-overlap alpha must be ~128, got \(po(20, 20))")

        // 4. Blur + drop shadow layer (200x100).
        var bf = Builder(vb: (0, 0, 200, 100))
        bf.pushLayer(opacity: 1.0, blurSigma: 4.0)
        bf.rect(30, 30, 40, 40); bf.paintPath(flags: NvSvgPicture.paintFill, fill: Rgba(r: 0, g: 0, b: 255, a: 255))
        bf.popLayer()
        bf.pushLayer(opacity: 1.0, blurSigma: 0.0, sdx: 12, sdy: 12, ssigma: 2.0, scolor: Rgba(r: 0, g: 255, b: 0, a: 255))
        bf.rect(120, 20, 40, 40); bf.paintPath(flags: NvSvgPicture.paintFill, fill: Rgba(r: 255, g: 0, b: 0, a: 255))
        bf.popLayer()

        let pf = try renderBitmap(bf.finish(), width: 200, height: 100)
        XCTAssertGreaterThanOrEqual(pf(50, 50).b, 240, "blur center stays blue: \(pf(50, 50))")
        let halo = pf(73, 50)
        XCTAssertTrue(halo.a > 15 && halo.a < 230 && halo.b >= 200, "blur edge must bleed softly: \(halo)")
        XCTAssertEqual(pf(5, 5).a, 0, "far corner stays transparent")
        let fg = pf(140, 40)
        XCTAssertGreaterThanOrEqual(fg.r, 245); XCTAssertLessThanOrEqual(fg.g, 10)
        let sh = pf(165, 65)
        XCTAssertGreaterThanOrEqual(sh.g, 200, "drop shadow at (+dx, +dy) must be green: \(sh)")
        XCTAssertGreaterThanOrEqual(sh.a, 150, "drop shadow alpha at (+dx, +dy): \(sh)")
        XCTAssertEqual(pf(114, 14).a, 0, "opposite (-dx, -dy) corner must have no shadow")
    }

    func testDegenerateGradientsRadialFrReflectRepeatAndExtremeLayers() throws {
        let red = Rgba(r: 255, g: 0, b: 0, a: 255)
        let green = Rgba(r: 0, g: 255, b: 0, a: 255)
        let blue = Rgba(r: 0, g: 0, b: 255, a: 255)

        // 1. Degenerate zero-length linear & coincident radial (r == fr == 20 > 0) fill with last stop on Pad.
        var bd = Builder(vb: (0, 0, 100, 100))
        bd.rect(0, 0, 100, 50)
        bd.beginLinearGradient(slot: 0, spread: 0, x1: 25, y1: 25, x2: 25, y2: 25)
        bd.stop(0, red); bd.stop(1, green)
        bd.paintPath(flags: NvSvgPicture.paintFill | NvSvgPicture.paintFillGradient)

        bd.rect(0, 50, 100, 50)
        bd.beginRadialGradient(slot: 0, spread: 0, cx: 50, cy: 75, r: 20, fx: 50, fy: 75, fr: 20)
        bd.stop(0, red); bd.stop(1, blue)
        bd.paintPath(flags: NvSvgPicture.paintFill | NvSvgPicture.paintFillGradient)

        let pd = try renderBitmap(bd.finish(), width: 100, height: 100)
        XCTAssertGreaterThanOrEqual(pd(50, 25).g, 250, "zero-length linear Pad must fill last stop green: \(pd(50, 25))")
        XCTAssertLessThanOrEqual(pd(50, 25).r, 5)
        XCTAssertGreaterThanOrEqual(pd(50, 75).b, 250, "coincident radial r==fr>0 Pad must fill last stop blue: \(pd(50, 75))")
        XCTAssertLessThanOrEqual(pd(50, 75).r, 5)

        // 2. Radial Reflect with fr=20, r=30 (dr=10): tiles BOTH inward inside fr and outward to corners!
        var br = Builder(vb: (0, 0, 100, 100))
        br.rect(0, 0, 100, 100)
        br.beginRadialGradient(slot: 0, spread: 1, cx: 50, cy: 50, r: 30, fx: 50, fy: 50, fr: 20)
        br.stop(0, red); br.stop(1, blue)
        br.paintPath(flags: NvSvgPicture.paintFill | NvSvgPicture.paintFillGradient)
        let pr = try renderBitmap(br.finish(), width: 100, height: 100)
        // Center d=0 (u=-2 -> red), inward d=10 (u=-1 -> blue), d=20 (u=0 -> red), d=30 (u=1 -> blue),
        // outward d=40 (u=2 -> red), corner d=68 at (2,2) (u=4.8 -> reflect 0.8 -> bluish).
        XCTAssertGreaterThanOrEqual(pr(50, 50).r, 220, "inward Reflect at d=0 (u=-2) must be red: \(pr(50, 50))")
        XCTAssertGreaterThanOrEqual(pr(60, 50).b, 220, "inward Reflect at d=10 (u=-1) must be blue: \(pr(60, 50))")
        XCTAssertGreaterThanOrEqual(pr(70, 50).r, 220, "Reflect at fr=20 (u=0) must be red: \(pr(70, 50))")
        XCTAssertGreaterThanOrEqual(pr(80, 50).b, 220, "Reflect at r=30 (u=1) must be blue: \(pr(80, 50))")
        XCTAssertGreaterThanOrEqual(pr(90, 50).r, 220, "outward Reflect at d=40 (u=2) must be red: \(pr(90, 50))")

        // 3. Radial Repeat with fr=20, r=30 (dr=10): inward d=19 (u=-0.1 -> 0.9 blue) vs d=11 (u=-0.9 -> 0.1 red).
        var bp = Builder(vb: (0, 0, 100, 100))
        bp.rect(0, 0, 100, 100)
        bp.beginRadialGradient(slot: 0, spread: 2, cx: 50, cy: 50, r: 30, fx: 50, fy: 50, fr: 20)
        bp.stop(0, red); bp.stop(1, blue)
        bp.paintPath(flags: NvSvgPicture.paintFill | NvSvgPicture.paintFillGradient)
        let pp = try renderBitmap(bp.finish(), width: 100, height: 100)
        XCTAssertGreaterThanOrEqual(pp(61, 50).r, 180, "inward Repeat at d=11 (u=-0.9 -> 0.1) must be red: \(pp(61, 50))")
        XCTAssertGreaterThanOrEqual(pp(69, 50).b, 180, "inward Repeat at d=19 (u=-0.1 -> 0.9) must be blue: \(pp(69, 50))")
        XCTAssertGreaterThanOrEqual(pp(81, 50).r, 180, "outward Repeat at d=31 (u=1.1 -> 0.1) must be red: \(pp(81, 50))")

        // 4. Extreme blur & shadow parameters render cleanly without crash/UB/misalignment.
        var be = Builder(vb: (0, 0, 100, 100))
        be.pushLayer(
            opacity: 1.0,
            blurSigma: Float.greatestFiniteMagnitude,
            sdx: Float.greatestFiniteMagnitude,
            sdy: -Float.greatestFiniteMagnitude,
            ssigma: Float.greatestFiniteMagnitude,
            scolor: green
        )
        be.rect(20, 20, 60, 60)
        be.paintPath(flags: NvSvgPicture.paintFill, fill: red)
        be.popLayer()
        _ = try renderBitmap(be.finish(), width: 100, height: 100)
    }
}
#endif
