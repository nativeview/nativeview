import CNvAbi
import Foundation
import NativeViewHost
@testable import NativeViewNotificationsApple
import NativeViewNotificationsAppleCore
import NotificationsHybridAbi
import NotificationsPolicy
import XCTest

@_silgen_name("nvn_stage_file_for_testing")
private func stageFileForTesting(
    _ uri: UnsafePointer<CChar>, _ kind: UInt8, _ outPath: UnsafeMutablePointer<CChar>?, _ outCap: Int
) -> Int32

/// Sink whose `emit_fn` runs an arbitrary closure (re-entrancy and teardown scenarios).
private final class ClosureSink: @unchecked Sendable {
    let lock = NSLock()
    var onEmit: (@Sendable () -> Void)?
    var calls = 0

    /// Attaches to `host` first (the retained APNs token of earlier pushes may replay on attach),
    /// then resets the count and arms `onEmit`.
    func attach(to host: AppleNotificationsHost?, _ body: (@Sendable () -> Void)?) {
        host?.setEventSink(sink)
        lock.withLock {
            calls = 0
            onEmit = body
        }
    }

    var sink: NvDirectEventSink {
        let emit: @convention(c) (
            UnsafeMutableRawPointer?, NvSurfaceToken, UInt32, UInt32, UInt32, UnsafePointer<UInt8>?, Int
        ) -> Int32 = { ctx, _, _, _, _, _, _ in
            guard let ctx else { return ModStatus.ok.rawValue }
            let me = Unmanaged<ClosureSink>.fromOpaque(ctx).takeUnretainedValue()
            let body: (@Sendable () -> Void)? = me.lock.withLock {
                me.calls += 1
                return me.onEmit
            }
            body?()
            return ModStatus.ok.rawValue
        }
        return NvDirectEventSink(sink_ctx: Unmanaged.passUnretained(self).toOpaque(), emit_fn: emit)
    }
}

private final class HostBox: @unchecked Sendable {
    let lock = NSLock()
    var host: AppleNotificationsHost?
}

private var clear: NvDirectEventSink { NvDirectEventSink(sink_ctx: nil, emit_fn: nil) }

private func silentPush(_ id: String) {
    NvApplePushDelegateBridge.didReceiveRemoteNotification(["aps": ["content-available": 1], "nv_id": id])
}

final class AppleNotificationsRegressionTests: XCTestCase {
    func testHostDestroyedInsideItsOwnCoreCallbackIsFreedSafely() throws {
        // The last reference is dropped from inside the host's own push callback: `deinit` runs
        // `nv_notifications_apple_destroy` while the core is still inside that host's frame.
        let sinkOwner = ClosureSink()
        let box = HostBox()
        box.host = AppleNotificationsHost()
        sinkOwner.attach(to: box.host) { box.lock.withLock { box.host = nil } }
        silentPush("self-destroy")
        XCTAssertNil(box.host)
        XCTAssertEqual(sinkOwner.lock.withLock { sinkOwner.calls }, 1)

        // The core keeps working for later hosts, and the destroyed one receives nothing more.
        let next = AppleNotificationsHost()
        silentPush("after-destroy")
        XCTAssertEqual(try next.pollPushMessages(surface: testSurface).map(\.id), ["after-destroy"])
        XCTAssertEqual(sinkOwner.lock.withLock { sinkOwner.calls }, 1)
    }

    func testDestroyingAHostFromANestedSiblingCallbackDoesNotDeadlock() throws {
        // host1's callback re-enters the core (nested fan-out); host2's nested callback then destroys
        // host1, whose outer frame is still on this thread. A single "active host" slot would
        // count zero own frames for host1 and wait forever.
        let box1 = HostBox()
        box1.host = AppleNotificationsHost()
        let host2 = AppleNotificationsHost()
        let sink1 = ClosureSink()
        let sink2 = ClosureSink()
        sink1.attach(to: box1.host) { [sink1] in
            if sink1.lock.withLock({ sink1.calls }) == 1 { silentPush("nested") }
        }
        sink2.attach(to: host2) { [sink2] in
            if sink2.lock.withLock({ sink2.calls }) == 2 { box1.lock.withLock { box1.host = nil } }
        }

        let done = expectation(description: "no deadlock")
        DispatchQueue.global().async {
            silentPush("outer")
            done.fulfill()
        }
        wait(for: [done], timeout: 5)
        XCTAssertNil(box1.host)
        XCTAssertEqual(try host2.pollPushMessages(surface: testSurface).map(\.id).sorted(), ["nested", "outer"])
        host2.setEventSink(clear)
    }

