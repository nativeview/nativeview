import CoreGraphics
import Foundation
import ImageIO
import NveHost
import NveSwiftUI
import UniformTypeIdentifiers
import XCTest

private func makeTestPngData(width: Int, height: Int, r: UInt8, g: UInt8, b: UInt8) -> Data {
    var pixels = [UInt8](repeating: 0, count: width * height * 4)
    for y in 0 ..< height {
        for x in 0 ..< width {
            let idx = (y * width + x) * 4
            pixels[idx] = r &+ UInt8(truncatingIfNeeded: x)
            pixels[idx + 1] = g &+ UInt8(truncatingIfNeeded: y)
            pixels[idx + 2] = b
            pixels[idx + 3] = 255
        }
    }
    let provider = CGDataProvider(data: Data(pixels) as CFData)!
    let bitmapInfo = CGBitmapInfo(
        rawValue: CGBitmapInfo.byteOrder32Big.rawValue | CGImageAlphaInfo.last.rawValue
    )
    let cg = CGImage(
        width: width,
        height: height,
        bitsPerComponent: 8,
        bitsPerPixel: 32,
        bytesPerRow: width * 4,
        space: CGColorSpaceCreateDeviceRGB(),
        bitmapInfo: bitmapInfo,
        provider: provider,
        decode: nil,
        shouldInterpolate: false,
        intent: .defaultIntent
    )!
    let out = NSMutableData()
    let dest = CGImageDestinationCreateWithData(out, UTType.png.identifier as CFString, 1, nil)!
    CGImageDestinationAddImage(dest, cg, nil)
    CGImageDestinationFinalize(dest)
    return out as Data
}

final class NveImageCacheAsyncTests: XCTestCase {
    func testThumbnailDownscalePreservesNaturalDimensionsAndSkipsSmallIcons() throws {
        let cache = NveImageCache(maxEntries: 16, maxBytes: 16 * 1024 * 1024, observeSystemPressure: false)

        // 1024x768 image decoded for a 100x75 physical box -> bucket 128, naturalSize stays 1024x768.
        let largePng = makeTestPngData(width: 1024, height: 768, r: 40, g: 120, b: 200)
        let decoded = try XCTUnwrap(cache.decodedImage(
            encoded: [UInt8](largePng),
            key: "large-photo",
            targetSizePx: CGSize(width: 100, height: 75),
            fit: .contain,
            asyncAllowed: false
        ))
        XCTAssertLessThanOrEqual(max(decoded.image.width, decoded.image.height), 128)
        XCTAssertEqual(decoded.naturalSize, CGSize(width: 1024, height: 768))
        XCTAssertFalse(decoded.isNaturalSize)
        XCTAssertEqual(decoded.bucketPx, 128)

        // Placement with `.scaleDown` against a 500x400 box MUST see natural 1024x768 (> box -> contain),
        // not the 128x96 decoded thumbnail (< box -> unscaled center).
        let placement = try XCTUnwrap(NveImagePlacement.compute(
            destination: CGRect(x: 0, y: 0, width: 500, height: 400),
            imageSize: decoded.naturalSize,
            fit: .scaleDown
        ))
        XCTAssertEqual(placement.drawRect.width, 500, accuracy: 0.5)
        XCTAssertEqual(placement.drawRect.height, 375, accuracy: 0.5)

        // Small UI icon (128x128 <= 256) skips downscaling even when target box is 32x32.
        let iconPng = makeTestPngData(width: 128, height: 128, r: 220, g: 60, b: 80)
        let iconDecoded = try XCTUnwrap(cache.decodedImage(
            encoded: [UInt8](iconPng),
            key: "small-icon",
            targetSizePx: CGSize(width: 32, height: 32),
            fit: .contain,
            asyncAllowed: false
        ))
        XCTAssertEqual(iconDecoded.image.width, 128)
        XCTAssertEqual(iconDecoded.image.height, 128)
        XCTAssertTrue(iconDecoded.isNaturalSize)
        XCTAssertEqual(iconDecoded.bucketPx, 0)
    }

