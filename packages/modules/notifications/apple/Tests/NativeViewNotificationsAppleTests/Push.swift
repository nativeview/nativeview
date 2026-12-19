import CNvAbi
import Foundation
import NativeViewHost
@testable import NativeViewNotificationsApple
import NativeViewNotificationsAppleCore
import NotificationsHybridAbi
import NotificationsPolicy
import XCTest

/// Interaction payload propagation, sink backlog replay, and the APNs app-delegate bridge. The
/// bridge entry points work in unbundled processes, so they run against the real shared core.
final class AppleNotificationsPushTests: XCTestCase {
    func testInteractionRecordCarriesActionReplyUrlDataAndRemoteFlag() throws {
        let host = AppleNotificationsHost()
        host.pushEventForTesting(
            kindRaw: NotificationEventKind.replied.rawValue, id: "chat-1", actionIndexRaw: 0,
            actionId: "reply", reply: "On my way", url: "myapp://chat/1", data: [("thread", "1"), ("bad key", "x")],
            isRemote: true
        )
        host.pushEventForTesting(
            kindRaw: NotificationEventKind.clicked.rawValue, id: "chat-2", actionId: "has space",
            url: "javascript:alert(1)", data: [("k", "v")]
        )
        host.pushEventForTesting(
            kindRaw: NotificationEventKind.dismissed.rawValue, id: "chat-3", actionIndexRaw: 1, actionId: "x",
            reply: "ignored", url: "myapp://x", data: [("k", "v")]
        )
        let events = try host.pollEvents(surface: testSurface)
        XCTAssertEqual(events.count, 3)

        XCTAssertEqual(events[0].kind, .replied)
        XCTAssertEqual(events[0].actionId, "reply")
        XCTAssertEqual(events[0].actionIndex, 0)
        XCTAssertEqual(events[0].replyText, "On my way")
        XCTAssertEqual(events[0].url, "myapp://chat/1")
        XCTAssertEqual(events[0].data, [NotificationDataEntry(key: "thread", value: "1")])
        XCTAssertTrue(events[0].isRemote)

        // Invalid action ids / URLs from the OS are dropped, never forwarded.
        XCTAssertEqual(events[1].kind, .clicked)
        XCTAssertNil(events[1].actionId)
        XCTAssertNil(events[1].actionIndex)
        XCTAssertNil(events[1].replyText)
        XCTAssertNil(events[1].url)
        XCTAssertEqual(events[1].data.count, 1)
        XCTAssertFalse(events[1].isRemote)

        // Dismissals carry nothing but the id.
        XCTAssertEqual(events[2].kind, .dismissed)
        XCTAssertNil(events[2].actionId)
        XCTAssertNil(events[2].actionIndex)
        XCTAssertNil(events[2].replyText)
        XCTAssertNil(events[2].url)
        XCTAssertTrue(events[2].data.isEmpty)
    }

    func testEventsBeforeSinkAttachAreReplayedOnAttach() throws {
        let capture = SinkCapture()
        let host = AppleNotificationsHost()
        host.pushEventForTesting(kindRaw: NotificationEventKind.clicked.rawValue, id: "cold-tap", actionId: "open")
        host.pushEventForTesting(kindRaw: NotificationEventKind.dismissed.rawValue, id: "cold-dismiss")
        XCTAssertTrue(capture.snapshot { $0.clicked.isEmpty })

        host.setEventSink(makeSink(capture))
        XCTAssertEqual(capture.snapshot { $0.clicked.map(\.id) }, ["cold-tap"])
        XCTAssertEqual(capture.snapshot { $0.clicked.first?.actionId }, "open")
        XCTAssertEqual(capture.snapshot { $0.dismissedIds }, ["cold-dismiss"])

        // Replayed once only; later events flow straight through.
        host.setEventSink(NvDirectEventSink(sink_ctx: nil, emit_fn: nil))
        host.setEventSink(makeSink(capture))
        host.pushEventForTesting(kindRaw: NotificationEventKind.clicked.rawValue, id: "warm-tap")
        XCTAssertEqual(capture.snapshot { $0.clicked.map(\.id) }, ["cold-tap", "warm-tap"])
        // Polling is an independent channel.
        XCTAssertEqual(try host.pollEvents(surface: testSurface).map(\.id), ["cold-tap", "cold-dismiss", "warm-tap"])
        host.setEventSink(NvDirectEventSink(sink_ctx: nil, emit_fn: nil))
    }

