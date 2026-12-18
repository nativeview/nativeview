import CNvAbi
import Foundation
import NativeViewHost
@testable import NativeViewNotificationsApple
import NativeViewNotificationsAppleCore
import NotificationsHybridAbi
import NotificationsPolicy
import XCTest

@_silgen_name("nvn_live_plan_for_testing")
private func nvnLivePlanForTesting(
    _ host: OpaquePointer,
    _ notifId: UnsafePointer<CChar>,
    _ subtitle: UnsafePointer<CChar>?,
    _ body: UnsafePointer<CChar>?,
    _ live: UnsafePointer<NvNotificationsAppleLive>,
    _ nowEpochS: Int64,
    _ outAction: UnsafeMutablePointer<UInt8>,
    _ outSuppressSound: UnsafeMutablePointer<UInt8>,
    _ outScheduleDismiss: UnsafeMutablePointer<UInt8>,
    _ outDismissDelayS: UnsafeMutablePointer<Double>,
    _ outSubtitle: UnsafeMutablePointer<CChar>,
    _ outSubtitleCap: Int
)

@_silgen_name("nvn_live_clear_for_testing")
private func nvnLiveClearForTesting(_ host: OpaquePointer, _ notifId: UnsafePointer<CChar>)

@_silgen_name("nvn_live_clear_all_for_testing")
private func nvnLiveClearAllForTesting(_ host: OpaquePointer)

private struct LivePlanSnapshot {
    let action: UInt8
    let suppressSound: Bool
    let scheduleDismiss: Bool
    let dismissDelayS: Double
    let subtitle: String
}

private func evalLivePlan(
    host: AppleNotificationsHost,
    id: String,
    subtitle: String? = nil,
    body: String = "",
    phase: LivePhase = .active,
    rev: UInt64 = 1,
    compactLabel: String? = nil,
    progressValue: Float? = nil,
    indeterminate: Bool = false,
    dismissAfterEpochS: Int64? = nil,
    nowEpochS: Int64 = 1_700_000_000
) -> LivePlanSnapshot {
    let strings = CStrings()
    var cLive = NvNotificationsAppleLive(
        rev: rev,
        compact_label: strings.slice(compactLabel),
        timer_target_unix_ms: 0,
        dismiss_after_epoch_s: dismissAfterEpochS ?? 0,
        stale_after_epoch_s: 0,
        progress_value: progressValue ?? 0,
        accent_rgba: 0,
        phase: phase.rawValue,
        has_progress: (progressValue != nil || indeterminate) ? 1 : 0,
        progress_indeterminate: indeterminate ? 1 : 0,
        has_accent: 0,
        has_timer: 0,
        timer_count_down: 0,
        has_dismiss_after: dismissAfterEpochS != nil ? 1 : 0,
        has_stale_after: 0
    )
    var action: UInt8 = 0
    var suppress: UInt8 = 0
    var sched: UInt8 = 0
    var delay: Double = 0
    var subBuf = [CChar](repeating: 0, count: 512)
    id.withCString { idPtr in
        body.withCString { bodyPtr in
            let run: (UnsafePointer<CChar>?) -> Void = { subPtr in
                subBuf.withUnsafeMutableBufferPointer { buf in
                    nvnLivePlanForTesting(
                        host.rawHandleForTesting, idPtr, subPtr, bodyPtr, &cLive, nowEpochS,
                        &action, &suppress, &sched, &delay, buf.baseAddress!, buf.count
                    )
                }
            }
            if let subtitle {
                subtitle.withCString { run($0) }
            } else {
                run(nil)
            }
        }
    }
    let formattedSub = subBuf.withUnsafeBufferPointer { buf in
        String(cString: buf.baseAddress!)
    }
    return LivePlanSnapshot(
        action: action,
        suppressSound: suppress != 0,
        scheduleDismiss: sched != 0,
        dismissDelayS: delay,
        subtitle: formattedSub
    )
}

final class AppleLiveNotificationsTests: XCTestCase {
    private let actionPost: UInt8 = 0
    private let actionIgnoreStale: UInt8 = 1
    private let actionCancelNow: UInt8 = 2

    func testCapabilitiesReportMacOsUserNotificationLiveSurface() throws {
        let host = AppleNotificationsHost()
        let caps = try host.capabilities(surface: testSurface)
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

        // Direct-FFI ABI round-trip preserves live capability fields.
        let raw = try caps.toAbi()
        let decoded = try NotificationsCapabilities.fromAbi(raw)
        XCTAssertEqual(decoded, caps)
    }

