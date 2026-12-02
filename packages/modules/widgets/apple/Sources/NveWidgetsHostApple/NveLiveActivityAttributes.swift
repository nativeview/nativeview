import CNveAbi
import Foundation
import NveHost

/// Shared validation & encoding utilities for Live Activity payloads across all Apple platforms.
///
/// Apple's APNs remote-update limit for Live Activities is 4,096 bytes. Enforcing a 2,400-byte raw
/// state cap guarantees 4/3x Base64 expansion stays at <= 3,200 bytes, leaving ~896 bytes for the
/// surrounding APNs `aps` / `attributes` / `alert` JSON envelope.
public enum NveLiveActivityPayload {
    /// Hard maximum raw domain `state_bytes` length (matching Rust `MAX_LIVE_ACTIVITY_STATE_BYTES`).
    public static let maxStateBytes: Int = 2_400

    /// Validates `stateBytes.count <= maxStateBytes` and encodes it as canonical Base64.
    public static func encodeStateB64(_ stateBytes: [UInt8]) throws(DirectError) -> String {
        guard stateBytes.count <= maxStateBytes else {
            throw .status(ModStatus.invalidArg.rawValue)
        }
        if stateBytes.isEmpty {
            return ""
        }
        return Data(stateBytes).base64EncodedString()
    }

    /// Decodes a Base64-encoded Live Activity state string, rejecting payloads over `maxStateBytes`.
    public static func decodeStateB64(_ stateB64: String) -> [UInt8]? {
        if stateB64.isEmpty {
            return []
        }
        guard let data = Data(base64Encoded: stateB64), data.count <= maxStateBytes else {
            return nil
        }
        return Array(data)
    }

    /// Formats a raw APNs device/push token as lowercase hexadecimal.
    public static func hexToken(_ data: Data) -> String {
        var out = String()
        out.reserveCapacity(data.count * 2)
        let hex: [Character] = Array("0123456789abcdef")
        for byte in data {
            out.append(hex[Int(byte >> 4)])
            out.append(hex[Int(byte & 0x0F)])
        }
        return out
    }
}

/// Thread-safe event sink forwarder for `WidgetsHost` Direct-FFI events (`0x001A`).
public final class NveWidgetsEventEmitter: @unchecked Sendable {
    private let lock = NSLock()
    private var sink: NveDirectEventSink?
    private var target: NveSurfaceToken

    public init(
        sink: NveDirectEventSink? = nil,
        target: NveSurfaceToken = NveSurfaceToken(surface_id: 0, reload_gen: 0)
    ) {
        self.sink = sink
        self.target = target
    }

    public func attach(
        sink: NveDirectEventSink?,
        target: NveSurfaceToken = NveSurfaceToken(surface_id: 0, reload_gen: 0)
    ) {
        lock.lock()
        self.sink = sink
        self.target = target
        lock.unlock()
    }

    private func currentSink() -> (NveDirectEventSink, NveSurfaceToken)? {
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
}

/// Platform bridge for Live Activity lifecycle operations (injectable for testing on all platforms).
public protocol NveLiveActivityBridge: Sendable {
    func start(req: LiveActivityStartRequest, stateB64: String, emitter: NveWidgetsEventEmitter) throws -> String
    func update(req: LiveActivityUpdateRequest, stateB64: String) throws
    func end(req: LiveActivityEndRequest, finalStateB64: String) throws
    func startObservingPushToStartTokens(emitter: NveWidgetsEventEmitter)
}

/// Honest non-iOS Live Activity bridge returning `NVE_MOD_UNSUPPORTED` on every operation.
public struct UnsupportedLiveActivityBridge: NveLiveActivityBridge {
    public init() {}

    public func start(req _: LiveActivityStartRequest, stateB64 _: String, emitter _: NveWidgetsEventEmitter) throws -> String {
        throw DirectError.status(ModStatus.unsupported.rawValue)
    }

    public func update(req _: LiveActivityUpdateRequest, stateB64 _: String) throws {
        throw DirectError.status(ModStatus.unsupported.rawValue)
    }

