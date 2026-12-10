import CNvAbi
import Foundation
import NativeViewHost
import NativeViewNotificationsApple
import NotificationsPolicy
import ShowcaseKit
import XCTest

@MainActor
final class NotificationsShowcaseControllerTests: XCTestCase {
    func testRealAppleHostPermissionAndC11ValidationRejections() {
        let appleHost = AppleNotificationsHost()
        let controller = NotificationsShowcaseController(
            host: appleHost,
            mode: .appleHost,
            isBundled: AppleNotificationsHost.isBundled,
            appleHost: appleHost
        )

        // Unbundled `swift test` process reports `.notDetermined` without crashing UNUserNotificationCenter.
        XCTAssertFalse(AppleNotificationsHost.isBundled)
        controller.checkPermission()
        XCTAssertEqual(controller.permission, .notDetermined)
        XCTAssertNil(controller.lastError)

        // Async requestPermission reports ModStatus.unsupported cleanly when unbundled.
        let permExp = expectation(description: "requestPermission completes")
        controller.requestPermission {
            permExp.fulfill()
        }
        wait(for: [permExp], timeout: 2.0)
        XCTAssertNotNil(controller.lastError)
        XCTAssertTrue(controller.lastError?.contains("Unsupported") == true)

        // Real C11 validator & AppleNotificationsHost reject every invalid/oversized payload.
        for probe in InvalidPayloadCase.allCases {
            controller.runInvalidPayloadProbe(probe)
            XCTAssertFalse(controller.validationErrors.isEmpty, "Expected validation errors for \(probe)")
            XCTAssertTrue(
                controller.lastError?.contains("Invalid Argument") == true,
                "Expected Invalid Argument error for \(probe), got: \(String(describing: controller.lastError))"
            )
            XCTAssertEqual(controller.deliveredCount, 0)
        }

        // Invalid cancel ID rejected by C11 validator and real host.
        controller.cancelNotification(id: "bad id")
        XCTAssertFalse(controller.validationErrors.isEmpty)
        XCTAssertTrue(controller.lastError?.contains("Invalid Argument") == true)

        // Valid payload on unbundled host passes C11 validation and hits AppleNotificationsHost (.unsupported).
        controller.send(
            request: NotificationRequest(
                id: "valid-unbundled",
                title: "Valid Title",
                body: "Valid body",
                subtitle: "Sub",
                tag: "tag-1",
                urgency: .normal,
                silent: false,
                actions: [
                    NotificationAction(id: "open", label: "Open", foreground: true),
                    NotificationAction(id: "dismiss", label: "Dismiss"),
                ]
            )
        )
        XCTAssertTrue(controller.validationErrors.isEmpty)
        XCTAssertTrue(controller.lastError?.contains("Unsupported") == true)
    }

