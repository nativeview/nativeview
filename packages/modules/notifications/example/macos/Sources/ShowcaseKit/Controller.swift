import CNvAbi
import Foundation
import NativeViewHost
import NativeViewNotificationsApple

/// One delivered notification tracked by the showcase UI.
public struct DeliveredNotificationEntry: Identifiable, Equatable, Sendable {
    public let id: String
    public let title: String
    public let body: String
    public let subtitle: String?
    public let tag: String?
    public let urgency: NotificationUrgency
    public let silent: Bool
    public let actions: [NotificationAction]

    public init(request: NotificationRequest) {
        self.id = request.id
        self.title = request.title
        self.body = request.body
        self.subtitle = request.subtitle
        self.tag = request.tag
        self.urgency = request.urgency
        self.silent = request.silent
        self.actions = request.actions
    }
}

/// One live event log row displaying a drained `NotificationEventRecord`.
public struct EventLogEntry: Identifiable, Equatable, Sendable {
    public let id: Int
    public let record: NotificationEventRecord

    public init(id: Int, record: NotificationEventRecord) {
        self.id = id
        self.record = record
    }

    /// One line with every field of the record, e.g.
    /// `Clicked deploy-1 · action_id=btn-2 · action_index=1 · foreground=false · url=app://deploys/1 · data={env=prod}`.
    public var summary: String {
        var parts: [String]
        switch record.kind {
        case .clicked: parts = ["Clicked \(record.id)"]
        case .replied: parts = ["Replied to \(record.id): \(record.replyText ?? "")"]
        case .dismissed: parts = ["Dismissed \(record.id)"]
        }
        if let actionId = record.actionId { parts.append("action_id=\(actionId)") }
        if let actionIndex = record.actionIndex { parts.append("action_index=\(actionIndex)") }
        parts.append("foreground=\(record.foreground)")
        if record.isRemote { parts.append("remote") }
        if let url = record.url { parts.append("url=\(url)") }
        if !record.data.isEmpty {
            parts.append("data={" + record.data.map { "\($0.key)=\($0.value)" }.joined(separator: ", ") + "}")
        }
        return parts.joined(separator: " · ")
    }
}

/// Human-readable label for `NotificationPermission`.
public func permissionDisplayName(_ permission: NotificationPermission) -> String {
    switch permission {
    case .notDetermined: return "Not Determined"
    case .denied: return "Denied"
    case .granted: return "Granted"
    case .provisional: return "Provisional"
    }
}

/// Human-readable label for `NotificationUrgency`.
public func urgencyDisplayName(_ urgency: NotificationUrgency) -> String {
    switch urgency {
    case .low: return "Low"
    case .normal: return "Normal"
    case .critical: return "Critical"
    }
}

/// Formats `DirectError` status codes into actionable UI diagnostics.
public func describeDirectError(_ error: Error) -> String {
    guard let direct = error as? DirectError else {
        return String(describing: error)
    }
    switch direct {
    case .status(let code):
        switch code {
        case ModStatus.unsupported.rawValue:
            return "Unsupported (\(code)): Apple UNUserNotificationCenter requires a bundled .app (switch to Simulated Driver to test delivery unbundled)."
        case ModStatus.permissionDenied.rawValue:
            return "Permission Denied (\(code))."
        case ModStatus.invalidArg.rawValue:
            return "Invalid Argument (\(code)): payload rejected by C11 policy validator."
        case ModStatus.cancelled.rawValue:
            return "Cancelled (\(code))."
        case ModStatus.ioError.rawValue:
            return "I/O Error (\(code))."
        default:
            return "Host status error (\(code))."
        }
    case .invalidEnum(let name, let raw):
        return "Invalid enum \(name) (\(raw))."
    default:
        return String(describing: direct)
    }
}

/// Testable `@MainActor` view-model driving `NotificationsShowcaseView` against any
/// `HybridNotificationsHost` (defaults to the real `AppleNotificationsHost`).
@MainActor
public final class NotificationsShowcaseController: ObservableObject {
    public typealias SleepClosure = @Sendable (Duration) async throws -> Void

    @Published public var backendMode: NotificationsBackendMode
    @Published public var draftId: String = "notif-1"
    @Published public var draftTitle: String = "Build Finished"
    @Published public var draftBody: String = "All Swift and Rust checks passed."
    @Published public var draftSubtitle: String = "Workspace CI"
    @Published public var draftTag: String = "builds"
    @Published public var draftUrgency: NotificationUrgency = .normal
    @Published public var draftSilent: Bool = false
    @Published public var draftDelaySeconds: Int = 0
    @Published public var draftActions: [NotificationAction] = [
        NotificationAction(id: "open", label: "Open", foreground: true),
        NotificationAction(id: "dismiss", label: "Dismiss"),
    ]
    @Published public var cancelIdInput: String = ""

