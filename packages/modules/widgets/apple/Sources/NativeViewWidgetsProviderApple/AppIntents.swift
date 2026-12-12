import Foundation
import NativeViewHost
#if canImport(Darwin)
import Darwin
#endif
#if canImport(os)
import os
#endif
#if canImport(WidgetKit)
import WidgetKit
#endif
#if canImport(AppIntents)
import AppIntents
#endif

/// Outbound HTTP request parameters extracted from `NvWidgetActionResult.performHttp`.
public struct NvWidgetHttpRequest: Equatable, Sendable {
    public let method: String
    public let path: String
    public let contentType: String
    public let body: [UInt8]

    public init(method: String, path: String, contentType: String, body: [UInt8]) {
        self.method = method
        self.path = path
        self.contentType = contentType
        self.body = body
    }
}

/// Transport outcome delivered back to `nv_widget_complete_http_action` for commit or rollback.
public struct NvWidgetHttpResponse: Equatable, Sendable {
    public let httpStatus: UInt16
    public let errKind: NvHttpCompletionErrorKind
    public let body: [UInt8]

    public init(
        httpStatus: UInt16,
        errKind: NvHttpCompletionErrorKind = .none,
        body: [UInt8] = []
    ) {
        self.httpStatus = httpStatus
        self.errKind = errKind
        self.body = body
    }
}

/// Async HTTP executor for `#[widget_rpc]` `PerformHttp` actions (injectable for deterministic tests).
public protocol NvWidgetHttpExecutor: Sendable {
    func execute(_ request: NvWidgetHttpRequest) async -> NvWidgetHttpResponse
}

/// Default `URLSession`-backed HTTP executor for WidgetKit extensions (zero tokio/hyper in `.appex`).
public struct URLSessionWidgetHttpExecutor: NvWidgetHttpExecutor {
    public let session: URLSession
    public let baseURL: URL?
    public let timeoutSeconds: TimeInterval
    public let authHeadersProvider: (@Sendable () async -> [String: String])?

    public init(
        session: URLSession = .shared,
        baseURL: URL? = nil,
        timeoutSeconds: TimeInterval = 15,
        authHeadersProvider: (@Sendable () async -> [String: String])? = nil
    ) {
        self.session = session
        self.baseURL = baseURL
        self.timeoutSeconds = timeoutSeconds
        self.authHeadersProvider = authHeadersProvider
    }

    public func execute(_ request: NvWidgetHttpRequest) async -> NvWidgetHttpResponse {
        guard let url = resolveURL(path: request.path) else {
            return NvWidgetHttpResponse(httpStatus: 0, errKind: .other)
        }
        var urlReq = URLRequest(url: url, timeoutInterval: timeoutSeconds)
        urlReq.httpMethod = request.method
        if !request.contentType.isEmpty {
            urlReq.setValue(request.contentType, forHTTPHeaderField: "Content-Type")
        }
        if !request.body.isEmpty {
            urlReq.httpBody = Data(request.body)
        }
        if let authHeadersProvider {
            let headers = await authHeadersProvider()
            for (k, v) in headers {
                urlReq.setValue(v, forHTTPHeaderField: k)
            }
        }
        do {
            let (data, response) = try await session.data(for: urlReq)
            guard let http = response as? HTTPURLResponse else {
                return NvWidgetHttpResponse(httpStatus: 0, errKind: .network)
            }
            let code = UInt16(clamping: max(0, http.statusCode))
            let errKind: NvHttpCompletionErrorKind
            if code == 401 || code == 403 {
                errKind = .auth
            } else {
                errKind = .none
            }
            return NvWidgetHttpResponse(httpStatus: code, errKind: errKind, body: Array(data))
        } catch let urlError as URLError {
            let kind: NvHttpCompletionErrorKind
            switch urlError.code {
            case .timedOut:
                kind = .timeout
            case .cancelled:
                kind = .cancelled
            case .userAuthenticationRequired, .userCancelledAuthentication:
                kind = .auth
            default:
                kind = .network
            }
            return NvWidgetHttpResponse(httpStatus: 0, errKind: kind)
        } catch is CancellationError {
            return NvWidgetHttpResponse(httpStatus: 0, errKind: .cancelled)
        } catch {
            return NvWidgetHttpResponse(httpStatus: 0, errKind: .other)
        }
    }

