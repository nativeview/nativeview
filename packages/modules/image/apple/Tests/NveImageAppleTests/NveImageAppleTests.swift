import NveHost
import NveImageApple
import NveMediaFit
import XCTest

final class NveImageAppleTests: XCTestCase {
    func testTableMetadataAndResourceWireCodecRoundTrip() {
        XCTAssertEqual(NveImageTables.Image.words, 7)
        XCTAssertEqual(NveImageTables.Image.key, Key64.of("nve.image"))
        XCTAssertEqual(NveImageSource.kind, Key64.of("nve.res.image_src"))

        // Tag 0 URL with valid zero padding and `encode()` / `cacheKey` parity.
        let urlBytes: [UInt8] = [0, 0, 0, 0, 3, 0, 0, 0, 0x61, 0x2E, 0x62, 0]
        let decodedUrl = NveImageSource(resourceBytes: urlBytes)
        XCTAssertEqual(decodedUrl, .url("a.b"))
        XCTAssertEqual(NveImageSource.url("a.b").encode(), urlBytes)
        XCTAssertEqual(decodedUrl?.cacheKey, "a.b")

        // Non-zero pad byte and legacy 5-byte header rejected.
        XCTAssertNil(NveImageSource(resourceBytes: [0, 0, 0, 0, 3, 0, 0, 0, 0x61, 0x2E, 0x62, 1]))
        XCTAssertNil(NveImageSource(resourceBytes: [0, 3, 0, 0, 0, 0x61, 0x2E, 0x62]))

        // Tag 1 encoded bytes round-trip and canonical `bytes:<16-hex>:<len>` cache key.
        let encBytes: [UInt8] = [1, 0, 0, 0, 3, 0, 0, 0, 0xFF, 0xD8, 0xFF, 0]
        let decodedEnc = NveImageSource(resourceBytes: encBytes)
        XCTAssertEqual(decodedEnc, .encoded([0xFF, 0xD8, 0xFF]))
        XCTAssertEqual(NveImageSource.encoded([0xFF, 0xD8, 0xFF]).encode(), encBytes)
        let expectedHex = String(Xxh64.hash([0xFF, 0xD8, 0xFF]), radix: 16, uppercase: false)
        let paddedHex = String(repeating: "0", count: max(0, 16 - expectedHex.count)) + expectedHex
        XCTAssertEqual(decodedEnc?.cacheKey, "bytes:\(paddedHex):3")

        // Non-data URL helper rejects inline bytes and data: URIs.
        XCTAssertEqual(urlBytes.withUnsafeBytes { NveImageSource.decodeNonDataUrl($0) }, "a.b")
        XCTAssertNil(encBytes.withUnsafeBytes { NveImageSource.decodeNonDataUrl($0) })
        let dataBytes = NveImageSource.url("DATA:image/png;base64,AA==").encode()
        XCTAssertNil(dataBytes.withUnsafeBytes { NveImageSource.decodeNonDataUrl($0) })

        // Verify shared NveMediaFit enums coexist with NveHost.
        XCTAssertEqual(NveMediaFit.NveImageFit.cover.rawValue, 0)
        XCTAssertEqual(NveMediaFit.NveImageSampling.auto.rawValue, 0)
    }
}
