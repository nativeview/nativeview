import CNvAbi
import Foundation
import NativeViewHost
import NativeViewNotificationsApple
import NotificationsHybridAbi
import NotificationsPolicy
import XCTest

final class AppleNotificationsHostTests: XCTestCase {
    private let surface = NvSurfaceToken(surface_id: 1, reload_gen: 1)

    func testUnbundledProcessSafelyReportsNotDeterminedAndUnsupported() throws {
        // `swift test` runs inside an unbundled `xctest` executable — `UNUserNotificationCenter`
        // must never be touched or throw `NSInternalInconsistencyException`.
        XCTAssertFalse(AppleNotificationsHost.isBundled)

        let host = AppleNotificationsHost()
        XCTAssertEqual(try host.checkPermission(surface: surface), .notDetermined)
        XCTAssertTrue(try host.pollEvents(surface: surface).isEmpty)

        // requestPermission completes cleanly with ModStatus.unsupported on unbundled hosts.
        final class PermBox: @unchecked Sendable {
            var result: Result<NotificationPermission, DirectError>?
        }
        let box = PermBox()
        let exp = expectation(description: "requestPermission unbundled")
        host.requestPermission(surface: surface, requestId: 1) { res in
            box.result = res
            exp.fulfill()
        }
        wait(for: [exp], timeout: 2.0)
        if case .failure(.status(let code)) = box.result {
            XCTAssertEqual(code, ModStatus.unsupported.rawValue)
        } else {
            XCTFail("Expected unsupported status, got \(String(describing: box.result))")
        }

        // Pre-cancelled requestId is suppressed cleanly without invoking completion.
        final class FlagBox: @unchecked Sendable { var called = false }
        let flag = FlagBox()
        host.cancel(surface: surface, requestId: 42)
        host.requestPermission(surface: surface, requestId: 42) { _ in
            flag.called = true
        }
        XCTAssertFalse(flag.called)

        // scheduleOrShow rejects invalid empty id / too-many actions before hitting the OS core.
        XCTAssertThrowsError(try host.scheduleOrShow(surface: surface, request: NotificationRequest(id: ""))) { err in
            guard case DirectError.status(let code) = err else {
                XCTFail("Expected DirectError.status, got \(err)")
                return
            }
            XCTAssertEqual(code, ModStatus.invalidArg.rawValue)
        }

        let tooManyActions = NotificationRequest(
            id: "act-overflow",
            title: "Hello",
            body: "World",
            actionLabels: Array(repeating: "Btn", count: Int(NV_MAX_NOTIFICATION_ACTION_LABELS) + 1)
        )
        XCTAssertThrowsError(try host.scheduleOrShow(surface: surface, request: tooManyActions)) { err in
            guard case DirectError.status(let code) = err else {
                XCTFail("Expected DirectError.status, got \(err)")
                return
            }
            XCTAssertEqual(code, ModStatus.invalidArg.rawValue)
        }

        // Valid request on unbundled CLI process returns unsupported cleanly.
        let validReq = NotificationRequest(
            id: "notif-1",
            title: "Build Finished",
            body: "All checks passed",
            subtitle: "CI",
            tag: "build",
            urgency: .normal,
            silent: false,
            actionLabels: ["Open", "Dismiss"]
        )
        XCTAssertThrowsError(try host.scheduleOrShow(surface: surface, request: validReq)) { err in
            guard case DirectError.status(let code) = err else {
                XCTFail("Expected DirectError.status, got \(err)")
                return
            }
            XCTAssertEqual(code, ModStatus.unsupported.rawValue)
        }

        // cancelNotification rejects empty id and returns unsupported on unbundled process for valid id.
        XCTAssertThrowsError(try host.cancelNotification(surface: surface, id: "")) { err in
            guard case DirectError.status(let code) = err else {
                XCTFail("Expected DirectError.status, got \(err)")
                return
            }
            XCTAssertEqual(code, ModStatus.invalidArg.rawValue)
        }
        XCTAssertThrowsError(try host.cancelNotification(surface: surface, id: "notif-1")) { err in
            guard case DirectError.status(let code) = err else {
                XCTFail("Expected DirectError.status, got \(err)")
                return
            }
            XCTAssertEqual(code, ModStatus.unsupported.rawValue)
        }
        XCTAssertThrowsError(try host.cancelAll(surface: surface)) { err in
            guard case DirectError.status(let code) = err else {
                XCTFail("Expected DirectError.status, got \(err)")
                return
            }
            XCTAssertEqual(code, ModStatus.unsupported.rawValue)
        }
    }

    func testDirectRegistrationOpsTable() throws {
        let host = AppleNotificationsHost()
        let reg = NotificationsHostRegistration(host)
        let ops = reg.opsPointer.pointee
        XCTAssertEqual(ops.interface_id, NotificationsDirectConstants.serviceId)
        XCTAssertEqual(ops.schema_hash, NotificationsDirectConstants.schemaHash)

        var permRaw: UInt8 = 99
        let rc = ops.check_permission!(ops.host_ctx, surface, &permRaw)
        XCTAssertEqual(rc, ModStatus.ok.rawValue)
        XCTAssertEqual(permRaw, NotificationPermission.notDetermined.rawValue)

        let cancelRc = ops.cancel_all!(ops.host_ctx, surface)
        XCTAssertEqual(cancelRc, ModStatus.unsupported.rawValue)
    }
}
