import CNvAbi
import Darwin
import Foundation
import NativeViewHost
import NativeViewNotificationsAppleCore
import NotificationsHybridAbi
import NotificationsPolicy

private final class EmitTlsStack {
    var owners: [UInt] = []
}

/// Per-thread stack of the queues whose emits are running on this thread (innermost last), so
/// `setEventSink` from inside `emit_fn` (directly, or via another queue's emit) only excludes this
/// queue's own frames and never self-deadlocks.
private enum EmitTls {
    private static let key: pthread_key_t = {
        var k: pthread_key_t = 0
        pthread_key_create(&k) { raw in
            Unmanaged<EmitTlsStack>.fromOpaque(raw).release()
        }
        return k
    }()

    private static func stack() -> EmitTlsStack {
        if let raw = pthread_getspecific(key) {
            return Unmanaged<EmitTlsStack>.fromOpaque(raw).takeUnretainedValue()
        }
        let state = EmitTlsStack()
        pthread_setspecific(key, Unmanaged.passRetained(state).toOpaque())
        return state
    }

    static func frames(of owner: UInt) -> Int {
        guard let raw = pthread_getspecific(key) else { return 0 }
        return Unmanaged<EmitTlsStack>.fromOpaque(raw).takeUnretainedValue().owners.lazy.filter { $0 == owner }.count
    }

    /// Reserves capacity first so `push` never allocates after an in-flight slot is taken.
    static func reserve() {
        let s = stack()
        s.owners.reserveCapacity(s.owners.count + 1)
    }

    static func push(_ owner: UInt) {
        stack().owners.append(owner)
    }

    static func pop() {
        _ = stack().owners.popLast()
    }
}

/// One Direct-FFI push event awaiting delivery to the event sink.
private enum Emission {
    case event(NotificationEventRecord)
    case push(PushMessageRecord)
    case token(PushRegistration)
    case livePushToken(id: String, tokenHex: String)
    case livePushToStartToken(tokenHex: String)
}

extension NvNotificationsAppleStr {
    /// Decoded UTF-8 string, or `nil` when the slice is absent.
    var string: String? {
        guard let ptr else { return nil }
        return String(decoding: UnsafeBufferPointer(start: ptr, count: len), as: UTF8.self)
    }

    var isValidNotificationId: Bool {
        nv_notif_validate_id(ptr, len) != 0
    }
}

private func decodeData(_ entries: UnsafePointer<NvNotificationsAppleDataEntry>?, _ count: Int) -> [NotificationDataEntry] {
    guard let entries, count > 0 else { return [] }
    return UnsafeBufferPointer(start: entries, count: min(count, Int(NV_MAX_NOTIFICATION_DATA_ENTRIES))).compactMap {
        guard nv_notif_validate_data_entry($0.key.ptr, $0.key.len, $0.value.ptr, $0.value.len) != 0,
              let key = $0.key.string else { return nil }
        return NotificationDataEntry(key: key, value: $0.value.string ?? "")
    }
}

/// Bounded FIFO of interaction events and push messages drained by `poll*`, plus Direct-FFI sink
/// fan-out. Emissions that arrive while no sink is attached (cold-launch taps, early pushes) are
/// replayed once a sink attaches.
final class AppleNotificationsEventQueue: @unchecked Sendable {
    private let mutex: UnsafeMutablePointer<pthread_mutex_t>
    private let cond: UnsafeMutablePointer<pthread_cond_t>
    private var events: [NotificationEventRecord] = []
    private var pushes: [PushMessageRecord] = []
    private var backlog: [Emission] = []
    private var registration: PushRegistration?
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

