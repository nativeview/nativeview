import CNvAbi
import Foundation
import NativeViewHost
@_exported import NativeViewWidgetsSharedApple

/// Thread-safe event sink forwarder for `WidgetsHost` Direct-FFI events (`0x001D`).
public final class NvWidgetsEventEmitter: @unchecked Sendable {
    private let lock = NSLock()
    private var sink: NvDirectEventSink?
    private var target: NvSurfaceToken

    public init(
        sink: NvDirectEventSink? = nil,
        target: NvSurfaceToken = NvSurfaceToken(surface_id: 0, reload_gen: 0)
    ) {
        self.sink = sink
        self.target = target
    }

    public func attach(
        sink: NvDirectEventSink?,
        target: NvSurfaceToken = NvSurfaceToken(surface_id: 0, reload_gen: 0)
    ) {
        lock.lock()
        self.sink = sink
        self.target = target
        lock.unlock()
    }

    private func currentSink() -> (NvDirectEventSink, NvSurfaceToken)? {
        lock.lock()
        let pair = sink.map { ($0, target) }
        lock.unlock()
        return pair
    }

    @discardableResult
    public func emitWidgetsChanged() -> Int32 {
        guard let (s, t) = currentSink() else { return ModStatus.unsupported.rawValue }
        return WidgetsHostHostRegistration.emitWidgetsChanged(sink: s, target: t)
    }

    @discardableResult
    public func emitLiveActivityPushToken(activityId: String, tokenHex: String) -> Int32 {
        guard let (s, t) = currentSink() else { return ModStatus.unsupported.rawValue }
        return WidgetsHostHostRegistration.emitLiveActivityPushToken(
            sink: s,
            target: t,
            activityId: activityId,
            tokenHex: tokenHex
        )
    }

    @discardableResult
    public func emitLiveActivityPushToStartToken(tokenHex: String) -> Int32 {
        guard let (s, t) = currentSink() else { return ModStatus.unsupported.rawValue }
        return WidgetsHostHostRegistration.emitLiveActivityPushToStartToken(
            sink: s,
            target: t,
            tokenHex: tokenHex
        )
    }

    @discardableResult
    public func emitLiveActivityAction(activityId: String, actionId: String, url: String?) -> Int32 {
        guard let (s, t) = currentSink() else { return ModStatus.unsupported.rawValue }
        return WidgetsHostHostRegistration.emitLiveActivityAction(
            sink: s,
            target: t,
            activityId: activityId,
            actionId: actionId,
            url: url
        )
    }
}

/// Platform bridge for Live Activity lifecycle operations (injectable for testing on all platforms).
public protocol NvLiveActivityBridge: Sendable {
    func start(req: LiveActivityStartRequest, stateB64: String, emitter: NvWidgetsEventEmitter) throws -> String
    func update(req: LiveActivityUpdateRequest, stateB64: String) throws
    func end(req: LiveActivityEndRequest, finalStateB64: String) throws
    func capabilities() -> LiveActivityCapabilities
    func activeActivities() -> [ActiveLiveActivityInfo]
    func startObservingPushToStartTokens(emitter: NvWidgetsEventEmitter)
}

/// Honest non-iOS Live Activity bridge returning `NV_MOD_UNSUPPORTED` on every operation.
public struct UnsupportedLiveActivityBridge: NvLiveActivityBridge {
    public init() {}

    public func start(req _: LiveActivityStartRequest, stateB64 _: String, emitter _: NvWidgetsEventEmitter) throws -> String {
        throw DirectError.status(ModStatus.unsupported.rawValue)
    }

    public func update(req _: LiveActivityUpdateRequest, stateB64 _: String) throws {
        throw DirectError.status(ModStatus.unsupported.rawValue)
    }

    public func end(req _: LiveActivityEndRequest, finalStateB64 _: String) throws {
        throw DirectError.status(ModStatus.unsupported.rawValue)
    }

    public func capabilities() -> LiveActivityCapabilities {
        LiveActivityCapabilities(
            supported: false,
            enabled: false,
            promotedEnabled: false,
            supportsProgressStyle: false,
            supportsRemotePush: false,
            reserved0: 0,
            reserved1: 0,
            reserved2: 0
        )
    }

    public func activeActivities() -> [ActiveLiveActivityInfo] {
        []
    }

    public func startObservingPushToStartTokens(emitter _: NvWidgetsEventEmitter) {}
}

#if canImport(ActivityKit) && os(iOS)
import ActivityKit

/// Native iOS ActivityKit bridge managing `Activity<NvLiveActivityAttributes>` lifecycle and APNs push tokens.
public final class ActivityKitLiveActivityBridge: NvLiveActivityBridge, @unchecked Sendable {
    private let lock = NSLock()
    private var tokenTasks: [String: Task<Void, Never>] = [:]
    private var pushToStartTask: Task<Void, Never>?

    public init() {}

    deinit {
        lock.lock()
        let tasks = Array(tokenTasks.values)
        tokenTasks.removeAll()
        let startTask = pushToStartTask
        pushToStartTask = nil
        lock.unlock()
        for t in tasks { t.cancel() }
        startTask?.cancel()
    }