    public func end(req _: LiveActivityEndRequest, finalStateB64 _: String) throws {
        throw DirectError.status(ModStatus.unsupported.rawValue)
    }

    public func startObservingPushToStartTokens(emitter _: NveWidgetsEventEmitter) {}
}

#if canImport(ActivityKit) && os(iOS)
import ActivityKit

/// Generic `ActivityAttributes` supporting multiple Live Activity kinds and iOS 17.2+ Push-to-Start
/// with zero user-authored Swift attribute structs.
public struct NveLiveActivityAttributes: ActivityAttributes, Sendable {
    public struct ContentState: Codable, Hashable, Sendable {
        public var rev: UInt64
        public var stateB64: String

        public init(rev: UInt64, stateB64: String) {
            self.rev = rev
            self.stateB64 = stateB64
        }
    }

    public var kind: String
    public var instanceId: String

    public init(kind: String, instanceId: String) {
        self.kind = kind
        self.instanceId = instanceId
    }
}

/// Native iOS ActivityKit bridge managing `Activity<NveLiveActivityAttributes>` lifecycle and APNs push tokens.
public final class ActivityKitLiveActivityBridge: NveLiveActivityBridge, @unchecked Sendable {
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
        emitter: NveWidgetsEventEmitter
    ) throws -> String {
        guard ActivityAuthorizationInfo().areActivitiesEnabled else {
            throw DirectError.status(ModStatus.permissionDenied.rawValue)
        }
        let attributes = NveLiveActivityAttributes(kind: req.kind, instanceId: req.instanceId)
        let state = NveLiveActivityAttributes.ContentState(rev: req.rev, stateB64: stateB64)
        let staleDate = req.staleDateEpochS.map { Date(timeIntervalSince1970: Double($0)) }
        let content = ActivityContent(
            state: state,
            staleDate: staleDate,
            relevanceScore: req.relevanceScore
        )
        let activity: Activity<NveLiveActivityAttributes>
        do {
            activity = try Activity<NveLiveActivityAttributes>.request(
                attributes: attributes,
                content: content,
                pushType: .token
            )
        } catch {
            throw DirectError.status(ModStatus.internalError.rawValue)
        }

        let activityId = activity.id
        if let initial = activity.pushToken {
            emitter.emitLiveActivityPushToken(
                activityId: activityId,
                tokenHex: NveLiveActivityPayload.hexToken(initial)
            )
        }

        let observerTask = Task {
            for await tokenData in activity.pushTokenUpdates {
                if Task.isCancelled { break }
                emitter.emitLiveActivityPushToken(
                    activityId: activityId,
                    tokenHex: NveLiveActivityPayload.hexToken(tokenData)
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
        guard let activity = Activity<NveLiveActivityAttributes>.activities.first(where: { $0.id == req.activityId }) else {
            throw DirectError.status(ModStatus.notFound.rawValue)
        }
        let state = NveLiveActivityAttributes.ContentState(rev: req.rev, stateB64: stateB64)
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
        guard let activity = Activity<NveLiveActivityAttributes>.activities.first(where: { $0.id == req.activityId }) else {
            throw DirectError.status(ModStatus.notFound.rawValue)
        }
        let state = NveLiveActivityAttributes.ContentState(rev: req.finalRev, stateB64: finalStateB64)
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

    public func startObservingPushToStartTokens(emitter: NveWidgetsEventEmitter) {
        guard #available(iOS 17.2, *) else { return }
        lock.lock()
        if pushToStartTask != nil {
            lock.unlock()
            return
        }
        let task = Task {
            for await tokenData in Activity<NveLiveActivityAttributes>.pushToStartTokenUpdates {
                if Task.isCancelled { break }
                emitter.emitLiveActivityPushToStartToken(
                    tokenHex: NveLiveActivityPayload.hexToken(tokenData)
                )
            }
        }
        pushToStartTask = task
        lock.unlock()
    }
}
#endif