    func testSimulatedDriverSendCancelDelayedAndEventLogFlows() async throws {
        let driver = SimulatedNotificationsHost(
            initialPermission: .notDetermined,
            requestResult: .granted
        )
        let controller = NotificationsShowcaseController(
            host: driver,
            mode: .simulated,
            isBundled: true,
            simulatedHost: driver,
            sleep: { _ in await Task.yield() }
        )

        // 1. Permission check & request.
        controller.checkPermission()
        XCTAssertEqual(controller.permission, .notDetermined)

        let permExp = expectation(description: "simulated requestPermission")
        controller.requestPermission {
            permExp.fulfill()
        }
        await fulfillment(of: [permExp], timeout: 2.0)
        XCTAssertEqual(controller.permission, .granted)
        XCTAssertNil(controller.lastError)

        // 2. Send instant notification with max NV_MAX_NOTIFICATION_ACTIONS buttons and metadata.
        let maxActions = Int(NV_MAX_NOTIFICATION_ACTIONS)
        let actions = (1...maxActions).map { NotificationAction(id: "btn-\($0)", label: "Btn \($0)") }
        let data = [NotificationDataEntry(key: "release", value: "v1.2")]
        controller.send(
            request: NotificationRequest(
                id: "deploy-1",
                title: "Deploy Ready",
                body: "Release v1.2 is live.",
                subtitle: "Production",
                tag: "deploys",
                urgency: .critical,
                silent: false,
                url: "app://deploys/1",
                actions: actions,
                data: data
            )
        )
        XCTAssertNil(controller.lastError)
        XCTAssertEqual(controller.deliveredCount, 1)
        XCTAssertEqual(controller.activeNotifications.map(\.id), ["deploy-1"])
        XCTAssertEqual(driver.activeNotifications.first?.actions, actions)

        // 3. Send delayed notification and verify delivery after injected sleep.
        controller.send(
            request: NotificationRequest(
                id: "delayed-1",
                title: "Delayed Alert",
                body: "Fired after delay",
                subtitle: "Timer",
                tag: "timers",
                urgency: .normal,
                silent: true,
                actions: [NotificationAction(id: "ack", label: "Ack")]
            ),
            delaySeconds: 2
        )
        XCTAssertEqual(controller.pendingDelayedIds, ["delayed-1"])
        for _ in 0..<10 where !controller.pendingDelayedIds.isEmpty {
            await Task.yield()
        }
        XCTAssertTrue(controller.pendingDelayedIds.isEmpty)
        XCTAssertEqual(controller.activeNotifications.map(\.id), ["deploy-1", "delayed-1"])
        XCTAssertEqual(controller.deliveredCount, 2)

        // 4. Simulate clicked (with actionIndex) and dismissed events -> poll into eventLog.
        try driver.simulateClick(id: "deploy-1", actionIndex: 1)
        try driver.simulateDismiss(id: "delayed-1")
        controller.pollEvents()
        XCTAssertNil(controller.lastError)
        XCTAssertTrue(controller.activeNotifications.isEmpty)
        XCTAssertEqual(controller.eventLog.count, 2)
        // Newest events are inserted at index 0.
        XCTAssertEqual(controller.eventLog[0].record, NotificationEventRecord(kind: .dismissed, id: "delayed-1", actionIndex: nil))
        XCTAssertEqual(
            controller.eventLog[1].record,
            NotificationEventRecord(
                kind: .clicked,
                id: "deploy-1",
                actionId: "btn-2",
                actionIndex: 1,
                url: "app://deploys/1",
                data: data
            )
        )
        XCTAssertEqual(
            controller.eventLog[1].summary,
            "Clicked deploy-1 · action_id=btn-2 · action_index=1 · foreground=false · url=app://deploys/1 · data={release=v1.2}"
        )
        XCTAssertEqual(controller.eventLog[0].summary, "Dismissed delayed-1 · foreground=false")

        // 5. Cancel by ID and Cancel All.
        controller.send(request: NotificationRequest(id: "c-1", title: "One", body: "Body 1"))
        controller.send(request: NotificationRequest(id: "c-2", title: "Two", body: "Body 2"))
        XCTAssertEqual(controller.activeNotifications.map(\.id), ["c-1", "c-2"])

        controller.cancelNotification(id: "c-1")
        XCTAssertEqual(controller.activeNotifications.map(\.id), ["c-2"])
        XCTAssertEqual(driver.cancelledIds, ["c-1"])

        controller.cancelAll()
        XCTAssertTrue(controller.activeNotifications.isEmpty)
        XCTAssertEqual(driver.cancelAllCount, 1)
    }

    func testEventLogSummaryShowsEveryRecordField() {
        let bodyTap = NotificationEventRecord(
            kind: .clicked,
            id: "chat-1",
            actionIndex: nil,
            url: "myapp://chat/1",
            data: [
                NotificationDataEntry(key: "thread", value: "42"),
                NotificationDataEntry(key: "from", value: "ana"),
            ],
            foreground: true
        )
        XCTAssertEqual(
            EventLogEntry(id: 1, record: bodyTap).summary,
            "Clicked chat-1 · foreground=true · url=myapp://chat/1 · data={thread=42, from=ana}"
        )
        let reply = NotificationEventRecord(
            kind: .replied,
            id: "chat-2",
            actionId: "reply",
            actionIndex: 0,
            replyText: "On my way",
            isRemote: true
        )
        XCTAssertEqual(
            EventLogEntry(id: 2, record: reply).summary,
            "Replied to chat-2: On my way · action_id=reply · action_index=0 · foreground=false · remote"
        )
    }

    func testDelayedNotificationCanBeCancelledBeforeDelivery() async {
        let started = expectation(description: "scheduled sleep started")
        let cancelled = expectation(description: "scheduled task received cancellation")
        let finished = expectation(description: "scheduled sleep exited")
        let gate = AsyncStream<Void>.makeStream()
        let driver = SimulatedNotificationsHost(initialPermission: .granted)
        let controller = NotificationsShowcaseController(
            host: driver,
            mode: .simulated,
            simulatedHost: driver,
            sleep: { _ in
                started.fulfill()
                defer { finished.fulfill() }
                await withTaskCancellationHandler {
                    for await _ in gate.stream {}
                } onCancel: {
                    cancelled.fulfill()
                    gate.continuation.finish()
                }
            }
        )

        controller.send(
            request: NotificationRequest(id: "cancel-me", title: "Pending", body: "Should not fire"),
            delaySeconds: 5
        )
        XCTAssertEqual(controller.pendingDelayedIds, ["cancel-me"])
        await fulfillment(of: [started], timeout: 2.0)

        controller.cancelNotification(id: "cancel-me")
        await fulfillment(of: [cancelled, finished], timeout: 2.0)
        await Task.yield()
        await Task.yield()

        XCTAssertTrue(controller.pendingDelayedIds.isEmpty)
        XCTAssertTrue(controller.activeNotifications.isEmpty)
        XCTAssertEqual(controller.deliveredCount, 0)
    }

