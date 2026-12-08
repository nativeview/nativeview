import CNvAbi
import Foundation
import NativeViewHost
import NativeViewLinkingApple

/// Formats `DirectError` and Swift errors into readable status feedback.
public func formatLinkingError(_ error: Error) -> String {
    if case let DirectError.status(code) = error {
        switch code {
        case ModStatus.invalidArg.rawValue:
            return "Invalid Argument (status \(code))"
        case ModStatus.unsupported.rawValue:
            return "Unsupported (status \(code))"
        case ModStatus.permissionDenied.rawValue:
            return "Permission Denied (status \(code))"
        case ModStatus.ioError.rawValue:
            return "I/O Error — no registered handler (status \(code))"
        case ModStatus.codec.rawValue:
            return "Codec Error (status \(code))"
        case ModStatus.cancelled.rawValue:
            return "Cancelled (status \(code))"
        default:
            return "Direct Error (status \(code))"
        }
    }
    return error.localizedDescription
}

/// Outcome badge for a live showcase log entry.
public enum LinkingEventOutcome: String, Sendable {
    case ok = "OK"
    case denied = "Denied"
    case rejected = "Rejected"
    case wake = "Wake-Up"
}

/// One action or inbound wake-up recorded in the showcase event log.
public struct LinkingEventEntry: Identifiable, Equatable, Sendable {
    public let id: Int
    public let action: String
    public let detail: String
    public let outcome: LinkingEventOutcome
    public let error: String?
}

/// Thread-safe bridge connecting `AppleLinkingHost.setEventSink` back to `LinkingShowcaseController`.
private final class EventSinkBridge: @unchecked Sendable {
    private let lock = NSLock()
    private var handler: (@Sendable (NvSurfaceToken) -> Void)?

    func setHandler(_ handler: (@Sendable (NvSurfaceToken) -> Void)?) {
        lock.withLock { self.handler = handler }
    }

    func emit(target: NvSurfaceToken) {
        let current = lock.withLock { handler }
        current?(target)
    }
}

private let appleSinkTrampoline: NvDirectEventSinkFn = { ctx, target, _, _, _, _, _ in
    guard let ctx else { return ModStatus.nullHandle.rawValue }
    let bridge = Unmanaged<EventSinkBridge>.fromOpaque(ctx).takeUnretainedValue()
    bridge.emit(target: target)
    return ModStatus.ok.rawValue
}

/// Testable SwiftUI controller driving the Apple linking showcase (macOS & iOS) over
/// `AppleLinkingHost` or `InMemoryLinkingHost`.
@MainActor
public final class LinkingShowcaseController: ObservableObject {
    public static let activeSurfaceId: UInt32 = 1
    public static let backgroundSurfaceId: UInt32 = 2
    public static let maxEventDetailBytes: Int = 256
    private static let maxEventLogEntries = 60

    @Published public var mode: LinkingBackendMode
    @Published public var draftUrl: String = UrlPreset.all[0].url
    @Published public var draftDeepLink: String = "nvdemo://workspace/item/42?source=inbound"
    @Published public var targetSurfaceId: UInt32 = 0

    @Published public private(set) var initialUrl: String?
    @Published public private(set) var lastCanOpenUrl: String?
    @Published public private(set) var lastCanOpenResult: Bool?
    @Published public private(set) var lastDrainedUrl: String?
    @Published public private(set) var drainedUrls: [String] = []
    @Published public private(set) var openedCount: Int = 0
    @Published public private(set) var wakeCount: Int = 0
    @Published public private(set) var lastOperation: String = "Ready"
    @Published public private(set) var lastError: String?
    @Published public private(set) var validationError: UrlValidationError?
    @Published public private(set) var events: [LinkingEventEntry] = []

    private let activeSurface = NvSurfaceToken(surface_id: activeSurfaceId, reload_gen: 1)
    private let appleHost: AppleLinkingHost
    private let memoryHost: InMemoryLinkingHost
    private let sinkBridge = EventSinkBridge()
    private var nextEventId = 1

