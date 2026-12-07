import CNvAbi
import Foundation
import NativeViewHost
import NativeViewNotificationsAppleCore
import NotificationsHybridAbi
import NotificationsPolicy

private final class AppleNotificationsEventQueue: @unchecked Sendable {
    private let lock = NSLock()
    private var events: [NotificationEventRecord] = []
    private var eventSink = NvDirectEventSink(sink_ctx: nil, emit_fn: nil)
    private let maxPending: Int

    init(maxPending: Int = Int(NV_MAX_NOTIFICATION_PENDING_EVENTS)) {
        self.maxPending = max(1, maxPending)
    }

    func setEventSink(_ sink: NvDirectEventSink) {
        lock.lock()
        eventSink = sink
        lock.unlock()
    }

    func push(kindRaw: UInt8, id: String, actionIndexRaw: UInt32) {
        guard let kind = NotificationEventKind(rawValue: kindRaw) else { return }
        let actionIndex: UInt32? = (actionIndexRaw == NV_NOTIFICATIONS_NO_ACTION_INDEX)
            ? nil
            : actionIndexRaw
        let record = NotificationEventRecord(kind: kind, id: id, actionIndex: actionIndex)
        lock.lock()
        if events.count >= maxPending {
            events.removeFirst(events.count - maxPending + 1)
        }
        events.append(record)
        let sink = eventSink
        lock.unlock()
        if sink.emit_fn != nil {
            let broadcast = NvSurfaceToken(surface_id: 0, reload_gen: 0)
            switch kind {
            case .clicked:
                _ = NotificationsHostRegistration.emitClicked(
                    sink: sink, target: broadcast, id: id, actionIndex: actionIndex)
            case .dismissed:
                _ = NotificationsHostRegistration.emitDismissed(
                    sink: sink, target: broadcast, id: id)
            }
        }
    }

    func drain() -> [NotificationEventRecord] {
        lock.lock()
        let out = events
        events.removeAll(keepingCapacity: true)
        lock.unlock()
        return out
    }
}

private final class ApplePermCancelState: @unchecked Sendable {
    private static let maxCancelTombstones = 256
    let lock = NSLock()
    var destroyed = false
    var active: [UInt64: ApplePermCallbackBox] = [:]
    var cancelledTombstones: Set<UInt64> = []
    var cancelOrder: [UInt64] = []

    func registerOrSuppress(
        requestId: UInt64,
        completion: @escaping @Sendable (Result<NotificationPermission, DirectError>) -> Void
    ) -> ApplePermCallbackBox? {
        lock.lock()
        defer { lock.unlock() }
        if destroyed || cancelledTombstones.remove(requestId) != nil {
            return nil
        }
        let box = ApplePermCallbackBox(
            requestId: requestId,
            hostState: self,
            completion: completion
        )
        active[requestId] = box
        return box
    }

    func cancel(requestId: UInt64) {
        lock.lock()
        if let activeBox = active.removeValue(forKey: requestId) {
            activeBox.cancelled = true
            lock.unlock()
            return
        }
        if cancelledTombstones.insert(requestId).inserted {
            cancelOrder.append(requestId)
            if cancelOrder.count > Self.maxCancelTombstones {
                let evicted = cancelOrder.removeFirst()
                cancelledTombstones.remove(evicted)
            }
        }
        lock.unlock()
    }

    func markDestroyed() {
        lock.lock()
        destroyed = true
        for (_, box) in active {
            box.cancelled = true
        }
        active.removeAll()
        cancelledTombstones.removeAll()
        cancelOrder.removeAll()
        lock.unlock()
    }
}

private final class ApplePermCallbackBox: @unchecked Sendable {
    let requestId: UInt64
    let hostState: ApplePermCancelState
    let completion: @Sendable (Result<NotificationPermission, DirectError>) -> Void
    var cancelled = false

    init(
        requestId: UInt64,
        hostState: ApplePermCancelState,
        completion: @escaping @Sendable (Result<NotificationPermission, DirectError>) -> Void
    ) {
        self.requestId = requestId
        self.hostState = hostState
        self.completion = completion
    }
}

