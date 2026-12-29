import CryptoKit
import Foundation
import NativeViewHost

/// Full namespaced binary KV storage interface shared by Apple-native storage hosts.
public protocol StorageStore: Sendable {
    func get(namespace: String, key: [UInt8]) throws -> [UInt8]?
    func put(namespace: String, key: [UInt8], value: [UInt8]) throws
    func delete(namespace: String, key: [UInt8]) throws -> Bool
    func scanPrefix(namespace: String, prefix: [UInt8], limit: Int) throws -> [StorageEntry]
    func listKeys(namespace: String) throws -> [[UInt8]]
    func commitBatch(namespace: String, ops: [StorageWriteOp]) throws
    func clear(namespace: String) throws -> Int
}

public extension StorageStore {
    func listKeys(namespace: String) throws -> [[UInt8]] {
        try scanPrefix(namespace: namespace, prefix: [], limit: StorageLimits.maxBatchOps).map(\.key)
    }

    @inlinable
    func get(namespace: String, key: some WireBytes) throws -> [UInt8]? {
        try get(namespace: namespace, key: key.copyWireBytes())
    }

    @inlinable
    func put(namespace: String, key: some WireBytes, value: some WireBytes) throws {
        try put(namespace: namespace, key: key.copyWireBytes(), value: value.copyWireBytes())
    }

    @inlinable
    func delete(namespace: String, key: some WireBytes) throws -> Bool {
        try delete(namespace: namespace, key: key.copyWireBytes())
    }

    @inlinable
    func scanPrefix(namespace: String, prefix: some WireBytes, limit: Int) throws -> [StorageEntry] {
        try scanPrefix(namespace: namespace, prefix: prefix.copyWireBytes(), limit: limit)
    }
}

/// Real Apple `UserDefaults(suiteName:)` storage host conforming to `StorageStore`.
///
/// Every read, delete, scan, batch, and clear is scoped strictly to
/// `defaults.persistentDomain(forName: suiteName)` using deterministic hex-encoded keys
/// (`nv:kv:v1:<namespace>:<hex(key)>`) and native binary `Data` payloads so entries never leak
/// from or into `NSGlobalDomain`, `NSArgumentDomain`, or `UserDefaults.standard`.
public final class AppleStorageHost: StorageStore, Sendable {
    public let suiteName: String
    public let keyPrefix: String
    private let defaults: NvLockedState<UserDefaults>

    public init(
        suiteName: String = "io.github.nativeview.storage",
        keyPrefix: String = StorageKeyCodec.defaultKeyPrefix
    ) throws {
        guard !suiteName.isEmpty, let suite = UserDefaults(suiteName: suiteName) else {
            throw DirectError.status(ModStatus.invalidArg.rawValue)
        }
        self.suiteName = suiteName
        self.keyPrefix = keyPrefix
        self.defaults = NvLockedState(suite)
    }

    public func get(namespace: String, key: [UInt8]) throws -> [UInt8]? {
        let encodedKey = try StorageKeyCodec.encodeKey(prefix: keyPrefix, namespace: namespace, key: key)
        let raw: Any? = defaults.withLockUnchecked {
            ($0.persistentDomain(forName: suiteName) ?? [:])[encodedKey]
        }
        guard let raw else {
            return nil
        }
        guard let data = raw as? Data, data.count <= StorageLimits.maxValueLength else {
            throw DirectError.status(ModStatus.codec.rawValue)
        }
        return [UInt8](data)
    }

    public func put(namespace: String, key: [UInt8], value: [UInt8]) throws {
        let encodedKey = try StorageKeyCodec.encodeKey(prefix: keyPrefix, namespace: namespace, key: key)
        try StorageValidation.validateValue(value)
        defaults.withLock { $0.set(Data(value), forKey: encodedKey) }
    }

    public func delete(namespace: String, key: [UInt8]) throws -> Bool {
        let encodedKey = try StorageKeyCodec.encodeKey(prefix: keyPrefix, namespace: namespace, key: key)
        return defaults.withLock { ud in
            let domain = ud.persistentDomain(forName: suiteName) ?? [:]
            guard domain[encodedKey] != nil else {
                return false
            }
            ud.removeObject(forKey: encodedKey)
            return true
        }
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

        let snapshot: [String: Any] = defaults.withLockUnchecked {
            $0.persistentDomain(forName: suiteName) ?? [:]
        }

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
        defaults.withLock { ud in
            var domain = ud.persistentDomain(forName: suiteName) ?? [:]
            for (encodedKey, payload) in encodedOps {
                if let data = payload {
                    domain[encodedKey] = data
                } else {
                    domain.removeValue(forKey: encodedKey)
                }
            }
            ud.setPersistentDomain(domain, forName: suiteName)
        }
    }

