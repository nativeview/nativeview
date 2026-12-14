import CNvAbi
import Foundation
import NativeViewHost
import NativeViewLinkingApple

/// Active host driver selected in the Apple linking showcase (macOS & iOS).
public enum LinkingBackendMode: String, CaseIterable, Identifiable, Sendable {
    #if os(iOS)
    case appleHost = "Apple UIApplication"
    #else
    case appleHost = "Apple NSWorkspace"
    #endif
    case inMemory = "In-Memory Driver"

    public var id: String { rawValue }
}

/// Deterministic in-memory `HybridLinkingHost` enforcing `NvDeepLinkPolicy` limits so users
/// and `swift test` can exercise every linking flow without launching external browser windows.
public final class InMemoryLinkingHost: HybridLinkingHost, @unchecked Sendable {
    private struct QueuedLink: Equatable {
        let target: UInt32
        let url: String
    }

    private let lock = NSLock()
    private var supportedSchemes: Set<String>
    private var opened: [String] = []
    private var inbox: [QueuedLink] = []
    private var wakeHandler: (@Sendable (NvSurfaceToken) -> Void)?

    public init(
        supportedSchemes: Set<String> = ["https", "http", "mailto", "tel", "nvdemo", "nv"]
    ) {
        self.supportedSchemes = Set(supportedSchemes.map { $0.lowercased() })
    }

    /// Snapshot of every URL successfully opened against this in-memory driver.
    public var openedUrls: [String] {
        lock.withLock { opened }
    }

    /// Current number of undrained entries in the in-memory deep-link inbox.
    public var queuedCount: Int {
        lock.withLock { inbox.count }
    }

    /// Attaches a `url_received` wake-up observer invoked after enqueuing a valid deep link.
    public func setWakeHandler(_ handler: (@Sendable (NvSurfaceToken) -> Void)?) {
        lock.withLock { wakeHandler = handler }
    }

    public func openUrl(surface _: NvSurfaceToken, url: String) throws {
        let validated: String
        switch validateOutgoingUrl(url, denyBlockedSchemes: true) {
        case let .success(clean):
            validated = clean
        case .failure:
            throw DirectError.status(ModStatus.invalidArg.rawValue)
        }

        let scheme = extractLowercasedScheme(validated)
        let allowed = lock.withLock { supportedSchemes.contains(scheme) }
        guard allowed else {
            throw DirectError.status(ModStatus.ioError.rawValue)
        }
        lock.withLock {
            opened.append(validated)
        }
    }

    public func canOpenUrl(surface _: NvSurfaceToken, url: String) throws -> Bool {
        let validated: String
        switch validateDeepLinkUrl(url) {
        case let .success(clean):
            validated = clean
        case .failure:
            throw DirectError.status(ModStatus.invalidArg.rawValue)
        }

        if case .failure = validateOutgoingUrl(validated, denyBlockedSchemes: true) {
            return false
        }
        let scheme = extractLowercasedScheme(validated)
        return lock.withLock { supportedSchemes.contains(scheme) }
    }

    public func takePendingUrl(surface: NvSurfaceToken) throws -> String? {
        lock.withLock {
            guard let index = inbox.firstIndex(where: { $0.target == 0 || $0.target == surface.surface_id }) else {
                return nil
            }
            return inbox.remove(at: index).url
        }
    }

    public func isAppClip(surface _: NvSurfaceToken) throws -> Bool {
        false
    }

    public func presentAppClipOverlay(surface _: NvSurfaceToken, position _: AppClipOverlayPosition) throws {
        throw DirectError.status(ModStatus.unsupported.rawValue)
    }

    public func dismissAppClipOverlay(surface _: NvSurfaceToken) throws {
        throw DirectError.status(ModStatus.unsupported.rawValue)
    }

    /// Validates and enqueues a deep link, evicting the oldest entry at `NvDeepLinkPolicy.maxPendingUrls`,
    /// then notifies the `url_received` wake-up handler.
    @discardableResult
    public func enqueueDeepLink(
        _ raw: String,
        target: NvSurfaceToken = NvSurfaceToken(surface_id: 0, reload_gen: 0),
        isLaunch: Bool = false
    ) -> Int32 {
        let validated: String
        switch validateDeepLinkUrl(raw) {
        case let .success(clean):
            validated = clean
        case .failure:
            return ModStatus.invalidArg.rawValue
        }

        let handler: (@Sendable (NvSurfaceToken) -> Void)? = lock.withLock {
            if isLaunch, inbox.contains(where: { $0.target == target.surface_id && $0.url == validated }) {
                return wakeHandler
            }
            if inbox.count >= LinkingPolicyLimits.maxQueueDepth {
                inbox.removeFirst()
            }
            inbox.append(QueuedLink(target: target.surface_id, url: validated))
            return wakeHandler
        }

        handler?(NvSurfaceToken(surface_id: 0, reload_gen: 0))
        return ModStatus.ok.rawValue
    }

    /// Drops targeted entries for a destroyed surface while keeping broadcast (`0`) entries.
    public func discardSurface(_ surfaceId: UInt32) {
        guard surfaceId != 0 else { return }
        lock.withLock {
            inbox.removeAll { $0.target == surfaceId }
        }
    }

    private func extractLowercasedScheme(_ url: String) -> String {
        guard let colon = url.firstIndex(of: ":") else { return "" }
        return String(url[..<colon]).lowercased()
    }
}
