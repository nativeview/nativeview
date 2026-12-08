import Foundation
import NativeViewHost
import NativeViewStorageApple
import SwiftUI

public struct ShowcaseEntryRow: Identifiable, Equatable, Sendable {
    public let id: String
    public let keyText: String
    public let rawKey: [UInt8]
    public let rawValue: [UInt8]
    public let displayValue: String
}

public struct ShowcaseLogEntry: Identifiable, Equatable, Sendable {
    public let id: Int
    public let message: String
    public let isError: Bool
}

@MainActor
public final class StorageShowcaseController: ObservableObject {
    public static let maxLogEntries = 50
    public static let defaultScanLimit = 256

    @Published public var mode: DriverMode {
        didSet {
            if oldValue != mode {
                lastReadBytes = nil
                lastError = nil
                reload(label: "Switched driver to \(mode.rawValue)")
            }
        }
    }
    @Published public private(set) var namespace: String = ShowcasePresets.defaultNamespace
    @Published public var namespaceInput: String = ShowcasePresets.defaultNamespace
    @Published public var keyText: String = ShowcasePresets.keyThemePref
    @Published public var valueText: String = ShowcasePresets.themePrefCycle[0]
    @Published public var prefixFilter: String = ""

    @Published public private(set) var entries: [ShowcaseEntryRow] = []
    @Published public private(set) var themePref: String?
    @Published public private(set) var draftNote: String?
    @Published public private(set) var counterRaw: [UInt8]?
    @Published public private(set) var lastReadBytes: [UInt8]?
    @Published public private(set) var lastReadKey: String?
    @Published public private(set) var lastOp: String = "Loaded"
    @Published public private(set) var statusMessage: String = "Ready"
    @Published public private(set) var lastError: String?
    @Published public private(set) var lastErrorStatus: Int32?
    @Published public private(set) var lastProbeStatus: ModStatus?
    @Published public private(set) var logs: [ShowcaseLogEntry] = []

    public let pool: StorageDriverPool
    private var nextLogId: Int = 1

    public init(
        pool: StorageDriverPool,
        initialMode: DriverMode = .userDefaultsSuite
    ) {
        self.pool = pool
        self.mode = initialMode
        reload(label: "Loaded")
    }

    public convenience init(initialMode: DriverMode = .userDefaultsSuite) throws {
        let pool = try StorageDriverPool()
        self.init(pool: pool, initialMode: initialMode)
    }

    private var activeStore: any StorageStore {
        pool.store(for: mode)
    }

    public var counterValue: UInt32 {
        counterRaw.flatMap(ShowcasePresets.decodeCounterBytes) ?? 0
    }

    public var keyCount: Int {
        entries.count
    }

    public var activeLocationSummary: String {
        switch mode {
        case .userDefaultsSuite:
            return "suite: \(pool.suiteName)"
        case .fileDirectory:
            return "dir: \(pool.storageDirectory.path)"
        }
    }

    public var formattedLastRead: String {
        guard let bytes = lastReadBytes else { return "<not found>" }
        return ShowcasePresets.formatDisplayValue(bytes, key: lastReadKey)
    }

    public func applyNamespaceInput() {
        switchNamespace(namespaceInput)
    }

    public func switchNamespace(_ newNamespace: String) {
        namespaceInput = newNamespace
        do {
            try StorageValidation.validateNamespace(newNamespace)
        } catch {
            recordError(op: "Namespace -> \(newNamespace)", error: error)
            return
        }
        namespace = newNamespace
        lastReadBytes = nil
        lastReadKey = nil
        reload(label: "Namespace -> \(newNamespace)")
    }

