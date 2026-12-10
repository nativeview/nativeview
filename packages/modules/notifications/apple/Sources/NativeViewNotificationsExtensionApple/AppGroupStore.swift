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
/// Every read-modify-write runs under an in-process lock plus, when the App Group container is
/// reachable, an exclusive `flock` on a file inside it, so the extension and the app never lose
/// each other's updates.
public final class NvNotificationAppGroupStore: @unchecked Sendable {
    /// Receipt ring capacity; older receipts are dropped first.
    public static let maxReceipts = 64

    private static let unreadKey = "nv.notifications.unread"
    private static let receiptsKey = "nv.notifications.receipts"
    private static let processLock = NSLock()

    private let defaults: UserDefaults
    private let lockPath: String?

    /// Returns `nil` when `suiteName` cannot back a `UserDefaults` suite.
    public init?(suiteName: String) {
        guard let defaults = UserDefaults(suiteName: suiteName) else { return nil }
        self.defaults = defaults
        self.lockPath = FileManager.default
            .containerURL(forSecurityApplicationGroupIdentifier: suiteName)?
            .appendingPathComponent("nv-notifications.lock").path
    }

    private func locked<R>(_ body: () -> R) -> R {
        Self.processLock.lock()
        defer { Self.processLock.unlock() }
        let fd = lockPath.map { open($0, O_CREAT | O_RDWR, 0o600) } ?? -1
        if fd >= 0 { flock(fd, LOCK_EX) }
        defer {
            if fd >= 0 {
                flock(fd, LOCK_UN)
                close(fd)
            }
        }
        return body()
    }

    /// Current unread count (never negative).
    public var unreadCount: Int {
        locked { max(0, defaults.integer(forKey: Self.unreadKey)) }
    }

    /// Atomically adds `delta` (clamped at zero) and returns the new count.
    @discardableResult
    public func incrementUnread(by delta: Int = 1) -> Int {
        locked {
            let (sum, overflow) = max(0, defaults.integer(forKey: Self.unreadKey)).addingReportingOverflow(delta)
            let next = overflow ? Int.max : max(0, sum)
            defaults.set(next, forKey: Self.unreadKey)
            return next
        }
    }

    /// Replaces the unread count (negative values clamp to zero).
    public func setUnreadCount(_ count: Int) {
        locked { defaults.set(max(0, count), forKey: Self.unreadKey) }
    }

    /// Appends `receipt`, keeping only the newest ``maxReceipts``.
    public func appendReceipt(_ receipt: NvNotificationReceipt) {
        locked {
            var list = loadReceipts()
            list.append(receipt)
            if list.count > Self.maxReceipts {
                list.removeFirst(list.count - Self.maxReceipts)
            }
            storeReceipts(list)
        }
    }

    /// Receipts oldest-first without removing them.
    public func receipts() -> [NvNotificationReceipt] {
        locked { loadReceipts() }
    }

    /// Returns and clears all receipts (main-app handoff).
    public func drainReceipts() -> [NvNotificationReceipt] {
        locked {
            let list = loadReceipts()
            defaults.removeObject(forKey: Self.receiptsKey)
            return list
        }
    }

    private func loadReceipts() -> [NvNotificationReceipt] {
        guard let data = defaults.data(forKey: Self.receiptsKey) else { return [] }
        return (try? PropertyListDecoder().decode([NvNotificationReceipt].self, from: data)) ?? []
    }

    private func storeReceipts(_ list: [NvNotificationReceipt]) {
        let encoder = PropertyListEncoder()
        encoder.outputFormat = .binary
        if let data = try? encoder.encode(list) {
            defaults.set(data, forKey: Self.receiptsKey)
        }
    }
}
