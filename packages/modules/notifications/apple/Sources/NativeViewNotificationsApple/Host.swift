import CNvAbi
import Darwin
import Foundation
import NativeViewHost
import NativeViewNotificationsAppleCore
import NotificationsHybridAbi
import NotificationsPolicy

private final class EmitTlsState {
    var owner: UInt = 0
    var depth: Int = 0
}

private enum EmitTls {
    private static let key: pthread_key_t = {
        var k: pthread_key_t = 0
        pthread_key_create(&k) { raw in
            Unmanaged<EmitTlsState>.fromOpaque(raw).release()
        }
        return k
    }()

    private static func currentState() -> EmitTlsState {
        if let raw = pthread_getspecific(key) {
            return Unmanaged<EmitTlsState>.fromOpaque(raw).takeUnretainedValue()
        }
        let state = EmitTlsState()
        pthread_setspecific(key, Unmanaged.passRetained(state).toOpaque())
        return state
    }

    static func depth(for owner: UInt) -> Int {
        guard let raw = pthread_getspecific(key) else { return 0 }
        let state = Unmanaged<EmitTlsState>.fromOpaque(raw).takeUnretainedValue()
        return state.owner == owner ? state.depth : 0
    }

    static func push(owner: UInt) -> (UInt, Int) {
        let state = currentState()
        let prev = (state.owner, state.depth)
        state.owner = owner
        state.depth = (prev.0 == owner) ? (prev.1 + 1) : 1
        return prev
    }

    static func pop(_ prev: (UInt, Int)) {
        let state = currentState()
        state.owner = prev.0
        state.depth = prev.1
    }
}

private final class AppleNotificationsEventQueue: @unchecked Sendable {
    private let mutex: UnsafeMutablePointer<pthread_mutex_t>
    private let cond: UnsafeMutablePointer<pthread_cond_t>
    private var events: [NotificationEventRecord] = []
    private var eventSink = NvDirectEventSink(sink_ctx: nil, emit_fn: nil)
    private var inFlightEmits: Int = 0
    private let maxPending: Int

    init(maxPending: Int = Int(NV_MAX_NOTIFICATION_PENDING_EVENTS)) {
        self.maxPending = max(1, maxPending)
        self.mutex = .allocate(capacity: 1)
        self.cond = .allocate(capacity: 1)
        pthread_mutex_init(self.mutex, nil)
        pthread_cond_init(self.cond, nil)
    }

    deinit {
        pthread_cond_destroy(cond)
        pthread_mutex_destroy(mutex)
        cond.deallocate()
        mutex.deallocate()
    }

    private var ownerAddr: UInt {
        UInt(bitPattern: ObjectIdentifier(self))
    }

    func setEventSink(_ sink: NvDirectEventSink) {
        let selfDepth = EmitTls.depth(for: ownerAddr)
        pthread_mutex_lock(mutex)
        let hadPrev = eventSink.emit_fn != nil
        eventSink = sink
        if hadPrev {
            while inFlightEmits > selfDepth {
                pthread_cond_wait(cond, mutex)
            }
        }
        pthread_mutex_unlock(mutex)
    }