    func testMonotonicRevAndSilentInPlaceReplacement() {
        let host = AppleNotificationsHost()

        // First post: sound is NOT suppressed.
        let first = evalLivePlan(host: host, id: "ride-1", rev: 1, compactLabel: "8 min", progressValue: 0.25)
        XCTAssertEqual(first.action, actionPost)
        XCTAssertFalse(first.suppressSound)
        XCTAssertFalse(first.scheduleDismiss)
        XCTAssertEqual(first.subtitle, "8 min \u{00B7} 25%")

        // Updating active live id with higher rev: silent in-place replacement (sound suppressed).
        let second = evalLivePlan(host: host, id: "ride-1", rev: 2, compactLabel: "4 min", progressValue: 0.6)
        XCTAssertEqual(second.action, actionPost)
        XCTAssertTrue(second.suppressSound)
        XCTAssertEqual(second.subtitle, "4 min \u{00B7} 60%")

        // Same rev (non-decreasing) is accepted and stays silent.
        let sameRev = evalLivePlan(host: host, id: "ride-1", rev: 2, compactLabel: "4 min", progressValue: 0.65)
        XCTAssertEqual(sameRev.action, actionPost)
        XCTAssertTrue(sameRev.suppressSound)

        // Stale rev (< lastRev) is ignored completely.
        let stale = evalLivePlan(host: host, id: "ride-1", rev: 1, compactLabel: "8 min", progressValue: 0.25)
        XCTAssertEqual(stale.action, actionIgnoreStale)

        // Independent id has its own rev tracking and plays sound on first post.
        let other = evalLivePlan(host: host, id: "ride-2", rev: 1)
        XCTAssertEqual(other.action, actionPost)
        XCTAssertFalse(other.suppressSound)

        // cancelNotification clears tracking for that id only.
        "ride-1".withCString { nvnLiveClearForTesting(host.rawHandleForTesting, $0) }
        let restarted = evalLivePlan(host: host, id: "ride-1", rev: 1)
        XCTAssertEqual(restarted.action, actionPost)
        XCTAssertFalse(restarted.suppressSound)

        // ride-2 is still tracked (update is silent).
        let otherUpdate = evalLivePlan(host: host, id: "ride-2", rev: 2)
        XCTAssertEqual(otherUpdate.action, actionPost)
        XCTAssertTrue(otherUpdate.suppressSound)

        // cancelAll clears all live tracking.
        nvnLiveClearAllForTesting(host.rawHandleForTesting)
        let afterClearAll = evalLivePlan(host: host, id: "ride-2", rev: 1)
        XCTAssertEqual(afterClearAll.action, actionPost)
        XCTAssertFalse(afterClearAll.suppressSound)
    }

    func testSubtitleFormattingAvoidsDuplication() {
        let host = AppleNotificationsHost()

        // Existing subtitle + compact label + progress all distinct.
        let all = evalLivePlan(
            host: host, id: "fmt-1", subtitle: "Order #42", body: "On the way",
            rev: 1, compactLabel: "5 min", progressValue: 0.5
        )
        XCTAssertEqual(all.subtitle, "Order #42 \u{00B7} 5 min \u{00B7} 50%")

        // Compact label already in subtitle & percentage already in body: no duplication.
        let noDup = evalLivePlan(
            host: host, id: "fmt-2", subtitle: "ETA 5 min", body: "Uploading 75% complete",
            rev: 1, compactLabel: "5 min", progressValue: 0.75
        )
        XCTAssertEqual(noDup.subtitle, "ETA 5 min")

        // Indeterminate progress does not append a percentage.
        let indet = evalLivePlan(
            host: host, id: "fmt-3", subtitle: nil, body: "Preparing",
            rev: 1, compactLabel: "Syncing", indeterminate: true
        )
        XCTAssertEqual(indet.subtitle, "Syncing")
    }

    func testEndedPhaseDismissalBehavior() {
        let host = AppleNotificationsHost()
        let now: Int64 = 1_700_000_000

        // Start active session.
        let start = evalLivePlan(host: host, id: "dl-1", rev: 1, nowEpochS: now)
        XCTAssertEqual(start.action, actionPost)
        XCTAssertFalse(start.suppressSound)

        // End with future dismissAfterEpochS: posts silently and schedules removal after deadline.
        let futureEnd = evalLivePlan(
            host: host, id: "dl-1", phase: .ended, rev: 2,
            dismissAfterEpochS: now + 30, nowEpochS: now
        )
        XCTAssertEqual(futureEnd.action, actionPost)
        XCTAssertTrue(futureEnd.suppressSound)
        XCTAssertTrue(futureEnd.scheduleDismiss)
        XCTAssertEqual(futureEnd.dismissDelayS, 30.0, accuracy: 0.001)

        // Stale active update after ended is ignored.
        let staleAfterEnd = evalLivePlan(host: host, id: "dl-1", phase: .active, rev: 1, nowEpochS: now)
        XCTAssertEqual(staleAfterEnd.action, actionIgnoreStale)

        // End with past dismissAfterEpochS cancels immediately and clears tracking.
        let pastEnd = evalLivePlan(
            host: host, id: "dl-1", phase: .ended, rev: 3,
            dismissAfterEpochS: now - 5, nowEpochS: now
        )
        XCTAssertEqual(pastEnd.action, actionCancelNow)
        XCTAssertFalse(pastEnd.scheduleDismiss)

        // Tracking was cleared on immediate cancel, so rev 1 starts fresh with sound.
        let fresh = evalLivePlan(host: host, id: "dl-1", phase: .active, rev: 1, nowEpochS: now)
        XCTAssertEqual(fresh.action, actionPost)
        XCTAssertFalse(fresh.suppressSound)
    }