    @Published public private(set) var permission: NotificationPermission = .notDetermined
    @Published public private(set) var activeNotifications: [DeliveredNotificationEntry] = []
    @Published public private(set) var pendingDelayedIds: [String] = []
    @Published public private(set) var eventLog: [EventLogEntry] = []
    @Published public private(set) var validationErrors: [String] = []
    @Published public private(set) var lastOperation: String = "Ready"
    @Published public private(set) var lastError: String?
    @Published public private(set) var deliveredCount: Int = 0

    public let isBundled: Bool
    private let surface = NvSurfaceToken(surface_id: 1, reload_gen: 1)
    private let sleep: SleepClosure
    private let appleHost: (any HybridNotificationsHost)?
    private let simulatedHost: SimulatedNotificationsHost
    private var activeHost: any HybridNotificationsHost
    private var nextRequestId: UInt64 = 1
    private var nextEventSeq: Int = 1
    private var scheduledTasks: [String: Task<Void, Never>] = [:]

    /// Creates a controller backed by the real `AppleNotificationsHost` (with optional switch to
    /// `SimulatedNotificationsHost` for interactive unbundled demos).
    public convenience init(
        sleep: @escaping SleepClosure = { try await Task.sleep(for: $0) }
    ) {
        let apple = AppleNotificationsHost()
        self.init(
            host: apple,
            mode: .appleHost,
            isBundled: AppleNotificationsHost.isBundled,
            appleHost: apple,
            simulatedHost: SimulatedNotificationsHost(),
            sleep: sleep
        )
    }

    /// Creates a controller wired to a caller-supplied `HybridNotificationsHost` for unit tests.
    public init(
        host: any HybridNotificationsHost,
        mode: NotificationsBackendMode = .simulated,
        isBundled: Bool = AppleNotificationsHost.isBundled,
        appleHost: (any HybridNotificationsHost)? = nil,
        simulatedHost: SimulatedNotificationsHost = SimulatedNotificationsHost(),
        sleep: @escaping SleepClosure = { try await Task.sleep(for: $0) }
    ) {
        self.activeHost = host
        self.backendMode = mode
        self.isBundled = isBundled
        self.appleHost = appleHost
        self.simulatedHost = simulatedHost
        self.sleep = sleep
    }

    deinit {
        for task in scheduledTasks.values {
            task.cancel()
        }
    }

    /// Returns the simulated driver if currently active (for synthetic event controls).
    public var activeSimulatedHost: SimulatedNotificationsHost? {
        activeHost as? SimulatedNotificationsHost
    }

    /// Switches between the live `AppleNotificationsHost` and the `SimulatedNotificationsHost`.
    public func selectBackendMode(_ mode: NotificationsBackendMode) {
        cancelScheduledTasksOnly()
        backendMode = mode
        switch mode {
        case .appleHost:
            activeHost = appleHost ?? AppleNotificationsHost()
        case .simulated:
            activeHost = simulatedHost
        }
        activeNotifications.removeAll()
        validationErrors.removeAll()
        lastError = nil
        lastOperation = "Switched to \(mode.rawValue)"
        checkPermission()
    }

    /// Synchronously queries permission via `HybridNotificationsHost.checkPermission`.
    public func checkPermission() {
        do {
            permission = try activeHost.checkPermission(surface: surface)
            lastOperation = "Checked Permission"
            lastError = nil
        } catch {
            lastOperation = "Check Permission"
            lastError = describeDirectError(error)
        }
    }

    /// Requests notification permission asynchronously via `HybridNotificationsHost.requestPermission`.
    public func requestPermission(onComplete: (@MainActor () -> Void)? = nil) {
        let reqId = nextRequestId
        nextRequestId += 1
        lastOperation = "Requesting Permission..."
        activeHost.requestPermission(surface: surface, requestId: reqId) { [weak self] result in
            Task { @MainActor [weak self] in
                guard let self else { return }
                switch result {
                case .success(let perm):
                    self.permission = perm
                    self.lastOperation = "Requested Permission"
                    self.lastError = nil
                case .failure(let err):
                    self.lastOperation = "Request Permission"
                    self.lastError = describeDirectError(err)
                }
                onComplete?()
            }
        }
    }