    func push(kindRaw: UInt8, idBytes: UnsafePointer<UInt8>, idLen: Int, actionIndexRaw: UInt32) {
        guard nv_notif_validate_id(idBytes, idLen) != 0 else { return }
        guard let kind = NotificationEventKind(rawValue: kindRaw) else { return }
        let id = String(decoding: UnsafeBufferPointer(start: idBytes, count: idLen), as: UTF8.self)
        let actionIndex: UInt32? = (
            kind == .clicked &&
            actionIndexRaw != NV_NOTIFICATIONS_NO_ACTION_INDEX &&
            actionIndexRaw < UInt32(NV_MAX_NOTIFICATION_ACTION_LABELS)
        ) ? actionIndexRaw : nil
        let record = NotificationEventRecord(kind: kind, id: id, actionIndex: actionIndex)

        pthread_mutex_lock(mutex)
        if events.count >= maxPending {
            events.removeFirst(events.count - maxPending + 1)
        }
        events.append(record)
        let sink = eventSink
        if sink.emit_fn != nil {
            inFlightEmits += 1
        }
        pthread_mutex_unlock(mutex)

        if sink.emit_fn != nil {
            let prevTls = EmitTls.push(owner: ownerAddr)
            defer {
                EmitTls.pop(prevTls)
                pthread_mutex_lock(mutex)
                inFlightEmits -= 1
                pthread_cond_broadcast(cond)
                pthread_mutex_unlock(mutex)
            }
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
        pthread_mutex_lock(mutex)
        let out = events
        events.removeAll(keepingCapacity: true)
        pthread_mutex_unlock(mutex)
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
        if let superseded = active[requestId] {
            superseded.cancelled = true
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
    queue.push(kindRaw: kind, idBytes: idPtr, idLen: idLen, actionIndexRaw: actionIndex)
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

private func validateIdentifierBytes(_ bytes: [UInt8], maxBytes: Int) -> Bool {
    bytes.withUnsafeBufferPointer { buf in
        nv_notif_validate_identifier(buf.baseAddress, buf.count, maxBytes) != 0
    }
}

private func validateAndSanitizeUtf8(
    _ bytes: [UInt8],
    maxBytes: Int,
    requireVisible: Bool,
    allowBodyBreaks: Bool
) throws -> [UInt8] {
    let valid = bytes.withUnsafeBufferPointer { buf in
        nv_notif_validate_text(buf.baseAddress, buf.count, maxBytes, requireVisible ? 1 : 0) != 0
    }
    guard valid else {
        throw DirectError.status(ModStatus.invalidArg.rawValue)
    }
    if bytes.isEmpty { return [] }
    var out = [UInt8](repeating: 0, count: bytes.count)
    var outLen: Int = 0
    let ok = bytes.withUnsafeBufferPointer { srcBuf in
        out.withUnsafeMutableBufferPointer { dstBuf in
            if allowBodyBreaks {
                return nv_notif_sanitize_body(
                    srcBuf.baseAddress, srcBuf.count, dstBuf.baseAddress, dstBuf.count, &outLen
                ) != 0
            } else {
                return nv_notif_sanitize_single_line(
                    srcBuf.baseAddress, srcBuf.count, dstBuf.baseAddress, dstBuf.count, &outLen
                ) != 0
            }
        }
    }
    guard ok else {
        throw DirectError.status(ModStatus.invalidArg.rawValue)
    }
    if outLen < out.count {
        out.removeLast(out.count - outLen)
    }
    return out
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
    /// Blocks until any in-flight emits on other threads complete before returning.
    public func setEventSink(_ sink: NvDirectEventSink) {
        eventQueue.setEventSink(sink)
    }

    /// Internal test hook driving the exact ingress event callback path without OS notifications.
    internal func pushEventForTesting(
        kindRaw: UInt8,
        id: String,
        actionIndexRaw: UInt32 = NV_NOTIFICATIONS_NO_ACTION_INDEX
    ) {
        let bytes = Array(id.utf8)
        bytes.withUnsafeBufferPointer { buf in
            guard let base = buf.baseAddress else { return }
            eventQueue.push(kindRaw: kindRaw, idBytes: base, idLen: buf.count, actionIndexRaw: actionIndexRaw)
        }
    }

    /// Internal test hook verifying `ApplePermCancelState` duplicate-requestId superseding.
    internal func registerPermissionForTesting(
        requestId: UInt64,
        completion: @escaping @Sendable (Result<NotificationPermission, DirectError>) -> Void
    ) -> UnsafeMutableRawPointer? {
        guard let box = cancelState.registerOrSuppress(requestId: requestId, completion: completion) else {
            return nil
        }
        return Unmanaged.passRetained(box).toOpaque()
    }

    internal static func completePermissionForTesting(
        ctx: UnsafeMutableRawPointer?,
        status: Int32,
        permRaw: UInt8
    ) {
        appleNotificationPermCallback(ctx: ctx, status: status, permRaw: permRaw)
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
        guard validateIdentifierBytes(idBytes, maxBytes: Int(NV_MAX_NOTIFICATION_ID_BYTES)) else {
            throw DirectError.status(ModStatus.invalidArg.rawValue)
        }
        let titleBytes = try validateAndSanitizeUtf8(
            Array(request.title.utf8),
            maxBytes: Int(NV_MAX_NOTIFICATION_TITLE_BYTES),
            requireVisible: true,
            allowBodyBreaks: false
        )
        let bodyBytes = try validateAndSanitizeUtf8(
            Array(request.body.utf8),
            maxBytes: Int(NV_MAX_NOTIFICATION_BODY_BYTES),
            requireVisible: false,
            allowBodyBreaks: true
        )
        var subtitleBytes: [UInt8] = []
        if let rawSub = request.subtitle {
            let cleanSub = try validateAndSanitizeUtf8(
                Array(rawSub.utf8),
                maxBytes: Int(NV_MAX_NOTIFICATION_SUBTITLE_BYTES),
                requireVisible: false,
                allowBodyBreaks: false
            )
            let visible = cleanSub.withUnsafeBufferPointer { buf in
                nv_notif_has_visible_content(buf.baseAddress, buf.count) != 0
            }
            if visible {
                subtitleBytes = cleanSub
            }
        }
        var tagBytes: [UInt8] = []
        if let rawTag = request.tag {
            let candidate = Array(rawTag.utf8)
            guard validateIdentifierBytes(candidate, maxBytes: Int(NV_MAX_NOTIFICATION_TAG_BYTES)) else {
                throw DirectError.status(ModStatus.invalidArg.rawValue)
            }
            tagBytes = candidate
        }
        if request.actionLabels.count > Int(NV_MAX_NOTIFICATION_ACTION_LABELS) {
            throw DirectError.status(ModStatus.invalidArg.rawValue)
        }

        // Pack all validated & sanitized action label UTF-8 slices into one contiguous buffer.
        var flatActions: [UInt8] = []
        var actionOffsets: [Int] = []
        var actionLens: [Int] = []
        actionOffsets.reserveCapacity(request.actionLabels.count)
        actionLens.reserveCapacity(request.actionLabels.count)
        for label in request.actionLabels {
            let clean = try validateAndSanitizeUtf8(
                Array(label.utf8),
                maxBytes: Int(NV_MAX_NOTIFICATION_ACTION_LABEL_BYTES),
                requireVisible: true,
                allowBodyBreaks: false
            )
            actionOffsets.append(flatActions.count)
            actionLens.append(clean.count)
            flatActions.append(contentsOf: clean)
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
        guard validateIdentifierBytes(idBytes, maxBytes: Int(NV_MAX_NOTIFICATION_ID_BYTES)) else {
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
