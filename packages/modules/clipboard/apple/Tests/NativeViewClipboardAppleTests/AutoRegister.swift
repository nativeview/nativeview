import NativeViewClipboardApple
import NativeViewHost
import XCTest

final class ClipboardAutoRegisterTests: XCTestCase {
    func testZeroArgClipboardClientWorksWithOnlyPackageImported() throws {
        // Fresh app: no NvServiceRegistry.shared.registerProvider(...) or transport setup.
        NvServiceRegistry.shared.restoreDefaults()
        let client = ClipboardClient()
        let previous = try? client.readText()
        defer {
            if let previous {
                try? client.writeText(previous)
            } else {
                try? client.clear()
            }
        }

        let probe = "nv-swift-autoregister-\(UUID().uuidString)"
        try client.writeText(probe)
        XCTAssertTrue(try client.hasText())
        XCTAssertEqual(try client.readText(), probe)

        // When nothing is registered, return Unsupported (-2) with an actionable package message.
        NvServiceRegistry.shared.clear()
        defer { NvServiceRegistry.shared.restoreDefaults() }
        let unconfigured = ClipboardClient()
        XCTAssertThrowsError(try unconfigured.hasText()) { error in
            guard let direct = error as? DirectError else {
                XCTFail("Expected DirectError, got \(error)")
                return
            }
            XCTAssertEqual(direct.statusCode, ModStatus.unsupported.rawValue)
            XCTAssertTrue(
                direct.localizedDescription.contains("NativeViewClipboardApple"),
                "Expected actionable package message, got: \(direct.localizedDescription)"
            )
        }
    }
}
