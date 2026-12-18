import CNvAbi
import Foundation
import NativeViewHost
import NativeViewWebAuthApple
import WebAuthHybridAbi
import XCTest
import os

final class ContractTests: XCTestCase {
    private let surface = NvSurfaceToken(surface_id: 1, reload_gen: 1)

    func testServiceIdMatchesSpec() {
        XCTAssertGreaterThanOrEqual(WebAuthDirectConstants.serviceId, 0x1000_0000)
    }

    func testCanAuthenticateAndIdleCancel() throws {
        let host = AppleWebAuthHost()
        XCTAssertTrue(try host.canAuthenticate(surface: surface))
        try host.cancelSession(surface: surface)
    }

    func testRejectsUnsafeUrlsAndSchemes() {
        let host = AppleWebAuthHost()
        let invalidCases: [(String, String)] = [
            ("javascript:alert(1)", "nvauth"),
            ("file:///etc/passwd", "nvauth"),
            ("http://example.com/oauth", "nvauth"),
            ("https://idp.example.com/oauth", "javascript"),
            ("https://idp.example.com/oauth", "1invalid"),
        ]
        for (url, scheme) in invalidCases {
            let exp = expectation(description: "reject \(url) \(scheme)")
            host.authenticate(
                surface: surface,
                requestId: 100,
                request: WebAuthRequest(url: url, callbackScheme: scheme, ephemeralSession: false)
            ) { result in
                if case .failure(.status(let code)) = result {
                    XCTAssertEqual(code, ModStatus.invalidArg.rawValue)
                } else {
                    XCTFail("Expected invalidArg for (\(url), \(scheme)), got \(result)")
                }
                exp.fulfill()
            }
            wait(for: [exp], timeout: 2.0)
        }
    }

    func testPreCancelledRequestIsSuppressed() {
        let host = AppleWebAuthHost()
        host.cancel(surface: surface, requestId: 777)
        let called = OSAllocatedUnfairLock(initialState: false)
        host.authenticate(
            surface: surface,
            requestId: 777,
            request: WebAuthRequest(
                url: "https://idp.example.com/authorize",
                callbackScheme: "nvauth",
                ephemeralSession: true
            )
        ) { _ in
            called.withLock { $0 = true }
        }
        XCTAssertFalse(called.withLock { $0 })
    }
}