    public init(
        mode: LinkingBackendMode = .appleHost,
        appleHost: AppleLinkingHost = AppleLinkingHost(),
        memoryHost: InMemoryLinkingHost = InMemoryLinkingHost(),
        initialUrl: String? = nil
    ) {
        self.mode = mode
        self.appleHost = appleHost
        self.memoryHost = memoryHost

        let onWake: @Sendable (NvSurfaceToken) -> Void = { [weak self] target in
            if Thread.isMainThread {
                MainActor.assumeIsolated {
                    self?.recordWakeEvent(targetSurfaceId: target.surface_id)
                }
            } else {
                Task { @MainActor [weak self] in
                    self?.recordWakeEvent(targetSurfaceId: target.surface_id)
                }
            }
        }
        sinkBridge.setHandler(onWake)
        memoryHost.setWakeHandler(onWake)

        let ctx = Unmanaged.passUnretained(sinkBridge).toOpaque()
        appleHost.setEventSink(NvDirectEventSink(sink_ctx: ctx, emit_fn: appleSinkTrampoline))

        if let initialUrl {
            simulateInitialUrl(initialUrl)
        }
    }

    deinit {
        appleHost.setEventSink(NvDirectEventSink(sink_ctx: nil, emit_fn: nil))
        sinkBridge.setHandler(nil)
        memoryHost.setWakeHandler(nil)
    }

    private var activeHost: any HybridLinkingHost {
        mode == .appleHost ? appleHost : memoryHost
    }

    /// Switches between `AppleLinkingHost` (`NSWorkspace` / `UIApplication`) and `InMemoryLinkingHost`.
    public func switchMode(_ newMode: LinkingBackendMode) {
        mode = newMode
        validationError = nil
        lastError = nil
        lastOperation = "Switched to \(newMode.rawValue)"
        appendEvent(action: "Driver", detail: newMode.rawValue, outcome: .ok, error: nil)
    }

    /// Loads a preset URL into the input field without immediately opening it.
    public func selectPreset(_ preset: UrlPreset) {
        draftUrl = preset.url
        validationError = nil
        lastError = nil
        lastOperation = "Selected \(preset.label)"
    }

    /// Probes `canOpenUrl` on the active host after running single-source policy validation.
    public func checkCanOpenUrl(_ raw: String) {
        validationError = nil
        lastCanOpenUrl = raw

        if case let .failure(err) = validateOutgoingUrl(raw, denyBlockedSchemes: true) {
            validationError = err
            if err.isBlockedSchemeOrBackslash {
                lastCanOpenResult = false
                lastError = "Blocked by policy: \(err.message)"
                lastOperation = "canOpenUrl denied by policy"
                appendEvent(action: "canOpenUrl", detail: raw, outcome: .denied, error: err.message)
                return
            }
        }

        do {
            let allowed = try activeHost.canOpenUrl(surface: activeSurface, url: raw)
            lastCanOpenResult = allowed
            lastError = nil
            lastOperation = allowed ? "canOpenUrl: Allowed" : "canOpenUrl: No handler"
            appendEvent(
                action: "canOpenUrl",
                detail: "\(raw) -> \(allowed ? "true" : "false")",
                outcome: allowed ? .ok : .denied,
                error: nil
            )
        } catch {
            let formatted = formatLinkingError(error)
            lastCanOpenResult = false
            lastError = formatted
            lastOperation = "canOpenUrl rejected"
            appendEvent(action: "canOpenUrl", detail: raw, outcome: .rejected, error: formatted)
        }
    }

    /// Attempts to open `raw` on the active host, enforcing policy checks before invoking OS launchers.
    public func openUrl(_ raw: String) {
        validationError = nil

        if case let .failure(err) = validateOutgoingUrl(raw, denyBlockedSchemes: true) {
            validationError = err
            if err.isBlockedSchemeOrBackslash && mode == .appleHost {
                // Never pass dangerous schemes (such as file://) through to NSWorkspace / UIApplication.
                let formatted = formatLinkingError(DirectError.status(ModStatus.invalidArg.rawValue))
                lastError = formatted
                lastOperation = "openUrl blocked by policy"
                appendEvent(action: "openUrl", detail: raw, outcome: .rejected, error: "\(formatted) — \(err.message)")
                return
            }
        }

        do {
            try activeHost.openUrl(surface: activeSurface, url: raw)
            openedCount += 1
            lastError = nil
            lastOperation = "Opened \(raw)"
            appendEvent(action: "openUrl", detail: raw, outcome: .ok, error: nil)
        } catch {
            let formatted = formatLinkingError(error)
            lastError = formatted
            lastOperation = "openUrl rejected"
            appendEvent(action: "openUrl", detail: raw, outcome: .rejected, error: formatted)
        }
    }

