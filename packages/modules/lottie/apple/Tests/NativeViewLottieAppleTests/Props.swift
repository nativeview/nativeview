import CoreGraphics
import Foundation
import NativeViewHost
import NativeViewLottieApple
import NativeViewLottieAppleCore
import NativeViewLottieDirect
import XCTest

private func packWords(_ words: [UInt32]) -> Data {
    var data = Data(capacity: words.count * 4)
    for w in words {
        var le = w.littleEndian
        withUnsafeBytes(of: &le) { data.append(contentsOf: $0) }
    }
    return data
}

private func makeMinimalLottieAsset(
    hash: UInt64 = 0x1234_5678_9ABC_DEF0,
    width: Float = 120.0,
    height: Float = 80.0,
    fps: Float = 60.0,
    inFrame: Float = 0.0,
    outFrame: Float = 60.0
) -> Data {
    packWords([
        0x4E56_4C54, // NVLT magic
        2,           // version 2
        UInt32(truncatingIfNeeded: hash),
        UInt32(truncatingIfNeeded: hash >> 32),
        width.bitPattern,
        height.bitPattern,
        fps.bitPattern,
        inFrame.bitPattern,
        outFrame.bitPattern,
        0, 0, 0, 0, 0, 0, 1, // layers..comps
        0, 0, 0, 0,          // markers, slots, gradients, dashes
        // comp[0]: first_layer = 0, layer_count = 0
        0, 0,
    ])
}

/// Builds a 64x64 `NVLT` v2 asset with a linear red->blue gradient rect on the left half `[0..64]`,
/// alpha-matted by a right-half solid mask `[32..64]` so only the right half survives in LTR
/// (and only the left half survives when RTL-mirrored).
private func makeMattedGradientAsset() -> Data {
    let none: UInt32 = 0x7FFF_FFFF
    var floats: [Float] = []
    func pushFloats(_ vals: [Float]) -> UInt32 {
        let off = UInt32(floats.count)
        floats.append(contentsOf: vals)
        return off
    }
    var tracks: [UInt32] = []
    func addTrack(_ vals: [Float]) -> UInt32 {
        let tid = UInt32(tracks.count / 4)
        tracks.append(contentsOf: [UInt32(vals.count), pushFloats(vals), 0, none])
        return tid
    }
    let rectPos = addTrack([32, 32])
    let rectSize = addTrack([64, 64])
    let gradStart = addTrack([0, 32])
    let gradEnd = addTrack([64, 32])
    let maskPos = addTrack([48, 32])
    let maskSize = addTrack([32, 64])
    let maskCol = addTrack([1, 1, 1])

    let gradOff = pushFloats([0.0, 1.0, 0.0, 0.0, 1.0, 1.0, 0.0, 0.0, 1.0, 1.0])
    let grads: [UInt32] = [2, gradOff, 0, 0]

    // Shapes: 0..1 = matte mask (rect + fill), 2..3 = content (rect + linear gradient fill)
    let shapes: [UInt32] = [
        2, maskPos, maskSize, none, none, none, none, none, 0, 0, 1, 0,
        5, maskCol, none, none, none, none, none, none, 0, 0, 1, 0,
        2, rectPos, rectSize, none, none, none, none, none, 0, 0, 1, 0,
        9, gradStart, gradEnd, none, none, none, none, none, 0, 1, 1, 0,
    ]
    // Layer 0: matte source (flags=2), Layer 1: matted content (matte_mode=1 alpha, matte_layer=0)
    let layers: [UInt32] = [
        2, none, Float(0).bitPattern, Float(60).bitPattern, Float(0).bitPattern,
        none, none, none, none, none, 0, 2, 0, 0, Float(1).bitPattern, 2, 0, none,
        2, none, Float(0).bitPattern, Float(60).bitPattern, Float(0).bitPattern,
        none, none, none, none, none, 2, 2, 0, 0, Float(1).bitPattern, 0, 1, 0,
    ]
    var w: [UInt32] = [
        0x4E56_4C54, 2, 0xABCD, 0x1234,
        Float(64).bitPattern, Float(64).bitPattern, Float(60).bitPattern,
        Float(0).bitPattern, Float(60).bitPattern,
        2, 4, UInt32(tracks.count / 4), 0, 0, UInt32(floats.count), 1,
        0, 0, 1, 0,
        0, 2,
    ]
    w.append(contentsOf: layers)
    w.append(contentsOf: shapes)
    w.append(contentsOf: tracks)
    w.append(contentsOf: grads)
    w.append(contentsOf: floats.map(\.bitPattern))
    return packWords(w)
}

