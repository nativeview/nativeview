import CNvAbi
import Foundation
import NativeViewHost
import NativeViewSecureStoreApple

public enum DriverMode: String, CaseIterable, Identifiable, Sendable {
    case appleKeychain = "macOS Keychain"
    case inMemory = "In-Memory Preview"

    public var id: String { rawValue }
}

public protocol VaultDriver: Sendable {
    func get(service: String, account: String) throws -> [UInt8]?
    func set(service: String, account: String, secret: [UInt8]) throws
    func delete(service: String, account: String) throws -> Bool
}

public final class KeychainVaultDriver: VaultDriver, @unchecked Sendable {
    private let host = AppleSecureStoreHost()
    private let surface = NvSurfaceToken(surface_id: 1, reload_gen: 1)

    public init() {}

    public func get(service: String, account: String) throws -> [UInt8]? {
        try host.get(surface: surface, service: service, account: account)
    }

    public func set(service: String, account: String, secret: [UInt8]) throws {
        try host.set(surface: surface, service: service, account: account, secret: secret)
    }

    public func delete(service: String, account: String) throws -> Bool {
        try host.delete(surface: surface, service: service, account: account)
    }
}

public final class MemoryVaultDriver: VaultDriver, @unchecked Sendable {
    private struct Key: Hashable {
        let service: String
        let account: String
    }

    private let lock = NSLock()
    private var entries: [Key: [UInt8]] = [:]

    public init() {}

    public func get(service: String, account: String) throws -> [UInt8]? {
        try validate(service: service, account: account)
        lock.lock()
        defer { lock.unlock() }
        return entries[Key(service: service, account: account)]
    }

    public func set(service: String, account: String, secret: [UInt8]) throws {
        try validate(service: service, account: account)
        lock.lock()
        defer { lock.unlock() }
        entries[Key(service: service, account: account)] = secret
    }

    public func delete(service: String, account: String) throws -> Bool {
        try validate(service: service, account: account)
        lock.lock()
        defer { lock.unlock() }
        return entries.removeValue(forKey: Key(service: service, account: account)) != nil
    }

    private func validate(service: String, account: String) throws {
        if service.isEmpty || account.isEmpty
            || service.utf8.contains(0) || account.utf8.contains(0) {
            throw DirectError.status(ModStatus.invalidArg.rawValue)
        }
    }
}
