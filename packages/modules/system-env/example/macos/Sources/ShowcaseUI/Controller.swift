import CNvAbi
import Foundation
import NativeViewHost
import NativeViewSystemEnvApple

/// Retained Direct-FFI event type emitted by `NativeViewSystemEnvApple`.
public enum SystemEnvEventKind: String, Equatable, Sendable {
    case themeChanged = "theme_changed"
    case localeChanged = "locale_changed"
}

/// Origin of a retained event recorded in the showcase log.
public enum SystemEnvEventSource: String, Equatable, Sendable {
    case liveOS = "Live OS"
    case override = "Override"
}

/// Single retained change event decoded from the `NvDirectEventSink` wire payload.
public struct SystemEnvEventEntry: Identifiable, Equatable, Sendable {
    public let id: Int
    public let timestamp: Date
    public let kind: SystemEnvEventKind
    public let source: SystemEnvEventSource
    public let summary: String
    public let wireBytesCount: Int
    public let retained: Bool

    public init(
        id: Int,
        timestamp: Date,
        kind: SystemEnvEventKind,
        source: SystemEnvEventSource,
        summary: String,
        wireBytesCount: Int,
        retained: Bool
    ) {
        self.id = id
        self.timestamp = timestamp
        self.kind = kind
        self.source = source
        self.summary = summary
        self.wireBytesCount = wireBytesCount
        self.retained = retained
    }
}

private final class DirectEventSinkBridge: NvServiceTransport, @unchecked Sendable {
    private let lock = NSLock()
    private var handler: (@Sendable (UInt32, UInt32, Data) -> Void)?
    private var nextSubId: UInt64 = 0
    private var streamSubscribers: [UInt64: AsyncStream<NvRawHostEvent>.Continuation] = [:]

    func setHandler(_ handler: (@Sendable (UInt32, UInt32, Data) -> Void)?) {
        lock.lock()
        self.handler = handler
        lock.unlock()
    }

    func invalidate() {
        lock.lock()
        self.handler = nil
        let subs = Array(streamSubscribers.values)
        streamSubscribers.removeAll()
        lock.unlock()
        for cont in subs {
            cont.finish()
        }
    }

    func invokeSync(serviceId _: UInt32, methodId _: UInt32, request _: [UInt8]) throws -> [UInt8] {
        throw DirectError.status(ModStatus.unsupported.rawValue)
    }

    func invokeAsync(serviceId: UInt32, methodId: UInt32, request: [UInt8]) async throws -> [UInt8] {
        try invokeSync(serviceId: serviceId, methodId: methodId, request: request)
    }

    func events(serviceId: UInt32) -> AsyncStream<NvRawHostEvent> {
        AsyncStream { cont in
            guard serviceId == SystemEnvDirectConstants.serviceId else {
                cont.finish()
                return
            }
            lock.lock()
            nextSubId &+= 1
            let id = nextSubId
            streamSubscribers[id] = cont
            lock.unlock()
            cont.onTermination = { [weak self] _ in
                guard let self else { return }
                self.lock.lock()
                self.streamSubscribers.removeValue(forKey: id)
                self.lock.unlock()
            }
        }
    }

    func makeSink() -> NvDirectEventSink {
        let ctx = Unmanaged.passUnretained(self).toOpaque()
        let emit: NvDirectEventSinkFn = { ctx, _, serviceId, eventId, flags, payloadPtr, payloadLen in
            guard let ctx, serviceId == SystemEnvDirectConstants.serviceId else {
                return ModStatus.ok.rawValue
            }
            let bridge = Unmanaged<DirectEventSinkBridge>.fromOpaque(ctx).takeUnretainedValue()
            let data: Data
            if let payloadPtr, payloadLen > 0 {
                data = Data(bytes: payloadPtr, count: Int(payloadLen))
            } else {
                data = Data()
            }
            bridge.dispatch(eventId: eventId, flags: flags, payload: data)
            return ModStatus.ok.rawValue
        }
        return NvDirectEventSink(sink_ctx: ctx, emit_fn: emit)
    }

