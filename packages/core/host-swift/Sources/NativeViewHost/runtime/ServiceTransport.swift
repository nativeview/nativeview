/// Service transport and default service registry for generated Swift 6 caller clients.
///
/// Generated `<Name>Client` types can be default-constructed (`<Name>Client()`) using the
/// app-registered in-process `<Name>Provider` or default `NvServiceTransport`, or constructed
/// explicitly with a provider or transport for tests and advanced use.

import Foundation

/// One raw push event delivered over an `NvServiceTransport`.
public struct NvRawHostEvent: Equatable, Sendable {
    public let serviceId: UInt32
    public let eventId: UInt32
    public let flags: UInt32
    public let payload: [UInt8]

    public init(serviceId: UInt32, eventId: UInt32, flags: UInt32, payload: [UInt8]) {
        self.serviceId = serviceId
        self.eventId = eventId
        self.flags = flags
        self.payload = payload
    }
}

/// Byte-level service transport shared by generated Swift caller clients.
public protocol NvServiceTransport: Sendable {
    /// Synchronously invokes `(serviceId, methodId, request)` and returns the reply bytes.
    func invokeSync(serviceId: UInt32, methodId: UInt32, request: [UInt8]) throws -> [UInt8]

    /// Asynchronously invokes `(serviceId, methodId, request)`, supporting Swift `Task` cancellation.
    func invokeAsync(serviceId: UInt32, methodId: UInt32, request: [UInt8]) async throws -> [UInt8]

    /// Returns an `AsyncStream` yielding raw push events emitted for `serviceId`.
    func events(serviceId: UInt32) -> AsyncStream<NvRawHostEvent>

    /// Verifies that the runtime's registered service matches `(serviceId, schemaHash, serviceName)`.
    func verifySchema(serviceId: UInt32, schemaHash: UInt64, serviceName: String) throws
}

public extension NvServiceTransport {
    func verifySchema(serviceId: UInt32, schemaHash: UInt64, serviceName: String) throws {}
}

/// Process-wide registry of in-process module providers and the default runtime transport used by
/// zero-argument client constructors (`<Name>Client()`).
public final class NvServiceRegistry: @unchecked Sendable {
    public static let shared = NvServiceRegistry()

    private struct State {
        var providers: [UInt32: any Sendable] = [:]
        var defaultTransport: (any NvServiceTransport)?
    }

    private let state = NvLockedState(State())

    private init() {}

    /// Registers an in-process provider for `serviceId` (zero FFI hop when resolved).
    public func registerProvider(_ provider: any Sendable, for serviceId: UInt32) {
        state.withLock { $0.providers[serviceId] = provider }
    }

    /// Unregisters the in-process provider for `serviceId`.
    public func unregisterProvider(for serviceId: UInt32) {
        state.withLock { _ = $0.providers.removeValue(forKey: serviceId) }
    }

    /// Returns the registered in-process provider for `serviceId` if it matches `T`.
    public func provider<T: Sendable>(for serviceId: UInt32, as _: T.Type = T.self) -> T? {
        state.withLock { $0.providers[serviceId] as? T }
    }

    /// Sets (or clears with `nil`) the default `NvServiceTransport` used when no in-process
    /// provider is registered for a service.
    public func setDefaultTransport(_ transport: (any NvServiceTransport)?) {
        state.withLock { $0.defaultTransport = transport }
    }

    /// Returns the currently registered default `NvServiceTransport`, if any.
    public func defaultTransport() -> (any NvServiceTransport)? {
        state.withLock { $0.defaultTransport }
    }

    /// Removes all registered providers and clears the default transport (for tests).
    public func clear() {
        state.withLock {
            $0.providers.removeAll()
            $0.defaultTransport = nil
        }
    }
}
