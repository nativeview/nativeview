/// Process-wide service registry (lazy default provider/event factories + explicit overrides)
/// and in-process `NvLocalEventHub` for standalone module events without a Rust runtime.

import Foundation

/// In-process `NvServiceTransport` delivering push events (with retained snapshot replay) to
/// zero-arg clients when a module is used standalone without an attached Native View runtime.
public final class NvLocalEventHub: NvServiceTransport, @unchecked Sendable {
    private struct State {
        var nextSubId: UInt64 = 0
        var subscribers: [UInt64: (UInt32, AsyncStream<NvRawHostEvent>.Continuation)] = [:]
        var retained: [UInt64: NvRawHostEvent] = [:]
    }

    private let state = NvLockedState(State())

    public init() {}

    public func invokeSync(serviceId _: UInt32, methodId _: UInt32, request _: [UInt8]) throws -> [UInt8] {
        throw DirectError.status(ModStatus.unsupported.rawValue)
    }

    public func invokeAsync(serviceId _: UInt32, methodId _: UInt32, request _: [UInt8]) async throws -> [UInt8] {
        throw DirectError.status(ModStatus.unsupported.rawValue)
    }

    /// Emits one raw event to all active subscribers for `serviceId`, caching it if retained.
    public func emit(serviceId: UInt32, eventId: UInt32, flags: UInt32, payload: [UInt8]) {
        let ev = NvRawHostEvent(serviceId: serviceId, eventId: eventId, flags: flags, payload: payload)
        let targets: [AsyncStream<NvRawHostEvent>.Continuation] = state.withLock { s in
            if (flags & nvDirectEventFlagRetained) != 0 {
                let key = (UInt64(serviceId) << 32) | UInt64(eventId)
                s.retained[key] = ev
            }
            var out: [AsyncStream<NvRawHostEvent>.Continuation] = []
            for (_, (svc, cont)) in s.subscribers where svc == serviceId {
                out.append(cont)
            }
            return out
        }
        for cont in targets {
            cont.yield(ev)
        }
    }

    public func events(serviceId: UInt32) -> AsyncStream<NvRawHostEvent> {
        AsyncStream { cont in
            let (subId, replay): (UInt64, [NvRawHostEvent]) = state.withLock { s in
                s.nextSubId &+= 1
                let id = s.nextSubId
                s.subscribers[id] = (serviceId, cont)
                let items = s.retained.values.filter { $0.serviceId == serviceId }
                return (id, items)
            }
            for ev in replay {
                cont.yield(ev)
            }
            cont.onTermination = { [weak self] _ in
                self?.state.withLock { _ = $0.subscribers.removeValue(forKey: subId) }
            }
        }
    }
}

/// Process-wide registry of in-process module providers, per-service local event hubs, and the
/// default runtime transport used by zero-argument client constructors (`<Name>Client()`).
public final class NvServiceRegistry: @unchecked Sendable {
    public static let shared = NvServiceRegistry()

    private struct State {
        var providers: [UInt32: any Sendable] = [:]
        var defaultProviderFactories: [UInt32: @Sendable () -> any Sendable] = [:]
        var defaultProviders: [UInt32: any Sendable] = [:]
        var defaultModuleLoaders: [UInt32: @Sendable () -> Void] = [:]
        var loadedModules: Set<UInt32> = []
        var defaultTransport: (any NvServiceTransport)?
        var eventTransports: [UInt32: any NvServiceTransport] = [:]
        var defaultEventFactories: [UInt32: @Sendable () -> any NvServiceTransport] = [:]
        var defaultEventTransports: [UInt32: any NvServiceTransport] = [:]
        var defaultsCleared = false
    }

    private let state = NvLockedState(State())

    private init() {}

    /// Registers a lazy one-time module loader (used by both `impl = "host"` and `impl = "rust"`
    /// packages to load native libraries and wire default providers/transports on first client use).
    public func registerDefaultModuleLoader(
        for serviceId: UInt32,
        _ loader: @escaping @Sendable () -> Void
    ) {
        state.withLock { s in
            if s.defaultModuleLoaders[serviceId] == nil {
                s.defaultModuleLoaders[serviceId] = loader
            }
        }
    }

    /// Invokes any registered default module loader for `serviceId` at most once (no-op if cleared).
    public func ensureModuleLoaded(for serviceId: UInt32) {
        let loader: (@Sendable () -> Void)? = state.withLock { s in
            if s.defaultsCleared || s.loadedModules.contains(serviceId) { return nil }
            guard let fn = s.defaultModuleLoaders[serviceId] else { return nil }
            s.loadedModules.insert(serviceId)
            return fn
        }
        loader?()
    }

    /// Registers an explicit in-process provider override for `serviceId` (zero FFI hop).
    public func registerProvider(_ provider: any Sendable, for serviceId: UInt32) {
        state.withLock { $0.providers[serviceId] = provider }
    }

