import NativeViewHost
import NativeViewImageApple
import NativeViewMediaFit
import XCTest

final class NativeViewImageAppleTests: XCTestCase {
    func testTableMetadataAndResourceWireCodecRoundTrip() {
        XCTAssertEqual(NvImageTables.Image.words, 13)
        XCTAssertEqual(NvImageTables.Image.key, Key64.of("nv.image"))
        XCTAssertEqual(NvImageSource.kind, Key64.of("nv.res.image_src"))

        // Tag 0 URL with valid zero padding and `encode()` / `cacheKey` parity.
        let urlBytes: [UInt8] = [0, 0, 0, 0, 3, 0, 0, 0, 0x61, 0x2E, 0x62, 0]
        let decodedUrl = NvImageSource(resourceBytes: urlBytes)
        XCTAssertEqual(decodedUrl, .url("a.b"))
        XCTAssertEqual(NvImageSource.url("a.b").encode(), urlBytes)
        XCTAssertEqual(decodedUrl?.cacheKey, "a.b")

        // Non-zero pad byte and legacy 5-byte header rejected.
        XCTAssertNil(NvImageSource(resourceBytes: [0, 0, 0, 0, 3, 0, 0, 0, 0x61, 0x2E, 0x62, 1]))
        XCTAssertNil(NvImageSource(resourceBytes: [0, 3, 0, 0, 0, 0x61, 0x2E, 0x62]))

        // Tag 1 encoded bytes round-trip and canonical `bytes:<16-hex>:<len>` cache key.
        let encBytes: [UInt8] = [1, 0, 0, 0, 3, 0, 0, 0, 0xFF, 0xD8, 0xFF, 0]
        let decodedEnc = NvImageSource(resourceBytes: encBytes)
        XCTAssertEqual(decodedEnc, .encoded([0xFF, 0xD8, 0xFF]))
        XCTAssertEqual(NvImageSource.encoded([0xFF, 0xD8, 0xFF]).encode(), encBytes)
        let expectedHex = String(Xxh64.hash([0xFF, 0xD8, 0xFF]), radix: 16, uppercase: false)
        let paddedHex = String(repeating: "0", count: max(0, 16 - expectedHex.count)) + expectedHex
        XCTAssertEqual(decodedEnc?.cacheKey, "bytes:\(paddedHex):3")

        // Non-data URL helper rejects inline bytes and data: URIs.
        XCTAssertEqual(urlBytes.withUnsafeBytes { NvImageSource.decodeNonDataUrl($0) }, "a.b")
        XCTAssertNil(encBytes.withUnsafeBytes { NvImageSource.decodeNonDataUrl($0) })
        let dataBytes = NvImageSource.url("DATA:image/png;base64,AA==").encode()
        XCTAssertNil(dataBytes.withUnsafeBytes { NvImageSource.decodeNonDataUrl($0) })

        // Verify shared NativeViewMediaFit enums coexist with NativeViewHost.
        XCTAssertEqual(NativeViewMediaFit.NvImageFit.cover.rawValue, 0)
        XCTAssertEqual(NativeViewMediaFit.NvImageSampling.auto.rawValue, 0)
    }
}