    func testLiveNotificationValidationRejectsOutOfBoundsFields() {
        let host = AppleNotificationsHost()
        let invalidLives: [LiveNotification] = [
            LiveNotification(compactLabel: String(repeating: "x", count: Int(NV_MAX_NOTIFICATION_LIVE_COMPACT_LABEL_BYTES) + 1)),
            LiveNotification(progress: LiveProgress(value: -0.1)),
            LiveNotification(progress: LiveProgress(value: 1.5)),
            LiveNotification(progress: LiveProgress(value: Float.nan)),
            LiveNotification(progress: LiveProgress(
                segments: (0...Int(NV_MAX_NOTIFICATION_LIVE_SEGMENTS)).map { _ in LiveProgressSegment(length: 1, colorRgba: 0xFFFFFFFF) }
            )),
            LiveNotification(progress: LiveProgress(
                milestones: (0...Int(NV_MAX_NOTIFICATION_LIVE_MILESTONES)).map { _ in LiveProgressMilestone(position: 0.5) }
            )),
            LiveNotification(progress: LiveProgress(milestones: [LiveProgressMilestone(position: 1.2)])),
            LiveNotification(stateBytes: [UInt8](repeating: 0xAA, count: Int(NV_MAX_NOTIFICATION_LIVE_STATE_BYTES) + 1)),
        ]
        for (idx, live) in invalidLives.enumerated() {
            let req = NotificationRequest(id: "live-bad-\(idx)", title: "Live", body: "Body", live: live)
            assertStatus(.invalidArg) { try host.scheduleOrShow(surface: testSurface, request: req) }
        }
    }

    func testLiveNotificationWireRoundTrip() throws {
        let request = NotificationRequest(
            id: "live-wire-1",
            title: "Delivery in progress",
            body: "Driver is 3 minutes away",
            subtitle: "Order #1024",
            tag: "delivery",
            urgency: .normal,
            silent: false,
            url: "myapp://orders/1024",
            actions: [NotificationAction(id: "view", label: "Track", foreground: true)],
            live: LiveNotification(
                phase: .active,
                rev: 42,
                compactLabel: "3 min",
                progress: LiveProgress(
                    value: 0.72,
                    accentRgba: 0x22C55EFF,
                    segments: [
                        LiveProgressSegment(length: 40, colorRgba: 0x22C55EFF),
                        LiveProgressSegment(length: 60, colorRgba: 0x3B82F6FF),
                    ],
                    milestones: [
                        LiveProgressMilestone(position: 0.5, colorRgba: 0xF59E0BFF),
                        LiveProgressMilestone(position: 1.0, colorRgba: nil),
                    ],
                    fillByProgress: true,
                    icons: LiveProgressIcons(tracker: "res://drawable/car", start: nil, end: "res://drawable/pin")
                ),
                timer: LiveTimer(targetUnixMs: 1_700_000_180_000, countDown: true),
                staleAfterEpochS: 1_700_000_600,
                dismissAfterEpochS: 1_700_000_900,
                kind: "delivery",
                stateBytes: [0x01, 0x02, 0xFE, 0xFF]
            )
        )
        var writer = WireWriter()
        try request.encodeWire(into: &writer)
        var reader = WireReader(writer.bytes)
        let decoded = try NotificationRequest.decodeWire(from: &reader)
        try reader.requireEnd()
        XCTAssertEqual(decoded, request)
    }

    func testLivePushTokenEventsEmitAndReplayOnSinkAttach() {
        let host = AppleNotificationsHost()
        let cap = SinkCapture()

        // Push tokens before sink attach are buffered; push-to-start retains only the latest.
        host.pushLivePushToStartTokenForTesting("aa00")
        host.pushLivePushToStartTokenForTesting("bb11")
        host.pushLiveTokenForTesting(id: "live-1", tokenHex: "deadbeef")

        host.setEventSink(makeSink(cap))
        host.pushLiveTokenForTesting(id: "live-1", tokenHex: "cafebabe")
        host.setEventSink(NvDirectEventSink(sink_ctx: nil, emit_fn: nil))

        let snap = cap.snapshot { ($0.livePushToStartTokens, $0.liveTokens) }
        XCTAssertEqual(snap.0, ["bb11"])
        XCTAssertEqual(snap.1.map(\.id), ["live-1", "live-1"])
        XCTAssertEqual(snap.1.map(\.tokenHex), ["deadbeef", "cafebabe"])
    }
}