    func testDeviceTokenIsHexEncodedRetainedAndEmittedOnlyOnRotation() throws {
        let capture = SinkCapture()
        let host = AppleNotificationsHost()
        host.setEventSink(makeSink(capture))
        let first = Data([0x00, 0x0F, 0xA5, 0xFF] + (0..<28).map { UInt8($0) })
        let firstHex = first.map { String(format: "%02x", $0) }.joined()

        NvApplePushDelegateBridge.didRegisterForRemoteNotifications(deviceToken: first)
        let reg = try XCTUnwrap(host.currentPushRegistration(surface: testSurface))
        XCTAssertEqual(reg.token, firstHex)
        XCTAssertEqual(reg.transport, .apns)
        XCTAssertEqual(capture.snapshot { $0.tokens.map(\.token) }, [firstHex])

        // Same token on the next launch: no duplicate event.
        NvApplePushDelegateBridge.didRegisterForRemoteNotifications(deviceToken: first)
        XCTAssertEqual(capture.snapshot { $0.tokens.count }, 1)

        // Rotation emits again.
        let rotated = Data((0..<32).map { UInt8(255 - $0) })
        NvApplePushDelegateBridge.didRegisterForRemoteNotifications(deviceToken: rotated)
        let rotatedHex = rotated.map { String(format: "%02x", $0) }.joined()
        XCTAssertEqual(capture.snapshot { $0.tokens.map(\.token) }, [firstHex, rotatedHex])

        // A host created later receives the retained token immediately.
        let late = AppleNotificationsHost()
        XCTAssertEqual(try late.currentPushRegistration(surface: testSurface)?.token, rotatedHex)
        let lateCapture = SinkCapture()
        late.setEventSink(makeSink(lateCapture))
        XCTAssertEqual(lateCapture.snapshot { $0.tokens.map(\.token) }, [rotatedHex])

        // Empty and oversized tokens are ignored; failures do not clear the cache.
        NvApplePushDelegateBridge.didRegisterForRemoteNotifications(deviceToken: Data())
        NvApplePushDelegateBridge.didRegisterForRemoteNotifications(
            deviceToken: Data(count: Int(NV_MAX_NOTIFICATION_PUSH_TOKEN_BYTES))
        )
        NvApplePushDelegateBridge.didFailToRegisterForRemoteNotifications(error: URLError(.notConnectedToInternet))
        XCTAssertEqual(try host.currentPushRegistration(surface: testSurface)?.token, rotatedHex)
        XCTAssertEqual(capture.snapshot { $0.tokens.count }, 2)
        host.setEventSink(NvDirectEventSink(sink_ctx: nil, emit_fn: nil))
        late.setEventSink(NvDirectEventSink(sink_ctx: nil, emit_fn: nil))
    }

    func testSilentAndContentAvailablePushesAreDelivered() throws {
        let capture = SinkCapture()
        let host = AppleNotificationsHost()
        host.setEventSink(makeSink(capture))

        XCTAssertTrue(NvApplePushDelegateBridge.didReceiveRemoteNotification([
            "aps": ["content-available": 1],
            "nv_id": "sync-1",
            "url": "myapp://sync",
            "folder": "inbox",
            "count": 3,
            "nested": ["ignored": true],
            "bad key": "x",
        ]))
        XCTAssertTrue(NvApplePushDelegateBridge.didReceiveRemoteNotification([
            "aps": ["content-available": 1, "alert": ["title": "New mail", "body": "From Ada"]],
            "nv_data": ["thread": "7"],
        ]))
        // Alert-only payloads are reported by the center delegate, not this bridge.
        XCTAssertFalse(NvApplePushDelegateBridge.didReceiveRemoteNotification(["aps": ["alert": "Hi"]]))
        XCTAssertFalse(NvApplePushDelegateBridge.didReceiveRemoteNotification(["aps": ["content-available": 0]]))
        XCTAssertFalse(NvApplePushDelegateBridge.didReceiveRemoteNotification(["no-aps": 1]))

        let polled = try host.pollPushMessages(surface: testSurface)
        XCTAssertEqual(polled.count, 2)
        XCTAssertEqual(polled[0].id, "sync-1")
        XCTAssertTrue(polled[0].silent)
        XCTAssertNil(polled[0].title)
        XCTAssertEqual(polled[0].url, "myapp://sync")
        XCTAssertEqual(polled[0].data, [
            NotificationDataEntry(key: "count", value: "3"),
            NotificationDataEntry(key: "folder", value: "inbox"),
        ])
        XCTAssertGreaterThan(polled[0].receivedUnixMs, 1_700_000_000_000)

        XCTAssertFalse(polled[1].silent)
        XCTAssertEqual(polled[1].title, "New mail")
        XCTAssertEqual(polled[1].body, "From Ada")
        XCTAssertEqual(polled[1].data, [NotificationDataEntry(key: "thread", value: "7")])
        XCTAssertFalse(polled[1].id.isEmpty, "a generated id stands in when the payload has none")

        XCTAssertEqual(capture.snapshot { $0.pushes.map(\.silent) }, [true, false])
        XCTAssertTrue(try host.pollPushMessages(surface: testSurface).isEmpty)
        host.setEventSink(NvDirectEventSink(sink_ctx: nil, emit_fn: nil))
    }

