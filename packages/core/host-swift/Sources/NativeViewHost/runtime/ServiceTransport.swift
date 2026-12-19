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

/// Optional zero-copy extension protocol implemented by native transports (such as
/// `NvRuntimeRouterTransport`) so generated clients decode replies and events directly from
/// borrowed stack scratch or `NvOwnedBuf` memory without intermediate `[UInt8]` copies or extra
/// forwarding `Task` / `AsyncStream` layers.
public protocol NvDirectDecodeTransport: NvServiceTransport {
    func invokeSyncDecoded<T>(
        serviceId: UInt32,
        methodId: UInt32,
        request: UnsafeBufferPointer<UInt8>,
        decode: (UnsafeBufferPointer<UInt8>) throws -> T
    ) throws -> T

    func invokeAsyncDecoded<T: Sendable>(
        serviceId: UInt32,
        methodId: UInt32,
        request: [UInt8],
        decode: @escaping @Sendable (UnsafeBufferPointer<UInt8>) throws -> T
    ) async throws -> T

    func invokeAsyncDecoded<T: Sendable>(
        serviceId: UInt32,
        methodId: UInt32,
        requestString: String,
        decode: @escaping @Sendable (UnsafeBufferPointer<UInt8>) throws -> T
    ) async throws -> T

    func subscribeEventsDecoded<T: Sendable>(
        serviceId: UInt32,
        eventId: UInt32,
        decode: @escaping @Sendable (UnsafeBufferPointer<UInt8>) -> T?
    ) -> AsyncThrowingStream<T, Error>
}

public extension NvServiceTransport {
    func verifySchema(serviceId: UInt32, schemaHash: UInt64, serviceName: String) throws {}

    func invokeSyncDecoded<T>(
        serviceId: UInt32,
        methodId: UInt32,
        request: UnsafeBufferPointer<UInt8>,
        decode: (UnsafeBufferPointer<UInt8>) throws -> T
    ) throws -> T {
        if let direct = self as? any NvDirectDecodeTransport {
            return try direct.invokeSyncDecoded(serviceId: serviceId, methodId: methodId, request: request, decode: decode)
        }
        let reqArr = request.isEmpty ? [] : Array(request)
        let reply = try invokeSync(serviceId: serviceId, methodId: methodId, request: reqArr)
        return try reply.withUnsafeBufferPointer { buf in try decode(buf) }
    }

    func invokeAsyncDecoded<T: Sendable>(
        serviceId: UInt32,
        methodId: UInt32,
        request: [UInt8],
        decode: @escaping @Sendable (UnsafeBufferPointer<UInt8>) throws -> T
    ) async throws -> T {
        if let direct = self as? any NvDirectDecodeTransport {
            return try await direct.invokeAsyncDecoded(serviceId: serviceId, methodId: methodId, request: request, decode: decode)
        }
        let reply = try await invokeAsync(serviceId: serviceId, methodId: methodId, request: request)
        return try reply.withUnsafeBufferPointer { buf in try decode(buf) }
    }

    func invokeAsyncDecoded<T: Sendable>(
        serviceId: UInt32,
        methodId: UInt32,
        requestString: String,
        decode: @escaping @Sendable (UnsafeBufferPointer<UInt8>) throws -> T
    ) async throws -> T {
        if let direct = self as? any NvDirectDecodeTransport {
            return try await direct.invokeAsyncDecoded(serviceId: serviceId, methodId: methodId, requestString: requestString, decode: decode)
        }
        let reply = try await invokeAsync(serviceId: serviceId, methodId: methodId, request: Array(requestString.utf8))
        return try reply.withUnsafeBufferPointer { buf in try decode(buf) }
    }

    func subscribeEventsDecoded<T: Sendable>(
        serviceId: UInt32,
        eventId: UInt32,
        decode: @escaping @Sendable (UnsafeBufferPointer<UInt8>) -> T?
    ) -> AsyncThrowingStream<T, Error> {
        if let direct = self as? any NvDirectDecodeTransport {
            return direct.subscribeEventsDecoded(serviceId: serviceId, eventId: eventId, decode: decode)
        }
        let raw = events(serviceId: serviceId)
        return AsyncThrowingStream { cont in
            let task = Task {
                for await item in raw where item.eventId == eventId {
                    if let val = item.payload.withUnsafeBufferPointer({ buf in decode(buf) }) {
                        cont.yield(val)
                    }
                }
                cont.finish()
            }
            cont.onTermination = { _ in task.cancel() }
        }
    }
}
