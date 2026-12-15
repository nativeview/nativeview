import CNvAbi
import Foundation
import NativeViewHost
import NativeViewNotificationsApple
import NotificationsPolicy

/// Active host backend selected in the Apple showcase.
public enum NotificationsBackendMode: String, CaseIterable, Identifiable, Sendable {
    case appleHost = "Apple Host"
    case simulated = "Simulated Driver"

    public var id: String { rawValue }
}

/// Curated presets exercising normal, critical, silent, and multi-action notifications.
public struct NotificationsPreset: Identifiable, Sendable {
    public let id: String
    public let buttonLabel: String
    public let request: NotificationRequest
    public let delaySeconds: Int

    public init(id: String, buttonLabel: String, request: NotificationRequest, delaySeconds: Int = 0) {
        self.id = id
        self.buttonLabel = buttonLabel
        self.request = request
        self.delaySeconds = delaySeconds
    }

    public static let all: [NotificationsPreset] = [
        NotificationsPreset(
            id: "preset-normal",
            buttonLabel: "Normal",
            request: NotificationRequest(
                id: "notif-normal",
                title: "Build Finished",
                body: "Workspace compilation succeeded with 0 warnings.",
                subtitle: "CI Runner",
                tag: "builds",
                urgency: .normal,
                silent: false
            )
        ),
        NotificationsPreset(
            id: "preset-critical",
            buttonLabel: "Critical",
            request: NotificationRequest(
                id: "notif-critical",
                title: "Deployment Alert",
                body: "Canary error rate crossed threshold on cluster eu-west.",
                subtitle: "Production",
                tag: "alerts",
                urgency: .critical,
                silent: false
            )
        ),
        NotificationsPreset(
            id: "preset-silent",
            buttonLabel: "Silent",
            request: NotificationRequest(
                id: "notif-silent",
                title: "Background Sync",
                body: "Synced 14 offline records silently.",
                subtitle: "Sync",
                tag: "sync",
                urgency: .low,
                silent: true
            )
        ),
        NotificationsPreset(
            id: "preset-actions",
            buttonLabel: "With Actions",
            request: NotificationRequest(
                id: "notif-actions",
                title: "New Review Comment",
                body: "Alex commented on PR #412: Looks good to merge.",
                subtitle: "Code Review",
                tag: "reviews",
                urgency: .normal,
                silent: false,
                actions: [
                    NotificationAction(id: "reply", label: "Reply", foreground: true),
                    NotificationAction(id: "approve", label: "Approve"),
                    NotificationAction(id: "open-diff", label: "Open Diff", foreground: true),
                    NotificationAction(id: "mute", label: "Mute", destructive: true),
                ]
            )
        ),
        NotificationsPreset(
            id: "preset-delayed",
            buttonLabel: "Delayed (3s)",
            request: NotificationRequest(
                id: "notif-delayed",
                title: "Scheduled Reminder",
                body: "Delivered after a 3-second delay.",
                subtitle: "Timer",
                tag: "reminders",
                urgency: .normal,
                silent: false,
                actions: [
                    NotificationAction(id: "snooze", label: "Snooze"),
                    NotificationAction(id: "done", label: "Done"),
                ]
            ),
            delaySeconds: 3
        ),
        NotificationsPreset(
            id: "preset-reply",
            buttonLabel: "Inline Reply",
            request: NotificationRequest(
                id: "notif-reply",
                title: "Message from Ada",
                body: "Are we still on for 3pm?",
                subtitle: "Chat",
                tag: "chat",
                urgency: .normal,
                silent: false,
                url: "nvshowcase://chat/ada",
                actions: [
                    NotificationAction(
                        id: "reply", label: "Reply", kind: .textInput,
                        inputPlaceholder: "Type a reply", submitLabel: "Send"
                    ),
                    NotificationAction(id: "mark-read", label: "Mark as Read"),
                ],
                data: [NotificationDataEntry(key: "thread", value: "ada")]
            )
        ),
        NotificationsPreset(
            id: "preset-os-trigger",
            buttonLabel: "OS Timer (5s)",
            request: NotificationRequest(
                id: "notif-os-trigger",
                title: "Scheduled by the OS",
                body: "Delivered by UNTimeIntervalNotificationTrigger after 5 seconds.",
                subtitle: "Timer",
                tag: "reminders",
                urgency: .normal,
                silent: false,
                badge: 1,
                trigger: NotificationTrigger(kind: .delaySeconds, valueI64: 5)
            )
        ),
    ]
}


