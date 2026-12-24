import CryptoKit
import Foundation
import NativeViewHost

/// Records of the transfers of one background session, one file each, replaced atomically.
///
/// They live in the app's private storage, stay out of backups, and can be read while the device is
/// locked once it was unlocked after its start, because the system may wake the app then.
internal final class TransferJournal: Sendable {
    let directory: URL
    /// `nil` once closed. On macOS an open file with a lock, because several processes can share this
    /// storage. Apps elsewhere have theirs to themselves, and the system ends an app that holds a file
    /// lock while it is suspended.
    private let hold: NvLockedState<Int32?>

    private static let suffix = "transfer"

    static let defaultRoot: URL = {
        let files = FileManager.default
        #if os(tvOS)
        // The only place where apps may write there. The system may empty it.
        let base = files.urls(for: .cachesDirectory, in: .userDomainMask)[0]
        #else
        let base = files.urls(for: .applicationSupportDirectory, in: .userDomainMask)[0]
        #endif
        let app = Bundle.main.bundleIdentifier ?? ProcessInfo.processInfo.processName
        return base.appendingPathComponent(app).appendingPathComponent("nativeview-http")
    }()

    /// Fails with `InvalidArg` while another process has the same journal open.
    init(root: URL, identifier: String) throws {
        let name = SHA256.hash(data: Data(identifier.utf8)).prefix(16).map { String(format: "%02x", $0) }.joined()
        directory = root.appendingPathComponent(name, isDirectory: true)
        var attributes: [FileAttributeKey: Any] = [.posixPermissions: 0o700]
        #if !os(macOS)
        attributes[.protectionKey] = FileProtectionType.completeUntilFirstUserAuthentication
        #endif
        do {
            try FileManager.default.createDirectory(at: directory, withIntermediateDirectories: true, attributes: attributes)
            var privately = URLResourceValues()
            privately.isExcludedFromBackup = true
            var target = directory
            try target.setResourceValues(privately)
        } catch {
            throw failure(.ioError)
        }
        #if os(macOS)
        let lock = open(directory.appendingPathComponent("lock").path, O_RDWR | O_CREAT | O_CLOEXEC, 0o600)
        guard lock >= 0 else { throw failure(.ioError) }
        guard flock(lock, LOCK_EX | LOCK_NB) == 0 else {
            Darwin.close(lock)
            throw failure(.invalidArg)
        }
        hold = NvLockedState(lock)
        #else
        hold = NvLockedState(0)
        #endif
    }

    deinit { close() }

    /// Leaves the records to whoever opens the journal next. Nothing is recorded afterwards.
    func close() {
        hold.withLock {
            #if os(macOS)
            if let lock = $0 { _ = Darwin.close(lock) }
            #endif
            $0 = nil
        }
    }

    /// Every readable record, oldest first, and whether earlier runs left anything at all. Deletes
    /// damaged records and files that belong to none.
    func load() -> (records: [TransferRecord], isNew: Bool) {
        let files = (try? FileManager.default.contentsOfDirectory(at: directory, includingPropertiesForKeys: nil)) ?? []
        let found = files.filter { $0.lastPathComponent != "lock" }
        let records = found.filter { $0.pathExtension == Self.suffix }.compactMap { file in
            (try? Data(contentsOf: file)).flatMap { try? PropertyListDecoder().decode(TransferRecord.self, from: $0) }
        }
        let known = Set(records.flatMap { [self.file(for: $0.key), body(for: $0.key)] }.map(\.lastPathComponent))
        for file in found where !known.contains(file.lastPathComponent) {
            try? FileManager.default.removeItem(at: file)
        }
        return (records.sorted { $0.createdAt < $1.createdAt }, found.isEmpty)
    }

    /// `durably`: also survives a power failure, so that later changes cannot overtake it.
    func write(_ record: TransferRecord, durably: Bool = false) throws {
        try hold.withLock { if $0 != nil { try replace(record, durably: durably) } }
    }

    private func replace(_ record: TransferRecord, durably: Bool) throws {
        let encoder = PropertyListEncoder()
        encoder.outputFormat = .binary
        let target = file(for: record.key)
        let staged = target.appendingPathExtension("tmp")
        try encoder.encode(record).write(to: staged)
        if durably { try staged.synchronize() }
        guard rename(staged.path, target.path) == 0 else { throw failure(.ioError) }
        if durably { try? directory.synchronize() }
    }

    func remove(_ key: String) {
        hold.withLock { if $0 != nil { unlink(file(for: key).path) } }
    }

    /// Where the body of a background upload waits that does not come from a file of the app.
    func body(for key: String) -> URL {
        directory.appendingPathComponent(key).appendingPathExtension("body")
    }

    private func file(for key: String) -> URL {
        directory.appendingPathComponent(key).appendingPathExtension(Self.suffix)
    }
}

internal extension URL {
    /// Writes a file or the entries of a directory through to the disk.
    func synchronize() throws {
        let descriptor = open(path, O_RDONLY)
        guard descriptor >= 0 else { throw failure(.ioError) }
        defer { close(descriptor) }
        guard fsync(descriptor) == 0 else { throw failure(.ioError) }
    }
}
