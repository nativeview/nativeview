import CNvAbi
import Foundation
import NativeViewClipboardAppleCore
import NativeViewHost

private final class AppleReadBox {
    var text: String?
}

private final class AppleBytesBox {
    var bytes: [UInt8]?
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

private func appleClipboardBytesCallback(
    ctx: UnsafeMutableRawPointer?,
    ptr: UnsafePointer<UInt8>?,
    len: Int
) {
    guard let ctx else { return }
    let box = Unmanaged<AppleBytesBox>.fromOpaque(ctx).takeUnretainedValue()
    if len == 0 || ptr == nil {
        box.bytes = []
    } else {
        box.bytes = Array(UnsafeBufferPointer(start: ptr!, count: len))
    }
}

/// Single-source clipboard payload validation backed directly by generated `NvClipboardPolicy`.
public enum ClipboardValidation {
    /// Standard 8-byte PNG file signature (`NvClipboardPolicy.clipboardPngSignature`).
    public static let pngSignature: [UInt8] = NvClipboardPolicy.clipboardPngSignature.map(UInt8.init)
    /// Maximum PNG image payload size in bytes (`NvClipboardPolicy.clipboardMaxImagePngBytes`).
    public static let maxImagePngBytes: Int = NvClipboardPolicy.clipboardMaxImagePngBytes
    /// Maximum number of file entries per write (`NvClipboardPolicy.clipboardMaxFileListCount`).
    public static let maxFileListCount: Int = NvClipboardPolicy.clipboardMaxFileListCount

    /// Validates plain-text clipboard input (rejects embedded NUL bytes).
    public static func validatePlainText(_ text: String) -> String? {
        if text.utf8.contains(0) {
            return "Plain text must not contain embedded NUL bytes."
        }
        return nil
    }

    /// Validates a multi-format `RichClipboardPayload`.
    public static func validateRichPayload(_ payload: RichClipboardPayload) -> [String] {
        var errors: [String] = []
        if payload.plainText == nil && payload.html == nil && payload.rtf == nil {
            errors.append("Rich clipboard payload must contain at least one representation (Plain, HTML, or RTF).")
            return errors
        }
        if let plain = payload.plainText, plain.utf8.contains(0) {
            errors.append("Rich plain text must not contain embedded NUL bytes.")
        }
        if let html = payload.html, html.utf8.contains(0) {
            errors.append("Rich HTML must not contain embedded NUL bytes.")
        }
        if let rtf = payload.rtf, rtf.utf8.contains(0) {
            errors.append("Rich RTF must not contain embedded NUL bytes.")
        }
        return errors
    }

    /// Validates PNG image bytes against `NvClipboardPolicy.clipboardPngSignature` and
    /// `NvClipboardPolicy.clipboardMaxImagePngBytes`.
    public static func validatePngBytes(_ png: [UInt8]) -> String? {
        let sig = NvClipboardPolicy.clipboardPngSignature
        if png.count < sig.count {
            return "PNG payload must be at least \(sig.count) bytes (got \(png.count))."
        }
        if png.count > NvClipboardPolicy.clipboardMaxImagePngBytes {
            return "PNG payload exceeds \(NvClipboardPolicy.clipboardMaxImagePngBytes) bytes (got \(png.count))."
        }
        for i in 0..<sig.count where Int(png[i]) != sig[i] {
            return "PNG payload does not start with the 8-byte PNG signature."
        }
        return nil
    }