/// Invalid payload cases exercising the real C11 `nv_notifications_policy.generated.h` validator.
public enum InvalidPayloadCase: String, CaseIterable, Identifiable, Sendable {
    case invalidId = "Invalid ID"
    case blankTitle = "Blank Title"
    case oversizedTitle = "Oversized Title"
    case tooManyActions = "Too Many Actions"

    public var id: String { rawValue }

    public func makeRequest() -> NotificationRequest {
        switch self {
        case .invalidId:
            return NotificationRequest(
                id: "bad id with spaces",
                title: "Invalid ID Probe",
                body: "Identifiers cannot contain whitespace."
            )
        case .blankTitle:
            return NotificationRequest(
                id: "probe-blank-title",
                title: "   \u{200B}   ",
                body: "Titles require visible non-whitespace characters."
            )
        case .oversizedTitle:
            return NotificationRequest(
                id: "probe-oversized-title",
                title: String(repeating: "T", count: NotificationsPolicyLimits.maxTitleBytes + 1),
                body: "Title exceeds NV_MAX_NOTIFICATION_TITLE_BYTES."
            )
        case .tooManyActions:
            return NotificationRequest(
                id: "probe-too-many-actions",
                title: "Too Many Actions",
                body: "Action list exceeds NV_MAX_NOTIFICATION_ACTIONS.",
                actions: (1...(NotificationsPolicyLimits.maxActions + 1)).map {
                    NotificationAction(id: "action-\($0)", label: "Action \($0)")
                }
            )
        }
    }
}

private let unsupported = DirectError.status(ModStatus.unsupported.rawValue)

/// Injectable in-memory `HybridNotificationsHost` enforcing the same C11 validation rules as
/// `AppleNotificationsHost` for deterministic tests and interactive unbundled demos.
public final class SimulatedNotificationsHost: HybridNotificationsHost, @unchecked Sendable {
    private let lock = NSLock()
    private var _permission: NotificationPermission
    private var _requestResult: NotificationPermission
    private var _active: [NotificationRequest] = []
    private var _delivered: [NotificationRequest] = []
    private var _cancelledIds: [String] = []
    private var _cancelAllCount: Int = 0
    private var _events: [NotificationEventRecord] = []
    private var _cancelledRequestIds: Set<UInt64> = []

    public init(
        initialPermission: NotificationPermission = .notDetermined,
        requestResult: NotificationPermission = .granted
    ) {
        self._permission = initialPermission
        self._requestResult = requestResult
    }

    public var permission: NotificationPermission {
        get { lock.withLock { _permission } }
        set { lock.withLock { _permission = newValue } }
    }

    public var activeNotifications: [NotificationRequest] {
        lock.withLock { _active }
    }

    public var deliveredHistory: [NotificationRequest] {
        lock.withLock { _delivered }
    }

    public var cancelledIds: [String] {
        lock.withLock { _cancelledIds }
    }

    public var cancelAllCount: Int {
        lock.withLock { _cancelAllCount }
    }

    public func capabilities(surface: NvSurfaceToken) throws -> NotificationsCapabilities {
        _ = surface
        return NotificationsCapabilities(
            supportsActionButtons: true,
            maxActions: UInt8(NotificationsPolicyLimits.maxActions)
        )
    }

    public func checkPermission(surface: NvSurfaceToken) throws -> NotificationPermission {
        _ = surface
        return lock.withLock { _permission }
    }

    public func requestPermission(
        surface: NvSurfaceToken,
        requestId: UInt64,
        completion: @escaping @Sendable (Result<NotificationPermission, DirectError>) -> Void
    ) {
        _ = surface
        let outcome: NotificationPermission? = lock.withLock {
            if _cancelledRequestIds.remove(requestId) != nil {
                return nil
            }
            _permission = _requestResult
            return _permission
        }
        if let perm = outcome {
            completion(.success(perm))
        }
    }

    public func scheduleOrShow(surface: NvSurfaceToken, request: NotificationRequest) throws {
        _ = surface
        let errors = validateNotificationRequestWithC11(request)
        if !errors.isEmpty {
            throw DirectError.status(ModStatus.invalidArg.rawValue)
        }
        try lock.withLock {
            if _permission == .denied {
                throw DirectError.status(ModStatus.permissionDenied.rawValue)
            }
            if let idx = _active.firstIndex(where: { $0.id == request.id }) {
                _active[idx] = request
            } else {
                _active.append(request)
            }
            _delivered.append(request)
        }
    }

