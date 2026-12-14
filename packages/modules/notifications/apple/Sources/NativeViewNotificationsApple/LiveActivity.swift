#if canImport(ActivityKit) && os(iOS)
@preconcurrency import ActivityKit
import Foundation
import NativeViewHost
import SwiftUI
#if canImport(WidgetKit)
import WidgetKit
#endif

@available(iOS 16.1, *)
public struct NvLiveNotificationAttributes: ActivityAttributes, Sendable {
    public struct ProgressSegment: Codable, Hashable, Sendable {
        public var length: UInt32
        public var colorRgba: UInt32

        public init(length: UInt32, colorRgba: UInt32) {
            self.length = length
            self.colorRgba = colorRgba
        }
    }

    public struct ProgressMilestone: Codable, Hashable, Sendable {
        public var position: Float
        public var colorRgba: UInt32?

        public init(position: Float, colorRgba: UInt32? = nil) {
            self.position = position
            self.colorRgba = colorRgba
        }
    }

    public struct ProgressState: Codable, Hashable, Sendable {
        public var value: Float?
        public var accentRgba: UInt32?
        public var segments: [ProgressSegment]
        public var milestones: [ProgressMilestone]
        public var fillByProgress: Bool?

        public init(
            value: Float? = nil,
            accentRgba: UInt32? = nil,
            segments: [ProgressSegment] = [],
            milestones: [ProgressMilestone] = [],
            fillByProgress: Bool? = nil
        ) {
            self.value = value
            self.accentRgba = accentRgba
            self.segments = segments
            self.milestones = milestones
            self.fillByProgress = fillByProgress
        }
    }

    public struct TimerState: Codable, Hashable, Sendable {
        public var targetUnixMs: Int64
        public var countDown: Bool

        public init(targetUnixMs: Int64, countDown: Bool) {
            self.targetUnixMs = targetUnixMs
            self.countDown = countDown
        }
    }

    public struct ContentState: Codable, Hashable, Sendable {
        public var title: String
        public var body: String
        public var subtitle: String?
        public var compactLabel: String?
        public var progress: ProgressState?
        public var timer: TimerState?
        public var url: String?
        public var rev: UInt64
        public var ended: Bool
        public var stateBytes: Data?

        public init(
            title: String,
            body: String = "",
            subtitle: String? = nil,
            compactLabel: String? = nil,
            progress: ProgressState? = nil,
            timer: TimerState? = nil,
            url: String? = nil,
            rev: UInt64 = 0,
            ended: Bool = false,
            stateBytes: Data? = nil
        ) {
            self.title = title
            self.body = body
            self.subtitle = subtitle
            self.compactLabel = compactLabel
            self.progress = progress
            self.timer = timer
            self.url = url
            self.rev = rev
            self.ended = ended
            self.stateBytes = stateBytes
        }
    }

    public var id: String
    public var kind: String?

    public init(id: String, kind: String? = nil) {
        self.id = id
        self.kind = kind
    }
}

@available(iOS 16.1, *)
private extension Color {
    init(nvRgba: UInt32) {
        let r = Double((nvRgba >> 24) & 0xFF) / 255.0
        let g = Double((nvRgba >> 16) & 0xFF) / 255.0
        let b = Double((nvRgba >> 8) & 0xFF) / 255.0
        let a = Double(nvRgba & 0xFF) / 255.0
        self.init(.sRGB, red: r, green: g, blue: b, opacity: a)
    }
}

/// Built-in SwiftUI view for `NvLiveNotificationAttributes` lock-screen and Dynamic Island
/// expanded presentations.
@available(iOS 16.1, *)
public struct LiveSessionView: View {
    public let attributes: NvLiveNotificationAttributes
    public let state: NvLiveNotificationAttributes.ContentState

    public init(
        attributes: NvLiveNotificationAttributes,
        state: NvLiveNotificationAttributes.ContentState
    ) {
        self.attributes = attributes
        self.state = state
    }

    private var accentColor: Color {
        if let rgba = state.progress?.accentRgba {
            return Color(nvRgba: rgba)
        }
        return .accentColor
    }

