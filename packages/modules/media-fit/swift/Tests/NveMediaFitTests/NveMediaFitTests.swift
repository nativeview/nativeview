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

@Test func unclippedDestRectHandlesAllFitModes() {
    let cover = NveImagePlacement.unclippedDestRect(dstW: 100, dstH: 100, natW: 200, natH: 100, fit: .cover)
    #expect(cover?.x == -50 && cover?.y == 0 && cover?.w == 200 && cover?.h == 100)

    let contain = NveImagePlacement.unclippedDestRect(dstW: 100, dstH: 100, natW: 200, natH: 100, fit: .contain)
    #expect(contain?.x == 0 && contain?.y == 25 && contain?.w == 100 && contain?.h == 50)

    let smallScaleDown = NveImagePlacement.unclippedDestRect(dstW: 100, dstH: 100, natW: 40, natH: 20, fit: .scaleDown)
    #expect(smallScaleDown?.x == 30 && smallScaleDown?.y == 40 && smallScaleDown?.w == 40 && smallScaleDown?.h == 20)

    #expect(NveImagePlacement.unclippedDestRect(dstW: 0, dstH: 100, natW: 50, natH: 50, fit: .cover) == nil)
}
