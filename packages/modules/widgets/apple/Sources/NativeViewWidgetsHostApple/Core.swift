import CNvAbi
import Foundation
import NativeViewHost
#if canImport(WidgetKit)
import WidgetKit
#endif

/// Configuration options for `AppleWidgetsHost`.
public struct NvWidgetsHostConfig: Hashable, Sendable {
    /// Optional Apple App Group identifier shared with the WidgetKit `.appex`
    /// (e.g. `"group.com.example.app"`). When `nil` or unavailable in unsigned test harnesses,
    /// `sharedContainerDir` falls back to Application Support.
    public var appGroupIdentifier: String?
    /// Subdirectory appended under the resolved container / Application Support root.
    public var subdirectory: String

    public init(appGroupIdentifier: String? = nil, subdirectory: String = "nativeview-widgets") {
        self.appGroupIdentifier = appGroupIdentifier
        self.subdirectory = subdirectory
    }
}

/// Platform bridge for WidgetKit `WidgetCenter` control-plane queries (injectable for tests).
public protocol NvWidgetCenterBridge: Sendable {
    func reloadTimelines(ofKind kind: String)
    func reloadAllTimelines()
    func currentConfigurations() throws -> [ActiveWidgetInfo]
}

/// Lock-protected one-shot transfer box for bridging WidgetKit's completion handler under Swift 6.
private final class _WidgetConfigBox: @unchecked Sendable {
    private let lock = NSLock()
    private var result: Result<[ActiveWidgetInfo], DirectError> = .success([])

    func store(_ value: Result<[ActiveWidgetInfo], DirectError>) {
        lock.lock()
        result = value
        lock.unlock()
    }

    func load() -> Result<[ActiveWidgetInfo], DirectError> {
        lock.lock()
        let v = result
        lock.unlock()
        return v
    }
}

/// Default `WidgetCenter` bridge using Apple's `WidgetKit` when available.
public struct SystemWidgetCenterBridge: NvWidgetCenterBridge {
    public init() {}

    public func reloadTimelines(ofKind kind: String) {
        #if canImport(WidgetKit)
        if #available(visionOS 26.0, *) {
            WidgetCenter.shared.reloadTimelines(ofKind: kind)
        } else {
            _ = kind
        }
        #else
        _ = kind
        #endif
    }

    public func reloadAllTimelines() {
        #if canImport(WidgetKit)
        if #available(visionOS 26.0, *) {
            WidgetCenter.shared.reloadAllTimelines()
        }
        #endif
    }

    public func currentConfigurations() throws -> [ActiveWidgetInfo] {
        #if canImport(WidgetKit)
        guard #available(iOS 17, macOS 14, watchOS 10, visionOS 26.0, *) else {
            throw DirectError.status(ModStatus.unsupported.rawValue)
        }
        let sem = DispatchSemaphore(value: 0)
        let box = _WidgetConfigBox()
        WidgetCenter.shared.getCurrentConfigurations { result in
            switch result {
            case .success(let infos):
                let mapped: [ActiveWidgetInfo] = infos.enumerated().map { idx, info in
                    ActiveWidgetInfo(
                        kind: info.kind,
                        family: Self.mapFamily(info.family),
                        instanceId: "\(info.kind):\(idx)",
                        configId: nil
                    )
                }
                box.store(.success(mapped))
            case .failure:
                box.store(.failure(.status(ModStatus.internalError.rawValue)))
            }
            sem.signal()
        }
        guard sem.wait(timeout: .now() + .seconds(10)) == .success else {
            throw DirectError.status(ModStatus.internalError.rawValue)
        }
        return try box.load().get()
        #else
        throw DirectError.status(ModStatus.unsupported.rawValue)
        #endif
    }

    #if canImport(WidgetKit)
    /// Maps WidgetKit's `WidgetFamily` to Rust `nativeview_widgets::WidgetFamily` (`u8`) discriminants.
    @available(iOS 17, macOS 14, watchOS 10, visionOS 26.0, *)
    public static func mapFamily(_ family: WidgetFamily) -> UInt8 {
        switch family {
        case .systemSmall: return 0
        case .systemMedium: return 1
        case .systemLarge: return 2
        case .systemExtraLarge: return 3
        case .accessoryCircular: return 4
        case .accessoryRectangular: return 5
        #if !os(visionOS)
        case .accessoryInline: return 6
        #endif
        default: return 3 // Covers newer extra-large variants such as `.systemExtraLargePortrait`.
        }
    }
    #endif
}

/// Resolves the shared App Group container URL (injectable for deterministic testing).
public typealias NvAppGroupContainerResolver = @Sendable (String) -> URL?

