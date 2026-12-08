import Foundation
import NativeViewHost

/// Full namespaced binary KV storage interface shared by Apple-native storage hosts.
public protocol StorageStore: HybridStorageSpec, Sendable {
    func scanPrefix(namespace: String, prefix: [UInt8], limit: Int) throws -> [StorageEntry]
    func listKeys(namespace: String) throws -> [[UInt8]]
    func commitBatch(namespace: String, ops: [StorageWriteOp]) throws
    func clear(namespace: String) throws -> Int
}

public extension StorageStore {
    func listKeys(namespace: String) throws -> [[UInt8]] {
        try scanPrefix(namespace: namespace, prefix: [], limit: StorageLimits.maxBatchOps).map(\.key)
    }
}

/// Real Apple `UserDefaults(suiteName:)` storage host conforming to `HybridStorageSpec` and `StorageStore`.
///
/// Every entry is stored under an isolated persistent domain (`suiteName`) using deterministic
/// hex-encoded keys (`nv:kv:v1:<namespace>:<hex(key)>`) and native binary `Data` payloads so
/// arbitrary binary keys/values, prefix enumeration, namespace isolation, and reloads work
/// natively without polluting `UserDefaults.standard`.
public final class AppleStorageHost: StorageStore, @unchecked Sendable {
    public let suiteName: String
    public let keyPrefix: String
    private let defaults: UserDefaults
    private let lock = NSLock()

    public init(
        suiteName: String = "io.github.nativeview.storage",
        keyPrefix: String = StorageKeyCodec.defaultKeyPrefix
    ) throws {
        guard !suiteName.isEmpty, let suite = UserDefaults(suiteName: suiteName) else {
            throw DirectError.status(ModStatus.invalidArg.rawValue)
        }
        self.suiteName = suiteName
        self.keyPrefix = keyPrefix
        self.defaults = suite
    }

    public func get(namespace: String, key: [UInt8]) throws -> [UInt8]? {
        let encodedKey = try StorageKeyCodec.encodeKey(prefix: keyPrefix, namespace: namespace, key: key)
        lock.lock()
        defer { lock.unlock() }
        guard let raw = defaults.object(forKey: encodedKey) else {
            return nil
        }
        guard let data = raw as? Data else {
            throw DirectError.status(ModStatus.codec.rawValue)
        }
        if data.count > StorageLimits.maxValueLength {
            throw DirectError.status(ModStatus.codec.rawValue)
        }
        return [UInt8](data)
    }

    public func put(namespace: String, key: [UInt8], value: [UInt8]) throws {
        let encodedKey = try StorageKeyCodec.encodeKey(prefix: keyPrefix, namespace: namespace, key: key)
        try StorageValidation.validateValue(value)
        lock.lock()
        defer { lock.unlock() }
        defaults.set(Data(value), forKey: encodedKey)
    }

    public func delete(namespace: String, key: [UInt8]) throws -> Bool {
        let encodedKey = try StorageKeyCodec.encodeKey(prefix: keyPrefix, namespace: namespace, key: key)
        lock.lock()
        defer { lock.unlock() }
        let existed = defaults.object(forKey: encodedKey) != nil
        if existed {
            defaults.removeObject(forKey: encodedKey)
        }
        return existed
    }

    public func scanPrefix(namespace: String, prefix: [UInt8], limit: Int) throws -> [StorageEntry] {
        let scanPrefix = try StorageKeyCodec.encodeScanPrefix(
            prefix: keyPrefix,
            namespace: namespace,
            keyPrefix: prefix
        )
        let cappedLimit = max(0, min(limit, StorageLimits.maxBatchOps))
        if cappedLimit == 0 {
            return []
        }

        lock.lock()
        let snapshot = defaults.dictionaryRepresentation()
        lock.unlock()

        var matchedKeys: [(encoded: String, raw: [UInt8], value: Any)] = []
        for (fullKey, rawVal) in snapshot {
            guard fullKey.hasPrefix(scanPrefix),
                  let decoded = StorageKeyCodec.decodeKey(prefix: keyPrefix, namespace: namespace, fullKey: fullKey)
            else {
                continue
            }
            matchedKeys.append((encoded: fullKey, raw: decoded, value: rawVal))
        }
        matchedKeys.sort { $0.encoded < $1.encoded }

        var entries: [StorageEntry] = []
        entries.reserveCapacity(min(matchedKeys.count, cappedLimit))
        for item in matchedKeys.prefix(cappedLimit) {
            guard let data = item.value as? Data, data.count <= StorageLimits.maxValueLength else {
                throw DirectError.status(ModStatus.codec.rawValue)
            }
            entries.append(StorageEntry(key: item.raw, value: [UInt8](data)))
        }
        return entries
    }