    /// Validates a clipboard file list against `NvClipboardPolicy.clipboardMaxFileListCount`,
    /// emptiness, NUL bytes, and local `file://` URI rules.
    public static func validateFilePaths(_ paths: [String]) -> String? {
        let maxCount = NvClipboardPolicy.clipboardMaxFileListCount
        if paths.isEmpty {
            return "File list must contain at least 1 entry."
        }
        if paths.count > maxCount {
            return "File list exceeds maximum of \(maxCount) entries (got \(paths.count))."
        }
        for (idx, path) in paths.enumerated() {
            if path.isEmpty {
                return "File path #\(idx + 1) must not be empty."
            }
            if path.utf8.contains(0) {
                return "File path #\(idx + 1) must not contain embedded NUL bytes."
            }
            if path.lowercased().hasPrefix("file://") {
                guard let url = URL(string: path), url.isFileURL else {
                    return "File URI #\(idx + 1) is malformed."
                }
                if let host = url.host, !host.isEmpty, host.lowercased() != "localhost" {
                    return "File URI #\(idx + 1) must reference the local host."
                }
                if path.lowercased().contains("%00") {
                    return "File URI #\(idx + 1) must not contain percent-encoded NUL bytes."
                }
            }
        }
        return nil
    }
}

/// Apple (macOS `NSPasteboard` / iOS & visionOS `UIPasteboard`) Swift 6 Direct-FFI Clipboard leaf,
/// delegating all pasteboard operations to the canonical `NativeViewClipboardAppleCore` C/ObjC core.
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
                nv_clip_apple_release_named(buf.baseAddress, buf.count)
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

    public func readText(surface: NvSurfaceToken) throws -> String? {
        _ = surface
        let box = AppleReadBox()
        let ctx = Unmanaged.passUnretained(box).toOpaque()
        let rc = withPasteboardName { ptr, len in
            nv_clip_apple_read_text(ptr, len, appleClipboardReadCallback, ctx)
        }
        if rc == NV_CLIP_APPLE_OK_NONE {
            return nil
        }
        if rc != NV_CLIP_APPLE_OK {
            throw DirectError.status(rc)
        }
        return box.text
    }

    public func writeText(surface: NvSurfaceToken, text: String) throws {
        _ = surface
        var copy = text
        let rc: Int32 = copy.withUTF8 { textBuf in
            withPasteboardName { namePtr, nameLen in
                nv_clip_apple_write_text(
                    namePtr,
                    nameLen,
                    textBuf.isEmpty ? nil : textBuf.baseAddress,
                    textBuf.count
                )
            }
        }
        if rc != NV_CLIP_APPLE_OK {
            throw DirectError.status(rc)
        }
    }

    public func hasText(surface: NvSurfaceToken) throws -> Bool {
        _ = surface
        var has: UInt8 = 0
        let rc = withPasteboardName { namePtr, nameLen in
            nv_clip_apple_has_text(namePtr, nameLen, &has)
        }
        if rc != NV_CLIP_APPLE_OK {
            throw DirectError.status(rc)
        }
        return has != 0
    }

    public func clear(surface: NvSurfaceToken) throws {
        _ = surface
        let rc = withPasteboardName { namePtr, nameLen in
            nv_clip_apple_clear(namePtr, nameLen)
        }
        if rc != NV_CLIP_APPLE_OK {
            throw DirectError.status(rc)
        }
    }