    /// Materializes the current form state into a `NotificationRequest`.
    public func buildDraftRequest() -> NotificationRequest {
        let trimmedSub = draftSubtitle.isEmpty ? nil : draftSubtitle
        let trimmedTag = draftTag.isEmpty ? nil : draftTag
        return NotificationRequest(
            id: draftId,
            title: draftTitle,
            body: draftBody,
            subtitle: trimmedSub,
            tag: trimmedTag,
            urgency: draftUrgency,
            silent: draftSilent,
            actions: draftActions
        )
    }

    /// Validates the current draft against the real C11 policy validator without sending.
    @discardableResult
    public func validateDraft() -> Bool {
        let errors = validateNotificationRequestWithC11(buildDraftRequest())
        validationErrors = errors
        if errors.isEmpty {
            lastOperation = "Validation OK"
            lastError = nil
            return true
        }
        lastOperation = "Validation Rejected"
        lastError = errors.joined(separator: " ")
        return false
    }

    /// Sends or schedules the current draft form.
    public func sendDraft() {
        send(request: buildDraftRequest(), delaySeconds: draftDelaySeconds)
    }

    /// Applies a curated preset to the form and sends/schedules it immediately.
    public func sendPreset(_ preset: NotificationsPreset) {
        draftId = preset.request.id
        draftTitle = preset.request.title
        draftBody = preset.request.body
        draftSubtitle = preset.request.subtitle ?? ""
        draftTag = preset.request.tag ?? ""
        draftUrgency = preset.request.urgency
        draftSilent = preset.request.silent
        draftDelaySeconds = preset.delaySeconds
        draftActions = preset.request.actions
        send(request: preset.request, delaySeconds: preset.delaySeconds)
    }

    /// Loads an invalid payload probe into the draft and submits it to verify real C11 rejection.
    public func runInvalidPayloadProbe(_ probe: InvalidPayloadCase) {
        let req = probe.makeRequest()
        draftId = req.id
        draftTitle = req.title
        draftBody = req.body
        draftSubtitle = req.subtitle ?? ""
        draftTag = req.tag ?? ""
        draftUrgency = req.urgency
        draftSilent = req.silent
        draftDelaySeconds = 0
        draftActions = req.actions
        send(request: req, delaySeconds: 0)
    }

    /// Sends immediately (`delaySeconds <= 0`) or schedules delayed delivery (`delaySeconds > 0`).
    public func send(request: NotificationRequest, delaySeconds: Int = 0) {
        let fieldErrors = validateNotificationRequestWithC11(request)
        validationErrors = fieldErrors

        if delaySeconds > 0 {
            if !fieldErrors.isEmpty {
                lastOperation = "Validation Rejected"
                lastError = "Invalid Argument (\(ModStatus.invalidArg.rawValue)): \(fieldErrors.joined(separator: " "))"
                return
            }
            scheduleDelayed(request: request, delaySeconds: delaySeconds)
            return
        }

        deliverNow(request: request, precomputedErrors: fieldErrors)
    }

    private func deliverNow(request: NotificationRequest, precomputedErrors: [String]) {
        cancelScheduledTask(for: request.id)
        do {
            try activeHost.scheduleOrShow(surface: surface, request: request)
            let entry = DeliveredNotificationEntry(request: request)
            if let idx = activeNotifications.firstIndex(where: { $0.id == request.id }) {
                activeNotifications[idx] = entry
            } else {
                activeNotifications.append(entry)
            }
            deliveredCount += 1
            validationErrors = []
            lastOperation = "Sent \(request.id)"
            lastError = nil
        } catch {
            lastOperation = "Send Failed"
            if !precomputedErrors.isEmpty {
                lastError = "\(describeDirectError(error)) \(precomputedErrors.joined(separator: " "))"
            } else {
                lastError = describeDirectError(error)
            }
        }
    }

    private func scheduleDelayed(request: NotificationRequest, delaySeconds: Int) {
        cancelScheduledTask(for: request.id)
        pendingDelayedIds.append(request.id)
        lastOperation = "Scheduled \(request.id) (+\(delaySeconds)s)"
        lastError = nil

        let delay = Duration.seconds(delaySeconds)
        let sleepFn = sleep
        scheduledTasks[request.id] = Task { @MainActor [weak self] in
            do {
                try await sleepFn(delay)
            } catch {
                return
            }
            guard let self, !Task.isCancelled else { return }
            self.scheduledTasks.removeValue(forKey: request.id)
            self.pendingDelayedIds.removeAll { $0 == request.id }
            self.deliverNow(request: request, precomputedErrors: [])
        }
    }

