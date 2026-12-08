import Foundation
import NativeViewHost
import ShowcaseKit
import XCTest

@MainActor
final class SecureStoreShowcaseTests: XCTestCase {
    func testUtf8AndBinaryRoundTripOverwriteAndDelete() {
        let controller = SecureStoreShowcaseController(initialMode: .inMemory)

        controller.readSecret()
        XCTAssertNil(controller.lastReadBytes)
        XCTAssertEqual(controller.formattedReadValue, "<not found>")

        controller.secretText = "s3cr3t-v1"
        controller.storeUtf8Secret()
        XCTAssertNil(controller.lastError)

        controller.readSecret()
        XCTAssertEqual(controller.lastReadBytes, Array("s3cr3t-v1".utf8))
        XCTAssertTrue(controller.formattedReadValue.contains("•"))

        controller.revealSecret = true
        XCTAssertEqual(controller.formattedReadValue, "s3cr3t-v1")

        // Binary payload with embedded 0x00 byte formats as hex when revealed.
        controller.storeBinarySample()
        controller.readSecret()
        XCTAssertEqual(controller.lastReadBytes, [0x00, 0x01, 0x7F, 0x80, 0xFE, 0xFF, 0x42])
        XCTAssertTrue(controller.formattedReadValue.hasPrefix("hex: 00 01 7F 80 FE FF 42"))

        // Delete removes entry and second delete reports absent cleanly.
        controller.deleteSecret()
        XCTAssertNil(controller.lastReadBytes)
        XCTAssertNil(controller.lastError)
        XCTAssertTrue(controller.statusMessage.contains("Deleted"))

        controller.deleteSecret()
        XCTAssertTrue(controller.statusMessage.contains("No entry existed"))
    }

    func testValidationProbesOnInMemoryAndAppleKeychainHost() {
        for mode in [DriverMode.inMemory, DriverMode.appleKeychain] {
            let controller = SecureStoreShowcaseController(initialMode: mode)

            controller.probeEmptyService()
            XCTAssertTrue(controller.lastError?.contains("invalidArg") == true, "mode=\(mode)")

            controller.probeEmptyAccount()
            XCTAssertTrue(controller.lastError?.contains("invalidArg") == true, "mode=\(mode)")

            controller.probeEmbeddedNulService()
            XCTAssertTrue(controller.lastError?.contains("invalidArg") == true, "mode=\(mode)")

            controller.probeEmbeddedNulAccount()
            XCTAssertTrue(controller.lastError?.contains("invalidArg") == true, "mode=\(mode)")
        }
    }
}
