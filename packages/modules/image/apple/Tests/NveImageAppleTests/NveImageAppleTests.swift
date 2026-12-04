import NveHost
import NveImageApple
import NveMediaFit
import XCTest

final class NveImageAppleTests: XCTestCase {
    func testTableMetadataAndResourceWireCodecRoundTrip() {
        XCTAssertEqual(NveImageTables.Image.words, 7)
        XCTAssertEqual(NveImageTables.Image.key, Key64.of("nve.image"))
        XCTAssertEqual(NveImageSource.kind, Key64.of("nve.res.image_src"))

        // Tag 0 URL with valid zero padding.
        let urlBytes: [UInt8] = [0, 0, 0, 0, 3, 0, 0, 0, 0x61, 0x2E, 0x62, 0]
        XCTAssertEqual(NveImageSource(resourceBytes: urlBytes), .url("a.b"))

        // Non-zero pad byte and legacy 5-byte header rejected.
        XCTAssertNil(NveImageSource(resourceBytes: [0, 0, 0, 0, 3, 0, 0, 0, 0x61, 0x2E, 0x62, 1]))
        XCTAssertNil(NveImageSource(resourceBytes: [0, 3, 0, 0, 0, 0x61, 0x2E, 0x62]))

        // Tag 1 encoded bytes round-trip.
        let encBytes: [UInt8] = [1, 0, 0, 0, 3, 0, 0, 0, 0xFF, 0xD8, 0xFF, 0]
        XCTAssertEqual(NveImageSource(resourceBytes: encBytes), .encoded([0xFF, 0xD8, 0xFF]))

        // Non-data URL helper rejects inline bytes and data: URIs.
        XCTAssertEqual(urlBytes.withUnsafeBytes { NveImageSource.decodeNonDataUrl($0) }, "a.b")
        XCTAssertNil(encBytes.withUnsafeBytes { NveImageSource.decodeNonDataUrl($0) })
        let dataUri = Array("DATA:image/png;base64,AA==".utf8)
        let pad = (4 - (dataUri.count & 3)) & 3
        let dataBytes: [UInt8] = [0, 0, 0, 0, UInt8(dataUri.count), 0, 0, 0] + dataUri + Array(repeating: 0, count: pad)
        XCTAssertNil(dataBytes.withUnsafeBytes { NveImageSource.decodeNonDataUrl($0) })

        // Verify shared NveMediaFit enums coexist with NveHost.
        XCTAssertEqual(NveMediaFit.NveImageFit.cover.rawValue, 0)
        XCTAssertEqual(NveMediaFit.NveImageSampling.auto.rawValue, 0)
    }
}