private func appleNotificationEventCallback(
    ctx: UnsafeMutableRawPointer?,
    kind: UInt8,
    idPtr: UnsafePointer<UInt8>?,
    idLen: Int,
    actionIndex: UInt32
) {
    guard let ctx, let idPtr, idLen > 0 else { return }
    let queue = Unmanaged<AppleNotificationsEventQueue>.fromOpaque(ctx).takeUnretainedValue()
    let id = String(decoding: UnsafeBufferPointer(start: idPtr, count: idLen), as: UTF8.self)
    queue.push(kindRaw: kind, id: id, actionIndexRaw: actionIndex)
}

private func appleNotificationPermCallback(
    ctx: UnsafeMutableRawPointer?,
    status: Int32,
    permRaw: UInt8
) {
    guard let ctx else { return }
    let box = Unmanaged<ApplePermCallbackBox>.fromOpaque(ctx).takeRetainedValue()
    let state = box.hostState
    state.lock.lock()
    if state.active[box.requestId] === box {
        state.active.removeValue(forKey: box.requestId)
    }
    let suppressed = box.cancelled || state.destroyed
    state.lock.unlock()
    if suppressed {
        return
    }
    if status == NV_NOTIFICATIONS_APPLE_OK {
        let perm = NotificationPermission(rawValue: permRaw) ?? .notDetermined
        box.completion(.success(perm))
    } else {
        box.completion(.failure(.status(status)))
    }
}

/// Apple (macOS / iOS / tvOS / watchOS / visionOS `UNUserNotificationCenter`) Swift 6 Direct-FFI
/// Notifications leaf, backed by the canonical `NativeViewNotificationsAppleCore` C/ObjC core.
public final class AppleNotificationsHost: HybridNotificationsHost, @unchecked Sendable {
    private let raw: OpaquePointer
    private let eventQueue: AppleNotificationsEventQueue
    private let eventQueueCtx: UnsafeMutableRawPointer
    private let cancelState = ApplePermCancelState()

    /// Returns `true` when the running process has a valid `NSBundle.mainBundle.bundleIdentifier`.
    public static var isBundled: Bool {
        nv_notifications_apple_is_bundled() != 0
    }

    public init() {
        let queue = AppleNotificationsEventQueue()
        let ctx = Unmanaged.passRetained(queue).toOpaque()
        guard let handle = nv_notifications_apple_create(appleNotificationEventCallback, ctx) else {
            Unmanaged<AppleNotificationsEventQueue>.fromOpaque(ctx).release()
            preconditionFailure("nv_notifications_apple_create returned null")
        }
        self.raw = handle
        self.eventQueue = queue
        self.eventQueueCtx = ctx
    }

    deinit {
        eventQueue.setEventSink(NvDirectEventSink(sink_ctx: nil, emit_fn: nil))
        cancelState.markDestroyed()
        // Blocks until all in-flight delegate callbacks finish before releasing `eventQueueCtx`.
        nv_notifications_apple_destroy(raw)
        Unmanaged<AppleNotificationsEventQueue>.fromOpaque(eventQueueCtx).release()
    }

    /// Attaches or detaches the Direct-FFI push event sink notified on click/dismiss events.
    public func setEventSink(_ sink: NvDirectEventSink) {
        eventQueue.setEventSink(sink)
    }

    public func checkPermission(surface: NvSurfaceToken) throws -> NotificationPermission {
        _ = surface
        var permRaw: UInt8 = 0
        let rc = nv_notifications_apple_check_permission(raw, &permRaw)
        if rc != NV_NOTIFICATIONS_APPLE_OK {
            throw DirectError.status(rc)
        }
        return NotificationPermission(rawValue: permRaw) ?? .notDetermined
    }

    public func requestPermission(
        surface: NvSurfaceToken,
        requestId: UInt64,
        completion: @escaping @Sendable (Result<NotificationPermission, DirectError>) -> Void
    ) {
        _ = surface
        guard let box = cancelState.registerOrSuppress(requestId: requestId, completion: completion) else {
            return
        }
        let ctx = Unmanaged.passRetained(box).toOpaque()
        nv_notifications_apple_request_permission(raw, appleNotificationPermCallback, ctx)
    }

