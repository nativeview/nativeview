import Darwin
import Foundation

/// One push handled by the Notification Service Extension, handed off to the main app.
public struct NvNotificationReceipt: Codable, Equatable, Sendable {
    public let id: String
    public let title: String
    public let receivedUnixMs: Int64

    public init(id: String, title: String, receivedUnixMs: Int64 = Int64(Date().timeIntervalSince1970 * 1000)) {
        self.id = id
        self.title = title
        self.receivedUnixMs = receivedUnixMs
    }
}

/// Small App Group store shared by the extension and the main app: an unread counter for the
/// icon badge and a bounded ring of the most recent receipts.
///
/// With an App Group container, the state lives in one binary property list inside it. Every
/// read-modify-write holds an exclusive `flock` on a sibling lock file and replaces the state file
/// atomically, so the extension and the app (separate processes) never lose each other's updates
/// or read a torn file. Without a container (entitlement missing, tests), `UserDefaults(suiteName:)`
/// backs the store for this process only.
public final class NvNotificationAppGroupStore: @unchecked Sendable {
    /// Receipt ring capacity; older receipts are dropped first.
    public static let maxReceipts = 64

    private struct State: Codable {
        var unread: Int = 0
        var receipts: [NvNotificationReceipt] = []
    }

    private enum Backing {
        case file(state: URL, lock: URL)
        case defaults(UserDefaults)
    }

    private static let unreadKey = "nv.notifications.unread"
    private static let receiptsKey = "nv.notifications.receipts"
    private static let processLock = NSLock()

    private let backing: Backing

    /// Returns `nil` when `suiteName` can back neither a writable container file nor a `UserDefaults` suite.
    public convenience init?(suiteName: String) {
        if let container = FileManager.default.containerURL(forSecurityApplicationGroupIdentifier: suiteName),
           Self.isWritableContainer(container)
        {
            self.init(directory: container)
        } else if let defaults = UserDefaults(suiteName: suiteName) {
            self.init(backing: .defaults(defaults))
        } else {
            return nil
        }
    }

    private static func isWritableContainer(_ url: URL) -> Bool {
        do {
            try FileManager.default.createDirectory(at: url, withIntermediateDirectories: true)
            return access(url.path, W_OK) == 0
        } catch {
            return false
        }
    }

    /// File-backed store in `directory` (the App Group container in production).
    convenience init(directory: URL) {
        self.init(backing: .file(
            state: directory.appendingPathComponent("nv-notifications-store.plist"),
            lock: directory.appendingPathComponent("nv-notifications-store.lock")
        ))
    }

    private init(backing: Backing) {
        self.backing = backing
    }

    /// Runs `body` on the current state under the in-process lock and, for file backing, an
    /// exclusive cross-process `flock`; persists the state when `body` changed it.
    private func transact<R>(_ body: (inout State) -> R) -> R {
        Self.processLock.lock()
        defer { Self.processLock.unlock() }
        switch backing {
        case .defaults(let defaults):
            var state = State(
                unread: max(0, defaults.integer(forKey: Self.unreadKey)),
                receipts: defaults.data(forKey: Self.receiptsKey).flatMap {
                    try? PropertyListDecoder().decode([NvNotificationReceipt].self, from: $0)
                } ?? []
            )
            let before = state
            let result = body(&state)
            if state.unread != before.unread { defaults.set(state.unread, forKey: Self.unreadKey) }
            if state.receipts != before.receipts {
                if state.receipts.isEmpty {
                    defaults.removeObject(forKey: Self.receiptsKey)
                } else if let data = Self.encode(state.receipts) {
                    defaults.set(data, forKey: Self.receiptsKey)
                }
            }
            return result
        case .file(let stateURL, let lockURL):
            try? FileManager.default.createDirectory(
                at: lockURL.deletingLastPathComponent(), withIntermediateDirectories: true)
            let fd = open(lockURL.path, O_CREAT | O_RDWR | O_CLOEXEC, 0o600)
            if fd >= 0 {
                while flock(fd, LOCK_EX) != 0 && errno == EINTR {}
            }
            defer {
                if fd >= 0 {
                    flock(fd, LOCK_UN)
                    close(fd)
                }
            }
            var state = (try? Data(contentsOf: stateURL)).flatMap {
                try? PropertyListDecoder().decode(State.self, from: $0)
            } ?? State()
            let before = state
            let result = body(&state)
            if state.unread != before.unread || state.receipts != before.receipts, let data = Self.encode(state) {
                try? data.write(to: stateURL, options: .atomic) // temp file + rename
            }
            return result
        }
    }

    private static func encode<T: Encodable>(_ value: T) -> Data? {
        let encoder = PropertyListEncoder()
        encoder.outputFormat = .binary
        return try? encoder.encode(value)
    }

    /// Current unread count (never negative).
    public var unreadCount: Int {
        transact { $0.unread }
    }

    /// Atomically adds `delta` (clamped at zero) and returns the new count.
    @discardableResult
    public func incrementUnread(by delta: Int = 1) -> Int {
        transact { state in
            let (sum, overflow) = max(0, state.unread).addingReportingOverflow(delta)
            state.unread = overflow ? (delta > 0 ? Int.max : 0) : max(0, sum)
            return state.unread
        }
    }

    /// Replaces the unread count (negative values clamp to zero).
    public func setUnreadCount(_ count: Int) {
        transact { $0.unread = max(0, count) }
    }

    /// Appends `receipt`, keeping only the newest ``maxReceipts``.
    public func appendReceipt(_ receipt: NvNotificationReceipt) {
        transact { state in
            state.receipts.append(receipt)
            if state.receipts.count > Self.maxReceipts {
                state.receipts.removeFirst(state.receipts.count - Self.maxReceipts)
            }
        }
    }

    /// Receipts oldest-first without removing them.
    public func receipts() -> [NvNotificationReceipt] {
        transact { $0.receipts }
    }

    /// Returns and clears all receipts (main-app handoff).
    public func drainReceipts() -> [NvNotificationReceipt] {
        transact { state in
            defer { state.receipts.removeAll() }
            return state.receipts
        }
    }
}