    public var body: some View {
        VStack(alignment: .leading, spacing: 8) {
            HStack(alignment: .firstTextBaseline, spacing: 8) {
                VStack(alignment: .leading, spacing: 2) {
                    Text(state.title)
                        .font(.headline)
                        .lineLimit(1)
                    if let subtitle = state.subtitle, !subtitle.isEmpty {
                        Text(subtitle)
                            .font(.subheadline)
                            .foregroundStyle(.secondary)
                            .lineLimit(1)
                    }
                }
                Spacer(minLength: 4)
                if let compact = state.compactLabel, !compact.isEmpty {
                    Text(compact)
                        .font(.caption.weight(.semibold))
                        .padding(.horizontal, 8)
                        .padding(.vertical, 3)
                        .background(accentColor.opacity(0.18), in: Capsule())
                        .foregroundStyle(accentColor)
                        .lineLimit(1)
                }
                if let timer = state.timer {
                    let targetDate = Date(timeIntervalSince1970: Double(timer.targetUnixMs) / 1000.0)
                    Group {
                        if timer.countDown {
                            let now = Date()
                            if targetDate > now {
                                Text(timerInterval: now...targetDate, countsDown: true)
                            } else {
                                Text("0:00")
                            }
                        } else {
                            Text(targetDate, style: .timer)
                        }
                    }
                    .font(.caption.monospacedDigit().weight(.semibold))
                    .foregroundStyle(.secondary)
                    .multilineTextAlignment(.trailing)
                }
            }

            if !state.body.isEmpty {
                Text(state.body)
                    .font(.caption)
                    .foregroundStyle(.secondary)
                    .lineLimit(2)
            }

            if let progress = state.progress {
                LiveProgressTrackView(progress: progress, defaultAccent: accentColor)
            }
        }
        .padding(.horizontal, 16)
        .padding(.vertical, 12)
        #if canImport(WidgetKit)
        .widgetURL(state.url.flatMap(URL.init(string:)))
        #endif
    }
}

@available(iOS 16.1, *)
private struct LiveProgressTrackView: View {
    let progress: NvLiveNotificationAttributes.ProgressState
    let defaultAccent: Color

    var body: some View {
        if let rawValue = progress.value {
            let clamped = CGFloat(min(1.0, max(0.0, rawValue)))
            GeometryReader { geo in
                let width = max(1, geo.size.width)
                let height: CGFloat = 6
                ZStack(alignment: .leading) {
                    if progress.segments.isEmpty {
                        Capsule()
                            .fill(Color.secondary.opacity(0.22))
                            .frame(height: height)
                        Capsule()
                            .fill(defaultAccent)
                            .frame(width: width * clamped, height: height)
                    } else {
                        segmentedTrack(width: width, height: height, clamped: clamped)
                    }
                    ForEach(Array(progress.milestones.enumerated()), id: \.offset) { _, ms in
                        let pos = CGFloat(min(1.0, max(0.0, ms.position)))
                        let dotColor = ms.colorRgba.map(Color.init(nvRgba:)) ?? defaultAccent
                        Circle()
                            .fill(dotColor)
                            .overlay(Circle().stroke(Color.white.opacity(0.9), lineWidth: 1))
                            .frame(width: 9, height: 9)
                            .offset(x: max(0, min(width - 9, width * pos - 4.5)))
                    }
                }
                .frame(height: 10)
            }
            .frame(height: 10)
        } else {
            ProgressView()
                .progressViewStyle(.linear)
                .tint(defaultAccent)
        }
    }

    @ViewBuilder
    private func segmentedTrack(width: CGFloat, height: CGFloat, clamped: CGFloat) -> some View {
        let total = max(1.0, progress.segments.reduce(0.0) { $0 + Double($1.length) })
        let fillByProgress = progress.fillByProgress ?? true
        HStack(spacing: 2) {
            ForEach(Array(progress.segments.enumerated()), id: \.offset) { idx, seg in
                let frac = Double(seg.length) / total
                let segStart = progress.segments[..<idx].reduce(0.0) { $0 + Double($1.length) } / total
                let segEnd = segStart + frac
                let segColor = Color(nvRgba: seg.colorRgba)
                let isReached = !fillByProgress || Double(clamped) >= segStart
                let opacity: Double = (!fillByProgress || Double(clamped) >= segEnd) ? 1.0 : (isReached ? 0.75 : 0.25)
                Capsule()
                    .fill(segColor.opacity(opacity))
                    .frame(width: max(2, (width - CGFloat(max(0, progress.segments.count - 1)) * 2) * CGFloat(frac)),
                           height: height)
            }
        }
    }
}

