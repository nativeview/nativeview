import CNvAbi
import Foundation
import NativeViewHost
import NativeViewWebAuthAppleCore
import WebAuthHybridAbi
import WebAuthPolicy

private final class AppleAuthCancelState: @unchecked Sendable {
    private static let maxCancelTombstones = 256
    let lock = NSLock()
    var destroyed = false
    var active: [UInt64: AppleAuthCallbackBox] = [:]
    var cancelledTombstones: Set<UInt64> = []
    var cancelOrder: [UInt64] = []

    func registerOrSuppress(
        requestId: UInt64,
        completion: @escaping @Sendable (Result<WebAuthResult, DirectError>) -> Void
    ) -> AppleAuthCallbackBox? {
        lock.lock()
        defer { lock.unlock() }
        if destroyed || cancelledTombstones.remove(requestId) != nil {
            return nil
        }
        if let superseded = active[requestId] {
            superseded.cancelled = true
        }
        let box = AppleAuthCallbackBox(
            requestId: requestId,
            hostState: self,
            completion: completion
        )
        active[requestId] = box
        return box
    }

    func finishBox(_ box: AppleAuthCallbackBox) -> Bool {
        lock.lock()
        if active[box.requestId] === box {
            active.removeValue(forKey: box.requestId)
        }
        let suppressed = box.cancelled || destroyed
        lock.unlock()
        return suppressed
    }

    func cancel(requestId: UInt64) -> Bool {
        lock.lock()
        if let activeBox = active.removeValue(forKey: requestId) {
            activeBox.cancelled = true
            lock.unlock()
            return true
        }
        if cancelledTombstones.insert(requestId).inserted {
            cancelOrder.append(requestId)
            if cancelOrder.count > Self.maxCancelTombstones {
                let evicted = cancelOrder.removeFirst()
                cancelledTombstones.remove(evicted)
            }
        }
        lock.unlock()
        return false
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

private final class AppleAuthCallbackBox: @unchecked Sendable {
    let requestId: UInt64
    let hostState: AppleAuthCancelState
    let completion: @Sendable (Result<WebAuthResult, DirectError>) -> Void
    var cancelled = false

    init(
        requestId: UInt64,
        hostState: AppleAuthCancelState,
        completion: @escaping @Sendable (Result<WebAuthResult, DirectError>) -> Void
    ) {
        self.requestId = requestId
        self.hostState = hostState
        self.completion = completion
    }
}

private func appleWebAuthDoneCallback(
    ctx: UnsafeMutableRawPointer?,
    status: Int32,
    outcomeRaw: UInt8,
    cbUrlPtr: UnsafePointer<UInt8>?,
    cbUrlLen: Int
) {
    guard let ctx else { return }
    let box = Unmanaged<AppleAuthCallbackBox>.fromOpaque(ctx).takeRetainedValue()
    if box.hostState.finishBox(box) {
        return
    }
    if status != NV_WEB_AUTH_APPLE_OK {
        box.completion(.failure(.status(status)))
        return
    }
    let outcome = WebAuthOutcome(rawValue: outcomeRaw) ?? .cancelled
    let callbackUrl: String?
    if outcome == .completed, let cbUrlPtr, cbUrlLen > 0 {
        callbackUrl = String(
            decoding: UnsafeBufferPointer(start: cbUrlPtr, count: cbUrlLen),
            as: UTF8.self
        )
    } else {
        callbackUrl = nil
    }
    box.completion(.success(WebAuthResult(outcome: outcome, callbackUrl: callbackUrl)))
}

/// Apple (`ASWebAuthenticationSession`) Swift 6 Direct-FFI WebAuth host leaf, backed by the
/// canonical `NativeViewWebAuthAppleCore` ObjC core.
public final class AppleWebAuthHost: HybridWebAuthHost, @unchecked Sendable {
    private let raw: OpaquePointer
    private let cancelState = AppleAuthCancelState()

    public init() {
        guard let handle = nv_web_auth_apple_create() else {
            preconditionFailure("nv_web_auth_apple_create returned null")
        }
        self.raw = handle
    }

    deinit {
        cancelState.markDestroyed()
        nv_web_auth_apple_destroy(raw)
    }

    public func canAuthenticate(surface: NvSurfaceToken) throws -> Bool {
        _ = surface
        return nv_web_auth_apple_can_authenticate(raw) != 0
    }

    public func authenticate(
        surface: NvSurfaceToken,
        requestId: UInt64,
        request: WebAuthRequest,
        completion: @escaping @Sendable (Result<WebAuthResult, DirectError>) -> Void
    ) {
        _ = surface
        guard let box = cancelState.registerOrSuppress(requestId: requestId, completion: completion) else {
            return
        }
        let urlBytes = Array(request.url.utf8)
        let schemeBytes = Array(request.callbackScheme.utf8)
        let valid = urlBytes.withUnsafeBufferPointer { uBuf in
            schemeBytes.withUnsafeBufferPointer { sBuf in
                nv_web_auth_validate_request(uBuf.baseAddress, uBuf.count, sBuf.baseAddress, sBuf.count) != 0
            }
        }
        guard valid else {
            if !cancelState.finishBox(box) {
                completion(.failure(.status(ModStatus.invalidArg.rawValue)))
            }
            return
        }

        let ctx = Unmanaged.passRetained(box).toOpaque()
        let rc = urlBytes.withUnsafeBufferPointer { uBuf in
            schemeBytes.withUnsafeBufferPointer { sBuf in
                nv_web_auth_apple_authenticate(
                    raw,
                    uBuf.baseAddress,
                    uBuf.count,
                    sBuf.baseAddress,
                    sBuf.count,
                    request.ephemeralSession ? 1 : 0,
                    appleWebAuthDoneCallback,
                    ctx
                )
            }
        }
        if rc != NV_WEB_AUTH_APPLE_OK {
            let released = Unmanaged<AppleAuthCallbackBox>.fromOpaque(ctx).takeRetainedValue()
            if !cancelState.finishBox(released) {
                released.completion(.failure(.status(rc)))
            }
        }
    }

    public func cancelSession(surface: NvSurfaceToken) throws {
        _ = surface
        let rc = nv_web_auth_apple_cancel(raw)
        if rc != NV_WEB_AUTH_APPLE_OK {
            throw DirectError.status(rc)
        }
    }

    public func cancel(surface: NvSurfaceToken, requestId: UInt64) {
        _ = surface
        if cancelState.cancel(requestId: requestId) {
            _ = nv_web_auth_apple_cancel(raw)
        }
    }
}