    /// Executes a policy validation rejection probe and records the exact structured error.
    public func runInvalidUrlProbe(_ probe: InvalidUrlProbe) {
        let candidate = probe.makeUrl()
        openUrl(candidate)
    }

    /// Simulates a cold-start launch deep link (`initialUrl`) delivered before runtime drain.
    public func simulateInitialUrl(_ raw: String) {
        validationError = nil
        if case let .failure(err) = validateDeepLinkUrl(raw) {
            validationError = err
            let formatted = formatLinkingError(DirectError.status(ModStatus.invalidArg.rawValue))
            lastError = formatted
            lastOperation = "initialUrl rejected"
            appendEvent(action: "initialUrl", detail: raw, outcome: .rejected, error: err.message)
            return
        }

        let target = NvSurfaceToken(surface_id: 0, reload_gen: 0)
        let status: Int32
        switch mode {
        case .appleHost:
            status = appleHost.deliverLaunchUrl(raw, target: target)
        case .inMemory:
            status = memoryHost.enqueueDeepLink(raw, target: target, isLaunch: true)
        }

        if status == ModStatus.ok.rawValue {
            if case let .success(clean) = validateDeepLinkUrl(raw) {
                initialUrl = clean
            }
            lastError = nil
            lastOperation = "Queued initialUrl"
            appendEvent(action: "initialUrl", detail: initialUrl ?? raw, outcome: .ok, error: nil)
        } else {
            let formatted = formatLinkingError(DirectError.status(status))
            lastError = formatted
            lastOperation = "initialUrl rejected"
            appendEvent(action: "initialUrl", detail: raw, outcome: .rejected, error: formatted)
        }
    }

    /// Simulates an inbound OS deep link targeted to `targetSurface` (`0` = broadcast).
    public func simulateIncomingDeepLink(_ raw: String, targetSurface: UInt32? = nil) {
        validationError = nil
        let targetId = targetSurface ?? targetSurfaceId
        let token = NvSurfaceToken(surface_id: targetId, reload_gen: targetId == 0 ? 0 : 1)

        if case let .failure(err) = validateDeepLinkUrl(raw) {
            validationError = err
        }

        let status: Int32
        switch mode {
        case .appleHost:
            status = appleHost.handleIncomingUrl(raw, target: token)
        case .inMemory:
            status = memoryHost.enqueueDeepLink(raw, target: token, isLaunch: false)
        }

        if status == ModStatus.ok.rawValue {
            lastError = nil
            lastOperation = "Queued inbound deep link (target=\(targetId))"
            appendEvent(
                action: "handleIncomingUrl",
                detail: "\(raw) [target=\(targetId)]",
                outcome: .ok,
                error: nil
            )
        } else {
            let formatted = formatLinkingError(DirectError.status(status))
            lastError = formatted
            lastOperation = "Inbound deep link rejected"
            appendEvent(action: "handleIncomingUrl", detail: raw, outcome: .rejected, error: formatted)
        }
    }

    /// Receives a real Apple SwiftUI `.onOpenURL` event and forwards it to the active host.
    public func receiveSystemOpenUrl(_ url: URL) {
        simulateIncomingDeepLink(url.absoluteString, targetSurface: 0)
    }

    /// Drains a single queued deep link for the active surface (`takePendingUrl`).
    @discardableResult
    public func takeNextDeepLink() -> String? {
        validationError = nil
        do {
            let next = try activeHost.takePendingUrl(surface: activeSurface)
            lastError = nil
            if let next {
                lastDrainedUrl = next
                drainedUrls.insert(next, at: 0)
                if drainedUrls.count > LinkingPolicyLimits.maxQueueDepth {
                    drainedUrls.removeLast(drainedUrls.count - LinkingPolicyLimits.maxQueueDepth)
                }
                lastOperation = "Drained \(next)"
                appendEvent(action: "takePendingUrl", detail: next, outcome: .ok, error: nil)
            } else {
                lastOperation = "Deep-link inbox empty"
                appendEvent(action: "takePendingUrl", detail: "(empty)", outcome: .denied, error: nil)
            }
            return next
        } catch {
            let formatted = formatLinkingError(error)
            lastError = formatted
            lastOperation = "takePendingUrl failed"
            appendEvent(action: "takePendingUrl", detail: "surface #\(Self.activeSurfaceId)", outcome: .rejected, error: formatted)
            return nil
        }
    }