final class NvLottiePropsTests: XCTestCase {
    func testDefaultsAndClamping() {
        let defaults = NvLottieProps()
        XCTAssertEqual(defaults.assetId, 0)
        XCTAssertEqual(defaults.slotsId, 0)
        XCTAssertNil(defaults.tint)
        XCTAssertTrue(defaults.playing)
        XCTAssertEqual(defaults.loopMode, .loop)
        XCTAssertEqual(defaults.fit, .contain)
        XCTAssertEqual(defaults.flags, 0)
        XCTAssertEqual(defaults.speed, 1.0)
        XCTAssertEqual(defaults.progress, -1.0)
        XCTAssertFalse(defaults.hasScrub)
        XCTAssertFalse(defaults.isReducedMotion)
        XCTAssertFalse(defaults.mirrorDirectional)
        XCTAssertFalse(defaults.inheritTextColor)

        let p = NvLottieProps(
            flags: UInt32(NvLottiePolicy.lottieFlagMirrorDirectional | NvLottiePolicy.lottieFlagInheritTextColor),
            speed: 99.0,
            progress: 0.5,
            tint: Rgba(packed: 0xFF00_FF00),
            slotsId: 42
        )
        XCTAssertEqual(p.speed, 16.0)
        XCTAssertTrue(p.hasScrub)
        XCTAssertTrue(p.mirrorDirectional)
        XCTAssertTrue(p.inheritTextColor)
        XCTAssertEqual(p.slotsId, 42)

        let cParams = p.toCParams(baseOpacity: 1.0, visible: true, inheritedTextColor: Rgba(packed: 0xFFFF_0000), isRtl: true)
        XCTAssertTrue(cParams.has_primary_color)
        XCTAssertEqual(cParams.primary_color, 0xFF00_FF00, "explicit tint beats inheritedTextColor")
        XCTAssertTrue(cParams.mirror_x)

        let inherited = NvLottieProps(flags: UInt32(NvLottiePolicy.lottieFlagInheritTextColor))
            .toCParams(baseOpacity: 1.0, visible: true, inheritedTextColor: Rgba(packed: 0xFF11_2233), isRtl: true)
        XCTAssertTrue(inherited.has_primary_color)
        XCTAssertEqual(inherited.primary_color, 0xFF11_2233)
        XCTAssertFalse(inherited.mirror_x, "mirror_x requires mirrorDirectional flag")
    }

    func testRejectsEmptyOrCorruptAssetBytes() {
        let bad = Data([0, 1, 2, 3])
        let ok = bad.withUnsafeBytes { raw -> Bool in
            guard let ptr = raw.baseAddress?.assumingMemoryBound(to: UInt8.self) else { return false }
            return nv_apple_lottie_header_info(ptr, raw.count, nil, nil, nil, nil, nil)
        }
        XCTAssertFalse(ok)
    }

