import CNvAbi
import Foundation
import NativeViewHost
import NativeViewNotificationsAppleCore
import NotificationsHybridAbi
import NotificationsPolicy

private typealias PermBox = NvCancellableRequestBox<NotificationPermission>
private typealias RegisterBox = NvCancellableRequestBox<PushRegistration>

private func checked(_ rc: Int32) throws {
    if rc != NV_NOTIFICATIONS_APPLE_OK {
        throw DirectError.status(rc)
    }
}

private func appleNotificationPermCallback(ctx: UnsafeMutableRawPointer?, status: Int32, permRaw: UInt8) {
    guard let ctx else { return }
    let box = Unmanaged<PermBox>.fromOpaque(ctx).takeRetainedValue()
    box.deliver(status == NV_NOTIFICATIONS_APPLE_OK
        ? .success(NotificationPermission(rawValue: permRaw) ?? .notDetermined)
        : .failure(.status(status)))
}

private func appleRegisterCallback(
    ctx: UnsafeMutableRawPointer?,
    status: Int32,
    token: NvNotificationsAppleStr,
    sandbox: UInt8
) {
    guard let ctx else { return }
    let box = Unmanaged<RegisterBox>.fromOpaque(ctx).takeRetainedValue()
    guard status == NV_NOTIFICATIONS_APPLE_OK, let hex = token.string else {
        box.deliver(.failure(.status(status == NV_NOTIFICATIONS_APPLE_OK ? ModStatus.ioError.rawValue : status)))
        return
    }
    box.deliver(.success(PushRegistration(transport: .apns, token: hex, sandbox: sandbox != 0)))
}

/// Apple (macOS / iOS / tvOS / watchOS / visionOS `UNUserNotificationCenter`) Swift 6 Direct-FFI
/// Notifications leaf, backed by the canonical `NativeViewNotificationsAppleCore` C/ObjC core.
///
/// Remote push needs the application delegate to forward its callbacks through
/// ``NvApplePushDelegateBridge``.
public final class AppleNotificationsHost: HybridNotificationsHost, Sendable {
    private let rawHandle: NvOpaqueHandle
    private let eventQueue: AppleNotificationsEventQueue
    private let eventQueueCtx: NvOpaqueHandle
    private let permRequests = NvCancellableRequestTracker<NotificationPermission>()
    private let pushRequests = NvCancellableRequestTracker<PushRegistration>()
    /// `requestId` -> core sequence number of in-flight async requests (bounded), for `cancel`.
    private let coreRequests = NvLockedState<[(requestId: UInt64, seq: UInt64)]>([])
    private var raw: OpaquePointer { rawHandle.raw }

    /// Returns `true` when the running process has a valid `NSBundle.mainBundle.bundleIdentifier`.
    public static var isBundled: Bool {
        nv_notifications_apple_is_bundled() != 0
    }

    public init() {
        let queue = AppleNotificationsEventQueue()
        let ctx = Unmanaged.passRetained(queue).toOpaque()
        var callbacks = AppleNotificationsCallbacks.make(ctx)
        guard let handle = nv_notifications_apple_create(&callbacks) else {
            Unmanaged<AppleNotificationsEventQueue>.fromOpaque(ctx).release()
            preconditionFailure("nv_notifications_apple_create returned null")
        }
        self.rawHandle = NvOpaqueHandle(handle)
        self.eventQueue = queue
        self.eventQueueCtx = NvOpaqueHandle(OpaquePointer(ctx))
    }

    deinit {
        eventQueue.setEventSink(NvDirectEventSink(sink_ctx: nil, emit_fn: nil))
        permRequests.markDestroyed()
        pushRequests.markDestroyed()
        // Blocks until in-flight core callbacks finish before releasing `eventQueueCtx`.
        nv_notifications_apple_destroy(rawHandle.raw)
        Unmanaged<AppleNotificationsEventQueue>.fromOpaque(UnsafeRawPointer(eventQueueCtx.raw)).release()
    }

    /// Attaches or detaches the Direct-FFI push event sink. Attaching replays events that arrived
    /// while no sink was bound (cold-launch taps, early pushes, the current push token); detaching
    /// blocks until in-flight emits on other threads complete.
    public func setEventSink(_ sink: NvDirectEventSink) {
        eventQueue.setEventSink(sink)
    }

    /// Internal test hook driving the exact OS ingress path without UserNotifications.
    internal func ingestEventForTesting(_ event: NvNotificationsAppleEvent) {
        eventQueue.ingest(event)
    }

    /// Internal test hook: the bookkeeping `unregisterPush` performs after the OS call succeeded.
    internal func clearPushRegistrationForTesting() {
        eventQueue.clearRegistration()
    }