    private func resolveURL(path: String) -> URL? {
        if path.hasPrefix("https://") || path.hasPrefix("http://") {
            return URL(string: path)
        }
        guard let baseURL else { return nil }
        let trimmed = path.hasPrefix("/") ? String(path.dropFirst()) : path
        return baseURL.appendingPathComponent(trimmed)
    }
}

/// Process-wide, lock-protected runtime configuration used by `NvWidgetActionIntent`,
/// `NvWidgetOptionQuery`, and `NvWidgetTimelineProvider` inside a WidgetKit `.appex`.
public final class NvWidgetProviderRuntime: @unchecked Sendable {
    public static let shared = NvWidgetProviderRuntime()

    private let lock = NSLock()
    private var bridgeOverride: NvWidgetCBridge?
    private var didInvokeProcessBootstrap = false
    private var httpExecutorStorage: any NvWidgetHttpExecutor
    private var reloadTimelineStorage: @Sendable (String?) -> Void
    private var openAppStorage: (@Sendable (String) -> Void)?
    private var lowererStorage: NvWidgetSceneLowerer
    private var defaultConfigKindStorage: String

    public init(
        bridge: NvWidgetCBridge? = nil,
        httpExecutor: any NvWidgetHttpExecutor = URLSessionWidgetHttpExecutor(),
        reloadTimeline: @escaping @Sendable (String?) -> Void = NvWidgetProviderRuntime.defaultReloadTimeline,
        openApp: (@Sendable (String) -> Void)? = nil,
        lowerer: NvWidgetSceneLowerer = NvWidgetSceneLowerer(),
        defaultConfigKind: String = ""
    ) {
        self.bridgeOverride = bridge
        self.httpExecutorStorage = httpExecutor
        self.reloadTimelineStorage = reloadTimeline
        self.openAppStorage = openApp
        self.lowererStorage = lowerer
        self.defaultConfigKindStorage = defaultConfigKind
    }

    public static let defaultReloadTimeline: @Sendable (String?) -> Void = { kind in
        #if canImport(WidgetKit)
        if #available(visionOS 26.0, *) {
            if let kind, !kind.isEmpty {
                WidgetCenter.shared.reloadTimelines(ofKind: kind)
            } else {
                WidgetCenter.shared.reloadAllTimelines()
            }
        } else {
            _ = kind
        }
        #else
        _ = kind
        #endif
    }

    /// Configures the provider runtime once during `.appex` startup (or per-test setup).
    public func configure(
        bridge: NvWidgetCBridge?,
        httpExecutor: (any NvWidgetHttpExecutor)? = nil,
        reloadTimeline: (@Sendable (String?) -> Void)? = nil,
        openApp: (@Sendable (String) -> Void)? = nil,
        lowerer: NvWidgetSceneLowerer? = nil,
        defaultConfigKind: String? = nil
    ) {
        lock.lock()
        bridgeOverride = bridge
        if let httpExecutor { httpExecutorStorage = httpExecutor }
        if let reloadTimeline { reloadTimelineStorage = reloadTimeline }
        if let openApp { openAppStorage = openApp }
        if let lowerer { lowererStorage = lowerer }
        if let defaultConfigKind { defaultConfigKindStorage = defaultConfigKind }
        lock.unlock()
    }

    public func currentBridge() -> NvWidgetCBridge? {
        lock.lock()
        if let explicit = bridgeOverride {
            lock.unlock()
            return explicit
        }
        let shouldBootstrap = !didInvokeProcessBootstrap
        if shouldBootstrap {
            didInvokeProcessBootstrap = true
        }
        lock.unlock()

        if shouldBootstrap {
            Self.invokeOptionalProcessBootstrap()
            lock.lock()
            let bootstrapped = bridgeOverride
            lock.unlock()
            if let bootstrapped {
                return bootstrapped
            }
        }
        return NvWidgetCBridge.liveFromProcess()
    }

    private static func invokeOptionalProcessBootstrap() {
        #if canImport(Darwin)
        let rtldDefault = UnsafeMutableRawPointer(bitPattern: -2)
        guard let sym = dlsym(rtldDefault, "nv_widget_provider_bootstrap") else { return }
        typealias BootstrapFn = @convention(c) () -> Void
        let fn = unsafeBitCast(sym, to: BootstrapFn.self)
        fn()
        #endif
    }

    public func currentHttpExecutor() -> any NvWidgetHttpExecutor {
        lock.lock()
        let exec = httpExecutorStorage
        lock.unlock()
        return exec
    }

    public func currentLowerer() -> NvWidgetSceneLowerer {
        lock.lock()
        let l = lowererStorage
        lock.unlock()
        return l
    }

    public func currentDefaultConfigKind() -> String {
        lock.lock()
        let k = defaultConfigKindStorage
        lock.unlock()
        return k
    }

    public func reloadTimeline(kind: String?) {
        lock.lock()
        let fn = reloadTimelineStorage
        lock.unlock()
        fn(kind)
    }

    public func openApp(route: String) {
        lock.lock()
        let fn = openAppStorage
        lock.unlock()
        fn?(route)
    }
}