    public func scheduleOrShow(surface: NvSurfaceToken, request: NotificationRequest) throws {
        _ = surface
        let idBytes = Array(request.id.utf8)
        if idBytes.isEmpty || idBytes.count > Int(NV_MAX_NOTIFICATION_ID_BYTES) {
            throw DirectError.status(ModStatus.invalidArg.rawValue)
        }
        if request.actionLabels.count > Int(NV_MAX_NOTIFICATION_ACTION_LABELS) {
            throw DirectError.status(ModStatus.invalidArg.rawValue)
        }

        let titleBytes = Array(request.title.utf8)
        let bodyBytes = Array(request.body.utf8)
        let subtitleBytes = request.subtitle.map { Array($0.utf8) } ?? []
        let tagBytes = request.tag.map { Array($0.utf8) } ?? []

        // Pack all action label UTF-8 slices into one contiguous buffer so pointers stay valid.
        var flatActions: [UInt8] = []
        var actionOffsets: [Int] = []
        var actionLens: [Int] = []
        actionOffsets.reserveCapacity(request.actionLabels.count)
        actionLens.reserveCapacity(request.actionLabels.count)
        for label in request.actionLabels {
            let bytes = label.utf8
            actionOffsets.append(flatActions.count)
            actionLens.append(bytes.count)
            flatActions.append(contentsOf: bytes)
        }

        let rc: Int32 = idBytes.withUnsafeBufferPointer { idBuf in
            titleBytes.withUnsafeBufferPointer { titleBuf in
                bodyBytes.withUnsafeBufferPointer { bodyBuf in
                    subtitleBytes.withUnsafeBufferPointer { subBuf in
                        tagBytes.withUnsafeBufferPointer { tagBuf in
                            flatActions.withUnsafeBufferPointer { flatBuf in
                                var ptrs: [UnsafePointer<UInt8>?] = []
                                ptrs.reserveCapacity(actionOffsets.count)
                                for i in 0..<actionOffsets.count {
                                    if actionLens[i] > 0, let base = flatBuf.baseAddress {
                                        ptrs.append(base.advanced(by: actionOffsets[i]))
                                    } else {
                                        ptrs.append(nil)
                                    }
                                }
                                return ptrs.withUnsafeBufferPointer { ptrsBuf in
                                    actionLens.withUnsafeBufferPointer { lensBuf in
                                        var cReq = NvNotificationsAppleShowRequest(
                                            id: idBuf.baseAddress,
                                            id_len: idBuf.count,
                                            title: titleBuf.isEmpty ? nil : titleBuf.baseAddress,
                                            title_len: titleBuf.count,
                                            body: bodyBuf.isEmpty ? nil : bodyBuf.baseAddress,
                                            body_len: bodyBuf.count,
                                            subtitle: subBuf.isEmpty ? nil : subBuf.baseAddress,
                                            subtitle_len: subBuf.count,
                                            tag: tagBuf.isEmpty ? nil : tagBuf.baseAddress,
                                            tag_len: tagBuf.count,
                                            urgency: request.urgency.rawValue,
                                            silent: request.silent ? 1 : 0,
                                            action_ptrs: ptrsBuf.isEmpty ? nil : ptrsBuf.baseAddress,
                                            action_lens: lensBuf.isEmpty ? nil : lensBuf.baseAddress,
                                            action_count: lensBuf.count
                                        )
                                        return nv_notifications_apple_show(raw, &cReq)
                                    }
                                }
                            }
                        }
                    }
                }
            }
        }
        if rc != NV_NOTIFICATIONS_APPLE_OK {
            throw DirectError.status(rc)
        }
    }

    public func cancelNotification(surface: NvSurfaceToken, id: String) throws {
        _ = surface
        let idBytes = Array(id.utf8)
        if idBytes.isEmpty || idBytes.count > Int(NV_MAX_NOTIFICATION_ID_BYTES) {
            throw DirectError.status(ModStatus.invalidArg.rawValue)
        }
        let rc = idBytes.withUnsafeBufferPointer { buf in
            nv_notifications_apple_cancel(raw, buf.baseAddress, buf.count)
        }
        if rc != NV_NOTIFICATIONS_APPLE_OK {
            throw DirectError.status(rc)
        }
    }

    public func cancelAll(surface: NvSurfaceToken) throws {
        _ = surface
        let rc = nv_notifications_apple_cancel_all(raw)
        if rc != NV_NOTIFICATIONS_APPLE_OK {
            throw DirectError.status(rc)
        }
    }

    public func pollEvents(surface: NvSurfaceToken) throws -> [NotificationEventRecord] {
        _ = surface
        return eventQueue.drain()
    }

    public func cancel(surface: NvSurfaceToken, requestId: UInt64) {
        _ = surface
        cancelState.cancel(requestId: requestId)
    }
}