    func testConcurrentSecondClearWaitsForEmitStartedUnderFirstSink() {
        let host = AppleNotificationsHost()
        let entered = DispatchSemaphore(value: 0)
        let release = DispatchSemaphore(value: 0)
        let sink = ClosureSink()
        sink.attach(to: host) {
            entered.signal()
            release.wait()
        }
        DispatchQueue.global().async { host.pushEventForTesting(kindRaw: NotificationEventKind.clicked.rawValue, id: "slow") }
        entered.wait()

        final class Flags: @unchecked Sendable {
            let lock = NSLock()
            var firstDone = false
            var secondDone = false
        }
        let flags = Flags()
        let both = expectation(description: "both clears return")
        both.expectedFulfillmentCount = 2
        DispatchQueue.global().async {
            host.setEventSink(clear)
            flags.lock.withLock { flags.firstDone = true }
            both.fulfill()
        }
        Thread.sleep(forTimeInterval: 0.05)
        DispatchQueue.global().async {
            // The sink is already cleared; this call must still wait for the in-flight emit.
            host.setEventSink(clear)
            flags.lock.withLock { flags.secondDone = true }
            both.fulfill()
        }
        Thread.sleep(forTimeInterval: 0.1)
        XCTAssertFalse(flags.lock.withLock { flags.firstDone || flags.secondDone })
        release.signal()
        wait(for: [both], timeout: 5)
    }

    func testCrossInstanceReentrantClearDoesNotDeadlock() {
        // host1 emit -> host2 emit -> host1.setEventSink(nil) on the same thread.
        let host1 = AppleNotificationsHost()
        let host2 = AppleNotificationsHost()
        let sink1 = ClosureSink()
        let sink2 = ClosureSink()
        sink2.attach(to: host2) { host1.setEventSink(clear) }
        sink1.attach(to: host1) { host2.pushEventForTesting(kindRaw: NotificationEventKind.clicked.rawValue, id: "inner") }
        let done = expectation(description: "returns")
        DispatchQueue.global().async {
            host1.pushEventForTesting(kindRaw: NotificationEventKind.clicked.rawValue, id: "outer")
            done.fulfill()
        }
        wait(for: [done], timeout: 5)
        XCTAssertEqual(sink2.lock.withLock { sink2.calls }, 1)
        host2.setEventSink(clear)
    }

    func testUnregisteredTokenIsNotReplayedToALaterSink() throws {
        let host = AppleNotificationsHost()
        NvApplePushDelegateBridge.didRegisterForRemoteNotifications(deviceToken: Data((0..<32).map { _ in UInt8.random(in: 0...255) }))
        XCTAssertNotNil(try host.currentPushRegistration(surface: testSurface))
        host.clearPushRegistrationForTesting()
        let capture = SinkCapture()
        host.setEventSink(makeSink(capture))
        XCTAssertTrue(capture.snapshot { $0.tokens.isEmpty }, "a stale token must not be replayed")
        XCTAssertNil(try host.currentPushRegistration(surface: testSurface))
        host.setEventSink(clear)
    }

    func testHostilePushPayloadsAreBoundedAndNeverRaise() throws {
        let host = AppleNotificationsHost()
        let longTitle = String(repeating: "é", count: Int(NV_MAX_NOTIFICATION_TITLE_BYTES))
        let payload: NSDictionary = [
            NSNumber(value: 1): "numeric key",
            "aps": ["content-available": 1, "alert": ["title": longTitle, "body": "a\u{0}b"]],
            "nv_id": "hostile",
            "k": "v",
        ]
        XCTAssertTrue(NvApplePushDelegateBridge.didReceiveRemoteNotification(payload as! [AnyHashable: Any]))
        let msg = try XCTUnwrap(host.pollPushMessages(surface: testSurface).first)
        XCTAssertEqual(msg.data, [NotificationDataEntry(key: "k", value: "v")])
        XCTAssertLessThanOrEqual(msg.title?.utf8.count ?? 0, Int(NV_MAX_NOTIFICATION_TITLE_BYTES))
        XCTAssertEqual(msg.body, "ab")
    }