    func testCoreGraphicsRendersGradientAndAlphaMatteAndRtl() {
        let asset = makeMattedGradientAsset()
        func renderPixel(x: Int, y: Int, mirrorX: Bool) -> (UInt8, UInt8, UInt8, UInt8) {
            var pixels = [UInt8](repeating: 0, count: 64 * 64 * 4)
            let cs = CGColorSpaceCreateDeviceRGB()
            guard let ctx = CGContext(
                data: &pixels, width: 64, height: 64, bitsPerComponent: 8, bytesPerRow: 64 * 4,
                space: cs, bitmapInfo: CGImageAlphaInfo.premultipliedLast.rawValue
            ) else {
                XCTFail("failed to create CGBitmapContext")
                return (0, 0, 0, 0)
            }
            ctx.translateBy(x: 0, y: 64)
            ctx.scaleBy(x: 1, y: -1)
            let ok = asset.withUnsafeBytes { raw -> Bool in
                guard let ptr = raw.baseAddress?.assumingMemoryBound(to: UInt8.self) else { return false }
                return nv_apple_cg_lottie_render_frame(
                    ctx, CGRect(x: 0, y: 0, width: 64, height: 64), ptr, raw.count,
                    nil, 0, 0.0, NvLottieFit.contain.rawValue, false, 0, mirrorX
                )
            }
            XCTAssertTrue(ok)
            let off = (y * 64 + x) * 4
            return (pixels[off], pixels[off + 1], pixels[off + 2], pixels[off + 3])
        }

        // LTR: mask covers [32..64], so left pixel (16, 32) is masked out (alpha 0),
        // and right pixel (56, 32) is painted with the blue end of the linear gradient.
        let ltrLeft = renderPixel(x: 16, y: 32, mirrorX: false)
        let ltrRight = renderPixel(x: 56, y: 32, mirrorX: false)
        XCTAssertEqual(ltrLeft.3, 0, "LTR left half masked out by alpha matte")
        XCTAssertGreaterThan(ltrRight.3, 240, "LTR right half visible inside alpha matte")
        XCTAssertGreaterThan(ltrRight.2, 180, "LTR right half samples blue gradient stop")

        // RTL mirrored: mask flips to [0..32], so (8, 32) is visible & blue and (48, 32) is masked out.
        let rtlLeft = renderPixel(x: 8, y: 32, mirrorX: true)
        let rtlRight = renderPixel(x: 48, y: 32, mirrorX: true)
        XCTAssertGreaterThan(rtlLeft.3, 240, "RTL left half visible after horizontal mirror")
        XCTAssertGreaterThan(rtlLeft.2, 180, "RTL left half samples mirrored blue gradient stop")
        XCTAssertEqual(rtlRight.3, 0, "RTL right half masked out after horizontal mirror")
    }

    func testDegenerateGradientStrokePathDoesNotFloodCanvas() {
        // Single-vertex path with gradient stroke produces an empty stroked path in CoreGraphics;
        // !CGContextIsPathEmpty(ctx) must guard CGContextClip so the canvas is never flooded.
        let none: UInt32 = 0x7FFF_FFFF
        var floats: [Float] = []
        func pushFloats(_ vals: [Float]) -> UInt32 {
            let off = UInt32(floats.count)
            floats.append(contentsOf: vals)
            return off
        }
        var tracks: [UInt32] = []
        func addTrack(_ vals: [Float]) -> UInt32 {
            let tid = UInt32(tracks.count / 4)
            tracks.append(contentsOf: [UInt32(vals.count), pushFloats(vals), 0, none])
            return tid
        }
        let gStart = addTrack([0, 0])
        let gEnd = addTrack([32, 32])
        let sw = addTrack([4])
        let gradOff = pushFloats([0.0, 1.0, 0.0, 0.0, 1.0, 1.0, 0.0, 0.0, 1.0, 1.0])
        let grads: [UInt32] = [2, gradOff, 0, 0]
        // Single vertex path keyframe (vcount=1, open): MoveTo only -> empty fill/stroke path.
        let vOff = pushFloats([16, 16, 0, 0, 0, 0])
        let pathKfs: [UInt32] = [Float(0).bitPattern, 1, vOff, 0, 0, 0, 0, 0]
        let shapes: [UInt32] = [
            1, none, none, none, none, none, none, none, 0, 1, 0, 0,
            10, gStart, gEnd, none, sw, none, none, none, 0, 0, 1 | (1 << 4) | (40 << 8), 0,
        ]
        let layers: [UInt32] = [
            2, none, Float(0).bitPattern, Float(60).bitPattern, Float(0).bitPattern,
            none, none, none, none, none, 0, 2, 0, 0, Float(1).bitPattern, 0, 0, none,
        ]
        var w: [UInt32] = [
            0x4E56_4C54, 2, 0xDEAD, 0xBEEF,
            Float(32).bitPattern, Float(32).bitPattern, Float(60).bitPattern,
            Float(0).bitPattern, Float(60).bitPattern,
            1, 2, UInt32(tracks.count / 4), 0, 1, UInt32(floats.count), 1,
            0, 0, 1, 0,
            0, 1,
        ]
        w.append(contentsOf: layers)
        w.append(contentsOf: shapes)
        w.append(contentsOf: tracks)
        w.append(contentsOf: pathKfs)
        w.append(contentsOf: grads)
        w.append(contentsOf: floats.map(\.bitPattern))
        let asset = packWords(w)

        var pixels = [UInt8](repeating: 0, count: 32 * 32 * 4)
        let cs = CGColorSpaceCreateDeviceRGB()
        guard let ctx = CGContext(
            data: &pixels, width: 32, height: 32, bitsPerComponent: 8, bytesPerRow: 32 * 4,
            space: cs, bitmapInfo: CGImageAlphaInfo.premultipliedLast.rawValue
        ) else {
            XCTFail("failed to create CGBitmapContext")
            return
        }
        let ok = asset.withUnsafeBytes { raw -> Bool in
            guard let ptr = raw.baseAddress?.assumingMemoryBound(to: UInt8.self) else { return false }
            return nv_apple_cg_lottie_render_frame(
                ctx, CGRect(x: 0, y: 0, width: 32, height: 32), ptr, raw.count,
                nil, 0, 0.0, NvLottieFit.contain.rawValue, false, 0, false
            )
        }
        XCTAssertTrue(ok)
        XCTAssertTrue(pixels.allSatisfy { $0 == 0 }, "empty gradient stroke path must not flood canvas")
    }