/// Errors surfaced when validating or running an interactive widget action.
public enum NvWidgetActionExecutionError: Error, Equatable, Sendable {
    case invalidActionId(String)
    case invalidSchemaHash(String)
    case invalidPayloadBase64
    case bridge(NvWidgetBridgeError)
}

/// Pure, testable action execution engine shared by `NvWidgetActionIntent` and unit tests.
public struct NvWidgetActionRunner: Sendable {
    public let runtime: NvWidgetProviderRuntime

    public init(runtime: NvWidgetProviderRuntime = .shared) {
        self.runtime = runtime
    }

    @discardableResult
    public func execute(
        actionIdString: String,
        schemaHashString: String,
        payloadB64: String,
        toggleValue: Bool?,
        reloadOnComplete: Bool = true
    ) async throws(NvWidgetActionExecutionError) -> NvWidgetActionResult {
        guard let actionId = UInt64(actionIdString) else {
            throw .invalidActionId(actionIdString)
        }
        guard let schemaHash = UInt64(schemaHashString) else {
            throw .invalidSchemaHash(schemaHashString)
        }
        let payload: [UInt8]
        if payloadB64.isEmpty {
            payload = []
        } else if let decoded = Data(base64Encoded: payloadB64) {
            payload = Array(decoded)
        } else {
            throw .invalidPayloadBase64
        }

        guard let bridge = runtime.currentBridge() else {
            throw .bridge(.runtimeUnavailable)
        }

        let request = NvWidgetActionRequest(
            actionId: actionId,
            schemaHash: schemaHash,
            payload: payload,
            toggleValue: toggleValue,
            nowNs: 0
        )
        let firstResult: NvWidgetActionResult
        do {
            firstResult = try bridge.dispatchAction(request)
        } catch {
            throw .bridge(error)
        }

        switch firstResult {
        case .completed(let reloadKind):
            if reloadOnComplete {
                runtime.reloadTimeline(kind: reloadKind)
            }
            return firstResult

        case .schemaMismatch(let reloadKind):
            if reloadOnComplete {
                runtime.reloadTimeline(kind: reloadKind)
            }
            return firstResult

        case .openApp(let route):
            runtime.openApp(route: route)
            return firstResult

        case let .performHttp(opId, reloadKind, method, path, contentType, body, reloadOptimistic):
            if reloadOptimistic {
                runtime.reloadTimeline(kind: reloadKind.isEmpty ? nil : reloadKind)
            }
            let response = await runtime.currentHttpExecutor().execute(
                NvWidgetHttpRequest(
                    method: method,
                    path: path,
                    contentType: contentType,
                    body: body
                )
            )
            let completion = NvHttpActionCompletion(
                opId: opId,
                reloadKind: reloadKind,
                httpStatus: response.httpStatus,
                errKind: response.errKind,
                body: response.body
            )
            let finalResult: NvWidgetActionResult
            do {
                finalResult = try bridge.completeHttpAction(completion)
            } catch {
                throw .bridge(error)
            }
            switch finalResult {
            case .completed(let finalKind), .schemaMismatch(let finalKind):
                if reloadOnComplete {
                    runtime.reloadTimeline(kind: finalKind ?? (reloadKind.isEmpty ? nil : reloadKind))
                }
            case .openApp(let route):
                runtime.openApp(route: route)
            case .performHttp:
                break
            }
            return finalResult
        }
    }
}

#if canImport(AppIntents)
/// Static `AppIntentsPackage` marker required for Release/TestFlight intent metadata extraction.
///
/// Consumer `.appex` targets MUST declare `static var includedPackages: [any AppIntentsPackage.Type] { [NvWidgetsAppIntentsPackage.self] }`.
@available(iOS 17, macOS 14, watchOS 10, tvOS 17, *)
public struct NvWidgetsAppIntentsPackage: AppIntentsPackage {}