    func testHysteresisAvoidsResizeThrashAndAsyncUpgradeUsesPlaceholder() throws {
        let cache = NveImageCache(maxEntries: 16, maxBytes: 16 * 1024 * 1024, observeSystemPressure: false)
        let largePng = makeTestPngData(width: 1024, height: 768, r: 90, g: 160, b: 220)
        let tmpFile = FileManager.default.temporaryDirectory
            .appendingPathComponent("nve_swift_hyst_\(UUID().uuidString).png")
        try largePng.write(to: tmpFile)
        defer { try? FileManager.default.removeItem(at: tmpFile) }
        let fileUri = tmpFile.absoluteString

        // Cold async request returns nil immediately and invokes callback off-main.
        let ready = expectation(description: "async 128px thumbnail decoded")
        let initial = cache.decodedImage(
            for: fileUri,
            targetSizePx: CGSize(width: 100, height: 75),
            fit: .contain,
            asyncAllowed: true
        ) {
            ready.fulfill()
        }
        XCTAssertNil(initial)
        wait(for: [ready], timeout: 5.0)
        cache.drain()
        XCTAssertEqual(cache.decodeCount, 1)

        // Sweep target size across 98..128px -> 0 extra decodes due to quantization & hysteresis.
        for edge in stride(from: 98, through: 128, by: 6) {
            let hit = cache.decodedImage(
                for: fileUri,
                targetSizePx: CGSize(width: edge, height: edge),
                fit: .contain,
                asyncAllowed: true
            ) {
                XCTFail("hysteresis hit must not re-decode")
            }
            XCTAssertNotNil(hit)
        }
        XCTAssertEqual(cache.decodeCount, 1)

        // Request upgrade to 512px -> immediately returns 128px placeholder AND decodes 512px async.
        let upgraded = expectation(description: "async 512px upgrade decoded")
        let placeholder = try XCTUnwrap(cache.decodedImage(
            for: fileUri,
            targetSizePx: CGSize(width: 512, height: 384),
            fit: .contain,
            asyncAllowed: true
        ) {
            upgraded.fulfill()
        })
        XCTAssertEqual(placeholder.bucketPx, 128)
        wait(for: [upgraded], timeout: 5.0)
        cache.drain()
        XCTAssertEqual(cache.decodeCount, 2)

        let sharp = try XCTUnwrap(cache.decodedImage(
            for: fileUri,
            targetSizePx: CGSize(width: 512, height: 384),
            fit: .contain,
            asyncAllowed: false
        ))
        XCTAssertEqual(sharp.bucketPx, 512)
        XCTAssertLessThanOrEqual(max(sharp.image.width, sharp.image.height), 512)
    }

    func testByteBudgetEvictionAndMemoryPressureTrimLevels() throws {
        // Budget fits ~3 128x128 RGBA images (~64 KiB each -> 200 KiB cap).
        let cache = NveImageCache(maxEntries: 32, maxBytes: 200 * 1024, observeSystemPressure: false)
        for i in 0 ..< 6 {
            let png = makeTestPngData(width: 128, height: 128, r: UInt8(i * 40), g: 100, b: 150)
            _ = cache.decodedImage(
                encoded: [UInt8](png),
                key: "img-\(i)",
                targetSizePx: CGSize(width: 128, height: 128),
                fit: .contain,
                asyncAllowed: false
            )
        }
        XCTAssertLessThanOrEqual(cache.totalBytes, 200 * 1024)
        XCTAssertGreaterThan(cache.count, 0)

        cache.trimMemory(.moderate)
        XCTAssertLessThanOrEqual(cache.totalBytes, 100 * 1024)

        cache.trimMemory(.background)
        #if os(macOS)
        XCTAssertLessThanOrEqual(cache.totalBytes, 50 * 1024)
        #else
        XCTAssertEqual(cache.totalBytes, 0)
        #endif

        let genBefore = cache.currentGeneration
        cache.trimMemory(.critical)
        XCTAssertEqual(cache.count, 0)
        XCTAssertEqual(cache.totalBytes, 0)
        XCTAssertGreaterThan(cache.currentGeneration, genBefore)
    }
}
