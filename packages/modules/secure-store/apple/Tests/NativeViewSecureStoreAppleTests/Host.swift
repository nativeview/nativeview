import CNvAbi
import Foundation
import NativeViewHost
import NativeViewSecureStoreApple
import XCTest

final class AppleSecureStoreHostTests: XCTestCase {
    private let surface = NvSurfaceToken(surface_id: 1, reload_gen: 1)

    func testRejectsEmptyAndNulKeys() {
        let host = AppleSecureStoreHost()
        XCTAssertNoThrow(try AppleSecureStoreHost.validateKey(service: "svc", account: "acct"))
        for (svc, acct) in [("", "acct"), ("svc", ""), ("s\0vc", "acct"), ("svc", "a\0ct")] {
            XCTAssertThrowsError(try AppleSecureStoreHost.validateKey(service: svc, account: acct)) { err in
                guard case DirectError.status(let code) = err else {
                    XCTFail("unexpected error: \(err)")
                    return
                }
                XCTAssertEqual(code, ModStatus.invalidArg.rawValue)
            }
            XCTAssertThrowsError(try host.get(surface: surface, service: svc, account: acct)) { err in
                guard case DirectError.status(let code) = err else {
                    XCTFail("unexpected error: \(err)")
                    return
                }
                XCTAssertEqual(code, ModStatus.invalidArg.rawValue)
            }
            XCTAssertThrowsError(try host.set(surface: surface, service: svc, account: acct, secret: [1, 2])) { err in
                guard case DirectError.status(let code) = err else {
                    XCTFail("unexpected error: \(err)")
                    return
                }
                XCTAssertEqual(code, ModStatus.invalidArg.rawValue)
            }
            XCTAssertThrowsError(try host.delete(surface: surface, service: svc, account: acct)) { err in
                guard case DirectError.status(let code) = err else {
                    XCTFail("unexpected error: \(err)")
                    return
                }
                XCTAssertEqual(code, ModStatus.invalidArg.rawValue)
            }
        }
    }

    func testKeychainRoundTripAndUpdate() {
        let host = AppleSecureStoreHost()
        let svc = "io.github.nativeview.swift.secure_store.test.\(ProcessInfo.processInfo.processIdentifier)"
        let acct = "probe"
        defer { _ = try? host.delete(surface: surface, service: svc, account: acct) }

        do {
            _ = try host.delete(surface: surface, service: svc, account: acct)
            XCTAssertNil(try host.get(surface: surface, service: svc, account: acct))

            let v1: [UInt8] = [0x00, 0x01, 0xFF, 0x42, 0x7A]
            try host.set(surface: surface, service: svc, account: acct, secret: v1)
            XCTAssertEqual(try host.get(surface: surface, service: svc, account: acct), v1)

            let v2: [UInt8] = Array("updated-secret-payload".utf8)
            try host.set(surface: surface, service: svc, account: acct, secret: v2)
            XCTAssertEqual(try host.get(surface: surface, service: svc, account: acct), v2)

            XCTAssertTrue(try host.delete(surface: surface, service: svc, account: acct))
            XCTAssertFalse(try host.delete(surface: surface, service: svc, account: acct))
            XCTAssertNil(try host.get(surface: surface, service: svc, account: acct))
        } catch DirectError.status(let code) where
            code == ModStatus.permissionDenied.rawValue || code == ModStatus.ioError.rawValue {
            // Headless locked CI keychains may refuse Keychain writes; validation above still ran.
        } catch {
            XCTFail("unexpected Keychain error: \(error)")
        }
    }
}