/// Shared implementation for background (`NvWidgetActionIntent`) and foreground
/// (`NvWidgetOpenAppActionIntent`) widget action intents.
public protocol NvWidgetActionIntentProtocol: AppIntent {
    var actionId: String { get set }
    var schemaHash: String { get set }
    var payloadB64: String { get set }
    var hasToggleValue: Bool { get set }
    var toggleValue: Bool { get set }
    init()
}

public extension NvWidgetActionIntentProtocol {
    init(
        actionId: UInt64,
        schemaHash: UInt64,
        payloadB64: String = "",
        toggleValue: Bool? = nil
    ) {
        self.init()
        self.actionId = String(actionId)
        self.schemaHash = String(schemaHash)
        self.payloadB64 = payloadB64
        self.hasToggleValue = toggleValue != nil
        self.toggleValue = toggleValue ?? false
    }

    init(descriptor: NvWidgetActionDescriptor, toggleValue: Bool? = nil) {
        self.init(
            actionId: descriptor.actionId,
            schemaHash: descriptor.schemaHash,
            payloadB64: descriptor.payloadB64,
            toggleValue: toggleValue ?? descriptor.toggleTargetValue
        )
    }

    func perform() async throws -> some IntentResult {
        let runner = NvWidgetActionRunner(runtime: .shared)
        do {
            // WidgetKit pauses external reloads during `perform()` and triggers an immediate
            // interaction reload automatically upon return; skip redundant mid-perform reloads.
            _ = try await runner.execute(
                actionIdString: actionId,
                schemaHashString: schemaHash,
                payloadB64: payloadB64,
                toggleValue: hasToggleValue ? toggleValue : nil,
                reloadOnComplete: false
            )
        } catch {
            #if canImport(os)
            let logger = Logger(subsystem: "io.github.nativeview.widgets", category: "AppIntent")
            logger.error("NvWidgetActionIntent failed (actionId=\(actionId, privacy: .public)): \(String(describing: error), privacy: .public)")
            #endif
            throw error
        }
        return .result()
    }
}

/// Interactive widget `AppIntent` carrying strictly primitive `@Parameter`s (never raw `Data`).
///
/// Intentionally does NOT conform to `LiveActivityIntent` (`SessionStartingAction`), which would
/// force iOS to wake the host `.app` process on every widget tap instead of running in `.appex`.
/// Use `NvLiveActivityActionIntent` for ActivityKit Live Activity controls.
public struct NvWidgetActionIntent: NvWidgetActionIntentProtocol {
    public static let title: LocalizedStringResource = "Run Widget Action"
    public static let openAppWhenRun: Bool = false
    public static let isDiscoverable: Bool = false

    @Parameter(title: "Action ID")
    public var actionId: String

    @Parameter(title: "Schema Hash")
    public var schemaHash: String

    @Parameter(title: "Payload")
    public var payloadB64: String

    @Parameter(title: "Has Toggle Value")
    public var hasToggleValue: Bool

    @Parameter(title: "Toggle Value")
    public var toggleValue: Bool

    public init() {
        self.actionId = "0"
        self.schemaHash = "0"
        self.payloadB64 = ""
        self.hasToggleValue = false
        self.toggleValue = false
    }
}

/// Foreground widget & Live Activity `AppIntent` with `openAppWhenRun = true` for actions carrying
/// `WIDGET_ACTION_OPENS_APP`, ensuring WidgetKit launches the host app before running `perform()`.
public struct NvWidgetOpenAppActionIntent: NvWidgetActionIntentProtocol {
    public static let title: LocalizedStringResource = "Open App For Widget Action"
    public static let openAppWhenRun: Bool = true
    public static let isDiscoverable: Bool = false

    @Parameter(title: "Action ID")
    public var actionId: String

    @Parameter(title: "Schema Hash")
    public var schemaHash: String

    @Parameter(title: "Payload")
    public var payloadB64: String

    @Parameter(title: "Has Toggle Value")
    public var hasToggleValue: Bool

    @Parameter(title: "Toggle Value")
    public var toggleValue: Bool

    public init() {
        self.actionId = "0"
        self.schemaHash = "0"
        self.payloadB64 = ""
        self.hasToggleValue = false
        self.toggleValue = false
    }
}

#if canImport(ActivityKit) && os(iOS)
@available(iOS 17, *)
extension NvWidgetOpenAppActionIntent: LiveActivityIntent {}
#endif