    /// Removes any explicit in-process provider override for `serviceId` (leaving defaults intact).
    public func unregisterProvider(for serviceId: UInt32) {
        state.withLock { _ = $0.providers.removeValue(forKey: serviceId) }
    }

    /// Registers a lazy default provider factory (called at most once on first lookup).
    public func registerDefaultProviderFactory(
        for serviceId: UInt32,
        _ factory: @escaping @Sendable () -> any Sendable
    ) {
        state.withLock { s in
            if s.defaultProviderFactories[serviceId] == nil {
                s.defaultProviderFactories[serviceId] = factory
            }
        }
    }

    /// Returns the registered in-process provider for `serviceId` if it matches `T`.
    public func provider<T: Sendable>(for serviceId: UInt32, as _: T.Type = T.self) -> T? {
        let factory: (@Sendable () -> any Sendable)? = state.withLock { s in
            if s.providers[serviceId] != nil { return nil }
            if s.defaultsCleared { return nil }
            if s.defaultProviders[serviceId] != nil { return nil }
            return s.defaultProviderFactories[serviceId]
        }
        if let factory {
            let created = factory()
            state.withLock { s in
                if !s.defaultsCleared && s.defaultProviders[serviceId] == nil {
                    s.defaultProviders[serviceId] = created
                }
            }
        }
        return state.withLock { s in
            if let explicit = s.providers[serviceId] as? T { return explicit }
            guard !s.defaultsCleared else { return nil }
            return s.defaultProviders[serviceId] as? T
        }
    }

    /// Sets (or clears with `nil`) the default `NvServiceTransport`.
    public func setDefaultTransport(_ transport: (any NvServiceTransport)?) {
        state.withLock { $0.defaultTransport = transport }
    }

    /// Clears the default transport only if it is identical (`===`) to `expected`.
    public func clearDefaultTransportIf(_ expected: any NvServiceTransport & AnyObject) {
        state.withLock { s in
            if let cur = s.defaultTransport as AnyObject?, cur === expected {
                s.defaultTransport = nil
            }
        }
    }

    /// Returns the currently registered default `NvServiceTransport`, if any.
    public func defaultTransport() -> (any NvServiceTransport)? {
        state.withLock { $0.defaultTransport }
    }

    /// Registers an explicit per-service event transport (used when no default transport is set).
    public func registerEventTransport(_ transport: any NvServiceTransport, for serviceId: UInt32) {
        state.withLock { $0.eventTransports[serviceId] = transport }
    }

    /// Removes any explicit per-service event transport override for `serviceId`.
    public func unregisterEventTransport(for serviceId: UInt32) {
        state.withLock { _ = $0.eventTransports.removeValue(forKey: serviceId) }
    }

    /// Registers a lazy default per-service event transport factory (called only when subscribed
    /// to without an active `defaultTransport`).
    public func registerDefaultEventTransportFactory(
        for serviceId: UInt32,
        _ factory: @escaping @Sendable () -> any NvServiceTransport
    ) {
        state.withLock { s in
            if s.defaultEventFactories[serviceId] == nil {
                s.defaultEventFactories[serviceId] = factory
            }
        }
    }

    /// Resolves the event transport for `serviceId`: `defaultTransport` → explicit per-service
    /// event transport → lazy default per-service event hub.
    public func eventTransport(for serviceId: UInt32) -> (any NvServiceTransport)? {
        let factory: (@Sendable () -> any NvServiceTransport)? = state.withLock { s in
            if s.defaultTransport != nil || s.eventTransports[serviceId] != nil { return nil }
            if s.defaultsCleared || s.defaultEventTransports[serviceId] != nil { return nil }
            return s.defaultEventFactories[serviceId]
        }
        if let factory {
            let created = factory()
            state.withLock { s in
                if !s.defaultsCleared && s.defaultEventTransports[serviceId] == nil {
                    s.defaultEventTransports[serviceId] = created
                }
            }
        }
        return state.withLock { s in
            if let tx = s.defaultTransport { return tx }
            if let explicit = s.eventTransports[serviceId] { return explicit }
            guard !s.defaultsCleared else { return nil }
            return s.defaultEventTransports[serviceId]
        }
    }

    /// Clears all active providers, event transports, default transport, and suppresses default
    /// factories until `restoreDefaults()` is called (for tests).
    public func clear() {
        state.withLock { s in
            s.providers.removeAll()
            s.defaultProviders.removeAll()
            s.loadedModules.removeAll()
            s.defaultTransport = nil
            s.eventTransports.removeAll()
            s.defaultEventTransports.removeAll()
            s.defaultsCleared = true
        }
    }

    /// Re-enables module-registered default factories after `clear()`.
    public func restoreDefaults() {
        state.withLock { $0.defaultsCleared = false }
    }

    /// `true` after `clear()` until `restoreDefaults()` is called.
    public var isDefaultsCleared: Bool {
        state.withLock { $0.defaultsCleared }
    }
}