    private func dispatch(eventId: UInt32, flags: UInt32, payload: Data) {
        lock.lock()
        let current = handler
        let subs = Array(streamSubscribers.values)
        lock.unlock()
        current?(eventId, flags, payload)
        if !subs.isEmpty {
            let ev = NvRawHostEvent(
                serviceId: SystemEnvDirectConstants.serviceId,
                eventId: eventId,
                flags: flags,
                payload: [UInt8](payload)
            )
            for cont in subs {
                cont.yield(ev)
            }
        }
    }
}

/// Main-actor controller wiring `SystemEnvProvider` (`AppleSystemEnvHost` by default)
/// to live OS theme/locale queries, interactive simulation overrides, and retained wire events.
@MainActor
public final class SystemEnvShowcaseController: ObservableObject {
    public static let maxHistoryCount = 60

    @Published public private(set) var liveTheme: RawThemeSnapshot = RawThemeSnapshot(
        colorScheme: .unspecified,
        contrast: .standard,
        reducedMotion: false,
        reducedTransparency: false,
        accentRgba: 0x007A_FFFF,
        fontScaleX1000: 1000,
        scaleFactorX100: 100
    )
    @Published public private(set) var liveLocale: LocaleSnapshot = LocaleSnapshot(
        tag: "en-US",
        language: "en",
        region: "US",
        textDirection: .ltr,
        uses24hClock: false,
        timezone: "UTC"
    )
    @Published public private(set) var overrideTheme: RawThemeSnapshot?
    @Published public private(set) var overrideLocale: LocaleSnapshot?
    @Published public private(set) var events: [SystemEnvEventEntry] = []
    @Published public private(set) var themeEventCount: Int = 0
    @Published public private(set) var localeEventCount: Int = 0
    @Published public private(set) var clientStreamThemeCount: Int = 0
    @Published public private(set) var clientStreamLocaleCount: Int = 0
    @Published public private(set) var isObservingOS: Bool = false
    @Published public private(set) var lastError: String?

    public let surface: NvSurfaceToken
    public let hostDescription: String
    /// Generated `SystemEnvClient` handling direct reads and live `themeChanged`/`localeChanged` streams.
    public let client: SystemEnvClient

    private nonisolated let host: any SystemEnvProvider
    private nonisolated let sinkBridge = DirectEventSinkBridge()
    private var streamTasks: [Task<Void, Never>] = []
    private var nextEventId: Int = 1
    private var pendingEventSource: SystemEnvEventSource = .liveOS

    public var activeTheme: RawThemeSnapshot {
        overrideTheme ?? liveTheme
    }

    public var activeLocale: LocaleSnapshot {
        overrideLocale ?? liveLocale
    }

    public var isThemeOverridden: Bool {
        overrideTheme != nil
    }

    public var isLocaleOverridden: Bool {
        overrideLocale != nil
    }

    public var hasAnyOverride: Bool {
        overrideTheme != nil || overrideLocale != nil
    }

    public init(
        host: any SystemEnvProvider = AppleSystemEnvHost(),
        surface: NvSurfaceToken = NvSurfaceToken(surface_id: 1, reload_gen: 1),
        autoObserve: Bool = true
    ) {
        self.host = host
        self.surface = surface
        self.client = SystemEnvClient(provider: host, surface: surface, events: sinkBridge)
        self.hostDescription = host is AppleSystemEnvHost
            ? "SystemEnvClient -> AppleSystemEnvHost"
            : "SystemEnvClient -> \(type(of: host))"

        sinkBridge.setHandler { [weak self] eventId, flags, payload in
            if Thread.isMainThread {
                MainActor.assumeIsolated {
                    self?.handleWireEvent(eventId: eventId, flags: flags, payload: payload)
                }
            } else {
                Task { @MainActor in
                    self?.handleWireEvent(eventId: eventId, flags: flags, payload: payload)
                }
            }
        }

        let themeStream = client.themeChanged
        let localeStream = client.localeChanged
        streamTasks.append(Task { [weak self] in
            do {
                for try await _ in themeStream {
                    self?.clientStreamThemeCount += 1
                }
            } catch {}
        })
        streamTasks.append(Task { [weak self] in
            do {
                for try await _ in localeStream {
                    self?.clientStreamLocaleCount += 1
                }
            } catch {}
        })

        queryLiveHostOnly()
        if autoObserve {
            startObserving()
        }
    }