    #if !os(watchOS)
    @MainActor
    func testAppleLottieViewOnCompleteInOnceModeAndReplay() {
        let asset = makeMinimalLottieAsset(fps: 60.0, inFrame: 0.0, outFrame: 6.0)
        let view = NvAppleLottieView(frame: CGRect(x: 0, y: 0, width: 120, height: 80))

        var completions = 0
        view.nvOnComplete = { completions += 1 }

        let onceProps = NvLottieProps(playing: true, loopMode: .once, speed: 1.0, playSeq: 0)
        view.apply(onceProps.toCParams(baseOpacity: 1.0, visible: true), assetData: asset, slotsData: nil)
        XCTAssertEqual(completions, 0)
        XCTAssertFalse(view.nvDisplayLinkActive)

        view.step(forTestingDeltaSeconds: 0.05)
        XCTAssertEqual(completions, 0)
        XCTAssertEqual(view.nvCurrentFrame, 3.0, accuracy: 0.01)

        view.step(forTestingDeltaSeconds: 0.06)
        XCTAssertEqual(completions, 1)
        XCTAssertEqual(view.nvCurrentFrame, 6.0, accuracy: 0.01)

        view.step(forTestingDeltaSeconds: 0.05)
        XCTAssertEqual(completions, 1)

        let replayProps = NvLottieProps(playing: true, loopMode: .once, speed: 1.0, playSeq: 1)
        view.apply(replayProps.toCParams(baseOpacity: 1.0, visible: true), assetData: asset, slotsData: nil)
        XCTAssertEqual(view.nvCurrentFrame, 0.0, accuracy: 0.01)
        view.step(forTestingDeltaSeconds: 0.1)
        XCTAssertEqual(completions, 2)
    }

    @MainActor
    func testAppleLottieViewLoopModeDoesNotFireOnComplete() {
        let asset = makeMinimalLottieAsset(fps: 60.0, inFrame: 0.0, outFrame: 6.0)
        let view = NvAppleLottieView(frame: CGRect(x: 0, y: 0, width: 120, height: 80))

        var completions = 0
        view.nvOnComplete = { completions += 1 }

        let loopProps = NvLottieProps(playing: true, loopMode: .loop, speed: 1.0)
        view.apply(loopProps.toCParams(baseOpacity: 1.0, visible: true), assetData: asset, slotsData: nil)
        for _ in 0..<5 { view.step(forTestingDeltaSeconds: 0.05) }
        XCTAssertEqual(completions, 0)
    }
    #endif
}
