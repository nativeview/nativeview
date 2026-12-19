import NativeViewHost
import NativeViewSystemEnvApple
import XCTest

final class SystemEnvAutoRegisterTests: XCTestCase {
    func testZeroArgSystemEnvClientMethodsEventsAndUnconfiguredError() async throws {
        // Fresh app: no manual provider or event-hub registration.
        NvServiceRegistry.shared.restoreDefaults()
        let client = SystemEnvClient()

        let theme = try client.getTheme()
        let locale = try client.getLocale()
        XCTAssertGreaterThanOrEqual(theme.scaleFactorX100, 50)
        XCTAssertFalse(locale.tag.isEmpty)

        var receivedTheme: SystemEnvThemeChangedEvent?
        for try await ev in client.themeChanged {
            receivedTheme = ev
            break
        }
        XCTAssertNotNil(receivedTheme)
        XCTAssertGreaterThanOrEqual(receivedTheme?.snapshot.scaleFactorX100 ?? 0, 50)

        // When nothing is registered, both methods and event streams fail with Unsupported (-2).
        NvServiceRegistry.shared.clear()
        defer { NvServiceRegistry.shared.restoreDefaults() }
        let unconfigured = SystemEnvClient()

        XCTAssertThrowsError(try unconfigured.getTheme()) { error in
            guard let direct = error as? DirectError else {
                XCTFail("Expected DirectError, got \(error)")
                return
            }
            XCTAssertEqual(direct.statusCode, ModStatus.unsupported.rawValue)
            XCTAssertTrue(direct.localizedDescription.contains("NativeViewSystemEnvApple"))
        }

        do {
            for try await _ in unconfigured.themeChanged {
                XCTFail("Unconfigured event stream must throw, never yield")
            }
            XCTFail("Unconfigured event stream must throw, never silently end")
        } catch let direct as DirectError {
            XCTAssertEqual(direct.statusCode, ModStatus.unsupported.rawValue)
            XCTAssertTrue(direct.localizedDescription.contains("NativeViewSystemEnvApple"))
        }
    }
}