    public func commitBatch(namespace: String, ops: [StorageWriteOp]) throws {
        try StorageValidation.validateNamespace(namespace)
        try StorageValidation.validateBatch(ops)
        if ops.isEmpty {
            return
        }
        let encodedOps: [(String, Data?)] = try ops.map { op in
            switch op {
            case let .put(key, value):
                let encoded = try StorageKeyCodec.encodeKey(prefix: keyPrefix, namespace: namespace, key: key)
                return (encoded, Data(value))
            case let .delete(key):
                let encoded = try StorageKeyCodec.encodeKey(prefix: keyPrefix, namespace: namespace, key: key)
                return (encoded, nil)
            }
        }
        lock.lock()
        defer { lock.unlock() }
        for (encodedKey, payload) in encodedOps {
            if let data = payload {
                defaults.set(data, forKey: encodedKey)
            } else {
                defaults.removeObject(forKey: encodedKey)
            }
        }
    }

    public func clear(namespace: String) throws -> Int {
        let scope = try StorageKeyCodec.encodeNamespacePrefix(prefix: keyPrefix, namespace: namespace)
        lock.lock()
        defer { lock.unlock() }
        let keys = defaults.dictionaryRepresentation().keys.filter { $0.hasPrefix(scope) }
        for key in keys {
            defaults.removeObject(forKey: key)
        }
        return keys.count
    }

    /// Removes the entire isolated `UserDefaults` persistent domain for this host.
    public func removePersistentDomain() {
        lock.lock()
        defer { lock.unlock() }
        defaults.removePersistentDomain(forName: suiteName)
    }
}

/// Real Apple atomic file-backed storage host (`FileManager` + `Data.write(.atomic)`) scoped to a
/// dedicated root directory, providing zero-pollution on-disk durability for showcases and tests.
public final class AppleFileStorageHost: StorageStore, @unchecked Sendable {
    public let rootDirectory: URL
    private let lock = NSLock()

    public init(rootDirectory: URL) {
        self.rootDirectory = rootDirectory.standardizedFileURL
    }

    public func get(namespace: String, key: [UInt8]) throws -> [UInt8]? {
        try StorageValidation.validateNamespace(namespace)
        try StorageValidation.validateKey(key)
        let fileURL = entryURL(namespace: namespace, key: key)
        lock.lock()
        defer { lock.unlock() }
        guard FileManager.default.fileExists(atPath: fileURL.path) else {
            return nil
        }
        do {
            let data = try Data(contentsOf: fileURL)
            if data.count > StorageLimits.maxValueLength {
                throw DirectError.status(ModStatus.codec.rawValue)
            }
            return [UInt8](data)
        } catch let err as DirectError {
            throw err
        } catch {
            throw DirectError.status(ModStatus.ioError.rawValue)
        }
    }

    public func put(namespace: String, key: [UInt8], value: [UInt8]) throws {
        try StorageValidation.validateNamespace(namespace)
        try StorageValidation.validateKey(key)
        try StorageValidation.validateValue(value)
        let nsDir = namespaceURL(namespace)
        let fileURL = entryURL(namespace: namespace, key: key)
        lock.lock()
        defer { lock.unlock() }
        do {
            try FileManager.default.createDirectory(at: nsDir, withIntermediateDirectories: true)
            try Data(value).write(to: fileURL, options: .atomic)
        } catch {
            throw DirectError.status(ModStatus.ioError.rawValue)
        }
    }

    public func delete(namespace: String, key: [UInt8]) throws -> Bool {
        try StorageValidation.validateNamespace(namespace)
        try StorageValidation.validateKey(key)
        let fileURL = entryURL(namespace: namespace, key: key)
        lock.lock()
        defer { lock.unlock() }
        guard FileManager.default.fileExists(atPath: fileURL.path) else {
            return false
        }
        do {
            try FileManager.default.removeItem(at: fileURL)
            return true
        } catch {
            throw DirectError.status(ModStatus.ioError.rawValue)
        }
    }