/// Main-App Direct-FFI implementation of `WidgetsHost` (`interface_id = 0x001D`).
///
/// Handles `WidgetCenter` timeline reloads & active-widget queries, App Group shared-container
/// lookup (with Application Support fallback), and `#if canImport(ActivityKit) && os(iOS)`
/// Live Activity lifecycle + APNs push token events while returning honest `UNSUPPORTED` on
/// non-iOS platforms.
public final class AppleWidgetsHost: WidgetsHostProvider, @unchecked Sendable {
    public let config: NvWidgetsHostConfig
    public let emitter: NvWidgetsEventEmitter
    private let widgetCenter: any NvWidgetCenterBridge
    private let liveActivities: any NvLiveActivityBridge
    private let appGroupResolver: NvAppGroupContainerResolver
    private let fallbackBaseDir: @Sendable () -> URL?

    public init(
        config: NvWidgetsHostConfig = NvWidgetsHostConfig(),
        widgetCenter: any NvWidgetCenterBridge = SystemWidgetCenterBridge(),
        liveActivities: (any NvLiveActivityBridge)? = nil,
        emitter: NvWidgetsEventEmitter = NvWidgetsEventEmitter(),
        appGroupResolver: @escaping NvAppGroupContainerResolver = {
            FileManager.default.containerURL(forSecurityApplicationGroupIdentifier: $0)
        },
        fallbackBaseDir: @escaping @Sendable () -> URL? = {
            FileManager.default.urls(for: .applicationSupportDirectory, in: .userDomainMask).first
        }
    ) {
        self.config = config
        self.widgetCenter = widgetCenter
        if let liveActivities {
            self.liveActivities = liveActivities
        } else {
            #if canImport(ActivityKit) && os(iOS)
            self.liveActivities = ActivityKitLiveActivityBridge()
            #else
            self.liveActivities = UnsupportedLiveActivityBridge()
            #endif
        }
        self.emitter = emitter
        self.appGroupResolver = appGroupResolver
        self.fallbackBaseDir = fallbackBaseDir
    }

    /// Attaches the Direct-FFI event sink and begins observing iOS 17.2+ push-to-start tokens.
    public func attachEventSink(
        _ sink: NvDirectEventSink?,
        target: NvSurfaceToken = NvSurfaceToken(surface_id: 0, reload_gen: 0)
    ) {
        emitter.attach(sink: sink, target: target)
        if sink != nil {
            liveActivities.startObservingPushToStartTokens(emitter: emitter)
        }
    }

    /// Emits `widgets_changed` to Rust when the host observes a widget configuration update.
    @discardableResult
    public func notifyWidgetsChanged() -> Int32 {
        emitter.emitWidgetsChanged()
    }

    public func reloadTimelines(surface _: NvSurfaceToken, kind: String?) throws {
        if let kind, !kind.isEmpty {
            widgetCenter.reloadTimelines(ofKind: kind)
        } else {
            widgetCenter.reloadAllTimelines()
        }
    }

    public func activeWidgets(surface _: NvSurfaceToken) throws -> [ActiveWidgetInfo] {
        try widgetCenter.currentConfigurations()
    }

    public func sharedContainerDir(surface _: NvSurfaceToken) throws -> String {
        let baseUrl: URL
        if let groupId = config.appGroupIdentifier, !groupId.isEmpty,
           let groupUrl = appGroupResolver(groupId)
        {
            baseUrl = groupUrl
        } else if let fallback = fallbackBaseDir() {
            baseUrl = fallback
        } else {
            throw DirectError.status(ModStatus.ioError.rawValue)
        }

        let targetUrl = config.subdirectory.isEmpty
            ? baseUrl
            : baseUrl.appendingPathComponent(config.subdirectory, isDirectory: true)
        do {
            try FileManager.default.createDirectory(at: targetUrl, withIntermediateDirectories: true)
        } catch {
            throw DirectError.status(ModStatus.ioError.rawValue)
        }
        return targetUrl.path
    }

    public func startLiveActivity(surface _: NvSurfaceToken, req: LiveActivityStartRequest) throws -> String {
        let stateB64 = try NvLiveActivityPayload.encodeStateB64(req.stateBytes)
        return try liveActivities.start(req: req, stateB64: stateB64, emitter: emitter)
    }

    public func updateLiveActivity(surface _: NvSurfaceToken, req: LiveActivityUpdateRequest) throws {
        let stateB64 = try NvLiveActivityPayload.encodeStateB64(req.stateBytes)
        try liveActivities.update(req: req, stateB64: stateB64)
    }

    public func endLiveActivity(surface _: NvSurfaceToken, req: LiveActivityEndRequest) throws {
        let finalStateB64 = try NvLiveActivityPayload.encodeStateB64(req.finalStateBytes)
        try liveActivities.end(req: req, finalStateB64: finalStateB64)
    }

    public func liveActivityCapabilities(surface _: NvSurfaceToken) throws -> LiveActivityCapabilities {
        liveActivities.capabilities()
    }

    public func activeLiveActivities(surface _: NvSurfaceToken) throws -> [ActiveLiveActivityInfo] {
        liveActivities.activeActivities()
    }
}