    func testPushesArrivingBeforeAnyHostAreBufferedForTheFirstHost() throws {
        // No host is alive between test methods, so this exercises the core's cold-launch buffer.
        let overflow = Int(NV_MAX_NOTIFICATION_PENDING_EVENTS) + 3
        for i in 0..<overflow {
            NvApplePushDelegateBridge.didReceiveRemoteNotification(["aps": ["content-available": 1], "nv_id": "cold-\(i)"])
        }
        let first = AppleNotificationsHost()
        let polled = try first.pollPushMessages(surface: testSurface).map(\.id)
        XCTAssertEqual(polled.count, Int(NV_MAX_NOTIFICATION_PENDING_EVENTS))
        XCTAssertEqual(polled.first, "cold-3", "oldest entries are dropped first")
        XCTAssertEqual(polled.last, "cold-\(overflow - 1)")

        // Replayed to the first host only.
        let second = AppleNotificationsHost()
        XCTAssertTrue(try second.pollPushMessages(surface: testSurface).isEmpty)

        // With hosts alive, delivery fans out to all of them.
        NvApplePushDelegateBridge.didReceiveRemoteNotification(["aps": ["content-available": 1], "nv_id": "live"])
        XCTAssertEqual(try first.pollPushMessages(surface: testSurface).map(\.id), ["live"])
        XCTAssertEqual(try second.pollPushMessages(surface: testSurface).map(\.id), ["live"])
    }

    func testHostTeardownWhileOtherThreadsDeliverIsSafe() {
        let done = expectation(description: "deliveries finished")
        done.expectedFulfillmentCount = 4
        for t in 0..<4 {
            DispatchQueue.global().async {
                for i in 0..<200 {
                    NvApplePushDelegateBridge.didReceiveRemoteNotification([
                        "aps": ["content-available": 1], "nv_id": "stress-\(t)-\(i)",
                    ])
                }
                done.fulfill()
            }
        }
        for _ in 0..<50 {
            let host = AppleNotificationsHost()
            host.setEventSink(makeSink(SinkCapture.shared))
            _ = try? host.pollPushMessages(surface: testSurface)
            host.setEventSink(NvDirectEventSink(sink_ctx: nil, emit_fn: nil))
        }
        wait(for: [done], timeout: 10)
        // Drain whatever the last teardown window buffered so later tests start clean.
        _ = AppleNotificationsHost()
    }

    func testPushDidRegisterZeroCopySurvivesTokenBufferPoison() throws {
        let host = AppleNotificationsHost()
        let rawToken: [UInt8] = (0..<32).map { UInt8(($0 * 11 + 7) & 0xFF) }
        let expectedHex = rawToken.map { String(format: "%02x", $0) }.joined()
        let buf = UnsafeMutablePointer<UInt8>.allocate(capacity: rawToken.count)
        for i in 0..<rawToken.count { buf[i] = rawToken[i] }
        nv_notifications_apple_push_did_register(buf, rawToken.count)
        // Poison and free immediately after call: push.m borrows synchronously via dataWithBytesNoCopy:NO.
        buf.initialize(repeating: 0xDE, count: rawToken.count)
        buf.deallocate()

        let reg = try XCTUnwrap(host.currentPushRegistration(surface: testSurface))
        XCTAssertEqual(reg.token, expectedHex)
    }
}

extension SinkCapture {
    static let shared = SinkCapture()
}
