import CNveAbi
import Foundation
import NveClipboardAppleCore
import NveHost

private final class AppleReadBox {
    var text: String?
}

private func appleClipboardReadCallback(
    ctx: UnsafeMutableRawPointer?,
    ptr: UnsafePointer<UInt8>?,
    len: Int
) {
    guard let ctx else { return }
    let box = Unmanaged<AppleReadBox>.fromOpaque(ctx).takeUnretainedValue()
    if len == 0 || ptr == nil {
        box.text = ""
    } else {
        box.text = String(decoding: UnsafeBufferPointer(start: ptr!, count: len), as: UTF8.self)
    }
}

/// Apple (macOS `NSPasteboard` / iOS & visionOS `UIPasteboard`) Swift 6 Direct-FFI Clipboard leaf,
/// delegating all pasteboard operations to the canonical `NveClipboardAppleCore` C/ObjC core.
public final class AppleClipboardHost: HybridClipboardHost, @unchecked Sendable {
    private static let maxCancelTombstones = 256
    private let pasteboardNameUtf8: [UInt8]?
    private let cancelLock = NSLock()
    private var cancelled: Set<UInt64> = []
    private var cancelOrder: [UInt64] = []

    /// Creates a clipboard host targeting the system general pasteboard, or a named pasteboard
    /// (for isolated tests) when `pasteboardName` is non-nil.
    public init(pasteboardName: String? = nil) {
        self.pasteboardNameUtf8 = pasteboardName.map { Array($0.utf8) }
    }

    deinit {
        if let name = pasteboardNameUtf8, !name.isEmpty {
            name.withUnsafeBufferPointer { buf in
                nve_clip_apple_release_named(buf.baseAddress, buf.count)
            }
        }
    }

    private func withPasteboardName<R>(_ body: (UnsafePointer<UInt8>?, Int) -> R) -> R {
        guard let name = pasteboardNameUtf8, !name.isEmpty else {
            return body(nil, 0)
        }
        return name.withUnsafeBufferPointer { buf in
            body(buf.baseAddress, buf.count)
        }
    }

    private func consumeCancelled(_ requestId: UInt64) -> Bool {
        cancelLock.lock()
        let dropped = cancelled.remove(requestId) != nil
        cancelLock.unlock()
        return dropped
    }

    public func readText(surface: NveSurfaceToken) throws -> String? {
        _ = surface
        let box = AppleReadBox()
        let ctx = Unmanaged.passUnretained(box).toOpaque()
        let rc = withPasteboardName { ptr, len in
            nve_clip_apple_read_text(ptr, len, appleClipboardReadCallback, ctx)
        }
        if rc == NVE_CLIP_APPLE_OK_NONE {
            return nil
        }
        if rc != NVE_CLIP_APPLE_OK {
            throw DirectError.status(rc)
        }
        return box.text
    }

    public func writeText(surface: NveSurfaceToken, text: String) throws {
        _ = surface
        var copy = text
        let rc: Int32 = copy.withUTF8 { textBuf in
            withPasteboardName { namePtr, nameLen in
                nve_clip_apple_write_text(
                    namePtr,
                    nameLen,
                    textBuf.isEmpty ? nil : textBuf.baseAddress,
                    textBuf.count
                )
            }
        }
        if rc != NVE_CLIP_APPLE_OK {
            throw DirectError.status(rc)
        }
    }

    public func hasText(surface: NveSurfaceToken) throws -> Bool {
        _ = surface
        var has: UInt8 = 0
        let rc = withPasteboardName { namePtr, nameLen in
            nve_clip_apple_has_text(namePtr, nameLen, &has)
        }
        if rc != NVE_CLIP_APPLE_OK {
            throw DirectError.status(rc)
        }
        return has != 0
    }

    public func clear(surface: NveSurfaceToken) throws {
        _ = surface
        let rc = withPasteboardName { namePtr, nameLen in
            nve_clip_apple_clear(namePtr, nameLen)
        }
        if rc != NVE_CLIP_APPLE_OK {
            throw DirectError.status(rc)
        }
    }

    public func readTextAsync(
        surface: NveSurfaceToken,
        requestId: UInt64,
        completion: @escaping @Sendable (Result<String?, DirectError>) -> Void
    ) {
        if consumeCancelled(requestId) { return }
        do {
            completion(.success(try readText(surface: surface)))
        } catch let err as DirectError {
            completion(.failure(err))
        } catch {
            completion(.failure(.status(ModStatus.internalError.rawValue)))
        }
    }

    public func writeTextAsync(
        surface: NveSurfaceToken,
        requestId: UInt64,
        text: String,
        completion: @escaping @Sendable (Result<Void, DirectError>) -> Void
    ) {
        if consumeCancelled(requestId) { return }
        do {
            try writeText(surface: surface, text: text)
            completion(.success(()))
        } catch let err as DirectError {
            completion(.failure(err))
        } catch {
            completion(.failure(.status(ModStatus.internalError.rawValue)))
        }
    }

    public func cancel(surface: NveSurfaceToken, requestId: UInt64) {
        _ = surface
        cancelLock.lock()
        if cancelled.insert(requestId).inserted {
            cancelOrder.append(requestId)
            while cancelOrder.count > Self.maxCancelTombstones {
                let oldest = cancelOrder.removeFirst()
                cancelled.remove(oldest)
            }
        }
        cancelLock.unlock()
    }
}