    func testReschedulingOrImmediateDeliveryCancelsPriorDelayedTask() async {
        let firstStarted = expectation(description: "first delayed task started")
        let firstCancelled = expectation(description: "first delayed task cancelled")
        let firstFinished = expectation(description: "first delayed task exited")
        let gate = AsyncStream<Void>.makeStream()
        let driver = SimulatedNotificationsHost(initialPermission: .granted)
        let controller = NotificationsShowcaseController(
            host: driver,
            mode: .simulated,
            simulatedHost: driver,
            sleep: { _ in
                firstStarted.fulfill()
                defer { firstFinished.fulfill() }
                await withTaskCancellationHandler {
                    for await _ in gate.stream {}
                } onCancel: {
                    firstCancelled.fulfill()
                    gate.continuation.finish()
                }
            }
        )

        controller.send(
            request: NotificationRequest(id: "same-id", title: "Old Delayed", body: "Should be superseded"),
            delaySeconds: 5
        )
        await fulfillment(of: [firstStarted], timeout: 2.0)

        // Immediate delivery for the same ID must cancel the pending delayed task.
        controller.send(
            request: NotificationRequest(id: "same-id", title: "Immediate", body: "Supersedes delayed"),
            delaySeconds: 0
        )
        await fulfillment(of: [firstCancelled, firstFinished], timeout: 2.0)
        await Task.yield()
        await Task.yield()

        XCTAssertTrue(controller.pendingDelayedIds.isEmpty)
        XCTAssertEqual(controller.deliveredCount, 1)
        XCTAssertEqual(controller.activeNotifications.map(\.title), ["Immediate"])
    }

    func testC11ValidationRejectsOversizedBodySubtitleAndTag() {
        let driver = SimulatedNotificationsHost(initialPermission: .granted)
        let controller = NotificationsShowcaseController(
            host: driver,
            mode: .simulated,
            simulatedHost: driver
        )

        // Oversized body.
        controller.send(
            request: NotificationRequest(
                id: "ok-body",
                title: "Title",
                body: String(repeating: "b", count: Int(NV_MAX_NOTIFICATION_BODY_BYTES) + 1)
            )
        )
        XCTAssertFalse(controller.validationErrors.isEmpty)
        XCTAssertEqual(controller.deliveredCount, 0)

        // Oversized subtitle.
        controller.send(
            request: NotificationRequest(
                id: "ok-sub",
                title: "Title",
                body: "Body",
                subtitle: String(repeating: "s", count: Int(NV_MAX_NOTIFICATION_SUBTITLE_BYTES) + 1)
            )
        )
        XCTAssertFalse(controller.validationErrors.isEmpty)
        XCTAssertEqual(controller.deliveredCount, 0)

        // Invalid tag (whitespace).
        controller.send(
            request: NotificationRequest(
                id: "ok-tag",
                title: "Title",
                body: "Body",
                tag: "bad tag"
            )
        )
        XCTAssertFalse(controller.validationErrors.isEmpty)
        XCTAssertEqual(controller.deliveredCount, 0)

        // Oversized action button label.
        controller.send(
            request: NotificationRequest(
                id: "ok-action-len",
                title: "Title",
                body: "Body",
                actions: [NotificationAction(
                    id: "a",
                    label: String(repeating: "a", count: Int(NV_MAX_NOTIFICATION_ACTION_LABEL_BYTES) + 1)
                )]
            )
        )
        XCTAssertFalse(controller.validationErrors.isEmpty)
        XCTAssertEqual(controller.deliveredCount, 0)

        // Invalid and duplicate action identifiers.
        for actions in [
            [NotificationAction(id: "has space", label: "Open")],
            [NotificationAction(id: "", label: "Open")],
            [NotificationAction(id: String(repeating: "i", count: Int(NV_MAX_NOTIFICATION_ACTION_ID_BYTES) + 1), label: "Open")],
            [NotificationAction(id: "dup", label: "One"), NotificationAction(id: "dup", label: "Two")],
        ] {
            controller.send(request: NotificationRequest(id: "ok-action-id", title: "Title", body: "Body", actions: actions))
            XCTAssertFalse(controller.validationErrors.isEmpty, "expected rejection for \(actions.map(\.id))")
            XCTAssertEqual(controller.deliveredCount, 0)
        }

        // Delayed invalid request is rejected immediately without scheduling a timer.
        controller.send(
            request: NotificationRequest(id: "bad id", title: "Title", body: "Body"),
            delaySeconds: 3
        )
        XCTAssertTrue(controller.pendingDelayedIds.isEmpty)
        XCTAssertFalse(controller.validationErrors.isEmpty)
    }
}