    public func scanPrefix(namespace: String, prefix: [UInt8], limit: Int) throws -> [StorageEntry] {
        try StorageValidation.validateNamespace(namespace)
        try StorageValidation.validatePrefix(prefix)
        let cappedLimit = max(0, min(limit, StorageLimits.maxBatchOps))
        if cappedLimit == 0 {
            return []
        }
        let prefixHex = StorageKeyCodec.encodeHex(prefix)
        let nsDir = namespaceURL(namespace)

        lock.lock()
        defer { lock.unlock() }
        guard FileManager.default.fileExists(atPath: nsDir.path) else {
            return []
        }
        let names: [String]
        do {
            names = try FileManager.default.contentsOfDirectory(atPath: nsDir.path)
        } catch {
            throw DirectError.status(ModStatus.ioError.rawValue)
        }

        let matched = names
            .filter { $0.hasSuffix(".bin") }
            .compactMap { fileName -> (hex: String, key: [UInt8], url: URL)? in
                let hex = String(fileName.dropLast(4))
                guard hex.hasPrefix(prefixHex), let rawKey = StorageKeyCodec.decodeHex(hex) else {
                    return nil
                }
                return (hex, rawKey, nsDir.appendingPathComponent(fileName))
            }
            .sorted { $0.hex < $1.hex }

        var entries: [StorageEntry] = []
        entries.reserveCapacity(min(matched.count, cappedLimit))
        for item in matched.prefix(cappedLimit) {
            do {
                let data = try Data(contentsOf: item.url)
                if data.count > StorageLimits.maxValueLength {
                    throw DirectError.status(ModStatus.codec.rawValue)
                }
                entries.append(StorageEntry(key: item.key, value: [UInt8](data)))
            } catch let err as DirectError {
                throw err
            } catch {
                throw DirectError.status(ModStatus.ioError.rawValue)
            }
        }
        return entries
    }

    public func commitBatch(namespace: String, ops: [StorageWriteOp]) throws {
        try StorageValidation.validateNamespace(namespace)
        try StorageValidation.validateBatch(ops)
        if ops.isEmpty {
            return
        }
        let nsDir = namespaceURL(namespace)
        lock.lock()
        defer { lock.unlock() }
        do {
            try FileManager.default.createDirectory(at: nsDir, withIntermediateDirectories: true)
            for op in ops {
                switch op {
                case let .put(key, value):
                    try Data(value).write(to: entryURL(namespace: namespace, key: key), options: .atomic)
                case let .delete(key):
                    let url = entryURL(namespace: namespace, key: key)
                    if FileManager.default.fileExists(atPath: url.path) {
                        try FileManager.default.removeItem(at: url)
                    }
                }
            }
        } catch {
            throw DirectError.status(ModStatus.ioError.rawValue)
        }
    }

    public func clear(namespace: String) throws -> Int {
        try StorageValidation.validateNamespace(namespace)
        let nsDir = namespaceURL(namespace)
        lock.lock()
        defer { lock.unlock() }
        guard FileManager.default.fileExists(atPath: nsDir.path) else {
            return 0
        }
        do {
            let names = try FileManager.default.contentsOfDirectory(atPath: nsDir.path)
            let binFiles = names.filter { $0.hasSuffix(".bin") }
            for name in binFiles {
                try FileManager.default.removeItem(at: nsDir.appendingPathComponent(name))
            }
            return binFiles.count
        } catch {
            throw DirectError.status(ModStatus.ioError.rawValue)
        }
    }

    /// Removes the entire isolated root directory for clean test teardown.
    public func removeAllData() {
        lock.lock()
        defer { lock.unlock() }
        try? FileManager.default.removeItem(at: rootDirectory)
    }

    private func namespaceURL(_ namespace: String) -> URL {
        rootDirectory.appendingPathComponent(namespace, isDirectory: true)
    }

    private func entryURL(namespace: String, key: [UInt8]) -> URL {
        namespaceURL(namespace).appendingPathComponent("\(StorageKeyCodec.encodeHex(key)).bin")
    }
}
