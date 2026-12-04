import Testing
@testable import NveMediaFit

@Test func generatedValueSetsMatchAbi() {
    #expect(NveImageFit.cover.rawValue == 0)
    #expect(NveImageFit.contain.rawValue == 1)
    #expect(NveImageFit.fill.rawValue == 2)
    #expect(NveImageFit.none_.rawValue == 3)
    #expect(NveImageFit.scaleDown.rawValue == 4)

    #expect(NveImageSampling.auto.rawValue == 0)
    #expect(NveImageSampling.nearest.rawValue == 1)
    #expect(NveImageSampling.linear.rawValue == 2)
    #expect(NveImageSampling.high.rawValue == 3)
}

@Test func computePlacementCoversAllFitModesAndOverflowGuards() {
    let cover = NveImagePlacement.compute(dstX: 10, dstY: 20, dstW: 100, dstH: 100, imgW: 200, imgH: 100, fit: .cover)
    #expect(cover == NveImagePlacement(srcX: 50, srcY: 0, srcW: 100, srcH: 100, dstX: 10, dstY: 20, dstW: 100, dstH: 100))

    let contain = NveImagePlacement.compute(dstX: 10, dstY: 20, dstW: 100, dstH: 100, imgW: 200, imgH: 100, fit: .contain)
    #expect(contain == NveImagePlacement(srcX: 0, srcY: 0, srcW: 200, srcH: 100, dstX: 10, dstY: 45, dstW: 100, dstH: 50))

    let fill = NveImagePlacement.compute(dstX: 10, dstY: 20, dstW: 100, dstH: 60, imgW: 200, imgH: 100, fit: .fill)
    #expect(fill == NveImagePlacement(srcX: 0, srcY: 0, srcW: 200, srcH: 100, dstX: 10, dstY: 20, dstW: 100, dstH: 60))

    let noneClip = NveImagePlacement.compute(dstX: 0, dstY: 0, dstW: 100, dstH: 100, imgW: 300, imgH: 200, fit: .none_)
    #expect(noneClip == NveImagePlacement(srcX: 100, srcY: 50, srcW: 100, srcH: 100, dstX: 0, dstY: 0, dstW: 100, dstH: 100))

    let scaleDownSmall = NveImagePlacement.compute(dstX: 0, dstY: 0, dstW: 100, dstH: 100, imgW: 40, imgH: 20, fit: .scaleDown)
    #expect(scaleDownSmall == NveImagePlacement(srcX: 0, srcY: 0, srcW: 40, srcH: 20, dstX: 30, dstY: 40, dstW: 40, dstH: 20))

    let scaleDownLarge = NveImagePlacement.compute(dstX: 0, dstY: 0, dstW: 100, dstH: 100, imgW: 200, imgH: 100, fit: .scaleDown)
    #expect(scaleDownLarge == NveImagePlacement(srcX: 0, srcY: 0, srcW: 200, srcH: 100, dstX: 0, dstY: 25, dstW: 100, dstH: 50))

    let scaled = NveImagePlacement.computeScaled(
        dstX: 0, dstY: 0, dstW: 100, dstH: 100,
        natW: 400, natH: 200, decW: 200, decH: 100, fit: .cover
    )
    #expect(scaled == NveImagePlacement(srcX: 50, srcY: 0, srcW: 100, srcH: 100, dstX: 0, dstY: 0, dstW: 100, dstH: 100))

    // Invalid, NaN, Infinity, and overflow (`Float.greatestFiniteMagnitude`) inputs return nil.
    #expect(NveImagePlacement.compute(dstX: .nan, dstY: 0, dstW: 100, dstH: 100, imgW: 10, imgH: 10, fit: .fill) == nil)
    #expect(NveImagePlacement.compute(dstX: 0, dstY: .infinity, dstW: 100, dstH: 100, imgW: 10, imgH: 10, fit: .cover) == nil)
    #expect(NveImagePlacement.compute(dstX: 0, dstY: 0, dstW: 0, dstH: 100, imgW: 10, imgH: 10, fit: .cover) == nil)
    #expect(NveImagePlacement.compute(dstX: 0, dstY: 0, dstW: 100, dstH: 100, imgW: 0, imgH: 10, fit: .cover) == nil)
    #expect(NveImagePlacement.compute(
        dstX: .greatestFiniteMagnitude, dstY: 0,
        dstW: .greatestFiniteMagnitude, dstH: 100,
        imgW: 100, imgH: 100, fit: .none_
    ) == nil)
    #expect(NveImagePlacement.compute(
        dstX: .greatestFiniteMagnitude, dstY: 0,
        dstW: .greatestFiniteMagnitude, dstH: 100,
        imgW: 100, imgH: 100, fit: .contain
    ) == nil)
}

@Test func unclippedDestRectScaledDimensionsAndSamplingMode() {
    let cover = NveImagePlacement.unclippedDestRect(dstW: 100, dstH: 100, natW: 200, natH: 100, fit: .cover)
    #expect(cover?.x == -50 && cover?.y == 0 && cover?.w == 200 && cover?.h == 100)

    let contain = NveImagePlacement.unclippedDestRect(dstW: 100, dstH: 100, natW: 200, natH: 100, fit: .contain)
    #expect(contain?.x == 0 && contain?.y == 25 && contain?.w == 100 && contain?.h == 50)

    let smallScaleDown = NveImagePlacement.unclippedDestRect(dstW: 100, dstH: 100, natW: 40, natH: 20, fit: .scaleDown)
    #expect(smallScaleDown?.x == 30 && smallScaleDown?.y == 40 && smallScaleDown?.w == 40 && smallScaleDown?.h == 20)

    #expect(NveImagePlacement.unclippedDestRect(dstW: 0, dstH: 100, natW: 50, natH: 50, fit: .cover) == nil)
    #expect(NveImagePlacement.unclippedDestRect(dstW: .greatestFiniteMagnitude, dstH: 100, natW: 1e-30, natH: 50, fit: .cover) == nil)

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
