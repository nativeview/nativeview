import CNveAbi
import Foundation
import NveHost
import Security

/// Shared Apple (`Security.framework` Keychain) Swift 6 Direct-FFI SecureStore host leaf.
public final class AppleSecureStoreHost: HybridSecureStoreHost, @unchecked Sendable {
    public init() {}

    private static func validateKey(service: String, account: String) throws {
        guard !service.isEmpty, !account.isEmpty,
              !service.utf8.contains(0), !account.utf8.contains(0) else {
            throw DirectError.status(ModStatus.invalidArg.rawValue)
        }
    }

    private static func mapStatus(_ status: OSStatus) -> DirectError {
        switch status {
        case errSecItemNotFound:
            return .status(ModStatus.notFound.rawValue)
        case errSecAuthFailed, errSecInteractionNotAllowed, errSecMissingEntitlement:
            return .status(ModStatus.permissionDenied.rawValue)
        case errSecParam:
            return .status(ModStatus.invalidArg.rawValue)
        case errSecUserCanceled:
            return .status(ModStatus.cancelled.rawValue)
        default:
            return .status(ModStatus.ioError.rawValue)
        }
    }

    public func get(surface: NveSurfaceToken, service: String, account: String) throws -> [UInt8]? {
        _ = surface
        try Self.validateKey(service: service, account: account)
        let query: [CFString: Any] = [
            kSecClass: kSecClassGenericPassword,
            kSecAttrService: service,
            kSecAttrAccount: account,
            kSecReturnData: kCFBooleanTrue as Any,
            kSecMatchLimit: kSecMatchLimitOne,
        ]
        var result: CFTypeRef?
        let status = SecItemCopyMatching(query as CFDictionary, &result)
        if status == errSecItemNotFound { return nil }
        guard status == errSecSuccess else { throw Self.mapStatus(status) }
        guard let data = result as? Data else { return nil }
        return Array(data)
    }

    public func set(surface: NveSurfaceToken, service: String, account: String, secret: [UInt8]) throws {
        _ = surface
        try Self.validateKey(service: service, account: account)
        let data = Data(secret)
        var attrs: [CFString: Any] = [
            kSecClass: kSecClassGenericPassword,
            kSecAttrService: service,
            kSecAttrAccount: account,
            kSecValueData: data,
        ]
        #if os(iOS) || os(tvOS) || os(watchOS) || os(visionOS)
        attrs[kSecAttrAccessible] = kSecAttrAccessibleAfterFirstUnlockThisDeviceOnly
        #endif
        let status = SecItemAdd(attrs as CFDictionary, nil)
        if status == errSecSuccess { return }
        if status == errSecDuplicateItem {
            let query: [CFString: Any] = [
                kSecClass: kSecClassGenericPassword,
                kSecAttrService: service,
                kSecAttrAccount: account,
            ]
            let update: [CFString: Any] = [kSecValueData: data]
            let updStatus = SecItemUpdate(query as CFDictionary, update as CFDictionary)
            if updStatus == errSecSuccess { return }
            // Retry `SecItemAdd` once if a concurrent deleter removed the item between Add and Update.
            if updStatus == errSecItemNotFound {
                let retryStatus = SecItemAdd(attrs as CFDictionary, nil)
                guard retryStatus == errSecSuccess else { throw Self.mapStatus(retryStatus) }
                return
            }
            throw Self.mapStatus(updStatus)
        }
        throw Self.mapStatus(status)
    }

    public func delete(surface: NveSurfaceToken, service: String, account: String) throws -> Bool {
        _ = surface
        try Self.validateKey(service: service, account: account)
        let query: [CFString: Any] = [
            kSecClass: kSecClassGenericPassword,
            kSecAttrService: service,
            kSecAttrAccount: account,
        ]
        let status = SecItemDelete(query as CFDictionary)
        if status == errSecSuccess { return true }
        if status == errSecItemNotFound { return false }
        throw Self.mapStatus(status)
    }
}