    public func clear(namespace: String) throws -> Int {
        let scope = try StorageKeyCodec.encodeNamespacePrefix(prefix: keyPrefix, namespace: namespace)
        return defaults.withLock { ud in
            var domain = ud.persistentDomain(forName: suiteName) ?? [:]
            let keys = domain.keys.filter { $0.hasPrefix(scope) }
            if keys.isEmpty {
                return 0
            }
            for key in keys {
                domain.removeValue(forKey: key)
            }
            ud.setPersistentDomain(domain, forName: suiteName)
            return keys.count
        }
    }

    /// Removes the entire isolated `UserDefaults` persistent domain for this host.
    public func removePersistentDomain() {
        defaults.withLock { $0.removePersistentDomain(forName: suiteName) }
    }
}

/// Real Apple atomic file-backed storage host (`FileManager` + `Data.write(.atomic)`) scoped to a
/// dedicated root directory.
///
/// Entries are stored as SHA-256 hash-keyed framed binary records (`<sha256>[_<probe>].rec`)
/// containing the full raw key and value so every valid key up to `StorageLimits.maxKeyLength`
/// (64 KiB) works without POSIX `ENAMETOOLONG` errors. `commitBatch` snapshots affected hash chains
/// and rolls back completely if any mid-batch write or delete fails.
public final class AppleFileStorageHost: StorageStore, Sendable {
    private static let recordMagic: [UInt8] = [0x4E, 0x56, 0x4B, 0x56] // "NVKV"
    private static let recordVersion: UInt8 = 1
    private static let recordHeaderSize = 13 // 4 magic + 1 version + 4 keyLen + 4 valLen
    private static let recordExtension = ".rec"

    private struct MutableState {
        var onBeforeBatchMutation: ((_ opIndex: Int, _ targetURL: URL) throws -> Void)?
    }

    public static let infoPlistExcludeFromBackupKey = "NvStorageExcludeFromBackup"
    public let rootDirectory: URL
    public let excludeFromBackup: Bool
    private let state = NvLockedState(MutableState())

    /// Test-only hook invoked immediately before each atomic file write/remove inside `commitBatch`.
    internal var onBeforeBatchMutation: ((_ opIndex: Int, _ targetURL: URL) throws -> Void)? {
        get { state.withLockUnchecked { $0.onBeforeBatchMutation } }
        set { state.withLockUnchecked { $0.onBeforeBatchMutation = newValue } }
    }

    /// Resolves the declarative `NvStorageExcludeFromBackup` boolean key from `infoDictionary`.
    public static func resolveDefaultExcludeFromBackup(infoDictionary: [String: Any]?) -> Bool {
        guard let raw = infoDictionary?[infoPlistExcludeFromBackupKey] else { return false }
        if let b = raw as? Bool { return b }
        if let n = raw as? NSNumber { return n.boolValue }
        if let s = raw as? String { return ["true", "yes", "1"].contains(s.trimmingCharacters(in: .whitespacesAndNewlines).lowercased()) }
        return false
    }

    /// Resolves `NvStorageExcludeFromBackup` from `bundle`'s `Info.plist` (defaults to `false`).
    public static func resolveDefaultExcludeFromBackup(bundle: Bundle = .main) -> Bool { resolveDefaultExcludeFromBackup(infoDictionary: bundle.infoDictionary) }

    /// Marks `url` with `NSURLIsExcludedFromBackupKey` if it exists; returns `false` cleanly on missing paths or I/O errors.
    @discardableResult
    public static func applyBackupExclusion(to url: URL) -> Bool {
        guard FileManager.default.fileExists(atPath: url.path) else { return false }
        var target = url; var values = URLResourceValues(); values.isExcludedFromBackup = true
        return (try? target.setResourceValues(values)) != nil
    }

    public init(rootDirectory: URL, excludeFromBackup: Bool = AppleFileStorageHost.resolveDefaultExcludeFromBackup()) {
        self.rootDirectory = rootDirectory.standardizedFileURL; self.excludeFromBackup = excludeFromBackup
        if excludeFromBackup { _ = Self.applyBackupExclusion(to: self.rootDirectory) }
    }

    public convenience init(rootDirectory: URL, bundle: Bundle) { self.init(rootDirectory: rootDirectory, excludeFromBackup: Self.resolveDefaultExcludeFromBackup(bundle: bundle)) }
    public convenience init(rootDirectory: URL, infoDictionary: [String: Any]?) { self.init(rootDirectory: rootDirectory, excludeFromBackup: Self.resolveDefaultExcludeFromBackup(infoDictionary: infoDictionary)) }