/// Generic v1 entity picker item backed by `nv_widget_list_config_options`.
@available(iOS 17, macOS 14, watchOS 10, tvOS 17, visionOS 26.0, *)
public struct NvWidgetOptionEntity: AppEntity, Hashable, Sendable {
    public static let typeDisplayRepresentation = TypeDisplayRepresentation(name: "Widget Option")
    public static let defaultQuery = NvWidgetOptionQuery()

    public let id: String
    public let title: String
    public let subtitle: String?

    public init(id: String, title: String, subtitle: String? = nil) {
        self.id = id
        self.title = title
        self.subtitle = subtitle
    }

    public init(option: NvWidgetConfigOption) {
        self.id = option.id
        self.title = option.title
        self.subtitle = option.subtitle
    }

    public var displayRepresentation: DisplayRepresentation {
        if let subtitle, !subtitle.isEmpty {
            return DisplayRepresentation(
                title: LocalizedStringResource(stringLiteral: title),
                subtitle: LocalizedStringResource(stringLiteral: subtitle)
            )
        }
        return DisplayRepresentation(title: LocalizedStringResource(stringLiteral: title))
    }
}

/// Entity query backed by `NvWidgetCBridge.listConfigOptions(kind:query:)`.
///
/// Supports multi-kind `.appex` extensions via `kindOverride` or `NvWidgetEntityConfigIntent.widgetKind`
/// (falling back to `NvWidgetProviderRuntime.shared.currentDefaultConfigKind()`).
@available(iOS 17, macOS 14, watchOS 10, tvOS 17, visionOS 26.0, *)
public struct NvWidgetOptionQuery: EntityStringQuery, Sendable {
    #if canImport(WidgetKit)
    @IntentParameterDependency<NvWidgetEntityConfigIntent>(\.$widgetKind)
    private var configIntent
    #endif

    public let kindOverride: String?

    public init() {
        self.kindOverride = nil
    }

    public init(widgetKind: String?) {
        self.kindOverride = widgetKind
    }

    public func entities(for identifiers: [String]) async throws -> [NvWidgetOptionEntity] {
        let wanted = Set(identifiers)
        let all = try fetchOptions(query: nil)
        return all.filter { wanted.contains($0.id) }
    }

    public func suggestedEntities() async throws -> [NvWidgetOptionEntity] {
        try fetchOptions(query: nil)
    }

    public func entities(matching string: String) async throws -> [NvWidgetOptionEntity] {
        try fetchOptions(query: string)
    }

    private func resolvedKind() -> String {
        if let kindOverride, !kindOverride.isEmpty {
            return kindOverride
        }
        #if canImport(WidgetKit)
        if let intentKind = configIntent?.widgetKind, !intentKind.isEmpty {
            return intentKind
        }
        #endif
        return NvWidgetProviderRuntime.shared.currentDefaultConfigKind()
    }

    private func fetchOptions(query: String?) throws -> [NvWidgetOptionEntity] {
        guard let bridge = NvWidgetProviderRuntime.shared.currentBridge() else {
            return []
        }
        let kind = resolvedKind()
        let options = try bridge.listConfigOptions(kind: kind, query: query)
        return options.map(NvWidgetOptionEntity.init(option:))
    }
}

#if canImport(WidgetKit)
/// Generic v1 `WidgetConfigurationIntent` selecting a single `NvWidgetOptionEntity` for a widget kind.
@available(iOS 17, macOS 14, watchOS 10, tvOS 17, visionOS 26.0, *)
public struct NvWidgetEntityConfigIntent: WidgetConfigurationIntent {
    public static let title: LocalizedStringResource = "Configure Widget"
    public static let description = IntentDescription("Choose what this widget displays.")

    @Parameter(title: "Widget Kind", default: "")
    public var widgetKind: String

    @Parameter(title: "Item")
    public var option: NvWidgetOptionEntity?

    public init() {
        self.widgetKind = ""
        self.option = nil
    }

    public init(widgetKind: String = "", option: NvWidgetOptionEntity?) {
        self.widgetKind = widgetKind
        self.option = option
    }

    /// Encodes the selected entity ID into UTF-8 bytes for `nv_widget_get_timeline` / `batch_begin`.
    public var encodedConfigBytes: [UInt8] {
        guard let id = option?.id, !id.isEmpty else { return [] }
        return Array(id.utf8)
    }
}
#endif
#endif
