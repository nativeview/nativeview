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
