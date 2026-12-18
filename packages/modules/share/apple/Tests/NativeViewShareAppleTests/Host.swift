import CNvAbi
import NativeViewHost
import ShareHybridAbi
import XCTest
@testable import NativeViewShareApple

final class AppleShareHostTests: XCTestCase {
    private let surface = NvSurfaceToken(surface_id: 1, reload_gen: 1)

    func testServiceIdMatchesGeneratedConstants() {
        XCTAssertGreaterThanOrEqual(ShareDirectConstants.serviceId, 0x1000_0000)
    }

    func testHeadlessCanShareDoesNotCrash() throws {
        let host = AppleShareHost()
        let available = try host.canShare(surface: surface)
        XCTAssertFalse(available, "Headless swift test binary has no active GUI window")
    }

    func testValidationRejectsEmptyAndBlockedScheme() {
        let host = AppleShareHost()
        let emptyExp = expectation(description: "empty rejected")
        host.share(
            surface: surface,
            requestId: 1,
            payload: SharePayload(title: "Title only", text: nil, url: nil, filePaths: [], subject: nil)
        ) { result in
            if case .failure(.status(let code)) = result {
                XCTAssertEqual(code, ModStatus.invalidArg.rawValue)
            } else {
                XCTFail("Expected InvalidArg for empty share payload, got \(result)")
            }
            emptyExp.fulfill()
        }

        let badSchemeExp = expectation(description: "javascript scheme rejected")
        host.share(
            surface: surface,
            requestId: 2,
            payload: SharePayload(title: nil, text: nil, url: "javascript:alert(1)", filePaths: [], subject: nil)
        ) { result in
            if case .failure(.status(let code)) = result {
                XCTAssertEqual(code, ModStatus.invalidArg.rawValue)
            } else {
                XCTFail("Expected InvalidArg for javascript: URL, got \(result)")
            }
            badSchemeExp.fulfill()
        }

        let fileSchemeExp = expectation(description: "file scheme rejected in url")
        host.share(
            surface: surface,
            requestId: 3,
            payload: SharePayload(title: nil, text: nil, url: "file:///etc/passwd", filePaths: [], subject: nil)
        ) { result in
            if case .failure(.status(let code)) = result {
                XCTAssertEqual(code, ModStatus.invalidArg.rawValue)
            } else {
                XCTFail("Expected InvalidArg for file: URL, got \(result)")
            }
            fileSchemeExp.fulfill()
        }

        wait(for: [emptyExp, badSchemeExp, fileSchemeExp], timeout: 2.0)
    }

    func testValidPayloadInHeadlessReturnsUnsupportedCleanly() {
        let host = AppleShareHost()
        let exp = expectation(description: "headless share unsupported")
        host.share(
            surface: surface,
            requestId: 10,
            payload: SharePayload(
                title: "NativeView",
                text: "Check out NativeView",
                url: "https://nativeview.org",
                filePaths: [],
                subject: "NativeView"
            )
        ) { result in
            if case .failure(.status(let code)) = result {
                XCTAssertEqual(code, ModStatus.unsupported.rawValue)
            } else {
                XCTFail("Expected Unsupported in headless XCTest without window, got \(result)")
            }
            exp.fulfill()
        }
        wait(for: [exp], timeout: 2.0)
    }

    func testDirectRegistrationPublishesOpsTable() {
        let host = AppleShareHost()
        let reg = ShareHostRegistration(host)
        let ops = reg.opsPointer.pointee
        XCTAssertEqual(ops.interface_id, ShareDirectConstants.serviceId)
        XCTAssertEqual(ops.schema_hash, ShareDirectConstants.schemaHash)
    }
}