@available(iOS 16.1, *)
private func hexEncode(_ data: Data) -> String {
    data.map { String(format: "%02x", $0) }.joined()
}

@available(iOS 16.1, *)
private struct ActivityBox: @unchecked Sendable {
    let activity: Activity<NvLiveNotificationAttributes>
}

@available(iOS 16.1, *)
private func isLiveActivityActive(_ activity: Activity<NvLiveNotificationAttributes>) -> Bool {
    if activity.activityState == .active { return true }
    if #available(iOS 16.2, *) {
        return activity.activityState == .stale
    }
    return false
}

@available(iOS 16.1, *)
private func endActivityImmediately(_ box: ActivityBox) {
    Task.detached {
        if #available(iOS 16.2, *) {
            await box.activity.end(nil, dismissalPolicy: .immediate)
        } else {
            await box.activity.end(dismissalPolicy: .immediate)
        }
    }
}

@available(iOS 16.1, *)
final class LiveActivityManager: Sendable {
    private struct State {
        var lastRevs: [String: UInt64] = [:]
        var activities: [String: ActivityBox] = [:]
        var tokenTasks: [String: Task<Void, Never>] = [:]
        var pushToStartTask: Task<Void, Never>?
    }

    private let state = NvLockedState<State>(State())
    private let eventQueue: AppleNotificationsEventQueue