    /// Swaps the sink and blocks until every emit on other threads has returned (on every call, so
    /// a concurrent second clear cannot return while an emit started under the first sink still
    /// runs). Attaching replays the backlog collected while no sink was bound.
    func setEventSink(_ sink: NvDirectEventSink) {
        let ownFrames = EmitTls.frames(of: ownerAddr)
        pthread_mutex_lock(mutex)
        eventSink = sink
        while inFlightEmits > ownFrames {
            pthread_cond_wait(cond, mutex)
        }
        let replay = sink.emit_fn != nil ? backlog : []
        let retainedStartToken = sink.emit_fn != nil ? latestLivePushToStartToken : nil
        if sink.emit_fn != nil { backlog.removeAll() }
        pthread_mutex_unlock(mutex)
        var replayedStartToken = false
        for emission in replay {
            if case .livePushToStartToken = emission { replayedStartToken = true }
            emit(emission)
        }
        if !replayedStartToken, let token = retainedStartToken {
            emit(.livePushToStartToken(tokenHex: token))
        }
    }

    private func bounded<T>(_ list: inout [T], _ item: T) {
        if list.count >= maxPending {
            list.removeFirst(list.count - maxPending + 1)
        }
        list.append(item)
    }

    func pushEvent(_ record: NotificationEventRecord) {
        pthread_mutex_lock(mutex)
        bounded(&events, record)
        pthread_mutex_unlock(mutex)
        emit(.event(record))
    }

    func pushMessage(_ message: PushMessageRecord) {
        pthread_mutex_lock(mutex)
        bounded(&pushes, message)
        pthread_mutex_unlock(mutex)
        emit(.push(message))
    }

    func pushToken(_ reg: PushRegistration) {
        pthread_mutex_lock(mutex)
        registration = reg
        backlog.removeAll { if case .token = $0 { return true } else { return false } }
        pthread_mutex_unlock(mutex)
        emit(.token(reg))
    }

    func pushLiveToken(id: String, tokenHex: String) {
        guard !id.isEmpty, !tokenHex.isEmpty else { return }
        emit(.livePushToken(id: id, tokenHex: tokenHex))
    }

    private var latestLivePushToStartToken: String?

    func pushLivePushToStartToken(_ tokenHex: String) {
        guard !tokenHex.isEmpty else { return }
        pthread_mutex_lock(mutex)
        latestLivePushToStartToken = tokenHex
        backlog.removeAll { if case .livePushToStartToken = $0 { return true } else { return false } }
        pthread_mutex_unlock(mutex)
        emit(.livePushToStartToken(tokenHex: tokenHex))
    }

    /// Forgets the registration, including a not-yet-delivered `push_token_changed`.
    func clearRegistration() {
        pthread_mutex_lock(mutex)
        registration = nil
        backlog.removeAll { if case .token = $0 { return true } else { return false } }
        pthread_mutex_unlock(mutex)
    }

    var currentRegistration: PushRegistration? {
        pthread_mutex_lock(mutex)
        defer { pthread_mutex_unlock(mutex) }
        return registration
    }

    private func emit(_ emission: Emission) {
        EmitTls.reserve()
        pthread_mutex_lock(mutex)
        let sink = eventSink
        if sink.emit_fn == nil {
            bounded(&backlog, emission)
            pthread_mutex_unlock(mutex)
            return
        }
        inFlightEmits += 1
        pthread_mutex_unlock(mutex)

        EmitTls.push(ownerAddr)
        defer {
            EmitTls.pop()
            pthread_mutex_lock(mutex)
            inFlightEmits -= 1
            pthread_cond_broadcast(cond)
            pthread_mutex_unlock(mutex)
        }
        let broadcast = NvSurfaceToken(surface_id: 0, reload_gen: 0)
        switch emission {
        case .event(let record) where record.kind == .dismissed:
            _ = NotificationsHostRegistration.emitDismissed(sink: sink, target: broadcast, id: record.id)
        case .event(let record):
            _ = NotificationsHostRegistration.emitClicked(sink: sink, target: broadcast, event: record)
        case .push(let message):
            _ = NotificationsHostRegistration.emitPushReceived(sink: sink, target: broadcast, message: message)
        case .token(let reg):
            _ = NotificationsHostRegistration.emitPushTokenChanged(sink: sink, target: broadcast, registration: reg)
        case .livePushToken(let id, let tokenHex):
            _ = NotificationsHostRegistration.emitLivePushToken(sink: sink, target: broadcast, id: id, tokenHex: tokenHex)
        case .livePushToStartToken(let tokenHex):
            _ = NotificationsHostRegistration.emitLivePushToStartToken(sink: sink, target: broadcast, tokenHex: tokenHex)
        }
    }

