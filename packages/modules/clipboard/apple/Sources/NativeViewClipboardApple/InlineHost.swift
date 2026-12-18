import CNvAbi
import NativeViewHost

/// A `HybridClipboardHost` whose synchronous pasteboard operations are fast enough to answer the
/// async entry points inline: each async call completes with its synchronous counterpart unless a
/// cancel for that request arrived first (a bounded tombstone), so every clipboard host shares
/// one cancellation and error-mapping policy.
public protocol NvInlineClipboardHost: HybridClipboardHost {
    /// Cancels that raced ahead of their request.
    var cancelTombstones: NvLockedState<NvCancelTombstones> { get }
}

extension NvInlineClipboardHost {
    private func completeInline<T>(
        _ requestId: UInt64,
        _ completion: @Sendable (Result<T, DirectError>) -> Void,
        _ body: () throws -> T
    ) {
        if cancelTombstones.withLock({ $0.consume(requestId) }) { return }
        completion(Result(directCatching: body))
    }

    public func cancel(surface: NvSurfaceToken, requestId: UInt64) {
        _ = surface
        guard requestId != 0 else { return }
        cancelTombstones.withLock { $0.insert(requestId) }
    }

    public func readTextAsync(
        surface: NvSurfaceToken,
        requestId: UInt64,
        completion: @escaping @Sendable (Result<String?, DirectError>) -> Void
    ) {
        completeInline(requestId, completion) { try readText(surface: surface) }
    }

    public func writeTextAsync(
        surface: NvSurfaceToken,
        requestId: UInt64,
        text: String,
        completion: @escaping @Sendable (Result<Void, DirectError>) -> Void
    ) {
        completeInline(requestId, completion) { try writeText(surface: surface, text: text) }
    }

    public func readRichAsync(
        surface: NvSurfaceToken,
        requestId: UInt64,
        completion: @escaping @Sendable (Result<RichClipboardPayload?, DirectError>) -> Void
    ) {
        completeInline(requestId, completion) { try readRich(surface: surface) }
    }

    public func writeRichAsync(
        surface: NvSurfaceToken,
        requestId: UInt64,
        payload: RichClipboardPayload,
        completion: @escaping @Sendable (Result<Void, DirectError>) -> Void
    ) {
        completeInline(requestId, completion) { try writeRich(surface: surface, payload: payload) }
    }

    public func readImagePngAsync(
        surface: NvSurfaceToken,
        requestId: UInt64,
        completion: @escaping @Sendable (Result<[UInt8]?, DirectError>) -> Void
    ) {
        completeInline(requestId, completion) { try readImagePng(surface: surface) }
    }

    public func writeImagePngAsync(
        surface: NvSurfaceToken,
        requestId: UInt64,
        png: [UInt8],
        completion: @escaping @Sendable (Result<Void, DirectError>) -> Void
    ) {
        completeInline(requestId, completion) { try writeImagePng(surface: surface, png: png) }
    }

    public func readFilesAsync(
        surface: NvSurfaceToken,
        requestId: UInt64,
        completion: @escaping @Sendable (Result<[String]?, DirectError>) -> Void
    ) {
        completeInline(requestId, completion) { try readFiles(surface: surface) }
    }

    public func writeFilesAsync(
        surface: NvSurfaceToken,
        requestId: UInt64,
        paths: [String],
        completion: @escaping @Sendable (Result<Void, DirectError>) -> Void
    ) {
        completeInline(requestId, completion) { try writeFiles(surface: surface, paths: paths) }
    }
}
