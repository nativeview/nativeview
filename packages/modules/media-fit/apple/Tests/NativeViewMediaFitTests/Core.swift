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

@Test func computePlacementCoversAllFitModesAndOverflowGuards() {
    let cover = NvImagePlacement.compute(dstX: 10, dstY: 20, dstW: 100, dstH: 100, imgW: 200, imgH: 100, fit: .cover)
    #expect(cover == NvImagePlacement(srcX: 50, srcY: 0, srcW: 100, srcH: 100, dstX: 10, dstY: 20, dstW: 100, dstH: 100))

    let contain = NvImagePlacement.compute(dstX: 10, dstY: 20, dstW: 100, dstH: 100, imgW: 200, imgH: 100, fit: .contain)
    #expect(contain == NvImagePlacement(srcX: 0, srcY: 0, srcW: 200, srcH: 100, dstX: 10, dstY: 45, dstW: 100, dstH: 50))

    let fill = NvImagePlacement.compute(dstX: 10, dstY: 20, dstW: 100, dstH: 60, imgW: 200, imgH: 100, fit: .fill)
    #expect(fill == NvImagePlacement(srcX: 0, srcY: 0, srcW: 200, srcH: 100, dstX: 10, dstY: 20, dstW: 100, dstH: 60))

    let noneClip = NvImagePlacement.compute(dstX: 0, dstY: 0, dstW: 100, dstH: 100, imgW: 300, imgH: 200, fit: .none_)
    #expect(noneClip == NvImagePlacement(srcX: 100, srcY: 50, srcW: 100, srcH: 100, dstX: 0, dstY: 0, dstW: 100, dstH: 100))

    let scaleDownSmall = NvImagePlacement.compute(dstX: 0, dstY: 0, dstW: 100, dstH: 100, imgW: 40, imgH: 20, fit: .scaleDown)
    #expect(scaleDownSmall == NvImagePlacement(srcX: 0, srcY: 0, srcW: 40, srcH: 20, dstX: 30, dstY: 40, dstW: 40, dstH: 20))

    let scaleDownLarge = NvImagePlacement.compute(dstX: 0, dstY: 0, dstW: 100, dstH: 100, imgW: 200, imgH: 100, fit: .scaleDown)
    #expect(scaleDownLarge == NvImagePlacement(srcX: 0, srcY: 0, srcW: 200, srcH: 100, dstX: 0, dstY: 25, dstW: 100, dstH: 50))

    let scaled = NvImagePlacement.computeScaled(
        dstX: 0, dstY: 0, dstW: 100, dstH: 100,
        natW: 400, natH: 200, decW: 200, decH: 100, fit: .cover
    )
    #expect(scaled == NvImagePlacement(srcX: 50, srcY: 0, srcW: 100, srcH: 100, dstX: 0, dstY: 0, dstW: 100, dstH: 100))

    // Invalid, NaN, Infinity, and overflow (`Float.greatestFiniteMagnitude`) inputs return nil.
    #expect(NvImagePlacement.compute(dstX: .nan, dstY: 0, dstW: 100, dstH: 100, imgW: 10, imgH: 10, fit: .fill) == nil)
    #expect(NvImagePlacement.compute(dstX: 0, dstY: .infinity, dstW: 100, dstH: 100, imgW: 10, imgH: 10, fit: .cover) == nil)
    #expect(NvImagePlacement.compute(dstX: 0, dstY: 0, dstW: 0, dstH: 100, imgW: 10, imgH: 10, fit: .cover) == nil)
    #expect(NvImagePlacement.compute(dstX: 0, dstY: 0, dstW: 100, dstH: 100, imgW: 0, imgH: 10, fit: .cover) == nil)
    #expect(NvImagePlacement.compute(
        dstX: .greatestFiniteMagnitude, dstY: 0,
        dstW: .greatestFiniteMagnitude, dstH: 100,
        imgW: 100, imgH: 100, fit: .none_
    ) == nil)
    #expect(NvImagePlacement.compute(
        dstX: .greatestFiniteMagnitude, dstY: 0,
        dstW: .greatestFiniteMagnitude, dstH: 100,
        imgW: 100, imgH: 100, fit: .contain
    ) == nil)
}

@Test func unclippedDestRectScaledDimensionsAndSamplingMode() {
    let cover = NvImagePlacement.unclippedDestRect(dstW: 100, dstH: 100, natW: 200, natH: 100, fit: .cover)
    #expect(cover?.x == -50 && cover?.y == 0 && cover?.w == 200 && cover?.h == 100)

    let contain = NvImagePlacement.unclippedDestRect(dstW: 100, dstH: 100, natW: 200, natH: 100, fit: .contain)
    #expect(contain?.x == 0 && contain?.y == 25 && contain?.w == 100 && contain?.h == 50)

    let smallScaleDown = NvImagePlacement.unclippedDestRect(dstW: 100, dstH: 100, natW: 40, natH: 20, fit: .scaleDown)
    #expect(smallScaleDown?.x == 30 && smallScaleDown?.y == 40 && smallScaleDown?.w == 40 && smallScaleDown?.h == 20)

    #expect(NvImagePlacement.unclippedDestRect(dstW: 0, dstH: 100, natW: 50, natH: 50, fit: .cover) == nil)
    #expect(NvImagePlacement.unclippedDestRect(dstW: .greatestFiniteMagnitude, dstH: 100, natW: 1e-30, natH: 50, fit: .cover) == nil)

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
