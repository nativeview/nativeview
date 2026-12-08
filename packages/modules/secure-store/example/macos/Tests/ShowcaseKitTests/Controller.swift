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
            // Mutate editable service to an invalid value to verify account probes stay decoupled.
            controller.service = ""

            controller.probeEmptyService()
            XCTAssertTrue(controller.lastError?.contains("invalidArg") == true, "mode=\(mode)")
            XCTAssertTrue(controller.statusMessage.contains("Validation probe passed"), "mode=\(mode)")

            controller.probeEmptyAccount()
            XCTAssertTrue(controller.lastError?.contains("invalidArg") == true, "mode=\(mode)")
            XCTAssertTrue(controller.statusMessage.contains("Validation probe passed"), "mode=\(mode)")

            controller.probeEmbeddedNulService()
            XCTAssertTrue(controller.lastError?.contains("invalidArg") == true, "mode=\(mode)")
            XCTAssertTrue(controller.statusMessage.contains("Validation probe passed"), "mode=\(mode)")

            controller.probeEmbeddedNulAccount()
            XCTAssertTrue(controller.lastError?.contains("invalidArg") == true, "mode=\(mode)")
            XCTAssertTrue(controller.statusMessage.contains("Validation probe passed"), "mode=\(mode)")
        }
    }

    func testValidationProbeRejectsNonInvalidArgStatusAndModeSwitchClearsReadout() {
        final class FailingDriver: VaultDriver, @unchecked Sendable {
            func get(service: String, account: String) throws -> [UInt8]? {
                throw DirectError.status(ModStatus.permissionDenied.rawValue)
            }
            func set(service: String, account: String, secret: [UInt8]) throws {}
            func delete(service: String, account: String) throws -> Bool { false }
        }

        let controller = SecureStoreShowcaseController(
            initialMode: .inMemory,
            keychainDriver: FailingDriver(),
            memoryDriver: MemoryVaultDriver()
        )
        controller.storeUtf8Secret()
        controller.readSecret()
        XCTAssertNotNil(controller.lastReadBytes)

        // Switching mode clears stale lastReadBytes immediately.
        controller.mode = .appleKeychain
        XCTAssertNil(controller.lastReadBytes)
        XCTAssertEqual(controller.formattedReadValue, "<not found>")

        // A driver returning permissionDenied instead of invalidArg must fail the validation probe.
        controller.probeEmptyService()
        XCTAssertEqual(controller.statusMessage, "Operation failed")
        XCTAssertTrue(controller.lastError?.contains("unexpected error") == true)
    }
}
