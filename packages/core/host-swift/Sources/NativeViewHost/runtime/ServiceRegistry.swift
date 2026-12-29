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
        /// Single-slot explicit override set by `setDefaultTransport(_:)`; replacing it releases
        /// the previous override immediately so callers that re-install transports never leak.
        var explicitDefaultTransport: (any NvServiceTransport)?
        /// Ordered stack of live runtime-session transports keyed by registration token; `.last`
        /// is active whenever `explicitDefaultTransport` is `nil`.
        var sessionTransports: [(token: UInt64, transport: any NvServiceTransport)] = []
        var nextSessionToken: UInt64 = 1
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
        let prev = state.withLock { $0.providers.updateValue(provider, forKey: serviceId) }
        withExtendedLifetime(prev) {}
    }

    /// Removes any explicit in-process provider override for `serviceId` (leaving defaults intact).
    public func unregisterProvider(for serviceId: UInt32) {
        let removed = state.withLock { $0.providers.removeValue(forKey: serviceId) }
        withExtendedLifetime(removed) {}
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

    /// Sets or clears the single-slot explicit default `NvServiceTransport` override.
    ///
    /// Replaces (and releases) any previous explicit override without accumulating strong
    /// references. Takes precedence over live session transports registered via
    /// ``pushSessionTransport(_:)`` until cleared with `setDefaultTransport(nil)`.
    public func setDefaultTransport(_ transport: (any NvServiceTransport)?) {
        let prev = state.withLock { s -> (any NvServiceTransport)? in
            let old = s.explicitDefaultTransport
            s.explicitDefaultTransport = transport
            return old
        }
        withExtendedLifetime(prev) {}
    }

    /// Registers a live runtime-session transport on the ordered session stack and returns a token
    /// to pass to ``removeSessionTransport(token:)`` when the session ends.
    @discardableResult
    public func pushSessionTransport(_ transport: any NvServiceTransport) -> UInt64 {
        state.withLock { s in
            let token = s.nextSessionToken
            s.nextSessionToken &+= 1
            if s.nextSessionToken == 0 { s.nextSessionToken = 1 }
            s.sessionTransports.append((token: token, transport: transport))
            return token
        }
    }

    /// Removes the session transport registered under `token`, falling back to the most recent
    /// remaining live session transport if any.
    public func removeSessionTransport(token: UInt64) {
        guard token != 0 else { return }
        let removed: [any NvServiceTransport] = state.withLock { s in
            var dropped: [any NvServiceTransport] = []
            s.sessionTransports.removeAll { entry in
                if entry.token == token {
                    dropped.append(entry.transport)
                    return true
                }
                return false
            }
            return dropped
        }
        withExtendedLifetime(removed) {}
    }

    private static func isSameTransportObject(
        _ lhs: any NvServiceTransport,
        _ rhs: any NvServiceTransport & AnyObject
    ) -> Bool {
        guard type(of: lhs) is AnyClass else { return false }
        #if canImport(ObjectiveC)
        return (lhs as AnyObject) === rhs
        #else
        return (lhs as? AnyObject) === rhs
        #endif
    }

    /// Removes `expected` (matched by `===`) if it is the explicit default override or on the
    /// live-session stack, falling back to the most recent remaining live transport if any.
    public func clearDefaultTransportIf(_ expected: any NvServiceTransport & AnyObject) {
        let removed: ((any NvServiceTransport)?, [any NvServiceTransport]) = state.withLock { s in
            var droppedExplicit: (any NvServiceTransport)? = nil
            if let cur = s.explicitDefaultTransport, Self.isSameTransportObject(cur, expected) {
                droppedExplicit = cur
                s.explicitDefaultTransport = nil
            }
            var droppedSession: [any NvServiceTransport] = []
            s.sessionTransports.removeAll { entry in
                if Self.isSameTransportObject(entry.transport, expected) {
                    droppedSession.append(entry.transport)
                    return true
                }
                return false
            }
            return (droppedExplicit, droppedSession)
        }
        withExtendedLifetime(removed) {}
    }

    /// Returns the active default `NvServiceTransport`: explicit override if set, else the most
    /// recently registered live session transport.
    public func defaultTransport() -> (any NvServiceTransport)? {
        state.withLock { $0.explicitDefaultTransport ?? $0.sessionTransports.last?.transport }
    }

    /// Registers an explicit per-service event transport (used when no default transport is set).
    public func registerEventTransport(_ transport: any NvServiceTransport, for serviceId: UInt32) {
        let prev = state.withLock { $0.eventTransports.updateValue(transport, forKey: serviceId) }
        withExtendedLifetime(prev) {}
    }

    /// Removes any explicit per-service event transport override for `serviceId`.
    public func unregisterEventTransport(for serviceId: UInt32) {
        let removed = state.withLock { $0.eventTransports.removeValue(forKey: serviceId) }
        withExtendedLifetime(removed) {}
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
            if s.explicitDefaultTransport != nil || !s.sessionTransports.isEmpty || s.eventTransports[serviceId] != nil {
                return nil
            }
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
            if let tx = s.explicitDefaultTransport ?? s.sessionTransports.last?.transport { return tx }
            if let explicit = s.eventTransports[serviceId] { return explicit }
            guard !s.defaultsCleared else { return nil }
            return s.defaultEventTransports[serviceId]
        }
    }

    /// Clears all active providers, event transports, default transport, and suppresses default
    /// factories until `restoreDefaults()` is called (for tests).
    public func clear() {
        let dropped = state.withLock { s in
            let oldProviders = s.providers
            let oldDefaultProviders = s.defaultProviders
            let oldExplicit = s.explicitDefaultTransport
            let oldSessions = s.sessionTransports
            let oldEvents = s.eventTransports
            let oldDefaultEvents = s.defaultEventTransports
            s.providers = [:]
            s.defaultProviders = [:]
            s.loadedModules.removeAll()
            s.explicitDefaultTransport = nil
            s.sessionTransports = []
            s.eventTransports = [:]
            s.defaultEventTransports = [:]
            s.defaultsCleared = true
            return (oldProviders, oldDefaultProviders, oldExplicit, oldSessions, oldEvents, oldDefaultEvents)
        }
        withExtendedLifetime(dropped) {}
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
