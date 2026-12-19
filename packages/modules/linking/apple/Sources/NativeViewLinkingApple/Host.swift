import CNvAbi
import Darwin
import Foundation
import NativeViewHost
import NativeViewHostAbi
import NativeViewLinkingAppleCore

private final class LinkingEmitTlsState {
    var owner: UInt = 0
    var depth: Int = 0
}

private enum LinkingEmitTls {
    private static let key: pthread_key_t = {
        var k: pthread_key_t = 0
        pthread_key_create(&k) { raw in
            Unmanaged<LinkingEmitTlsState>.fromOpaque(raw).release()
        }
        return k
    }()

    private static func currentState() -> LinkingEmitTlsState {
        if let raw = pthread_getspecific(key) {
            return Unmanaged<LinkingEmitTlsState>.fromOpaque(raw).takeUnretainedValue()
        }
        let state = LinkingEmitTlsState()
        pthread_setspecific(key, Unmanaged.passRetained(state).toOpaque())
        return state
    }

    static func depth(for owner: UInt) -> Int {
        guard let raw = pthread_getspecific(key) else { return 0 }
        let state = Unmanaged<LinkingEmitTlsState>.fromOpaque(raw).takeUnretainedValue()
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

/// Structured URL policy rejection error returned by `validateOutgoingLinkingUrl`.
public enum LinkingUrlValidationError: Error, Equatable, Sendable {
    case empty
    case exceedsMaxBytes(actual: Int, max: Int)
    case controlOrWhitespace
    case missingScheme
    case invalidScheme
    case missingTarget
    case missingAuthority(scheme: String)
    case blockedScheme(String)
    case backslashBeforeQuery

    public var message: String {
        switch self {
        case .empty:
            return "URL must not be empty."
        case let .exceedsMaxBytes(actual, max):
            return "URL length \(actual) bytes exceeds NvDeepLinkPolicy.maxUrlBytes (\(max) bytes)."
        case .controlOrWhitespace:
            return "URL must not contain NUL, ASCII control bytes, or interior whitespace."
        case .missingScheme:
            return "URL must include a scheme followed by ':'."
        case .invalidScheme:
            return "URL scheme must match RFC 3986 ALPHA *( ALPHA / DIGIT / '+' / '-' / '.' )."
        case .missingTarget:
            return "URL must include a non-empty target after ':'."
        case let .missingAuthority(scheme):
            return "\(scheme) URL requires an authority host (e.g. \(scheme)://example.com)."
        case let .blockedScheme(scheme):
            return "Blocked URL scheme '\(scheme):' is refused by outgoing link policy."
        case .backslashBeforeQuery:
            return "URL authority/path must not contain backslashes before '?' or '#'."
        }
    }
}

/// Validates a deep link per `nativeview_linking::contract` via `NativeViewLinkingAppleCore`, returning the
/// trimmed URL or `nil`.
public func validateLinkingUrl(_ raw: String) -> String? {
    let bytes = Array(raw.utf8)
    var start: Int = 0
    var len: Int = 0
    let ok = bytes.withUnsafeBufferPointer { buf in
        nv_linking_apple_validate_url(
            buf.baseAddress,
            buf.count,
            NvDeepLinkPolicy.maxUrlBytes,
            &start,
            &len
        )
    }
    guard ok != 0 else { return nil }
    return String(decoding: bytes[start..<(start + len)], as: UTF8.self)
}

/// Validates an outgoing URL via single-source `NativeViewLinkingAppleCore` (`url_validate_c.h`),
/// enforcing `NvDeepLinkPolicy.maxUrlBytes`, HTTP(S) authority checks, and dangerous-scheme blocking.
public func validateOutgoingLinkingUrl(
    _ raw: String,
    denyBlockedSchemes: Bool = true
) -> Result<String, LinkingUrlValidationError> {
    let bytes = Array(raw.utf8)
    var start: Int = 0
    var len: Int = 0
    var colon: Int = 0
    let status = bytes.withUnsafeBufferPointer { buf in
        nv_linking_apple_validate_outgoing_url(
            buf.baseAddress,
            buf.count,
            NvDeepLinkPolicy.maxUrlBytes,
            denyBlockedSchemes ? 1 : 0,
            &start,
            &len,
            &colon
        )
    }

    switch UInt32(status) {
    case NV_LINKING_APPLE_URL_OK:
        let trimmed = String(decoding: bytes[start..<(start + len)], as: UTF8.self)
        let scheme = String(decoding: bytes[start..<(start + colon)], as: UTF8.self).lowercased()
        if scheme == "http" || scheme == "https" {
            guard let parsed = URL(string: trimmed), let host = parsed.host, !host.isEmpty else {
                return .failure(.missingAuthority(scheme: scheme))
            }
        }
        return .success(trimmed)
    case NV_LINKING_APPLE_URL_ERR_EMPTY:
        return .failure(.empty)
    case NV_LINKING_APPLE_URL_ERR_TOO_LONG:
        let trimmedLen = raw.trimmingCharacters(in: CharacterSet(charactersIn: " \t\n\u{0C}\r")).utf8.count
        return .failure(.exceedsMaxBytes(actual: trimmedLen, max: NvDeepLinkPolicy.maxUrlBytes))
    case NV_LINKING_APPLE_URL_ERR_CONTROL_OR_WHITESPACE:
        return .failure(.controlOrWhitespace)
    case NV_LINKING_APPLE_URL_ERR_MISSING_SCHEME:
        return .failure(.missingScheme)
    case NV_LINKING_APPLE_URL_ERR_INVALID_SCHEME:
        return .failure(.invalidScheme)
    case NV_LINKING_APPLE_URL_ERR_MISSING_TARGET:
        return .failure(.missingTarget)
    case NV_LINKING_APPLE_URL_ERR_MISSING_AUTHORITY:
        let scheme = String(decoding: bytes[start..<(start + colon)], as: UTF8.self).lowercased()
        return .failure(.missingAuthority(scheme: scheme))
    case NV_LINKING_APPLE_URL_ERR_BLOCKED_SCHEME:
        let scheme = String(decoding: bytes[start..<(start + colon)], as: UTF8.self).lowercased()
        return .failure(.blockedScheme(scheme))
    case NV_LINKING_APPLE_URL_ERR_BACKSLASH_BEFORE_QUERY:
        return .failure(.backslashBeforeQuery)
    default:
        return .failure(.invalidScheme)
    }
}

/// Thread-safe bounded FIFO of validated deep links backed directly by `libnv_runtime`'s Rust
/// `nv_linking_queue_*` C ABI through `NativeViewLinkingAppleCore` (zero duplicated C queue).
/// Lazily acquires the native queue handle on first use so hosts constructed before `dlopen` /
/// `AppleLinkingHost.bindRuntime(...)` activate cleanly once `libnv_runtime` is bound.
final class LinkingQueue: Sendable {
    static let capacity: Int = NvDeepLinkPolicy.maxPendingUrls

    private let raw: NvLockedState<NvOpaqueHandle?>

    init() {
        self.raw = NvLockedState(nv_linking_apple_queue_create().map(NvOpaqueHandle.init))
    }

    deinit {
        if let q = raw.value {
            nv_linking_apple_queue_destroy(q.raw)
        }
    }

    private func ensureRaw() -> OpaquePointer? {
        raw.withLock { handle in
            if handle == nil {
                handle = nv_linking_apple_queue_create().map(NvOpaqueHandle.init)
            }
            return handle
        }?.raw
    }

    var isAvailable: Bool {
        ensureRaw() != nil
    }

    var count: Int {
        guard let q = ensureRaw() else { return 0 }
        return nv_linking_apple_queue_len(q)
    }

    @discardableResult
    func enqueue(_ url: String, target: UInt32) -> Bool {
        guard let q = ensureRaw() else { return false }
        let bytes = Array(url.utf8)
        return bytes.withUnsafeBufferPointer { buf in
            nv_linking_apple_queue_enqueue(q, target, buf.baseAddress, buf.count, 0) != 0
        }
    }

    @discardableResult
    func enqueueLaunch(_ url: String, target: UInt32) -> Bool {
        guard let q = ensureRaw() else { return false }
        let bytes = Array(url.utf8)
        return bytes.withUnsafeBufferPointer { buf in
            nv_linking_apple_queue_enqueue(q, target, buf.baseAddress, buf.count, 1) != 0
        }
    }

    func take(surface: UInt32) -> String? {
        guard let q = ensureRaw() else { return nil }
        final class Box { var value: String? }
        let box = Box()
        let ctx = Unmanaged.passUnretained(box).toOpaque()
        let got = nv_linking_apple_queue_take(q, surface, { ctx, ptr, len in
            guard let ctx, let ptr else { return }
            let out = Unmanaged<Box>.fromOpaque(ctx).takeUnretainedValue()
            out.value = String(decoding: UnsafeBufferPointer(start: ptr, count: len), as: UTF8.self)
        }, ctx)
        return got != 0 ? box.value : nil
    }

    func discard(surface: UInt32) {
        guard let q = ensureRaw() else { return }
        nv_linking_apple_queue_discard_surface(q, surface)
    }
}

/// Native Apple Direct-FFI linking leaf (`NSWorkspace` / `UIApplication`) backed by
/// `NativeViewLinkingAppleCore`. The host forwards every inbound deep link (SwiftUI `.onOpenURL`,
/// `AppDelegate` / `SceneDelegate` callbacks) to `handleIncomingUrl`.
public final class AppleLinkingHost: LinkingProvider, @unchecked Sendable {
    /// Bounded incoming deep-link FIFO capacity enforced by `libnv_runtime`.
    public static let maxPendingUrls: Int = LinkingQueue.capacity

    /// Binds `NativeViewLinkingAppleCore` to an already-opened `libnv_runtime` `dlopen` handle
    /// (supports `RTLD_LOCAL` loads invisible to `dlsym(RTLD_DEFAULT, ...)`).
    @discardableResult
    public static func bindRuntime(handle: UnsafeMutableRawPointer?) -> Bool {
        nv_linking_apple_bind_runtime_handle(handle) != 0
    }

    /// Binds `NativeViewLinkingAppleCore` from any symbol address inside `libnv_runtime`
    /// (resolves the owning image via `dladdr` + `RTLD_NOLOAD`, supporting `RTLD_LOCAL` loads).
    @discardableResult
    public static func bindRuntime(symbol: UnsafeRawPointer) -> Bool {
        nv_linking_apple_bind_runtime_symbol(symbol) != 0
    }

    /// Opens `libraryPath` (`RTLD_NOW | RTLD_LOCAL`) and binds `NativeViewLinkingAppleCore` to it.
    @discardableResult
    public static func bindRuntime(libraryPath: String) -> Bool {
        guard let h = dlopen(libraryPath, RTLD_NOW | RTLD_LOCAL) else { return false }
        if nv_linking_apple_bind_runtime_handle(h) != 0 {
            return true
        }
        dlclose(h)
        return false
    }

    /// `true` when `libnv_runtime`'s single-source Rust `nv_linking_queue_*` symbols are bound.
    public static var isRuntimeBound: Bool {
        nv_linking_apple_has_runtime() != 0
    }

    internal static func unbindRuntimeForTesting() {
        nv_linking_apple_bind_runtime_fns(nil)
    }

    private let mutex: UnsafeMutablePointer<pthread_mutex_t>
    private let cond: UnsafeMutablePointer<pthread_cond_t>
    private let pending = LinkingQueue()
    private var eventSink = NvDirectEventSink(sink_ctx: nil, emit_fn: nil)
    private var inFlightEmits: Int = 0

    public init() {
        self.mutex = .allocate(capacity: 1)
        self.cond = .allocate(capacity: 1)
        pthread_mutex_init(self.mutex, nil)
        pthread_cond_init(self.cond, nil)
    }

    deinit {
        setEventSink(NvDirectEventSink(sink_ctx: nil, emit_fn: nil))
        pthread_cond_destroy(cond)
        pthread_mutex_destroy(mutex)
        cond.deallocate()
        mutex.deallocate()
    }

    private var ownerAddr: UInt {
        UInt(bitPattern: ObjectIdentifier(self))
    }

    private func emitUrlReceivedWake() -> Int32 {
        pthread_mutex_lock(mutex)
        let sink = eventSink
        if sink.emit_fn != nil {
            inFlightEmits += 1
        }
        pthread_mutex_unlock(mutex)

        guard sink.emit_fn != nil else { return ModStatus.ok.rawValue }
        let prevTls = LinkingEmitTls.push(owner: ownerAddr)
        defer {
            LinkingEmitTls.pop(prevTls)
            pthread_mutex_lock(mutex)
            inFlightEmits -= 1
            pthread_cond_broadcast(cond)
            pthread_mutex_unlock(mutex)
        }
        return LinkingHostRegistration.emitUrlReceived(
            sink: sink,
            target: NvSurfaceToken(surface_id: 0, reload_gen: 0)
        )
    }

    public func openUrl(surface _: NvSurfaceToken, url: String) throws {
        let bytes = Array(url.utf8)
        let st = bytes.withUnsafeBufferPointer { buf in
            nv_linking_apple_open_url(buf.baseAddress, buf.count)
        }
        if st != NV_LINKING_APPLE_OK {
            throw DirectError.status(st)
        }
    }

    public func canOpenUrl(surface _: NvSurfaceToken, url: String) throws -> Bool {
        let bytes = Array(url.utf8)
        var can: UInt8 = 0
        let st = bytes.withUnsafeBufferPointer { buf in
            nv_linking_apple_can_open_url(buf.baseAddress, buf.count, &can)
        }
        if st != NV_LINKING_APPLE_OK {
            throw DirectError.status(st)
        }
        return can != 0
    }

    public func takePendingUrl(surface: NvSurfaceToken) throws -> String? {
        pending.take(surface: surface.surface_id)
    }

    public func isAppClip(surface _: NvSurfaceToken) throws -> Bool {
        nv_linking_apple_is_app_clip() != 0
    }

    public func presentAppClipOverlay(surface _: NvSurfaceToken, position: AppClipOverlayPosition) throws {
        let st = nv_linking_apple_present_app_clip_overlay(position.rawValue)
        if st != NV_LINKING_APPLE_OK {
            throw DirectError.status(st)
        }
    }

    public func dismissAppClipOverlay(surface _: NvSurfaceToken) throws {
        let st = nv_linking_apple_dismiss_app_clip_overlay()
        if st != NV_LINKING_APPLE_OK {
            throw DirectError.status(st)
        }
    }

    /// Queues `url` for `target.surface_id` (`0` = broadcast), then wakes every surface with the
    /// payload-free `url_received`. Returns `invalidArg` (nothing queued) for a rejected URL.
    @discardableResult
    public func handleIncomingUrl(
        _ url: String,
        target: NvSurfaceToken = NvSurfaceToken(surface_id: 0, reload_gen: 0)
    ) -> Int32 {
        guard pending.isAvailable else {
            return ModStatus.unsupported.rawValue
        }
        guard pending.enqueue(url, target: target.surface_id) else {
            return ModStatus.invalidArg.rawValue
        }
        return emitUrlReceivedWake()
    }

    /// Replays a cold-start launch deep link for `target.surface_id` (`0` = broadcast) without
    /// duplicating an identical undrained entry (`enqueueLaunch`), then emits `url_received`.
    @discardableResult
    public func deliverLaunchUrl(
        _ url: String,
        target: NvSurfaceToken = NvSurfaceToken(surface_id: 0, reload_gen: 0)
    ) -> Int32 {
        guard pending.isAvailable else {
            return ModStatus.unsupported.rawValue
        }
        guard pending.enqueueLaunch(url, target: target.surface_id) else {
            return ModStatus.invalidArg.rawValue
        }
        return emitUrlReceivedWake()
    }

    /// Drops a destroyed surface's (e.g. a closed window's) targeted deep links.
    public func discardSurface(_ surfaceId: UInt32) {
        pending.discard(surface: surfaceId)
    }

    /// Attaches (or, with a null sink, detaches) the runtime's `url_received` event sink.
    /// Blocks until any in-flight emits on other threads complete before returning.
    public func setEventSink(_ sink: NvDirectEventSink) {
        let selfDepth = LinkingEmitTls.depth(for: ownerAddr)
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
}

private let _nvDefaultLinkingHost = NvLockedState<AppleLinkingHost?>(nil)

private func _nvSharedDefaultLinkingHost() -> AppleLinkingHost {
    _nvDefaultLinkingHost.withLock { slot in
        if let existing = slot { return existing }
        let host = AppleLinkingHost()
        slot = host
        return host
    }
}

private let _nvRegisterLinkingOnce: Void = {
    NvServiceRegistry.shared.registerDefaultProviderFactory(for: LinkingDirectConstants.serviceId) {
        _nvSharedDefaultLinkingHost()
    }
    NvServiceRegistry.shared.registerDefaultEventTransportFactory(for: LinkingDirectConstants.serviceId) {
        let hub = NvLocalEventHub()
        _nvSharedDefaultLinkingHost().setEventSink(hub.directEventSink)
        return hub
    }
}()

@inline(__always)
internal func _nvEnsureLinkingRegistered() {
    _ = _nvRegisterLinkingOnce
}