    deinit {
        if let appleHost = host as? AppleSystemEnvHost {
            appleHost.stopObserving()
        }
        sinkBridge.invalidate()
    }

    public func startObserving() {
        if let appleHost = host as? AppleSystemEnvHost {
            pendingEventSource = .liveOS
            appleHost.startObserving(sink: sinkBridge.makeSink())
            isObservingOS = true
        } else {
            isObservingOS = false
            emitThemeSnapshot(activeTheme, source: isThemeOverridden ? .override : .liveOS)
            emitLocaleSnapshot(activeLocale, source: isLocaleOverridden ? .override : .liveOS)
        }
    }

    public func stopObserving() {
        if let appleHost = host as? AppleSystemEnvHost {
            appleHost.stopObserving()
        }
        isObservingOS = false
    }

    public func refreshFromLiveOS(clearOverrides: Bool = true) {
        if clearOverrides {
            overrideTheme = nil
            overrideLocale = nil
        }
        let succeeded = queryLiveHostOnly()
        guard succeeded else { return }
        if !isThemeOverridden {
            emitThemeSnapshot(liveTheme, source: .liveOS)
        }
        if !isLocaleOverridden {
            emitLocaleSnapshot(liveLocale, source: .liveOS)
        }
    }

    public func clearOverrides() {
        let hadTheme = overrideTheme != nil
        let hadLocale = overrideLocale != nil
        overrideTheme = nil
        overrideLocale = nil
        if hadTheme {
            emitThemeSnapshot(liveTheme, source: .liveOS)
        }
        if hadLocale {
            emitLocaleSnapshot(liveLocale, source: .liveOS)
        }
    }

    public func applyThemePreset(_ preset: ThemePreset) {
        overrideTheme = preset.snapshot
        emitThemeSnapshot(preset.snapshot, source: .override)
    }

    public func applyLocalePreset(_ preset: LocalePreset) {
        overrideLocale = preset.snapshot
        emitLocaleSnapshot(preset.snapshot, source: .override)
    }

    public func setColorScheme(_ scheme: RawColorScheme) {
        var next = activeTheme
        guard next.colorScheme != scheme else { return }
        next.colorScheme = scheme
        overrideTheme = next
        emitThemeSnapshot(next, source: .override)
    }

    public func setContrast(_ contrast: RawContrastLevel) {
        var next = activeTheme
        guard next.contrast != contrast else { return }
        next.contrast = contrast
        overrideTheme = next
        emitThemeSnapshot(next, source: .override)
    }

    public func setReducedMotion(_ enabled: Bool) {
        var next = activeTheme
        guard next.reducedMotion != enabled else { return }
        next.reducedMotion = enabled
        overrideTheme = next
        emitThemeSnapshot(next, source: .override)
    }

    public func setReducedTransparency(_ enabled: Bool) {
        var next = activeTheme
        guard next.reducedTransparency != enabled else { return }
        next.reducedTransparency = enabled
        overrideTheme = next
        emitThemeSnapshot(next, source: .override)
    }

    public func setFontScale(_ scale: Double) {
        let clamped = SystemEnvCatalog.clampFontScaleX1000(scale)
        var next = activeTheme
        guard next.fontScaleX1000 != clamped else { return }
        next.fontScaleX1000 = clamped
        overrideTheme = next
        emitThemeSnapshot(next, source: .override)
    }

    public func setScaleFactor(_ factor: Double) {
        let clamped = SystemEnvCatalog.clampScaleFactorX100(factor)
        var next = activeTheme
        guard next.scaleFactorX100 != clamped else { return }
        next.scaleFactorX100 = clamped
        overrideTheme = next
        emitThemeSnapshot(next, source: .override)
    }