    public func readTextAsync(
        surface: NvSurfaceToken,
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
        surface: NvSurfaceToken,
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

    private func readFormat(_ format: ClipboardFormat) throws -> String? {
        let box = AppleReadBox()
        let ctx = Unmanaged.passUnretained(box).toOpaque()
        let rc = withPasteboardName { ptr, len in
            nv_clip_apple_read_format(ptr, len, format.rawValue, appleClipboardReadCallback, ctx)
        }
        if rc == NV_CLIP_APPLE_OK_NONE {
            return nil
        }
        if rc != NV_CLIP_APPLE_OK {
            throw DirectError.status(rc)
        }
        return box.text
    }

    public func readRich(surface: NvSurfaceToken) throws -> RichClipboardPayload? {
        _ = surface
        let plain = try readFormat(.plainText)
        let html = try readFormat(.html)
        let rtf = try readFormat(.rtf)
        if plain == nil && html == nil && rtf == nil {
            return nil
        }
        return RichClipboardPayload(plainText: plain, html: html, rtf: rtf)
    }

    public func writeRich(surface: NvSurfaceToken, payload: RichClipboardPayload) throws {
        _ = surface
        let plainBytes = payload.plainText.map { Array($0.utf8) }
        let htmlBytes = payload.html.map { Array($0.utf8) }
        let rtfBytes = payload.rtf.map { Array($0.utf8) }
        let rc: Int32 = withPasteboardName { namePtr, nameLen in
            func withOptBytes<R>(_ bytes: [UInt8]?, _ body: (UnsafePointer<UInt8>?, Int, UInt8) -> R) -> R {
                guard let bytes else { return body(nil, 0, 0) }
                if bytes.isEmpty { return body(nil, 0, 1) }
                return bytes.withUnsafeBufferPointer { buf in
                    body(buf.baseAddress, buf.count, 1)
                }
            }
            return withOptBytes(plainBytes) { pp, pl, hp in
                withOptBytes(htmlBytes) { hpPtr, hl, hh in
                    withOptBytes(rtfBytes) { rp, rl, hr in
                        nv_clip_apple_write_rich(namePtr, nameLen, pp, pl, hp, hpPtr, hl, hh, rp, rl, hr)
                    }
                }
            }
        }
        if rc != NV_CLIP_APPLE_OK {
            throw DirectError.status(rc)
        }
    }

    public func hasFormat(surface: NvSurfaceToken, format: ClipboardFormat) throws -> Bool {
        _ = surface
        var has: UInt8 = 0
        let rc = withPasteboardName { namePtr, nameLen in
            nv_clip_apple_has_format(namePtr, nameLen, format.rawValue, &has)
        }
        if rc != NV_CLIP_APPLE_OK {
            throw DirectError.status(rc)
        }
        return has != 0
    }

    public func readRichAsync(
        surface: NvSurfaceToken,
        requestId: UInt64,
        completion: @escaping @Sendable (Result<RichClipboardPayload?, DirectError>) -> Void
    ) {
        if consumeCancelled(requestId) { return }
        do {
            completion(.success(try readRich(surface: surface)))
        } catch let err as DirectError {
            completion(.failure(err))
        } catch {
            completion(.failure(.status(ModStatus.internalError.rawValue)))
        }
    }

    public func writeRichAsync(
        surface: NvSurfaceToken,
        requestId: UInt64,
        payload: RichClipboardPayload,
        completion: @escaping @Sendable (Result<Void, DirectError>) -> Void
    ) {
        if consumeCancelled(requestId) { return }
        do {
            try writeRich(surface: surface, payload: payload)
            completion(.success(()))
        } catch let err as DirectError {
            completion(.failure(err))
        } catch {
            completion(.failure(.status(ModStatus.internalError.rawValue)))
        }
    }

    public func readImagePng(surface: NvSurfaceToken) throws -> [UInt8]? {
        _ = surface
        let box = AppleBytesBox()
        let ctx = Unmanaged.passUnretained(box).toOpaque()
        let rc = withPasteboardName { ptr, len in
            nv_clip_apple_read_image_png(ptr, len, appleClipboardBytesCallback, ctx)
        }
        if rc == NV_CLIP_APPLE_OK_NONE { return nil }
        if rc != NV_CLIP_APPLE_OK { throw DirectError.status(rc) }
        return box.bytes
    }

    public func writeImagePng(surface: NvSurfaceToken, png: [UInt8]) throws {
        _ = surface
        guard ClipboardValidation.validatePngBytes(png) == nil else {
            throw DirectError.status(ModStatus.invalidArg.rawValue)
        }
        let rc: Int32 = png.withUnsafeBufferPointer { buf in
            withPasteboardName { namePtr, nameLen in
                nv_clip_apple_write_image_png(
                    namePtr, nameLen, buf.isEmpty ? nil : buf.baseAddress, buf.count
                )
            }
        }
        if rc != NV_CLIP_APPLE_OK { throw DirectError.status(rc) }
    }

    public func readImagePngAsync(
        surface: NvSurfaceToken,
        requestId: UInt64,
        completion: @escaping @Sendable (Result<[UInt8]?, DirectError>) -> Void
    ) {
        if consumeCancelled(requestId) { return }
        do {
            completion(.success(try readImagePng(surface: surface)))
        } catch let err as DirectError {
            completion(.failure(err))
        } catch {
            completion(.failure(.status(ModStatus.internalError.rawValue)))
        }
    }

    public func writeImagePngAsync(
        surface: NvSurfaceToken,
        requestId: UInt64,
        png: [UInt8],
        completion: @escaping @Sendable (Result<Void, DirectError>) -> Void
    ) {
        if consumeCancelled(requestId) { return }
        do {
            try writeImagePng(surface: surface, png: png)
            completion(.success(()))
        } catch let err as DirectError {
            completion(.failure(err))
        } catch {
            completion(.failure(.status(ModStatus.internalError.rawValue)))
        }
    }

    public func readFiles(surface: NvSurfaceToken) throws -> [String]? {
        _ = surface
        let box = AppleBytesBox()
        let ctx = Unmanaged.passUnretained(box).toOpaque()
        let rc = withPasteboardName { ptr, len in
            nv_clip_apple_read_files(ptr, len, appleClipboardBytesCallback, ctx)
        }
        if rc == NV_CLIP_APPLE_OK_NONE { return nil }
        if rc != NV_CLIP_APPLE_OK { throw DirectError.status(rc) }
        guard let raw = box.bytes else { return nil }
        var out: [String] = []
        var start = 0
        for i in 0..<raw.count where raw[i] == 0 {
            if i > start {
                let slice = Array(raw[start..<i])
                guard Utf8.isValid(slice) else {
                    throw DirectError.status(ModStatus.codec.rawValue)
                }
                out.append(String(decoding: slice, as: UTF8.self))
            }
            start = i + 1
        }
        if start < raw.count {
            let slice = Array(raw[start..<raw.count])
            guard Utf8.isValid(slice) else {
                throw DirectError.status(ModStatus.codec.rawValue)
            }
            out.append(String(decoding: slice, as: UTF8.self))
        }
        return out.isEmpty ? nil : out
    }

    public func writeFiles(surface: NvSurfaceToken, paths: [String]) throws {
        _ = surface
        guard !paths.isEmpty && paths.count <= NvClipboardPolicy.clipboardMaxFileListCount else {
            throw DirectError.status(ModStatus.invalidArg.rawValue)
        }
        var nulBuf: [UInt8] = []
        for p in paths {
            guard !p.isEmpty && !p.utf8.contains(0) else {
                throw DirectError.status(ModStatus.invalidArg.rawValue)
            }
            nulBuf.append(contentsOf: p.utf8)
            nulBuf.append(0)
        }
        let rc: Int32 = nulBuf.withUnsafeBufferPointer { buf in
            withPasteboardName { namePtr, nameLen in
                nv_clip_apple_write_files(namePtr, nameLen, buf.baseAddress, buf.count)
            }
        }
        if rc != NV_CLIP_APPLE_OK { throw DirectError.status(rc) }
    }

    public func readFilesAsync(
        surface: NvSurfaceToken,
        requestId: UInt64,
        completion: @escaping @Sendable (Result<[String]?, DirectError>) -> Void
    ) {
        if consumeCancelled(requestId) { return }
        do {
            completion(.success(try readFiles(surface: surface)))
        } catch let err as DirectError {
            completion(.failure(err))
        } catch {
            completion(.failure(.status(ModStatus.internalError.rawValue)))
        }
    }

    public func writeFilesAsync(
        surface: NvSurfaceToken,
        requestId: UInt64,
        paths: [String],
        completion: @escaping @Sendable (Result<Void, DirectError>) -> Void
    ) {
        if consumeCancelled(requestId) { return }
        do {
            try writeFiles(surface: surface, paths: paths)
            completion(.success(()))
        } catch let err as DirectError {
            completion(.failure(err))
        } catch {
            completion(.failure(.status(ModStatus.internalError.rawValue)))
        }
    }

    public func cancel(surface: NvSurfaceToken, requestId: UInt64) {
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