    private func writeAtomically(_ data: Data, to url: URL) throws {
        try data.write(to: url, options: .atomic); if excludeFromBackup { _ = Self.applyBackupExclusion(to: url) }
    }

    private func ensureNamespaceDirectory(_ nsDir: URL) throws {
        try FileManager.default.createDirectory(at: nsDir, withIntermediateDirectories: true)
        if excludeFromBackup { _ = Self.applyBackupExclusion(to: rootDirectory); _ = Self.applyBackupExclusion(to: nsDir) }
    }

    public func get(namespace: String, key: [UInt8]) throws -> [UInt8]? {
        try StorageValidation.validateNamespace(namespace)
        try StorageValidation.validateKey(key)
        let nsDir = namespaceURL(namespace)
        let hashHex = Self.hashKeyHex(key)
        return try state.withLock { _ in
            switch try findSlot(nsDir: nsDir, hashHex: hashHex, key: key) {
            case let .found(_, _, entry):
                return entry.value
            case .absent:
                return nil
            }
        }
    }

    public func put(namespace: String, key: [UInt8], value: [UInt8]) throws {
        try StorageValidation.validateNamespace(namespace)
        try StorageValidation.validateKey(key)
        try StorageValidation.validateValue(value)
        let nsDir = namespaceURL(namespace)
        let hashHex = Self.hashKeyHex(key)
        let recordData = Self.encodeRecord(key: key, value: value)
        try state.withLock { _ in
            do {
                try ensureNamespaceDirectory(nsDir)
                let targetURL: URL
                switch try findSlot(nsDir: nsDir, hashHex: hashHex, key: key) {
                case let .found(_, url, _):
                    targetURL = url
                case let .absent(nextIndex):
                    targetURL = slotURL(nsDir: nsDir, hashHex: hashHex, index: nextIndex)
                }
                try writeAtomically(recordData, to: targetURL)
            } catch let err as DirectError {
                throw err
            } catch {
                throw DirectError.status(ModStatus.ioError.rawValue)
            }
        }
    }

    public func delete(namespace: String, key: [UInt8]) throws -> Bool {
        try StorageValidation.validateNamespace(namespace)
        try StorageValidation.validateKey(key)
        let nsDir = namespaceURL(namespace)
        let hashHex = Self.hashKeyHex(key)
        return try state.withLock { s in
            try deleteUnlocked(nsDir: nsDir, hashHex: hashHex, key: key, opIndex: nil, hook: s.onBeforeBatchMutation)
        }
    }

    public func scanPrefix(namespace: String, prefix: [UInt8], limit: Int) throws -> [StorageEntry] {
        try StorageValidation.validateNamespace(namespace)
        try StorageValidation.validatePrefix(prefix)
        let cappedLimit = max(0, min(limit, StorageLimits.maxBatchOps))
        if cappedLimit == 0 {
            return []
        }
        let nsDir = namespaceURL(namespace)
        return try state.withLock { _ in
            guard FileManager.default.fileExists(atPath: nsDir.path) else {
                return []
            }
            let names: [String]
            do {
                names = try FileManager.default.contentsOfDirectory(atPath: nsDir.path)
            } catch {
                throw DirectError.status(ModStatus.ioError.rawValue)
            }

            var matched: [StorageEntry] = []
            for fileName in names where fileName.hasSuffix(Self.recordExtension) {
                let entry = try readRecord(at: nsDir.appendingPathComponent(fileName))
                if entry.key.starts(with: prefix) {
                    matched.append(entry)
                }
            }
            matched.sort { $0.key.lexicographicallyPrecedes($1.key) }
            if matched.count > cappedLimit {
                return Array(matched.prefix(cappedLimit))
            }
            return matched
        }
    }