    public func start(
        req: LiveActivityStartRequest,
        stateB64: String,
        emitter: NvWidgetsEventEmitter
    ) throws -> String {
        guard ActivityAuthorizationInfo().areActivitiesEnabled else {
            throw DirectError.status(ModStatus.permissionDenied.rawValue)
        }
        let attributes = NvLiveActivityAttributes(kind: req.kind, instanceId: req.instanceId)
        let state = NvLiveActivityAttributes.ContentState(rev: req.rev, stateB64: stateB64)
        let staleDate = req.staleDateEpochS.map { Date(timeIntervalSince1970: Double($0)) }
        let content = ActivityContent(
            state: state,
            staleDate: staleDate,
            relevanceScore: req.relevanceScore
        )
        let activity: Activity<NvLiveActivityAttributes>
        do {
            activity = try Activity<NvLiveActivityAttributes>.request(
                attributes: attributes,
                content: content,
                pushType: .token
            )
        } catch {
            // Fall back to a local-only Live Activity when APNs push entitlement
            // (`aps-environment`) is absent (e.g. iOS Simulator or ad-hoc signed builds).
            do {
                activity = try Activity<NvLiveActivityAttributes>.request(
                    attributes: attributes,
                    content: content,
                    pushType: nil
                )
            } catch {
                throw DirectError.status(ModStatus.internalError.rawValue)
            }
        }

        let activityId = activity.id
        if let initial = activity.pushToken {
            emitter.emitLiveActivityPushToken(
                activityId: activityId,
                tokenHex: NvLiveActivityPayload.hexToken(initial)
            )
        }

        let observerTask = Task {
            for await tokenData in activity.pushTokenUpdates {
                if Task.isCancelled { break }
                emitter.emitLiveActivityPushToken(
                    activityId: activityId,
                    tokenHex: NvLiveActivityPayload.hexToken(tokenData)
                )
            }
        }
        lock.lock()
        tokenTasks[activityId]?.cancel()
        tokenTasks[activityId] = observerTask
        lock.unlock()
        return activityId
    }

    public func update(req: LiveActivityUpdateRequest, stateB64: String) throws {
        guard let activity = Activity<NvLiveActivityAttributes>.activities.first(where: { $0.id == req.activityId }) else {
            throw DirectError.status(ModStatus.notFound.rawValue)
        }
        let state = NvLiveActivityAttributes.ContentState(rev: req.rev, stateB64: stateB64)
        let staleDate = req.staleDateEpochS.map { Date(timeIntervalSince1970: Double($0)) }
        let content = ActivityContent(
            state: state,
            staleDate: staleDate,
            relevanceScore: req.relevanceScore
        )
        let sem = DispatchSemaphore(value: 0)
        Task.detached(priority: .userInitiated) {
            await activity.update(content)
            sem.signal()
        }
        if sem.wait(timeout: .now() + .seconds(10)) == .timedOut {
            throw DirectError.status(ModStatus.internalError.rawValue)
        }
    }

    public func end(req: LiveActivityEndRequest, finalStateB64: String) throws {
        guard let activity = Activity<NvLiveActivityAttributes>.activities.first(where: { $0.id == req.activityId }) else {
            throw DirectError.status(ModStatus.notFound.rawValue)
        }
        let state = NvLiveActivityAttributes.ContentState(rev: req.finalRev, stateB64: finalStateB64)
        let content = ActivityContent(state: state, staleDate: nil)
        let policy: ActivityUIDismissalPolicy
        switch req.dismissalPolicy {
        case .default:
            policy = .default
        case .immediate:
            policy = .immediate
        case .afterDate:
            if let epoch = req.dismissAfterEpochS {
                policy = .after(Date(timeIntervalSince1970: Double(epoch)))
            } else {
                policy = .default
            }
        }
        let sem = DispatchSemaphore(value: 0)
        Task.detached(priority: .userInitiated) {
            await activity.end(content, dismissalPolicy: policy)
            sem.signal()
        }
        if sem.wait(timeout: .now() + .seconds(10)) == .timedOut {
            throw DirectError.status(ModStatus.internalError.rawValue)
        }

        lock.lock()
        let task = tokenTasks.removeValue(forKey: req.activityId)
        lock.unlock()
        task?.cancel()
    }

    public func capabilities() -> LiveActivityCapabilities {
        let enabled = ActivityAuthorizationInfo().areActivitiesEnabled
        return LiveActivityCapabilities(
            supported: true,
            enabled: enabled,
            promotedEnabled: enabled,
            supportsProgressStyle: false,
            supportsRemotePush: true,
            reserved0: 0,
            reserved1: 0,
            reserved2: 0
        )
    }

    public func activeActivities() -> [ActiveLiveActivityInfo] {
        Activity<NvLiveActivityAttributes>.activities
            .filter { $0.activityState == .active || $0.activityState == .stale }
            .map { activity in
                ActiveLiveActivityInfo(
                    activityId: activity.id,
                    kind: activity.attributes.kind,
                    rev: activity.content.state.rev,
                    isPromoted: true
                )
            }
    }

    public func startObservingPushToStartTokens(emitter: NvWidgetsEventEmitter) {
        guard #available(iOS 17.2, *) else { return }
        lock.lock()
        if pushToStartTask != nil {
            lock.unlock()
            return
        }
        let task = Task {
            for await tokenData in Activity<NvLiveActivityAttributes>.pushToStartTokenUpdates {
                if Task.isCancelled { break }
                emitter.emitLiveActivityPushToStartToken(
                    tokenHex: NvLiveActivityPayload.hexToken(tokenData)
                )
            }
        }
        pushToStartTask = task
        lock.unlock()
    }
}
#endif
