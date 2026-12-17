import Foundation
import Testing
@testable import NativeViewMediaFit

@Test func generatedValueSetsMatchAbi() {
    #expect(NvImageFit.cover.rawValue == 0)
    #expect(NvImageFit.contain.rawValue == 1)
    #expect(NvImageFit.fill.rawValue == 2)
    #expect(NvImageFit.none_.rawValue == 3)
    #expect(NvImageFit.scaleDown.rawValue == 4)

    #expect(NvImageSampling.auto.rawValue == 0)
    #expect(NvImageSampling.nearest.rawValue == 1)
    #expect(NvImageSampling.linear.rawValue == 2)
    #expect(NvImageSampling.high.rawValue == 3)
}

private func near(_ a: Float, _ b: Float) -> Bool { abs(a - b) <= 2e-3 * max(1, abs(b)) }

/// Replays the Rust-blessed `tests/golden/framing.txt` cases (cross-language parity).
@Test func framingFixtureMatchesRust() throws {
    let fixture = URL(fileURLWithPath: #filePath)
        .deletingLastPathComponent().deletingLastPathComponent()
        .deletingLastPathComponent().deletingLastPathComponent()
        .appendingPathComponent("tests/golden/framing.txt")
    let text = try String(contentsOf: fixture, encoding: .utf8)
    var cases = 0
    for line in text.split(separator: "\n") where !line.hasPrefix("#") {
        let halves = line.split(separator: "|")
        let input = halves[0].split(separator: " ").compactMap { Float(String($0)) }
        let expected = halves[1].split(separator: " ")
        let fit = try #require(NvImageFit(rawValue: UInt32(input[6])))
        let framing = NvFraming(
            fit: fit,
            position: NvObjectPosition(x: input[7], y: input[8]),
            viewBox: NvViewBox(x: input[9], y: input[10], w: input[11], h: input[12])
        )
        let p = NvImagePlacement.compute(
            dstX: input[0], dstY: input[1], dstW: input[2], dstH: input[3],
            imgW: input[4], imgH: input[5], framing: framing
        )
        if expected.first == "none" {
            #expect(p == nil, "\(line)")
        } else {
            let want = expected.compactMap { Float(String($0)) }
            guard let got = p else { Issue.record("missing placement: \(line)"); continue }
            let values = [got.srcX, got.srcY, got.srcW, got.srcH, got.dstX, got.dstY, got.dstW, got.dstH,
                          got.imageX, got.imageY, got.imageW, got.imageH]
            #expect(zip(values, want).allSatisfy { near($0, $1) }, "\(values) != \(want): \(line)")
        }
        cases += 1
    }
    #expect(cases >= 90)
}

@Test func placementEdgeCasesAndScaledTextures() {
    let cover = NvImagePlacement.compute(dstX: 10, dstY: 20, dstW: 100, dstH: 100, imgW: 200, imgH: 100, framing: NvFraming(fit: .cover))
    #expect(cover == NvImagePlacement(srcX: 50, srcY: 0, srcW: 100, srcH: 100, dstX: 10, dstY: 20, dstW: 100, dstH: 100,
                                      imageX: -40, imageY: 20, imageW: 200, imageH: 100))
    let half = NvFraming(fit: .cover, position: NvObjectPosition(x: 0, y: 0.5), viewBox: NvViewBox(x: 0.5, y: 0, w: 0.5, h: 1))
    let right = NvImagePlacement.compute(dstX: 0, dstY: 0, dstW: 100, dstH: 50, imgW: 200, imgH: 100, framing: half)
    #expect(right?.srcX == 100 && right?.srcW == 100 && right?.imageX == -100)
    #expect(!half.isPlain && NvFraming(fit: .fill).isPlain)
    #expect(NvViewBox(x: 0, y: 0, w: 0.25, h: 0.5).decodeTarget(dstW: 100, dstH: 100) == (400, 200))
    #expect(NvViewBox(x: .nan, y: 0, w: 0.5, h: 0.5).isFull)

    let scaled = NvImagePlacement.computeScaled(
        dstX: 0, dstY: 0, dstW: 100, dstH: 100, natW: 400, natH: 200, decW: 200, decH: 100, framing: NvFraming(fit: .cover)
    )
    #expect(scaled?.srcX == 50 && scaled?.srcW == 100 && scaled?.srcH == 100)
    #expect(NvImagePlacement.computeScaled(dstX: 0, dstY: 0, dstW: 100, dstH: 100, natW: 400, natH: 200, decW: 0, decH: 100,
                                           framing: NvFraming(fit: .cover)) == nil)

    // Invalid, NaN, Infinity, overflow, and empty view boxes return nil.
    let fill = NvFraming(fit: .fill)
    #expect(NvImagePlacement.compute(dstX: .nan, dstY: 0, dstW: 100, dstH: 100, imgW: 10, imgH: 10, framing: fill) == nil)
    #expect(NvImagePlacement.compute(dstX: 0, dstY: .infinity, dstW: 100, dstH: 100, imgW: 10, imgH: 10, framing: fill) == nil)
    #expect(NvImagePlacement.compute(dstX: 0, dstY: 0, dstW: 0, dstH: 100, imgW: 10, imgH: 10, framing: fill) == nil)
    #expect(NvImagePlacement.compute(dstX: 0, dstY: 0, dstW: 100, dstH: 100, imgW: 0, imgH: 10, framing: fill) == nil)
    #expect(NvImagePlacement.compute(dstX: .greatestFiniteMagnitude, dstY: 0, dstW: .greatestFiniteMagnitude, dstH: 100,
                                     imgW: 100, imgH: 100, framing: NvFraming(fit: .contain)) == nil)
    let empty = NvFraming(fit: .cover, viewBox: NvViewBox(x: 0, y: 0, w: 0, h: 1))
    #expect(NvImagePlacement.compute(dstX: 0, dstY: 0, dstW: 100, dstH: 100, imgW: 10, imgH: 10, framing: empty) == nil)
}

@Test func scaledDimensionsAndSamplingMode() {
    #expect(computeScaledDimensions(natW: 4000, natH: 2000, maxEdge: 512) == (512, 256))
    #expect(computeScaledDimensions(natW: 2000, natH: 4000, maxEdge: 512) == (256, 512))
    #expect(computeScaledDimensions(natW: 100, natH: 50, maxEdge: 512) == (100, 50))
    #expect(computeScaledDimensions(natW: 100, natH: 50, maxEdge: 0) == (100, 50))
    #expect(computeScaledDimensions(natW: 10000, natH: 1, maxEdge: 64) == (64, 1))

    #expect(resolveSamplingMode(.nearest, isExact: false, isMinifying: true) == .nearest)
    #expect(resolveSamplingMode(.auto, isExact: true, isMinifying: false) == .nearest)
    #expect(resolveSamplingMode(.auto, isExact: false, isMinifying: true) == .trilinear)
    #expect(resolveSamplingMode(.auto, isExact: false, isMinifying: false) == .linear)
    #expect(resolveSamplingMode(.linear, isExact: true, isMinifying: true) == .linear)
    #expect(resolveSamplingMode(.high, isExact: true, isMinifying: false) == .nearest)
    #expect(resolveSamplingMode(.high, isExact: false, isMinifying: true) == .trilinear)
    #expect(resolveSamplingMode(.high, isExact: false, isMinifying: false) == .cubic)
}