    public func commitBatch(namespace: String, ops: [StorageWriteOp]) throws {
        try StorageValidation.validateNamespace(namespace)
        try StorageValidation.validateBatch(ops)
        if ops.isEmpty {
            return
        }
        let nsDir = namespaceURL(namespace)
        try state.withLock { s in
            let nsDirExisted = FileManager.default.fileExists(atPath: nsDir.path)
            var touchedHashes: [String] = []
            var seenHashes = Set<String>()
            for op in ops {
                let key: [UInt8]
                switch op {
                case let .put(k, _): key = k
                case let .delete(k): key = k
                }
                let hashHex = Self.hashKeyHex(key)
                if seenHashes.insert(hashHex).inserted {
                    touchedHashes.append(hashHex)
                }
            }

            // Snapshot all existing slot files for every hash chain touched by this batch.
            var chainSnapshots: [String: [(index: Int, url: URL, data: Data)]] = [:]
            do {
                for hashHex in touchedHashes {
                    chainSnapshots[hashHex] = try snapshotChain(nsDir: nsDir, hashHex: hashHex)
                }
                try ensureNamespaceDirectory(nsDir)
            } catch let err as DirectError {
                throw err
            } catch {
                throw DirectError.status(ModStatus.ioError.rawValue)
            }

            do {
                for (opIndex, op) in ops.enumerated() {
                    switch op {
                    case let .put(key, value):
                        let hashHex = Self.hashKeyHex(key)
                        let recordData = Self.encodeRecord(key: key, value: value)
                        let targetURL: URL
                        switch try findSlot(nsDir: nsDir, hashHex: hashHex, key: key) {
                        case let .found(_, url, _):
                            targetURL = url
                        case let .absent(nextIndex):
                            targetURL = slotURL(nsDir: nsDir, hashHex: hashHex, index: nextIndex)
                        }
                        try s.onBeforeBatchMutation?(opIndex, targetURL)
                        try writeAtomically(recordData, to: targetURL)
                    case let .delete(key):
                        let hashHex = Self.hashKeyHex(key)
                        _ = try deleteUnlocked(nsDir: nsDir, hashHex: hashHex, key: key, opIndex: opIndex, hook: s.onBeforeBatchMutation)
                    }
                }
            } catch let err {
                rollbackChains(nsDir: nsDir, touchedHashes: touchedHashes, snapshots: chainSnapshots, nsDirExisted: nsDirExisted)
                if let directErr = err as? DirectError {
                    throw directErr
                }
                throw DirectError.status(ModStatus.ioError.rawValue)
            }
        }
    }

    public func clear(namespace: String) throws -> Int {
        try StorageValidation.validateNamespace(namespace)
        let nsDir = namespaceURL(namespace)
        return try state.withLock { _ in
            guard FileManager.default.fileExists(atPath: nsDir.path) else {
                return 0
            }
            do {
                let names = try FileManager.default.contentsOfDirectory(atPath: nsDir.path)
                let recFiles = names.filter { $0.hasSuffix(Self.recordExtension) }
                for name in recFiles {
                    try FileManager.default.removeItem(at: nsDir.appendingPathComponent(name))
                }
                return recFiles.count
            } catch {
                throw DirectError.status(ModStatus.ioError.rawValue)
            }
        }
    }

    /// Removes the entire isolated root directory for clean test teardown.
    public func removeAllData() {
        state.withLock { _ in
            try? FileManager.default.removeItem(at: rootDirectory)
        }
    }

    // MARK: - Internal helpers

    private enum SlotLookup {
        case found(index: Int, url: URL, entry: StorageEntry)
        case absent(nextFreeIndex: Int)
    }

    private func namespaceURL(_ namespace: String) -> URL {
        rootDirectory.appendingPathComponent(namespace, isDirectory: true)
    }

    private func slotURL(nsDir: URL, hashHex: String, index: Int) -> URL {
        let name = index == 0 ? "\(hashHex)\(Self.recordExtension)" : "\(hashHex)_\(index)\(Self.recordExtension)"
        return nsDir.appendingPathComponent(name)
    }

    private func findSlot(nsDir: URL, hashHex: String, key: [UInt8]) throws -> SlotLookup {
        var index = 0
        while true {
            let url = slotURL(nsDir: nsDir, hashHex: hashHex, index: index)
            guard FileManager.default.fileExists(atPath: url.path) else {
                return .absent(nextFreeIndex: index)
            }
            let entry = try readRecord(at: url)
            if entry.key == key {
                return .found(index: index, url: url, entry: entry)
            }
            index += 1
        }
    }