    public func cancelNotification(surface: NvSurfaceToken, id: String) throws {
        _ = surface
        if validateNotificationIdWithC11(id) != nil {
            throw DirectError.status(ModStatus.invalidArg.rawValue)
        }
        lock.withLock {
            _active.removeAll { $0.id == id }
            _cancelledIds.append(id)
        }
    }

    public func cancelAll(surface: NvSurfaceToken) throws {
        _ = surface
        lock.withLock {
            _active.removeAll()
            _cancelAllCount += 1
        }
    }

    public func cancelAllPackage(surface: NvSurfaceToken) throws {
        try cancelAll(surface: surface)
    }

    public func listPending(surface: NvSurfaceToken) throws -> [PendingNotificationInfo] {
        _ = surface
        throw unsupported
    }

    public func listDelivered(surface: NvSurfaceToken) throws -> [String] {
        _ = surface
        return lock.withLock { _active.map(\.id) }
    }

    public func upsertChannel(surface: NvSurfaceToken, channel: NotificationChannelSpec) throws {
        _ = (surface, channel)
        throw unsupported
    }

    public func deleteChannel(surface: NvSurfaceToken, channelId: String) throws {
        _ = (surface, channelId)
        throw unsupported
    }

    public func setBadgeCount(surface: NvSurfaceToken, count: UInt32?) throws {
        _ = (surface, count)
        throw unsupported
    }

    public func setForegroundPresentation(surface: NvSurfaceToken, policy: ForegroundPresentation) throws {
        _ = (surface, policy)
        throw unsupported
    }

    public func registerPush(
        surface: NvSurfaceToken,
        requestId: UInt64,
        config: PushRegisterConfig,
        completion: @escaping @Sendable (Result<PushRegistration, DirectError>) -> Void
    ) {
        _ = (surface, requestId, config)
        completion(.failure(unsupported))
    }

    public func unregisterPush(
        surface: NvSurfaceToken,
        requestId: UInt64,
        completion: @escaping @Sendable (Result<Void, DirectError>) -> Void
    ) {
        _ = (surface, requestId)
        completion(.failure(unsupported))
    }

    public func currentPushRegistration(surface: NvSurfaceToken) throws -> PushRegistration? {
        _ = surface
        return nil
    }

    public func pollPushMessages(surface: NvSurfaceToken) throws -> [PushMessageRecord] {
        _ = surface
        return []
    }

    public func pollEvents(surface: NvSurfaceToken) throws -> [NotificationEventRecord] {
        _ = surface
        return lock.withLock {
            let drained = _events
            _events.removeAll(keepingCapacity: true)
            return drained
        }
    }

    public func cancel(surface: NvSurfaceToken, requestId: UInt64) {
        _ = surface
        lock.withLock {
            _ = _cancelledRequestIds.insert(requestId)
        }
    }

    /// Enqueues a synthetic click event validated against the same C11 identifier and action limits.
    public func simulateClick(id: String, actionIndex: UInt32? = nil) throws {
        if validateNotificationIdWithC11(id) != nil {
            throw DirectError.status(ModStatus.invalidArg.rawValue)
        }
        if let idx = actionIndex, idx >= UInt32(NotificationsPolicyLimits.maxActions) {
            throw DirectError.status(ModStatus.invalidArg.rawValue)
        }
        lock.withLock {
            let request = _active.first { $0.id == id }
            _active.removeAll { $0.id == id }
            let action = actionIndex.flatMap { idx in
                request.flatMap { Int(idx) < $0.actions.count ? $0.actions[Int(idx)] : nil }
            }
            enqueueLocked(NotificationEventRecord(
                kind: .clicked,
                id: id,
                actionId: action?.id,
                actionIndex: actionIndex,
                url: request?.url,
                data: request?.data ?? [],
                // Body clicks and untracked actions open the app; tracked actions follow their flag.
                foreground: action?.foreground ?? true
            ))
        }
    }

    /// Enqueues a synthetic dismiss event validated against the C11 identifier rules.
    public func simulateDismiss(id: String) throws {
        if validateNotificationIdWithC11(id) != nil {
            throw DirectError.status(ModStatus.invalidArg.rawValue)
        }
        lock.withLock {
            _active.removeAll { $0.id == id }
            enqueueLocked(NotificationEventRecord(kind: .dismissed, id: id, actionIndex: nil))
        }
    }

    private func enqueueLocked(_ record: NotificationEventRecord) {
        let cap = max(1, NotificationsPolicyLimits.maxPendingEvents)
        if _events.count >= cap {
            _events.removeFirst(_events.count - cap + 1)
        }
        _events.append(record)
    }
}
