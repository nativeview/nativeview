import CNvAbi
import Foundation
import NativeViewHost
@testable import NativeViewNotificationsApple
import NativeViewNotificationsAppleCore
import NotificationsHybridAbi
import NotificationsPolicy
import XCTest

private final class SwiftSinkCapture: @unchecked Sendable {
    let lock = NSLock()
    var clickedIds: [String] = []
    var clickedActions: [UInt32?] = []
    var clickedKinds: [NotificationEventKind] = []
    var dismissedIds: [String] = []
}

private final class SwiftDrainStressCtx: @unchecked Sendable {
    let entered = DispatchSemaphore(value: 0)
    let release = DispatchSemaphore(value: 0)
    let lock = NSLock()
    var freed = false
    var emits = 0
}

private final class SwiftReentrantCtx: @unchecked Sendable {
    unowned let host: AppleNotificationsHost
    let lock = NSLock()
    var calls = 0

    init(host: AppleNotificationsHost) {
        self.host = host
    }
}

final class AppleNotificationsHostTests: XCTestCase {
    private let surface = NvSurfaceToken(surface_id: 1, reload_gen: 1)

    private func assertInvalidArg(_ block: () throws -> Void) {
        XCTAssertThrowsError(try block()) { err in
            guard case DirectError.status(let code) = err else {
                XCTFail("Expected DirectError.status, got \(err)")
                return
            }
            XCTAssertEqual(code, ModStatus.invalidArg.rawValue)
        }
    }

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

        // Full contract.rs validation rejections before hitting the OS core.
        assertInvalidArg { try host.scheduleOrShow(surface: surface, request: NotificationRequest(id: "")) }
        assertInvalidArg {
            try host.scheduleOrShow(
                surface: surface,
                request: NotificationRequest(id: "has space", title: "Hello", body: "World")
            )
        }
        assertInvalidArg {
            try host.scheduleOrShow(
                surface: surface,
                request: NotificationRequest(id: "bidi\u{202E}id", title: "Hello", body: "World")
            )
        }
        assertInvalidArg {
            try host.scheduleOrShow(
                surface: surface,
                request: NotificationRequest(id: "ok", title: "   \u{200B}  ", body: "World")
            )
        }
        assertInvalidArg {
            try host.scheduleOrShow(
                surface: surface,
                request: NotificationRequest(
                    id: "ok",
                    title: String(repeating: "t", count: Int(NV_MAX_NOTIFICATION_TITLE_BYTES) + 1),
                    body: "World"
                )
            )
        }
        assertInvalidArg {
            try host.scheduleOrShow(
                surface: surface,
                request: NotificationRequest(
                    id: "ok",
                    title: "Hello",
                    body: String(repeating: "b", count: Int(NV_MAX_NOTIFICATION_BODY_BYTES) + 1)
                )
            )
        }
        assertInvalidArg {
            try host.scheduleOrShow(
                surface: surface,
                request: NotificationRequest(
                    id: "ok",
                    title: "Hello",
                    body: "World",
                    subtitle: String(repeating: "s", count: Int(NV_MAX_NOTIFICATION_SUBTITLE_BYTES) + 1)
                )
            )
        }
        assertInvalidArg {
            try host.scheduleOrShow(
                surface: surface,
                request: NotificationRequest(id: "ok", title: "Hello", body: "World", tag: "")
            )
        }
        assertInvalidArg {
            try host.scheduleOrShow(
                surface: surface,
                request: NotificationRequest(
                    id: "act-overflow",
                    title: "Hello",
                    body: "World",
                    actions: (0...Int(NV_MAX_NOTIFICATION_ACTIONS)).map {
                        NotificationAction(id: "a\($0)", label: "Btn")
                    }
                )
            )
        }
        assertInvalidArg {
            try host.scheduleOrShow(
                surface: surface,
                request: NotificationRequest(
                    id: "act-too-long",
                    title: "Hello",
                    body: "World",
                    actions: [NotificationAction(
                        id: "x",
                        label: String(repeating: "x", count: Int(NV_MAX_NOTIFICATION_ACTION_LABEL_BYTES) + 1)
                    )]
                )
            )
        }
        for badId in ["", "has space", String(repeating: "i", count: Int(NV_MAX_NOTIFICATION_ACTION_ID_BYTES) + 1)] {
            assertInvalidArg {
                try host.scheduleOrShow(
                    surface: surface,
                    request: NotificationRequest(
                        id: "act-bad-id",
                        title: "Hello",
                        body: "World",
                        actions: [NotificationAction(id: badId, label: "Open")]
                    )
                )
            }
        }
        assertInvalidArg {
            try host.scheduleOrShow(
                surface: surface,
                request: NotificationRequest(
                    id: "act-blank-label",
                    title: "Hello",
                    body: "World",
                    actions: [NotificationAction(id: "blank", label: "  \u{200B} ")]
                )
            )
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
            actions: [
                NotificationAction(id: "open", label: "Open", foreground: true),
                NotificationAction(id: "dismiss", label: "Dismiss", destructive: true),
            ]
        )
        XCTAssertThrowsError(try host.scheduleOrShow(surface: surface, request: validReq)) { err in
            guard case DirectError.status(let code) = err else {
                XCTFail("Expected DirectError.status, got \(err)")
                return
            }
            XCTAssertEqual(code, ModStatus.unsupported.rawValue)
        }