    init(eventQueue: AppleNotificationsEventQueue) {
        self.eventQueue = eventQueue
        if #available(iOS 17.2, *) {
            let queue = eventQueue
            let task = Task.detached {
                for await tokenData in Activity<NvLiveNotificationAttributes>.pushToStartTokenUpdates {
                    if Task.isCancelled { break }
                    let hex = hexEncode(tokenData)
                    if !hex.isEmpty {
                        queue.pushLivePushToStartToken(hex)
                    }
                }
            }
            state.withLock { $0.pushToStartTask = task }
        }
    }

    deinit {
        let tasks = state.withLock { s -> [Task<Void, Never>] in
            var all = Array(s.tokenTasks.values)
            if let pts = s.pushToStartTask { all.append(pts) }
            s.tokenTasks.removeAll()
            s.pushToStartTask = nil
            return all
        }
        for t in tasks { t.cancel() }
    }

    static var isEnabled: Bool {
        ActivityAuthorizationInfo().areActivitiesEnabled
    }

    /// Handles a live notification via ActivityKit. Returns `true` if handled (or ignored as stale),
    /// or `false` when ActivityKit is disabled/unavailable so the caller falls back to `UNUserNotificationCenter`.
    func handleShow(_ request: NotificationRequest, live: LiveNotification) -> Bool {
        guard Self.isEnabled else { return false }

        let prevRev: UInt64? = state.withLock { s in s.lastRevs[request.id] }
        if let prevRev, live.rev < prevRev {
            return true
        }

        let contentState = Self.makeContentState(request: request, live: live)
        let staleDate = live.staleAfterEpochS.map { Date(timeIntervalSince1970: TimeInterval($0)) }
        let existing = findActivity(id: request.id)

        if live.phase == .ended {
            state.withLock { s in s.lastRevs[request.id] = live.rev }
            guard let box = existing else { return true }
            let policy: ActivityUIDismissalPolicy = {
                if let epochS = live.dismissAfterEpochS {
                    let date = Date(timeIntervalSince1970: TimeInterval(epochS))
                    return date <= Date() ? .immediate : .after(date)
                }
                return .default
            }()
            removeTracking(id: request.id, clearRev: false)
            Task.detached {
                if #available(iOS 16.2, *) {
                    let content = ActivityContent(state: contentState, staleDate: staleDate)
                    await box.activity.end(content, dismissalPolicy: policy)
                } else {
                    await box.activity.end(using: contentState, dismissalPolicy: policy)
                }
            }
            return true
        }

        if let box = existing, isLiveActivityActive(box.activity) {
            state.withLock { s in s.lastRevs[request.id] = live.rev }
            Task.detached {
                if #available(iOS 16.2, *) {
                    let content = ActivityContent(state: contentState, staleDate: staleDate)
                    await box.activity.update(content)
                } else {
                    await box.activity.update(using: contentState)
                }
            }
            return true
        }

        let attributes = NvLiveNotificationAttributes(id: request.id, kind: live.kind)
        do {
            let activity: Activity<NvLiveNotificationAttributes>
            if #available(iOS 16.2, *) {
                let content = ActivityContent(state: contentState, staleDate: staleDate)
                activity = try Activity.request(attributes: attributes, content: content, pushType: .token)
            } else {
                activity = try Activity.request(attributes: attributes, contentState: contentState, pushType: .token)
            }
            state.withLock { s in s.lastRevs[request.id] = live.rev }
            observePushToken(id: request.id, box: ActivityBox(activity: activity))
            return true
        } catch {
            // ActivityKit failed (e.g. missing NSSupportsLiveActivities or limit exceeded): fall back.
            return false
        }
    }

    func cancel(id: String) {
        let box = findActivity(id: id)
        removeTracking(id: id, clearRev: true)
        guard let box else { return }
        endActivityImmediately(box)
    }

    func cancelAll() {
        let (tracked, tasks) = state.withLock { s -> ([ActivityBox], [Task<Void, Never>]) in
            let acts = Array(s.activities.values)
            let ts = Array(s.tokenTasks.values)
            s.lastRevs.removeAll()
            s.activities.removeAll()
            s.tokenTasks.removeAll()
            return (acts, ts)
        }
        for t in tasks { t.cancel() }
        var seen = Set<String>()
        var toEnd: [ActivityBox] = []
        for b in tracked + Activity<NvLiveNotificationAttributes>.activities.map(ActivityBox.init) {
            if seen.insert(b.activity.id).inserted { toEnd.append(b) }
        }
        for box in toEnd {
            endActivityImmediately(box)
        }
    }

    private func findActivity(id: String) -> ActivityBox? {
        if let cached = state.withLock({ $0.activities[id] }) {
            return cached
        }
        return Activity<NvLiveNotificationAttributes>.activities
            .first { $0.attributes.id == id }
            .map(ActivityBox.init)
    }

    private func removeTracking(id: String, clearRev: Bool) {
        let task = state.withLock { s -> Task<Void, Never>? in
            if clearRev { s.lastRevs.removeValue(forKey: id) }
            s.activities.removeValue(forKey: id)
            return s.tokenTasks.removeValue(forKey: id)
        }
        task?.cancel()
    }

    private func observePushToken(id: String, box: ActivityBox) {
        let queue = eventQueue
        let task = Task.detached {
            for await tokenData in box.activity.pushTokenUpdates {
                if Task.isCancelled { break }
                let hex = hexEncode(tokenData)
                if !hex.isEmpty {
                    queue.pushLiveToken(id: id, tokenHex: hex)
                }
            }
        }
        let old = state.withLock { s -> Task<Void, Never>? in
            s.activities[id] = box
            let prev = s.tokenTasks[id]
            s.tokenTasks[id] = task
            return prev
        }
        old?.cancel()
    }

    private static func makeContentState(
        request: NotificationRequest,
        live: LiveNotification
    ) -> NvLiveNotificationAttributes.ContentState {
        let progressState: NvLiveNotificationAttributes.ProgressState? = live.progress.map { p in
            NvLiveNotificationAttributes.ProgressState(
                value: p.value,
                accentRgba: p.accentRgba,
                segments: p.segments.map { .init(length: $0.length, colorRgba: $0.colorRgba) },
                milestones: p.milestones.map { .init(position: $0.position, colorRgba: $0.colorRgba) },
                fillByProgress: p.fillByProgress
            )
        }
        let timerState: NvLiveNotificationAttributes.TimerState? = live.timer.map {
            .init(targetUnixMs: $0.targetUnixMs, countDown: $0.countDown)
        }
        return NvLiveNotificationAttributes.ContentState(
            title: request.title,
            body: request.body,
            subtitle: request.subtitle,
            compactLabel: live.compactLabel,
            progress: progressState,
            timer: timerState,
            url: request.url,
            rev: live.rev,
            ended: live.phase == .ended,
            stateBytes: live.stateBytes.isEmpty ? nil : Data(live.stateBytes)
        )
    }
}
#endif