    internal func registerPermissionForTesting(
        requestId: UInt64,
        completion: @escaping @Sendable (Result<NotificationPermission, DirectError>) -> Void
    ) -> UnsafeMutableRawPointer? {
        permRequests.registerOrSuppress(requestId: requestId, completion: completion)
            .map { Unmanaged.passRetained($0).toOpaque() }
    }

    internal static func completePermissionForTesting(ctx: UnsafeMutableRawPointer?, status: Int32, permRaw: UInt8) {
        appleNotificationPermCallback(ctx: ctx, status: status, permRaw: permRaw)
    }

    public func capabilities(surface: NvSurfaceToken) throws -> NotificationsCapabilities {
        _ = surface
        var caps = NvNotificationsAppleCapabilities()
        nv_notifications_apple_capabilities(&caps)
        return NotificationsCapabilities(
            supportsScheduling: caps.supports_scheduling != 0,
            supportsRepeatingSchedule: caps.supports_repeating_schedule != 0,
            supportsActionButtons: caps.supports_action_buttons != 0,
            supportsInlineReply: caps.supports_inline_reply != 0,
            supportsAttachments: caps.supports_attachments != 0,
            supportsAppBadge: caps.supports_app_badge != 0,
            supportsRemotePush: caps.supports_remote_push != 0,
            supportsSilentPush: caps.supports_silent_push != 0,
            supportsForegroundPolicy: caps.supports_foreground_policy != 0,
            maxActions: caps.max_actions,
            maxAttachments: caps.max_attachments,
            pushTransport: PushTransportKind(rawValue: caps.push_transport) ?? .none
        )
    }

    public func checkPermission(surface: NvSurfaceToken) throws -> NotificationPermission {
        _ = surface
        var permRaw: UInt8 = 0
        try checked(nv_notifications_apple_check_permission(raw, &permRaw))
        return NotificationPermission(rawValue: permRaw) ?? .notDetermined
    }

    public func requestPermission(
        surface: NvSurfaceToken,
        requestId: UInt64,
        completion: @escaping @Sendable (Result<NotificationPermission, DirectError>) -> Void
    ) {
        _ = surface
        guard let box = permRequests.registerOrSuppress(requestId: requestId, completion: completion) else {
            return
        }
        let seq = nv_notifications_apple_request_permission(
            raw, appleNotificationPermCallback, Unmanaged.passRetained(box).toOpaque())
        trackCoreRequest(requestId: requestId, seq: seq)
    }

    public func scheduleOrShow(surface: NvSurfaceToken, request: NotificationRequest) throws {
        _ = surface
        try checked(withAppleShowRequest(request) { nv_notifications_apple_show(raw, $0) })
    }

    public func cancelNotification(surface: NvSurfaceToken, id: String) throws {
        _ = surface
        let bytes = Array(id.utf8)
        try checked(bytes.withUnsafeBufferPointer { nv_notifications_apple_cancel(raw, $0.baseAddress, $0.count) })
    }

    public func cancelAll(surface: NvSurfaceToken) throws {
        _ = surface
        try checked(nv_notifications_apple_cancel_all(raw))
    }

    public func listPending(surface: NvSurfaceToken) throws -> [PendingNotificationInfo] {
        _ = surface
        var out: [PendingNotificationInfo] = []
        try withUnsafeMutablePointer(to: &out) { ptr in
            try checked(nv_notifications_apple_list_pending(raw, { ctx, item in
                guard let ctx, let p = item?.pointee, let id = p.id.string else { return }
                ctx.assumingMemoryBound(to: [PendingNotificationInfo].self).pointee.append(PendingNotificationInfo(
                    id: id,
                    title: p.title.string ?? "",
                    channelId: p.channel_id.string,
                    nextFireUnixMs: p.next_fire_unix_ms >= 0 ? p.next_fire_unix_ms : nil,
                    repeats: p.repeats != 0
                ))
            }, ptr))
        }
        return out
    }

    public func listDelivered(surface: NvSurfaceToken) throws -> [String] {
        _ = surface
        var out: [String] = []
        try withUnsafeMutablePointer(to: &out) { ptr in
            try checked(nv_notifications_apple_list_delivered(raw, { ctx, id in
                guard let ctx, let s = id.string else { return }
                ctx.assumingMemoryBound(to: [String].self).pointee.append(s)
            }, ptr))
        }
        return out
    }

    /// Apple has no user-configurable channels: valid input reports `unsupported`, like every leaf
    /// without channels, after the same validation as the others.
    public func upsertChannel(surface: NvSurfaceToken, channel: NotificationChannelSpec) throws {
        _ = surface
        let valid = withUtf8(channel.id) { id in
            withUtf8(channel.name) { name in
                withUtf8(channel.description) { desc in
                    withUtf8(channel.groupId) { group in
                        nv_notif_validate_channel(
                            id.ptr, id.len, name.ptr, name.len, desc.ptr, desc.len, group.ptr, group.len) != 0
                    }
                }
            }
        }
        guard valid else { throw DirectError.status(ModStatus.invalidArg.rawValue) }
        throw DirectError.status(ModStatus.unsupported.rawValue)
    }