    func drainEvents() -> [NotificationEventRecord] {
        pthread_mutex_lock(mutex)
        defer { pthread_mutex_unlock(mutex) }
        let out = events
        events.removeAll(keepingCapacity: true)
        return out
    }

    func drainPushes() -> [PushMessageRecord] {
        pthread_mutex_lock(mutex)
        defer { pthread_mutex_unlock(mutex) }
        let out = pushes
        pushes.removeAll(keepingCapacity: true)
        return out
    }

    /// Ingress filter shared by the OS callback and tests: drops invalid ids/kinds and clamps
    /// out-of-range action indices.
    func ingest(_ ev: NvNotificationsAppleEvent) {
        guard ev.id.isValidNotificationId, let id = ev.id.string,
              let kind = NotificationEventKind(rawValue: ev.kind) else { return }
        let dismissed = kind == .dismissed
        let actionIndex: UInt32? = (!dismissed && ev.action_index < UInt32(NV_MAX_NOTIFICATION_ACTIONS))
            ? ev.action_index : nil
        let actionId = dismissed ? nil : ev.action_id.string.flatMap {
            nv_notif_validate_action_id(ev.action_id.ptr, ev.action_id.len) != 0 ? $0 : nil
        }
        let url = ev.url.string.flatMap { nv_notif_validate_url(ev.url.ptr, ev.url.len) != 0 ? $0 : nil }
        pushEvent(NotificationEventRecord(
            kind: kind,
            id: id,
            actionId: actionId,
            actionIndex: actionIndex,
            replyText: kind == .replied ? (ev.reply_text.string ?? "") : nil,
            url: dismissed ? nil : url,
            data: dismissed ? [] : decodeData(ev.data, ev.data_count),
            isRemote: ev.is_remote != 0,
            // Dismissals never open the app; body taps always do.
            foreground: !dismissed && (ev.foreground != 0 || (kind == .clicked && actionIndex == nil && actionId == nil))
        ))
    }

    func ingest(_ msg: NvNotificationsApplePushMessage) {
        guard msg.id.isValidNotificationId, let id = msg.id.string else { return }
        pushMessage(PushMessageRecord(
            id: id,
            title: msg.title.string,
            body: msg.body.string,
            url: msg.url.string.flatMap { nv_notif_validate_url(msg.url.ptr, msg.url.len) != 0 ? $0 : nil },
            silent: msg.silent != 0,
            data: decodeData(msg.data, msg.data_count),
            receivedUnixMs: msg.received_unix_ms
        ))
    }

    func ingestToken(_ hex: NvNotificationsAppleStr, sandbox: UInt8) {
        guard let token = hex.string, !token.isEmpty else { return }
        pushToken(PushRegistration(transport: .apns, token: token, sandbox: sandbox != 0))
    }
}

/// C trampolines handed to `nv_notifications_apple_create`; `ctx` is the retained queue.
enum AppleNotificationsCallbacks {
    static func make(_ ctx: UnsafeMutableRawPointer) -> NvNotificationsAppleCallbacks {
        NvNotificationsAppleCallbacks(
            ctx: ctx,
            on_event: { ctx, ev in
                guard let ctx, let ev else { return }
                Unmanaged<AppleNotificationsEventQueue>.fromOpaque(ctx).takeUnretainedValue().ingest(ev.pointee)
            },
            on_push_token: { ctx, hex, sandbox in
                guard let ctx else { return }
                Unmanaged<AppleNotificationsEventQueue>.fromOpaque(ctx).takeUnretainedValue()
                    .ingestToken(hex, sandbox: sandbox)
            },
            on_push_message: { ctx, msg in
                guard let ctx, let msg else { return }
                Unmanaged<AppleNotificationsEventQueue>.fromOpaque(ctx).takeUnretainedValue().ingest(msg.pointee)
            }
        )
    }
}