    public func reload(label: String = "Reloaded") {
        do {
            let prefixBytes = Array(prefixFilter.utf8)
            let scanned = try activeStore.scanPrefix(
                namespace: namespace,
                prefix: prefixBytes,
                limit: Self.defaultScanLimit
            )

            // Read preset keys directly via O(1) get() so >256 entries never hide them.
            let themeRaw = try activeStore.get(
                namespace: namespace,
                key: Array(ShowcasePresets.keyThemePref.utf8)
            )
            let draftRaw = try activeStore.get(
                namespace: namespace,
                key: Array(ShowcasePresets.keyDraftNote.utf8)
            )
            let counterBytes = try activeStore.get(
                namespace: namespace,
                key: Array(ShowcasePresets.keyCounterBytes.utf8)
            )
            themePref = themeRaw.map { String(decoding: $0, as: UTF8.self) }
            draftNote = draftRaw.map { String(decoding: $0, as: UTF8.self) }
            counterRaw = counterBytes

            entries = scanned.map { entry in
                let keyStr = String(decoding: entry.key, as: UTF8.self)
                return ShowcaseEntryRow(
                    id: StorageKeyCodec.encodeHex(entry.key),
                    keyText: keyStr,
                    rawKey: entry.key,
                    rawValue: entry.value,
                    displayValue: ShowcasePresets.formatDisplayValue(entry.value, key: keyStr)
                )
            }
            clearError()
            lastOp = label
            statusMessage = "Status: OK (\(entries.count) keys in '\(namespace)')"
            appendLog("\(label) [\(mode.rawValue)] ns=\(namespace) keys=\(entries.count)", isError: false)
        } catch {
            recordError(op: label, error: error)
        }
    }

    public func reopenStore() {
        do {
            try pool.reopen()
            reload(label: "Reopened Host")
        } catch {
            recordError(op: "Reopen Host", error: error)
        }
    }

    public func saveThemePref() {
        let next = ShowcasePresets.nextCycleValue(current: themePref, cycle: ShowcasePresets.themePrefCycle)
        putRaw(key: Array(ShowcasePresets.keyThemePref.utf8), value: Array(next.utf8), label: "Saved theme_pref")
    }

    public func saveDraftNote() {
        let next = ShowcasePresets.nextCycleValue(current: draftNote, cycle: ShowcasePresets.draftNoteCycle)
        putRaw(key: Array(ShowcasePresets.keyDraftNote.utf8), value: Array(next.utf8), label: "Saved draft_note")
    }

    public func incrementCounter() {
        let next = counterValue &+ 1
        let bytes = ShowcasePresets.encodeCounterBytes(next)
        putRaw(key: Array(ShowcasePresets.keyCounterBytes.utf8), value: bytes, label: "Incremented counter_bytes")
    }

    public func batchSeed() {
        let next = counterValue &+ 1
        let ops: [StorageWriteOp] = [
            .put(key: Array(ShowcasePresets.keyThemePref.utf8), value: Array(ShowcasePresets.themePrefCycle[0].utf8)),
            .put(key: Array(ShowcasePresets.keyDraftNote.utf8), value: Array(ShowcasePresets.draftNoteCycle[0].utf8)),
            .put(key: Array(ShowcasePresets.keyCounterBytes.utf8), value: ShowcasePresets.encodeCounterBytes(next)),
        ]
        do {
            try activeStore.commitBatch(namespace: namespace, ops: ops)
            reload(label: "Batch Seeded")
        } catch {
            recordError(op: "Batch Seed", error: error)
        }
    }

    public func putUtf8() {
        putRaw(key: Array(keyText.utf8), value: Array(valueText.utf8), label: "Put '\(keyText)'")
    }

    public func putBinarySample() {
        putRaw(key: Array(keyText.utf8), value: ShowcasePresets.binarySample, label: "Put Binary '\(keyText)'")
    }

    public func putRaw(key: [UInt8], value: [UInt8], label: String) {
        do {
            try activeStore.put(namespace: namespace, key: key, value: value)
            lastReadBytes = value
            lastReadKey = String(decoding: key, as: UTF8.self)
            reload(label: label)
        } catch {
            recordError(op: label, error: error)
        }
    }

    @discardableResult
    public func getValue() -> [UInt8]? {
        getRaw(key: Array(keyText.utf8))
    }

    @discardableResult
    public func getRaw(key: [UInt8]) -> [UInt8]? {
        do {
            let value = try activeStore.get(namespace: namespace, key: key)
            let keyStr = String(decoding: key, as: UTF8.self)
            lastReadBytes = value
            lastReadKey = value == nil ? nil : keyStr
            clearError()
            lastOp = "Get"
            if let value {
                statusMessage = "Status: read \(value.count) B for '\(keyStr)'"
                appendLog("GET [\(mode.rawValue)] \(namespace)/\(keyStr) -> \(value.count) B", isError: false)
            } else {
                statusMessage = "Status: key '\(keyStr)' not found"
                appendLog("GET [\(mode.rawValue)] \(namespace)/\(keyStr) -> nil", isError: false)
            }
            return value
        } catch {
            recordError(op: "Get", error: error)
            return nil
        }
    }

