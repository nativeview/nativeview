import CNvAbi
import Foundation
import NativeViewHost
import NativeViewSecureStoreAppleCore

private final class AppleSecretBox {
    var bytes: [UInt8] = []
}

private func appleSecureStoreReadCallback(
    ctx: UnsafeMutableRawPointer?,
    ptr: UnsafePointer<UInt8>?,
    len: Int
) {
    guard let ctx else { return }
    let box = Unmanaged<AppleSecretBox>.fromOpaque(ctx).takeUnretainedValue()
    if len == 0 || ptr == nil {
        box.bytes = []
    } else {
        box.bytes = Array(UnsafeBufferPointer(start: ptr!, count: len))
    }
}

/// Shared Apple (`Security.framework` Keychain) Swift 6 Direct-FFI SecureStore host leaf,
/// delegating all Keychain operations to the canonical `NativeViewSecureStoreAppleCore` C/ObjC core.
public final class AppleSecureStoreHost: SecureStoreProvider, Sendable {
    public init() {}

    /// Validates service and account identifiers against the canonical SecureStore key policy
    /// (non-empty and free of embedded NUL bytes), throwing `DirectError.status(ModStatus.invalidArg.rawValue)`.
    public static func validateKey(service: String, account: String) throws {
        if service.isEmpty || account.isEmpty
            || service.utf8.contains(0) || account.utf8.contains(0) {
            throw DirectError.status(ModStatus.invalidArg.rawValue)
        }
    }

    public func get(surface: NvSurfaceToken, service: String, account: String) throws -> [UInt8]? {
        _ = surface
        let box = AppleSecretBox()
        let ctx = Unmanaged.passUnretained(box).toOpaque()
        var svc = service
        var acct = account
        var osStatus: Int32 = 0
        let rc: Int32 = svc.withUTF8 { svcBuf in
            acct.withUTF8 { acctBuf in
                nv_secure_store_apple_get(
                    svcBuf.isEmpty ? nil : svcBuf.baseAddress,
                    svcBuf.count,
                    acctBuf.isEmpty ? nil : acctBuf.baseAddress,
                    acctBuf.count,
                    appleSecureStoreReadCallback,
                    ctx,
                    &osStatus
                )
            }
        }
        if rc == NV_SECURE_STORE_APPLE_OK_NONE {
            return nil
        }
        if rc != NV_SECURE_STORE_APPLE_OK {
            throw DirectError.status(rc)
        }
        return box.bytes
    }

    public func set(surface: NvSurfaceToken, service: String, account: String, secret: [UInt8]) throws {
        _ = surface
        var svc = service
        var acct = account
        var osStatus: Int32 = 0
        let rc: Int32 = svc.withUTF8 { svcBuf in
            acct.withUTF8 { acctBuf in
                secret.withUnsafeBufferPointer { secBuf in
                    nv_secure_store_apple_set(
                        svcBuf.isEmpty ? nil : svcBuf.baseAddress,
                        svcBuf.count,
                        acctBuf.isEmpty ? nil : acctBuf.baseAddress,
                        acctBuf.count,
                        secBuf.isEmpty ? nil : secBuf.baseAddress,
                        secBuf.count,
                        &osStatus
                    )
                }
            }
        }
        if rc != NV_SECURE_STORE_APPLE_OK {
            throw DirectError.status(rc)
        }
    }

    public func delete(surface: NvSurfaceToken, service: String, account: String) throws -> Bool {
        _ = surface
        var svc = service
        var acct = account
        var deleted: UInt8 = 0
        var osStatus: Int32 = 0
        let rc: Int32 = svc.withUTF8 { svcBuf in
            acct.withUTF8 { acctBuf in
                nv_secure_store_apple_delete(
                    svcBuf.isEmpty ? nil : svcBuf.baseAddress,
                    svcBuf.count,
                    acctBuf.isEmpty ? nil : acctBuf.baseAddress,
                    acctBuf.count,
                    &deleted,
                    &osStatus
                )
            }
        }
        if rc != NV_SECURE_STORE_APPLE_OK {
            throw DirectError.status(rc)
        }
        return deleted != 0
    }
}

private let _nvRegisterSecureStoreOnce: Void = {
    NvServiceRegistry.shared.registerDefaultProviderFactory(for: SecureStoreDirectConstants.serviceId) {
        AppleSecureStoreHost()
    }
}()

@inline(__always)
internal func _nvEnsureSecureStoreRegistered() {
    _ = _nvRegisterSecureStoreOnce
}