    private func deleteUnlocked(
        nsDir: URL,
        hashHex: String,
        key: [UInt8],
        opIndex: Int?,
        hook: ((_ opIndex: Int, _ targetURL: URL) throws -> Void)?
    ) throws -> Bool {
        let foundIndex: Int
        let foundURL: URL
        switch try findSlot(nsDir: nsDir, hashHex: hashHex, key: key) {
        case let .found(index, url, _):
            foundIndex = index
            foundURL = url
        case .absent:
            return false
        }

        // Keep collision chains dense by shifting the tail slot into the vacated slot.
        var lastIndex = foundIndex
        while FileManager.default.fileExists(atPath: slotURL(nsDir: nsDir, hashHex: hashHex, index: lastIndex + 1).path) {
            lastIndex += 1
        }
        do {
            if let opIndex {
                try hook?(opIndex, foundURL)
            }
            if lastIndex == foundIndex {
                try FileManager.default.removeItem(at: foundURL)
            } else {
                let tailURL = slotURL(nsDir: nsDir, hashHex: hashHex, index: lastIndex)
                let tailData = try Data(contentsOf: tailURL)
                try writeAtomically(tailData, to: foundURL)
                try FileManager.default.removeItem(at: tailURL)
            }
            return true
        } catch let err as DirectError {
            throw err
        } catch {
            throw DirectError.status(ModStatus.ioError.rawValue)
        }
    }

    private func snapshotChain(nsDir: URL, hashHex: String) throws -> [(index: Int, url: URL, data: Data)] {
        var slots: [(index: Int, url: URL, data: Data)] = []
        var index = 0
        while true {
            let url = slotURL(nsDir: nsDir, hashHex: hashHex, index: index)
            guard FileManager.default.fileExists(atPath: url.path) else {
                break
            }
            let data = try Data(contentsOf: url)
            slots.append((index: index, url: url, data: data))
            index += 1
        }
        return slots
    }

    private func rollbackChains(
        nsDir: URL,
        touchedHashes: [String],
        snapshots: [String: [(index: Int, url: URL, data: Data)]],
        nsDirExisted: Bool
    ) {
        for hashHex in touchedHashes {
            let saved = snapshots[hashHex] ?? []
            for slot in saved {
                try? writeAtomically(slot.data, to: slot.url)
            }
            var extraIndex = saved.count
            while true {
                let extraURL = slotURL(nsDir: nsDir, hashHex: hashHex, index: extraIndex)
                guard FileManager.default.fileExists(atPath: extraURL.path) else {
                    break
                }
                try? FileManager.default.removeItem(at: extraURL)
                extraIndex += 1
            }
        }
        if !nsDirExisted, let remaining = try? FileManager.default.contentsOfDirectory(atPath: nsDir.path), remaining.isEmpty {
            try? FileManager.default.removeItem(at: nsDir)
        }
    }

    private func readRecord(at url: URL) throws -> StorageEntry {
        let data: Data
        do {
            data = try Data(contentsOf: url)
        } catch {
            throw DirectError.status(ModStatus.ioError.rawValue)
        }
        return try Self.decodeRecord(data)
    }

    private static func hashKeyHex(_ key: [UInt8]) -> String {
        let digest = SHA256.hash(data: key)
        return StorageKeyCodec.encodeHex(Array(digest))
    }

    private static func encodeRecord(key: [UInt8], value: [UInt8]) -> Data {
        var bytes = [UInt8]()
        bytes.reserveCapacity(recordHeaderSize + key.count + value.count)
        bytes.append(contentsOf: recordMagic)
        bytes.append(recordVersion)
        NvLittleEndian.appendU32(UInt32(key.count), to: &bytes)
        NvLittleEndian.appendU32(UInt32(value.count), to: &bytes)
        bytes.append(contentsOf: key)
        bytes.append(contentsOf: value)
        return Data(bytes)
    }

    private static func decodeRecord(_ data: Data) throws -> StorageEntry {
        guard data.count >= recordHeaderSize else {
            throw DirectError.status(ModStatus.codec.rawValue)
        }
        let bytes = [UInt8](data)
        guard bytes[0] == recordMagic[0],
              bytes[1] == recordMagic[1],
              bytes[2] == recordMagic[2],
              bytes[3] == recordMagic[3],
              bytes[4] == recordVersion
        else {
            throw DirectError.status(ModStatus.codec.rawValue)
        }
        guard let keyLen = Int(exactly: NvLittleEndian.loadU32(bytes, at: 5)),
              let valLen = Int(exactly: NvLittleEndian.loadU32(bytes, at: 9))
        else {
            throw DirectError.status(ModStatus.codec.rawValue)
        }
        guard keyLen >= 1,
              keyLen <= StorageLimits.maxKeyLength,
              valLen >= 0,
              valLen <= StorageLimits.maxValueLength,
              bytes.count == recordHeaderSize + keyLen + valLen
        else {
            throw DirectError.status(ModStatus.codec.rawValue)
        }
        let keyStart = recordHeaderSize
        let keyEnd = keyStart + keyLen
        let key = Array(bytes[keyStart..<keyEnd])
        let value = Array(bytes[keyEnd..<(keyEnd + valLen)])
        return StorageEntry(key: key, value: value)
    }
}