    @discardableResult
    public func deleteKey() -> Bool {
        deleteRaw(key: Array(keyText.utf8))
    }

    @discardableResult
    public func deleteRaw(key: [UInt8]) -> Bool {
        do {
            let removed = try activeStore.delete(namespace: namespace, key: key)
            if removed {
                lastReadBytes = nil
                lastReadKey = nil
            }
            let keyLabel = String(decoding: key, as: UTF8.self)
            reload(label: removed ? "Deleted '\(keyLabel)'" : "Delete Absent '\(keyLabel)'")
            return removed
        } catch {
            recordError(op: "Delete", error: error)
            return false
        }
    }

    @discardableResult
    public func clearNamespace() -> Int {
        do {
            let removed = try activeStore.clear(namespace: namespace)
            lastReadBytes = nil
            lastReadKey = nil
            reload(label: "Cleared \(removed) keys")
            return removed
        } catch {
            recordError(op: "Clear", error: error)
            return 0
        }
    }

    public func probeInvalidNamespace(_ badNamespace: String, label: String) {
        runValidationProbe(label: label) {
            try activeStore.put(namespace: badNamespace, key: [0x6B], value: [0x76])
        }
    }

    public func probeEmptyKey() {
        runValidationProbe(label: "empty key") {
            try activeStore.put(namespace: ShowcasePresets.defaultNamespace, key: [], value: [0x76])
        }
    }

    public func probeOversizedKey() {
        runValidationProbe(label: "oversized key (>64 KiB)") {
            let hugeKey = [UInt8](repeating: 0x41, count: StorageLimits.maxKeyLength + 1)
            try activeStore.put(namespace: ShowcasePresets.defaultNamespace, key: hugeKey, value: [0x76])
        }
    }

    public func clearLogs() {
        logs.removeAll()
        statusMessage = "Log cleared"
    }

    public func teardownIsolatedStorage() {
        pool.teardownIsolatedStorage()
    }

    private func runValidationProbe(label: String, action: () throws -> Void) {
        do {
            try action()
            lastProbeStatus = nil
            lastError = "Validation probe (\(label)) unexpectedly succeeded"
            lastErrorStatus = nil
            statusMessage = "Probe failed"
            appendLog("PROBE FAIL [\(mode.rawValue)] \(label) succeeded unexpectedly", isError: true)
        } catch DirectError.status(ModStatus.invalidArg.rawValue) {
            let code = ModStatus.invalidArg.rawValue
            clearError()
            lastProbeStatus = .invalidArg
            lastOp = "Probe OK"
            statusMessage = "Validation probe passed (\(label)): invalidArg (\(code))"
            appendLog("PROBE OK [\(mode.rawValue)] \(label) -> invalidArg (\(code))", isError: false)
        } catch {
            lastProbeStatus = nil
            recordError(op: "Probe \(label)", error: error)
        }
    }

    private func clearError() {
        lastError = nil
        lastErrorStatus = nil
    }

    private func recordError(op: String, error: Error) {
        lastOp = op
        if case let DirectError.status(code) = error {
            lastErrorStatus = code
            let name = ModStatus(rawValue: code).map { "\($0)" } ?? "status"
            lastError = "\(op) failed: \(name) (\(code))"
        } else {
            lastErrorStatus = nil
            lastError = "\(op) failed: \(error)"
        }
        statusMessage = "Status: \(lastError ?? "error")"
        appendLog("ERR [\(mode.rawValue)] \(lastError ?? "\(error)")", isError: true)
    }

    private func appendLog(_ message: String, isError: Bool) {
        logs.insert(ShowcaseLogEntry(id: nextLogId, message: message, isError: isError), at: 0)
        nextLogId += 1
        if logs.count > Self.maxLogEntries {
            logs.removeLast(logs.count - Self.maxLogEntries)
        }
    }
}