        // cancelNotification rejects invalid id and returns unsupported on unbundled process for valid id.
        assertInvalidArg { try host.cancelNotification(surface: surface, id: "") }
        assertInvalidArg { try host.cancelNotification(surface: surface, id: "bad id") }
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
        XCTAssertThrowsError(try host.cancelAllPackage(surface: surface)) { err in
            guard case DirectError.status(let code) = err else {
                XCTFail("Expected DirectError.status, got \(err)")
                return
            }
            XCTAssertEqual(code, ModStatus.unsupported.rawValue)
        }
    }

    func testSetEventSinkPushEmissionIngressFilteringAndDeinit() throws {
        let cap = SwiftSinkCapture()
        let capCtx = Unmanaged.passRetained(cap).toOpaque()
        defer { Unmanaged<SwiftSinkCapture>.fromOpaque(capCtx).release() }

        let emitFn: @convention(c) (
            UnsafeMutableRawPointer?, NvSurfaceToken, UInt32, UInt32, UInt32,
            UnsafePointer<UInt8>?, Int
        ) -> Int32 = { ctx, _, svc, evId, _, ptr, len in
            guard let ctx, svc == NotificationsDirectConstants.serviceId else {
                return ModStatus.invalidArg.rawValue
            }
            let c = Unmanaged<SwiftSinkCapture>.fromOpaque(ctx).takeUnretainedValue()
            let bytes = (ptr != nil && len > 0) ? Data(bytes: ptr!, count: len) : Data()
            c.lock.lock()
            defer { c.lock.unlock() }
            if evId == 1 {
                var reader = WireReader(Array(bytes))
                if let ev = try? NotificationsClickedEvent.decodeWire(from: &reader) {
                    c.clickedIds.append(ev.event.id)
                    c.clickedActions.append(ev.event.actionIndex)
                    c.clickedKinds.append(ev.event.kind)
                }
            } else if evId == 2 {
                c.dismissedIds.append(String(decoding: bytes, as: UTF8.self))
            }
            return ModStatus.ok.rawValue
        }

        do {
            let host = AppleNotificationsHost()
            host.setEventSink(NvDirectEventSink(sink_ctx: capCtx, emit_fn: emitFn))

            // Invalid OS event IDs are filtered on ingress (never queued or pushed).
            host.pushEventForTesting(kindRaw: NotificationEventKind.clicked.rawValue, id: "bad id", actionIndexRaw: 0)
            host.pushEventForTesting(kindRaw: NotificationEventKind.clicked.rawValue, id: "bidi\u{202E}bad", actionIndexRaw: 0)

            // Unknown kind raw values are dropped on ingress.
            host.pushEventForTesting(kindRaw: 0, id: "ev-unknown-kind", actionIndexRaw: 0)
            host.pushEventForTesting(kindRaw: 9, id: "ev-unknown-kind", actionIndexRaw: 0)

            // Valid click, reply & dismiss (dismiss clamps actionIndex to nil; out-of-range index clamps to nil).
            host.pushEventForTesting(kindRaw: NotificationEventKind.clicked.rawValue, id: "ev-click", actionIndexRaw: 1)
            host.pushEventForTesting(kindRaw: NotificationEventKind.replied.rawValue, id: "ev-reply", actionIndexRaw: 0)
            host.pushEventForTesting(
                kindRaw: NotificationEventKind.clicked.rawValue,
                id: "ev-click-oob",
                actionIndexRaw: UInt32(NV_MAX_NOTIFICATION_ACTIONS)
            )
            host.pushEventForTesting(
                kindRaw: NotificationEventKind.dismissed.rawValue, id: "ev-dismiss", actionIndexRaw: 2, foreground: true
            )

            let drained = try host.pollEvents(surface: surface)
            XCTAssertEqual(drained.map(\.id), ["ev-click", "ev-reply", "ev-click-oob", "ev-dismiss"])
            XCTAssertEqual(drained.map(\.kind), [.clicked, .replied, .clicked, .dismissed])
            XCTAssertEqual(drained.map(\.actionIndex), [1, 0, nil, nil])
            // Background action/reply keep `foreground = false`; the clamped index becomes a body
            // tap (always foreground); dismissals never are.
            XCTAssertEqual(drained.map(\.foreground), [false, false, true, false])
            XCTAssertTrue(drained.allSatisfy { !$0.isRemote && $0.data.isEmpty })
            XCTAssertTrue(try host.pollEvents(surface: surface).isEmpty)

            XCTAssertEqual(cap.clickedIds, ["ev-click", "ev-reply", "ev-click-oob"])
            XCTAssertEqual(cap.clickedActions, [1, 0, nil])
            XCTAssertEqual(cap.clickedKinds, [.clicked, .replied, .clicked])
            XCTAssertEqual(cap.dismissedIds, ["ev-dismiss"])
            // `host` goes out of scope here, exercising `deinit` sink teardown + native destroy.
        }
    }

    func testConcurrentSetEventSinkNullDrainsInFlightEmitAndReentrantClearDoesNotDeadlock() {
        let host = AppleNotificationsHost()

        // 1. Concurrent teardown drain barrier.
        let stress = SwiftDrainStressCtx()
        let stressCtx = Unmanaged.passRetained(stress).toOpaque()
        defer { Unmanaged<SwiftDrainStressCtx>.fromOpaque(stressCtx).release() }

        let blockingEmit: @convention(c) (
            UnsafeMutableRawPointer?, NvSurfaceToken, UInt32, UInt32, UInt32,
            UnsafePointer<UInt8>?, Int
        ) -> Int32 = { ctx, _, _, _, _, _, _ in
            guard let ctx else { return ModStatus.ok.rawValue }
            let st = Unmanaged<SwiftDrainStressCtx>.fromOpaque(ctx).takeUnretainedValue()
            st.entered.signal()
            st.release.wait()
            st.lock.lock()
            let wasFreed = st.freed
            st.emits += 1
            st.lock.unlock()
            XCTAssertFalse(wasFreed, "sink ctx freed while emit was still in flight!")
            return ModStatus.ok.rawValue
        }

        host.setEventSink(NvDirectEventSink(sink_ctx: stressCtx, emit_fn: blockingEmit))

        let emitterDone = expectation(description: "emitter done")
        DispatchQueue.global().async {
            host.pushEventForTesting(kindRaw: NotificationEventKind.clicked.rawValue, id: "drain-1", actionIndexRaw: 0)
            emitterDone.fulfill()
        }

        stress.entered.wait()

        let clearedFlag = SwiftDrainStressCtx()
        let clearerDone = expectation(description: "clearer done")
        DispatchQueue.global().async {
            host.setEventSink(NvDirectEventSink(sink_ctx: nil, emit_fn: nil))
            clearedFlag.lock.lock()
            clearedFlag.emits = 1
            clearedFlag.lock.unlock()
            clearerDone.fulfill()
        }

        Thread.sleep(forTimeInterval: 0.025)
        clearedFlag.lock.lock()
        let clearedTooEarly = clearedFlag.emits != 0
        clearedFlag.lock.unlock()
        XCTAssertFalse(clearedTooEarly, "setEventSink(null) must block until in-flight emit returns")

        stress.release.signal()
        wait(for: [clearerDone, emitterDone], timeout: 2.0)

        stress.lock.lock()
        stress.freed = true
        let emitCount = stress.emits
        stress.lock.unlock()
        XCTAssertEqual(emitCount, 1)

        // 2. Re-entrant setEventSink(null) from inside emit_fn does not self-deadlock.
        let rctx = SwiftReentrantCtx(host: host)
        let rptr = Unmanaged.passRetained(rctx).toOpaque()
        defer { Unmanaged<SwiftReentrantCtx>.fromOpaque(rptr).release() }

        let reentrantEmit: @convention(c) (
            UnsafeMutableRawPointer?, NvSurfaceToken, UInt32, UInt32, UInt32,
            UnsafePointer<UInt8>?, Int
        ) -> Int32 = { ctx, _, _, _, _, _, _ in
            guard let ctx else { return ModStatus.ok.rawValue }
            let st = Unmanaged<SwiftReentrantCtx>.fromOpaque(ctx).takeUnretainedValue()
            st.lock.lock()
            st.calls += 1
            st.lock.unlock()
            st.host.setEventSink(NvDirectEventSink(sink_ctx: nil, emit_fn: nil))
            return ModStatus.ok.rawValue
        }

        host.setEventSink(NvDirectEventSink(sink_ctx: rptr, emit_fn: reentrantEmit))
        host.pushEventForTesting(kindRaw: NotificationEventKind.dismissed.rawValue, id: "reentrant-1")
        host.pushEventForTesting(kindRaw: NotificationEventKind.dismissed.rawValue, id: "reentrant-2")
        XCTAssertEqual(rctx.calls, 1)
    }

    func testV2CapabilitiesAndUnbundledOperationsReportUnsupported() throws {
        let host = AppleNotificationsHost()
        let caps = try host.capabilities(surface: surface)
        XCTAssertTrue(caps.supportsScheduling)
        XCTAssertTrue(caps.supportsRepeatingSchedule)
        XCTAssertTrue(caps.supportsActionButtons)
        XCTAssertTrue(caps.supportsInlineReply)
        XCTAssertTrue(caps.supportsAttachments)
        XCTAssertTrue(caps.supportsAppBadge)
        // Unbundled (`swift test`): no app delegate can receive an APNs token, so remote push is
        // honestly reported as unavailable.
        XCTAssertFalse(caps.supportsRemotePush)
        XCTAssertFalse(caps.supportsSilentPush)
        XCTAssertTrue(caps.supportsForegroundPolicy)
        XCTAssertFalse(caps.supportsChannels)
        XCTAssertFalse(caps.supportsSandboxedPortal)
        XCTAssertEqual(caps.maxActions, 4)
        XCTAssertEqual(caps.maxAttachments, 4)
        XCTAssertEqual(caps.pushTransport, .none)
        #if os(macOS)
        XCTAssertEqual(caps.liveSurface, .userNotification)
        XCTAssertFalse(caps.supportsLivePromoted)
        XCTAssertFalse(caps.supportsLiveProgress)
        XCTAssertFalse(caps.supportsLiveTimer)
        #elseif os(iOS)
        XCTAssertEqual(caps.liveSurface, .activityKit)
        XCTAssertTrue(caps.supportsLiveProgress)
        XCTAssertTrue(caps.supportsLiveTimer)
        #endif

        // `swift test` runs unbundled: every OS-backed v2 operation is cleanly unsupported.
        assertStatus(.unsupported) { _ = try host.listPending(surface: surface) }
        assertStatus(.unsupported) { _ = try host.listDelivered(surface: surface) }
        assertStatus(.unsupported) { try host.setBadgeCount(surface: surface, count: 3) }
        assertStatus(.unsupported) { try host.setBadgeCount(surface: surface, count: nil) }
        assertStatus(.unsupported) {
            try host.setForegroundPresentation(surface: surface, policy: ForegroundPresentation(showBanner: true))
        }
        // Apple has no user-configurable channels.
        assertStatus(.unsupported) {
            try host.upsertChannel(surface: surface, channel: NotificationChannelSpec(id: "c", name: "C"))
        }
        assertStatus(.unsupported) { try host.deleteChannel(surface: surface, channelId: "c") }

        final class Box: @unchecked Sendable {
            var register: Result<PushRegistration, DirectError>?
            var unregister: Result<Void, DirectError>?
        }
        let box = Box()
        host.registerPush(surface: surface, requestId: 1, config: PushRegisterConfig(requestProvisional: true)) {
            box.register = $0
        }
        host.unregisterPush(surface: surface, requestId: 2) { box.unregister = $0 }
        guard case .failure(.status(let regCode)) = box.register,
              case .failure(.status(let unregCode)) = box.unregister else {
            XCTFail("unbundled push registration must complete synchronously with a failure")
            return
        }
        XCTAssertEqual(regCode, ModStatus.unsupported.rawValue)
        XCTAssertEqual(unregCode, ModStatus.unsupported.rawValue)
        XCTAssertTrue(try host.pollPushMessages(surface: surface).isEmpty)
    }

    func testV2RequestFieldsAreValidatedByTheSharedCore() {
        let host = AppleNotificationsHost()
        func request(
            trigger: NotificationTrigger? = nil,
            url: String? = nil,
            channelId: String? = nil,
            actions: [NotificationAction] = [],
            attachments: [NotificationAttachment] = [],
            data: [NotificationDataEntry] = []
        ) -> NotificationRequest {
            NotificationRequest(
                id: "v2", title: "Title", body: "Body", channelId: channelId, url: url, trigger: trigger,
                actions: actions, attachments: attachments, data: data
            )
        }
        let invalid: [NotificationRequest] = [
            request(trigger: NotificationTrigger(kind: .delaySeconds, valueI64: 0)),
            request(trigger: NotificationTrigger(kind: .delaySeconds, valueI64: 30, repeats: true)),
            request(trigger: NotificationTrigger(kind: .unixTimestampMs, valueI64: 1_000, repeats: true)),
            request(trigger: NotificationTrigger(kind: .calendarDaily, hour: 24)),
            request(trigger: NotificationTrigger(kind: .calendarDaily, minute: 60)),
            request(trigger: NotificationTrigger(kind: .calendarWeekly, hour: 9, weekday: 0)),
            request(trigger: NotificationTrigger(kind: .calendarWeekly, hour: 9, weekday: 8)),
            request(url: ""),
            request(url: "javascript:alert(1)"),
            request(url: "DATA:text/html,x"),
            request(url: "myapp://open\u{202E}x"),
            request(channelId: "has space"),
            request(actions: [NotificationAction(id: "dup", label: "A"), NotificationAction(id: "dup", label: "B")]),
            request(actions: [NotificationAction(id: "b", label: "Btn", inputPlaceholder: "type")]),
            request(actions: [NotificationAction(id: "b", label: "Btn", submitLabel: "Send")]),
            request(attachments: [NotificationAttachment(uri: "http://insecure.example/a.png")]),
            request(attachments: [NotificationAttachment(uri: "ftp://x/a.png")]),
            request(attachments: [NotificationAttachment(uri: "file:///tmp/a.png", mimeType: "")]),
            request(attachments: (0...4).map { NotificationAttachment(uri: "file:///tmp/\($0).png") }),
            request(data: [NotificationDataEntry(key: "bad key", value: "v")]),
            request(data: [NotificationDataEntry(key: "k", value: "nul\u{0}")]),
            request(data: (0...16).map { NotificationDataEntry(key: "k\($0)", value: "v") }),
        ]
        for (i, req) in invalid.enumerated() {
            XCTAssertThrowsError(try host.scheduleOrShow(surface: surface, request: req), "case \(i)") { err in
                XCTAssertEqual(err as? DirectError, .status(ModStatus.invalidArg.rawValue), "case \(i)")
            }
        }

        // A fully populated valid v2 request passes validation and reaches the (unbundled) OS check.
        let valid = request(
            trigger: NotificationTrigger(kind: .calendarWeekly, hour: 9, minute: 30, weekday: 7, repeats: true),
            url: "myapp://inbox/42",
            channelId: "messages",
            actions: [
                NotificationAction(
                    id: "reply", label: "Reply", kind: .textInput, inputPlaceholder: "Message", submitLabel: "Send"
                ),
                NotificationAction(id: "archive", label: "Archive", destructive: true),
            ],
            attachments: [NotificationAttachment(uri: "file:///tmp/photo.png", kind: .image, mimeType: "image/png")],
            data: [NotificationDataEntry(key: "thread", value: "42")]
        )
        assertStatus(.unsupported) { try host.scheduleOrShow(surface: surface, request: valid) }
    }

    func testDuplicateRequestIdCancelsSupersededToken() {
        let host = AppleNotificationsHost()
        final class Counter: @unchecked Sendable {
            let lock = NSLock()
            var firstCalled = false
            var secondCalled = false
        }
        let counter = Counter()
        let ctx1 = host.registerPermissionForTesting(requestId: 77) { _ in
            counter.lock.lock()
            counter.firstCalled = true
            counter.lock.unlock()
        }
        let ctx2 = host.registerPermissionForTesting(requestId: 77) { _ in
            counter.lock.lock()
            counter.secondCalled = true
            counter.lock.unlock()
        }
        XCTAssertNotNil(ctx1)
        XCTAssertNotNil(ctx2)

        AppleNotificationsHost.completePermissionForTesting(
            ctx: ctx1, status: NV_NOTIFICATIONS_APPLE_OK, permRaw: NotificationPermission.granted.rawValue)
        AppleNotificationsHost.completePermissionForTesting(
            ctx: ctx2, status: NV_NOTIFICATIONS_APPLE_OK, permRaw: NotificationPermission.granted.rawValue)

        XCTAssertFalse(counter.firstCalled, "superseded duplicate requestId must be cancelled")
        XCTAssertTrue(counter.secondCalled)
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

        var caps = NvHybridNotificationsCapabilities()
        XCTAssertEqual(ops.capabilities!(ops.host_ctx, surface, &caps), ModStatus.ok.rawValue)
        XCTAssertEqual(try NotificationsCapabilities.fromAbi(caps).maxActions, UInt8(NV_MAX_NOTIFICATION_ACTIONS))
    }
}