    public func deleteChannel(surface: NvSurfaceToken, channelId: String) throws {
        _ = surface
        guard withUtf8(channelId, { nv_notif_validate_channel_id($0.ptr, $0.len) != 0 }) else {
            throw DirectError.status(ModStatus.invalidArg.rawValue)
        }
        throw DirectError.status(ModStatus.unsupported.rawValue)
    }

    public func setBadgeCount(surface: NvSurfaceToken, count: UInt32?) throws {
        _ = surface
        try checked(nv_notifications_apple_set_badge_count(raw, count != nil ? 1 : 0, count ?? 0))
    }

    public func setForegroundPresentation(surface: NvSurfaceToken, policy: ForegroundPresentation) throws {
        _ = surface
        var flags: UInt8 = 0
        if policy.showBanner { flags |= UInt8(NV_NOTIFICATIONS_FG_BANNER) }
        if policy.playSound { flags |= UInt8(NV_NOTIFICATIONS_FG_SOUND) }
        if policy.updateBadge { flags |= UInt8(NV_NOTIFICATIONS_FG_BADGE) }
        if policy.addToList { flags |= UInt8(NV_NOTIFICATIONS_FG_LIST) }
        try checked(nv_notifications_apple_set_foreground_presentation(raw, flags))
    }

    public func registerPush(
        surface: NvSurfaceToken,
        requestId: UInt64,
        config: PushRegisterConfig,
        completion: @escaping @Sendable (Result<PushRegistration, DirectError>) -> Void
    ) {
        _ = surface
        let validConfig = withUtf8(config.vapidPublicKey) { vapid in
            withUtf8(config.serviceWorkerPath) { sw in
                nv_notif_validate_push_register_config(vapid.ptr, vapid.len, sw.ptr, sw.len) != 0
            }
        }
        guard validConfig else {
            completion(.failure(.status(ModStatus.invalidArg.rawValue)))
            return
        }
        guard let box = pushRequests.registerOrSuppress(requestId: requestId, completion: completion) else {
            return
        }
        let seq = nv_notifications_apple_register_push(
            raw, config.requestProvisional ? 1 : 0, appleRegisterCallback, Unmanaged.passRetained(box).toOpaque())
        trackCoreRequest(requestId: requestId, seq: seq)
    }

    public func unregisterPush(
        surface: NvSurfaceToken,
        requestId: UInt64,
        completion: @escaping @Sendable (Result<Void, DirectError>) -> Void
    ) {
        _ = (surface, requestId)
        let rc = nv_notifications_apple_unregister_push(raw)
        if rc == NV_NOTIFICATIONS_APPLE_OK {
            eventQueue.clearRegistration()
            completion(.success(()))
        } else {
            completion(.failure(.status(rc)))
        }
    }

    public func currentPushRegistration(surface: NvSurfaceToken) throws -> PushRegistration? {
        _ = surface
        return eventQueue.currentRegistration
    }

    public func pollEvents(surface: NvSurfaceToken) throws -> [NotificationEventRecord] {
        _ = surface
        return eventQueue.drainEvents()
    }

    public func pollPushMessages(surface: NvSurfaceToken) throws -> [PushMessageRecord] {
        _ = surface
        return eventQueue.drainPushes()
    }

    public func cancel(surface: NvSurfaceToken, requestId: UInt64) {
        _ = surface
        permRequests.cancel(requestId: requestId)
        pushRequests.cancel(requestId: requestId)
        let seqs: [UInt64] = coreRequests.withLock { list in
            let matched = list.filter { $0.requestId == requestId }.map(\.seq)
            list.removeAll { $0.requestId == requestId }
            return matched
        }
        // Frees the core's pending node (and its 30 s timer) now instead of at completion.
        for seq in seqs {
            nv_notifications_apple_cancel_request(raw, seq)
        }
    }

    private func trackCoreRequest(requestId: UInt64, seq: UInt64) {
        guard seq != 0 else { return }
        coreRequests.withLock { list in
            if list.count >= 256 { list.removeFirst(list.count - 255) }
            list.append((requestId, seq))
        }
    }
}

/// Borrowed UTF-8 view of an optional string (`ptr == nil` when absent) for the C validators.
private func withUtf8<R>(_ s: String?, _ body: ((ptr: UnsafePointer<UInt8>?, len: Int)) -> R) -> R {
    guard let s else { return body((nil, 0)) }
    var copy = s
    return copy.withUTF8 { buf in
        // A present-but-empty string still needs a non-nil pointer (absent and empty differ).
        withUnsafePointer(to: 0 as UInt8) { empty in
            body((buf.baseAddress ?? empty, buf.count))
        }
    }
}