    func testPushConfigAndChannelValidationPrecedesUnsupported() {
        let host = AppleNotificationsHost()
        final class Box: @unchecked Sendable { var result: Result<PushRegistration, DirectError>? }
        let bad = Box()
        host.registerPush(surface: testSurface, requestId: 9, config: PushRegisterConfig(vapidPublicKey: "")) {
            bad.result = $0
        }
        guard case .failure(.status(let code)) = bad.result else { return XCTFail("expected failure") }
        XCTAssertEqual(code, ModStatus.invalidArg.rawValue)

        assertStatus(.invalidArg) {
            try host.upsertChannel(surface: testSurface, channel: NotificationChannelSpec(id: "bad id", name: "N"))
        }
        assertStatus(.invalidArg) {
            try host.upsertChannel(surface: testSurface, channel: NotificationChannelSpec(id: "c", name: " \u{200B}"))
        }
        assertStatus(.invalidArg) { try host.deleteChannel(surface: testSurface, channelId: "") }
        assertStatus(.unsupported) {
            try host.upsertChannel(surface: testSurface, channel: NotificationChannelSpec(id: "c", name: "Chat"))
        }
    }

    func testLocalAttachmentStagingIsBoundedAndNeverFollowsLinks() throws {
        let fm = FileManager.default
        let dir = fm.temporaryDirectory.appendingPathComponent("nv stage \(UUID().uuidString)")
        try fm.createDirectory(at: dir, withIntermediateDirectories: true)
        defer { try? fm.removeItem(at: dir) }
        let png: [UInt8] = [
            0x89, 0x50, 0x4E, 0x47, 0x0D, 0x0A, 0x1A, 0x0A, 0x00, 0x00, 0x00, 0x0D, 0x49, 0x48, 0x44, 0x52,
            0x00, 0x00, 0x00, 0x01, 0x00, 0x00, 0x00, 0x01, 0x08, 0x06, 0x00, 0x00, 0x00, 0x1F, 0x15, 0xC4,
            0x89, 0x00, 0x00, 0x00, 0x0D, 0x49, 0x44, 0x41, 0x54, 0x78, 0x9C, 0x63, 0xF8, 0xCF, 0xC0, 0xF0,
            0x1F, 0x00, 0x05, 0x00, 0x01, 0xFF, 0x89, 0x99, 0x3D, 0x1D, 0x00, 0x00, 0x00, 0x00, 0x49, 0x45,
            0x4E, 0x44, 0xAE, 0x42, 0x60, 0x82,
        ]
        let image = dir.appendingPathComponent("photo one.png")
        try Data(png).write(to: image)
        try fm.createSymbolicLink(at: dir.appendingPathComponent("link.png"), withDestinationURL: image)
        let big = dir.appendingPathComponent("big.m4a")
        fm.createFile(atPath: big.path, contents: nil)
        try FileHandle(forWritingTo: big).truncate(atOffset: 6 * 1024 * 1024)

        func stage(_ uri: String, kind: UInt8 = 0) -> (Int32, String?) {
            var out = [CChar](repeating: 0, count: 1024)
            let rc = uri.withCString { stageFileForTesting($0, kind, &out, out.count) }
            let bytes = out.prefix { $0 != 0 }.map { UInt8(bitPattern: $0) }
            return (rc, rc == NV_NOTIFICATIONS_APPLE_OK ? String(decoding: bytes, as: UTF8.self) : nil)
        }
        // Literal spaces and percent-escapes both resolve; the caller's file stays in place.
        for uri in ["file://\(image.path)", image.absoluteString, "file://localhost\(image.path)"] {
            let (rc, staged) = stage(uri)
            XCTAssertEqual(rc, NV_NOTIFICATIONS_APPLE_OK, uri)
            XCTAssertEqual(staged.flatMap { fm.contents(atPath: $0) }, Data(png), uri)
            XCTAssertTrue(fm.fileExists(atPath: image.path))
            staged.map { try? fm.removeItem(atPath: $0) }
        }
        XCTAssertEqual(stage("file://\(dir.path)/link.png").0, NV_NOTIFICATIONS_APPLE_INVALID_ARG, "symlink")
        XCTAssertEqual(stage("file://\(dir.path)").0, NV_NOTIFICATIONS_APPLE_INVALID_ARG, "directory")
        XCTAssertEqual(stage("file://\(dir.path)/../x.png").0, NV_NOTIFICATIONS_APPLE_INVALID_ARG, "dot-dot")
        XCTAssertEqual(stage("file://\(big.path)", kind: 1).0, NV_NOTIFICATIONS_APPLE_INVALID_ARG, "audio > 5 MB")
        XCTAssertEqual(stage("file://evil.example/etc/passwd").0, NV_NOTIFICATIONS_APPLE_INVALID_ARG, "remote host")
        XCTAssertEqual(stage("file://\(dir.path)/missing.png").0, NV_NOTIFICATIONS_APPLE_IO_ERROR, "missing")
        XCTAssertEqual(stage("https://cdn.example/a.png").0, NV_NOTIFICATIONS_APPLE_UNSUPPORTED, "remote media")
    }
}