    public func clearLog() {
        events.removeAll()
        lastError = nil
    }

    @discardableResult
    private func queryLiveHostOnly() -> Bool {
        do {
            liveTheme = try client.getTheme()
            liveLocale = try client.getLocale()
            lastError = nil
            return true
        } catch {
            lastError = String(describing: error)
            return false
        }
    }

    private func emitThemeSnapshot(_ snapshot: RawThemeSnapshot, source: SystemEnvEventSource) {
        let previousSource = pendingEventSource
        pendingEventSource = source
        defer { pendingEventSource = previousSource }

        if let appleHost = host as? AppleSystemEnvHost, isObservingOS {
            let status = appleHost.notifyThemeChanged(snapshot, target: surface)
            if status < 0 {
                lastError = "notifyThemeChanged failed (status \(status))"
            }
        } else {
            let status = SystemEnvHostRegistration.emitThemeChanged(
                sink: sinkBridge.makeSink(),
                target: surface,
                snapshot: snapshot
            )
            if status < 0 {
                lastError = "emitThemeChanged failed (status \(status))"
            }
        }
    }

    private func emitLocaleSnapshot(_ locale: LocaleSnapshot, source: SystemEnvEventSource) {
        let previousSource = pendingEventSource
        pendingEventSource = source
        defer { pendingEventSource = previousSource }

        if let appleHost = host as? AppleSystemEnvHost, isObservingOS {
            let status = appleHost.notifyLocaleChanged(locale, target: surface)
            if status < 0 {
                lastError = "notifyLocaleChanged failed (status \(status))"
            }
        } else {
            let status = SystemEnvHostRegistration.emitLocaleChanged(
                sink: sinkBridge.makeSink(),
                target: surface,
                locale: locale
            )
            if status < 0 {
                lastError = "emitLocaleChanged failed (status \(status))"
            }
        }
    }

    private func handleWireEvent(eventId: UInt32, flags: UInt32, payload: Data) {
        let source = pendingEventSource
        let retained = (flags & UInt32(NV_DIRECT_EVENT_FLAG_RETAINED)) != 0
        let bytes = [UInt8](payload)

        do {
            switch eventId {
            case SystemEnvDirectConstants.eventThemeChanged:
                var reader = WireReader(bytes)
                let decoded = try SystemEnvThemeChangedEvent.decodeWire(from: &reader)
                if source == .liveOS {
                    liveTheme = decoded.snapshot
                }
                themeEventCount += 1
                appendEvent(
                    kind: .themeChanged,
                    source: source,
                    summary: SystemEnvCatalog.themeSummary(decoded.snapshot),
                    wireBytesCount: bytes.count,
                    retained: retained
                )
            case SystemEnvDirectConstants.eventLocaleChanged:
                var reader = WireReader(bytes)
                let decoded = try SystemEnvLocaleChangedEvent.decodeWire(from: &reader)
                if source == .liveOS {
                    liveLocale = decoded.locale
                }
                localeEventCount += 1
                appendEvent(
                    kind: .localeChanged,
                    source: source,
                    summary: SystemEnvCatalog.localeSummary(decoded.locale),
                    wireBytesCount: bytes.count,
                    retained: retained
                )
            default:
                break
            }
        } catch {
            lastError = "Failed to decode retained event \(eventId): \(error)"
        }
    }

    private func appendEvent(
        kind: SystemEnvEventKind,
        source: SystemEnvEventSource,
        summary: String,
        wireBytesCount: Int,
        retained: Bool
    ) {
        let entry = SystemEnvEventEntry(
            id: nextEventId,
            timestamp: Date(),
            kind: kind,
            source: source,
            summary: summary,
            wireBytesCount: wireBytesCount,
            retained: retained
        )
        nextEventId += 1
        events.insert(entry, at: 0)
        if events.count > Self.maxHistoryCount {
            events.removeLast(events.count - Self.maxHistoryCount)
        }
    }
}
