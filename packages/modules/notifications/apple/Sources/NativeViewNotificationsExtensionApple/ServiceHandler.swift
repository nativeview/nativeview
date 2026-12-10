#if !os(tvOS)
import Foundation
import UserNotifications

/// App-level rewrite step run before media download: end-to-end decryption, localization, or any
/// other payload mutation. Mutate `content` in place; throwing delivers the original content.
public protocol NvNotificationPayloadMutator: Sendable {
    func mutate(_ content: UNMutableNotificationContent, request: UNNotificationRequest) async throws
}

/// `Sendable` wrapper for UserNotifications values handed into the processing task. The values
/// are only touched from that task (or under `Delivery`'s lock).
private struct Unchecked<Value>: @unchecked Sendable {
    let value: Value
}

/// Delivers exactly one content to the system: the processed result, or the best attempt when
/// time expires first.
private final class Delivery: @unchecked Sendable {
    private let lock = NSLock()
    private var handler: ((UNNotificationContent) -> Void)?
    private var bestAttempt: UNNotificationContent
    private var task: Task<Void, Never>?

    init(original: UNNotificationContent, handler: @escaping (UNNotificationContent) -> Void) {
        self.bestAttempt = original
        self.handler = handler
    }

    func attach(_ task: Task<Void, Never>) {
        lock.withLock { self.task = task }
    }

    func update(_ content: UNNotificationContent) {
        lock.withLock { bestAttempt = content }
    }

    /// Delivers `content` unless something was delivered already; returns whether it was.
    @discardableResult
    func finish(_ content: UNNotificationContent) -> Bool {
        let handler: ((UNNotificationContent) -> Void)? = lock.withLock {
            defer { self.handler = nil }
            return self.handler
        }
        handler?(content)
        return handler != nil
    }

    /// Cancels in-flight work (downloads stop immediately) and delivers the best attempt.
    func expire() {
        let (task, content): (Task<Void, Never>?, UNNotificationContent) = lock.withLock { (self.task, bestAttempt) }
        task?.cancel()
        finish(content)
    }
}

/// Notification Service Extension principal class. Subclass it in the `.appex` and point
/// `NSExtensionPrincipalClass` at the subclass:
///
/// ```swift
/// final class NotificationService: NvNotificationServiceHandler {
///     override var appGroupIdentifier: String? { "group.com.example.app" }
/// }
/// ```
///
/// For each push carrying `"mutable-content": 1` it runs the optional ``mutator``, records a
/// receipt (and optionally bumps the unread badge) in the App Group store, then downloads the
/// media referenced by `nv_attachment_url` / `attachment_url` / `image_url` (HTTPS only, type and
/// size checked, streamed to a temporary file) and attaches it. When the system signals expiry,
/// downloads are cancelled and the best content so far is delivered.
open class NvNotificationServiceHandler: UNNotificationServiceExtension, @unchecked Sendable {
    /// Payload keys searched, in order, for the media URL.
    public static let attachmentURLKeys = ["nv_attachment_url", "attachment_url", "image_url"]

    private let lock = NSLock()
    private var delivery: Delivery?

    /// Optional payload rewrite step; `nil` skips it.
    open var mutator: (any NvNotificationPayloadMutator)? { nil }
    /// App Group suite for ``NvNotificationAppGroupStore`` handoff; `nil` disables it.
    open var appGroupIdentifier: String? { nil }
    /// Sets `content.badge` from the App Group unread counter (incremented per push).
    open var incrementsUnreadBadge: Bool { false }
    /// Upper bound for downloaded media; Apple's per-type attachment limits still apply.
    open var maxAttachmentBytes: Int64 { 10 * 1024 * 1024 }
    /// Session configuration for media downloads (tests inject `protocolClasses`).
    open var downloadConfiguration: URLSessionConfiguration { .ephemeral }

    override open func didReceive(
        _ request: UNNotificationRequest,
        withContentHandler contentHandler: @escaping (UNNotificationContent) -> Void
    ) {
        let delivery = Delivery(original: request.content, handler: contentHandler)
        lock.withLock { self.delivery = delivery }
        let input = Unchecked(value: request)
        let config = Unchecked(value: downloadConfiguration)
        let mutator = self.mutator
        let store = appGroupIdentifier.flatMap(NvNotificationAppGroupStore.init(suiteName:))
        let bumpBadge = incrementsUnreadBadge
        let maxBytes = maxAttachmentBytes
        delivery.attach(Task {
            let request = input.value
            guard let content = request.content.mutableCopy() as? UNMutableNotificationContent else {
                delivery.finish(request.content)
                return
            }
            if let mutator {
                do {
                    try await mutator.mutate(content, request: request)
                } catch {
                    delivery.finish(request.content)
                    return
                }
            }
            // After expiry the best attempt is already delivered: leave shared state untouched.
            if let store, !Task.isCancelled {
                store.appendReceipt(NvNotificationReceipt(id: request.identifier, title: content.title))
                if bumpBadge {
                    content.badge = NSNumber(value: store.incrementUnread())
                }
            }
            delivery.update(content.copy() as? UNNotificationContent ?? content)
            if !Task.isCancelled, let url = Self.attachmentURL(in: content.userInfo),
               let attachment = try? await NvMediaDownloader(configuration: config.value, maxBytes: maxBytes)
                   .attachment(from: url) {
                content.attachments = [attachment]
            }
            if !delivery.finish(content) {
                // Expired meanwhile: the system never takes these files.
                for attachment in content.attachments {
                    try? FileManager.default.removeItem(at: attachment.url)
                }
            }
        })
    }

    override open func serviceExtensionTimeWillExpire() {
        let current: Delivery? = lock.withLock { delivery }
        current?.expire()
    }

    /// First valid absolute URL found under ``attachmentURLKeys`` (top level or inside `nv_data`).
    public static func attachmentURL(in userInfo: [AnyHashable: Any]) -> URL? {
        let nested = userInfo["nv_data"] as? [AnyHashable: Any] ?? [:]
        for key in attachmentURLKeys {
            if let raw = (userInfo[key] ?? nested[key]) as? String, let url = URL(string: raw), url.scheme != nil {
                return url
            }
        }
        return nil
    }
}
#endif
