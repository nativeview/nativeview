import CNvAbi
import Foundation
import NativeViewHost
import NativeViewWebAuthAppleCore
import WebAuthHybridAbi
import WebAuthPolicy

private typealias AppleAuthCallbackBox = NvCancellableRequestBox<WebAuthResult>

private func appleWebAuthDoneCallback(
    ctx: UnsafeMutableRawPointer?,
    status: Int32,
    outcomeRaw: UInt8,
    cbUrlPtr: UnsafePointer<UInt8>?,
    cbUrlLen: Int
) {
    guard let ctx else { return }
    let box = Unmanaged<AppleAuthCallbackBox>.fromOpaque(ctx).takeRetainedValue()
    if box.finish() {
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
public final class AppleWebAuthHost: WebAuthProvider, Sendable {
    private let rawHandle: NvOpaqueHandle
    private let cancelState = NvCancellableRequestTracker<WebAuthResult>()
    private var raw: OpaquePointer { rawHandle.raw }

    public init() {
        guard let handle = nv_web_auth_apple_create() else {
            preconditionFailure("nv_web_auth_apple_create returned null")
        }
        self.rawHandle = NvOpaqueHandle(handle)
    }

    deinit {
        cancelState.markDestroyed()
        nv_web_auth_apple_destroy(rawHandle.raw)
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
            box.deliver(.failure(.status(ModStatus.invalidArg.rawValue)))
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
            released.deliver(.failure(.status(rc)))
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

private let _nvRegisterWebAuthOnce: Void = {
    NvServiceRegistry.shared.registerDefaultProviderFactory(for: WebAuthDirectConstants.serviceId) {
        AppleWebAuthHost()
    }
}()

@inline(__always)
internal func _nvEnsureWebAuthRegistered() {
    _ = _nvRegisterWebAuthOnce
}