    /// Cancels a pending delayed task and/or active host notification by `id`.
    public func cancelNotification(id: String) {
        if let idErr = validateNotificationIdWithC11(id) {
            validationErrors = [idErr]
            // Still invoke host to verify real host rejection parity.
            do {
                try activeHost.cancelNotification(surface: surface, id: id)
            } catch {
                lastOperation = "Cancel Rejected"
                lastError = "\(describeDirectError(error)) \(idErr)"
                return
            }
        }

        let wasPending = cancelScheduledTask(for: id)
        let wasActive = activeNotifications.contains { $0.id == id }
        if wasPending && !wasActive {
            lastOperation = "Cancelled Scheduled \(id)"
            lastError = nil
            return
        }

        do {
            try activeHost.cancelNotification(surface: surface, id: id)
            activeNotifications.removeAll { $0.id == id }
            validationErrors = []
            lastOperation = "Cancelled \(id)"
            lastError = nil
        } catch {
            lastOperation = "Cancel Failed"
            lastError = describeDirectError(error)
        }
    }

    /// Cancels all pending delayed notifications and invokes `HybridNotificationsHost.cancelAll`.
    public func cancelAll() {
        cancelScheduledTasksOnly()
        do {
            try activeHost.cancelAll(surface: surface)
            activeNotifications.removeAll()
            validationErrors = []
            lastOperation = "Cancelled All"
            lastError = nil
        } catch {
            lastOperation = "Cancel All Failed"
            lastError = describeDirectError(error)
        }
    }

    /// Atomically drains click/dismiss `NotificationEventRecord`s from the host into `eventLog`.
    public func pollEvents() {
        do {
            let drained = try activeHost.pollEvents(surface: surface)
            for rec in drained {
                activeNotifications.removeAll { $0.id == rec.id }
                eventLog.insert(EventLogEntry(id: nextEventSeq, record: rec), at: 0)
                nextEventSeq += 1
            }
            if eventLog.count > NotificationsPolicyLimits.maxPendingEvents {
                eventLog.removeLast(eventLog.count - NotificationsPolicyLimits.maxPendingEvents)
            }
            lastOperation = drained.isEmpty ? "Polled Events (0)" : "Polled \(drained.count) Event(s)"
            lastError = nil
        } catch {
            lastOperation = "Poll Events Failed"
            lastError = describeDirectError(error)
        }
    }

    /// Adds a new action button with a unique identifier, up to `NV_MAX_NOTIFICATION_ACTIONS`.
    public func addAction() {
        guard draftActions.count < NotificationsPolicyLimits.maxActions else { return }
        var serial = draftActions.count + 1
        while draftActions.contains(where: { $0.id == "action-\(serial)" }) {
            serial += 1
        }
        draftActions.append(NotificationAction(id: "action-\(serial)", label: "Action \(serial)"))
    }

    /// Removes the action at `index` if valid.
    public func removeAction(at index: Int) {
        guard draftActions.indices.contains(index) else { return }
        draftActions.remove(at: index)
    }

    /// Clears the rendered event log list.
    public func clearEventLog() {
        eventLog.removeAll()
    }

    /// Simulates a click or dismiss event when running on `SimulatedNotificationsHost`, then polls.
    public func simulateAndPollEvent(id: String, kind: NotificationEventKind, actionIndex: UInt32? = nil) {
        guard let sim = activeSimulatedHost else {
            lastError = "Synthetic events require Simulated Driver mode."
            return
        }
        do {
            switch kind {
            case .clicked, .replied:
                try sim.simulateClick(id: id, actionIndex: actionIndex)
            case .dismissed:
                try sim.simulateDismiss(id: id)
            }
            pollEvents()
        } catch {
            lastError = describeDirectError(error)
        }
    }

    @discardableResult
    private func cancelScheduledTask(for id: String) -> Bool {
        guard let task = scheduledTasks.removeValue(forKey: id) else {
            return false
        }
        task.cancel()
        pendingDelayedIds.removeAll { $0 == id }
        return true
    }

    private func cancelScheduledTasksOnly() {
        for task in scheduledTasks.values {
            task.cancel()
        }
        scheduledTasks.removeAll()
        pendingDelayedIds.removeAll()
    }
}