    /// Polls and drains every currently queued deep link matching the active surface.
    @discardableResult
    public func pollDeepLinks() -> [String] {
        validationError = nil
        var batch: [String] = []
        let limit = LinkingPolicyLimits.maxQueueDepth + 1
        do {
            while batch.count < limit, let next = try activeHost.takePendingUrl(surface: activeSurface) {
                batch.append(next)
            }
            lastError = nil
            if batch.isEmpty {
                lastOperation = "pollDeepLinks: inbox empty"
                appendEvent(action: "pollDeepLinks", detail: "0 URLs drained", outcome: .denied, error: nil)
            } else {
                lastDrainedUrl = batch.last
                for url in batch {
                    drainedUrls.insert(url, at: 0)
                }
                if drainedUrls.count > LinkingPolicyLimits.maxQueueDepth {
                    drainedUrls.removeLast(drainedUrls.count - LinkingPolicyLimits.maxQueueDepth)
                }
                lastOperation = "Polled \(batch.count) deep link(s)"
                appendEvent(
                    action: "pollDeepLinks",
                    detail: "\(batch.count) URL(s): \(batch.joined(separator: ", "))",
                    outcome: .ok,
                    error: nil
                )
            }
        } catch {
            let formatted = formatLinkingError(error)
            lastError = formatted
            lastOperation = "pollDeepLinks failed"
            appendEvent(action: "pollDeepLinks", detail: "error", outcome: .rejected, error: formatted)
        }
        return batch
    }

    /// Drops every queued entry targeted at `surfaceId` (broadcast entries stay).
    public func discardSurface(_ surfaceId: UInt32) {
        validationError = nil
        switch mode {
        case .appleHost:
            appleHost.discardSurface(surfaceId)
        case .inMemory:
            memoryHost.discardSurface(surfaceId)
        }
        lastError = nil
        lastOperation = "Discarded targeted entries for surface #\(surfaceId)"
        appendEvent(action: "discardSurface", detail: "surface #\(surfaceId)", outcome: .ok, error: nil)
    }

    /// Clears the showcase live event log.
    public func clearEventLog() {
        events.removeAll()
        lastError = nil
        validationError = nil
        lastOperation = "Cleared event log"
    }

    private func recordWakeEvent(targetSurfaceId: UInt32) {
        wakeCount += 1
        appendEvent(
            action: "url_received",
            detail: "Payload-free wake-up (target=\(targetSurfaceId))",
            outcome: .wake,
            error: nil
        )
    }

    private static func truncateEventDetail(_ detail: String) -> String {
        let byteCount = detail.utf8.count
        guard byteCount > maxEventDetailBytes else { return detail }
        let suffix = "… (\(byteCount) B)"
        let prefixBudget = max(0, maxEventDetailBytes - suffix.utf8.count)
        var prefix = ""
        prefix.reserveCapacity(prefixBudget)
        var keptBytes = 0
        for character in detail {
            let charBytes = character.utf8.count
            if keptBytes + charBytes > prefixBudget {
                break
            }
            prefix.append(character)
            keptBytes += charBytes
        }
        return "\(prefix)\(suffix)"
    }

    private func appendEvent(
        action: String,
        detail: String,
        outcome: LinkingEventOutcome,
        error: String?
    ) {
        let entry = LinkingEventEntry(
            id: nextEventId,
            action: action,
            detail: Self.truncateEventDetail(detail),
            outcome: outcome,
            error: error
        )
        nextEventId += 1
        events.insert(entry, at: 0)
        if events.count > Self.maxEventLogEntries {
            events.removeLast(events.count - Self.maxEventLogEntries)
        }
    }
}

private extension UrlValidationError {
    var isBlockedSchemeOrBackslash: Bool {
        switch self {
        case .blockedScheme, .backslashBeforeQuery, .missingAuthority:
            return true
        case .empty, .exceedsMaxBytes, .controlOrWhitespace, .missingScheme, .invalidScheme, .missingTarget:
            return false
        }
    }
}
