import CNvAbi
import Foundation
import NativeViewClipboardApple
import NativeViewHost

/// Active host backend selected in the macOS showcase.
public enum ClipboardBackendMode: String, CaseIterable, Identifiable, Sendable {
    case appleHost = "Apple Pasteboard"
    case inMemory = "In-Memory Driver"

    public var id: String { rawValue }
}

/// Selectable UTF-8 plain-text preset.
public struct TextPreset: Identifiable, Sendable {
    public let id: String
    public let label: String
    public let text: String

    public static let all: [TextPreset] = [
        TextPreset(id: "preset-hello", label: "Hello UTF-8", text: "Hello, Native View! 🚀"),
        TextPreset(
            id: "preset-multiline",
            label: "Multiline Note",
            text: "Line 1: Direct-FFI\nLine 2: Clipboard Showcase"
        ),
        TextPreset(id: "preset-unicode", label: "Unicode / CJK", text: "Café naïve résumé — 日本語"),
    ]
}

/// Selectable multi-format rich clipboard preset.
public struct RichPreset: Identifiable, Sendable {
    public let id: String
    public let label: String
    public let payload: RichClipboardPayload

    public static let all: [RichPreset] = [
        RichPreset(
            id: "preset-rich-html",
            label: "HTML + Plain",
            payload: RichClipboardPayload(
                plainText: "NativeView Rich Summary",
                html: "<strong>NativeView</strong> <em>Rich Summary</em>",
                rtf: nil
            )
        ),
        RichPreset(
            id: "preset-rich-full",
            label: "HTML + RTF + Plain",
            payload: RichClipboardPayload(
                plainText: "Release Notes v0.1",
                html: "<h2>Release Notes v0.1</h2><p>Direct-FFI Clipboard</p>",
                rtf: #"{\rtf1\ansi Release Notes v0.1}"#
            )
        ),
    ]
}

/// Selectable file-list preset.
public struct FileListPreset: Identifiable, Sendable {
    public let id: String
    public let label: String
    public let paths: [String]

    public static let all: [FileListPreset] = [
        FileListPreset(
            id: "preset-files-docs",
            label: "Docs & Spaces",
            paths: ["/tmp/hello world.txt", "/tmp/caf\u{00E9}/notes.md"]
        ),
        FileListPreset(
            id: "preset-files-single",
            label: "Single File",
            paths: ["/tmp/nativeview-export.png"]
        ),
    ]
}

/// Deterministic in-memory `HybridClipboardHost` enforcing `NvClipboardPolicy` so `swift test`
/// and offline demos exercise all clipboard operations without mutating `NSPasteboard.general`.
public final class InMemoryClipboardHost: HybridClipboardHost, @unchecked Sendable {
    private static let maxCancelTombstones = 256
    private let lock = NSLock()
    private var payload: RichClipboardPayload?
    private var pngBytes: [UInt8]?
    private var filePaths: [String]?
    private var cancelled: Set<UInt64> = []
    private var cancelOrder: [UInt64] = []

    public init(initialText: String? = nil) {
        if let initialText {
            self.payload = RichClipboardPayload(plainText: initialText, html: nil, rtf: nil)
        }
    }

    private func consumeCancelled(_ requestId: UInt64) -> Bool {
        lock.withLock { cancelled.remove(requestId) != nil }
    }

    public func readText(surface: NvSurfaceToken) throws -> String? {
        _ = surface
        return lock.withLock { payload?.plainText }
    }

    public func writeText(surface: NvSurfaceToken, text: String) throws {
        _ = surface
        if validatePlainText(text) != nil {
            throw DirectError.status(ModStatus.invalidArg.rawValue)
        }
        lock.withLock {
            payload = RichClipboardPayload(plainText: text, html: nil, rtf: nil)
            pngBytes = nil
            filePaths = nil
        }
    }

    public func hasText(surface: NvSurfaceToken) throws -> Bool {
        try hasFormat(surface: surface, format: .plainText)
    }

    public func clear(surface: NvSurfaceToken) throws {
        _ = surface
        lock.withLock {
            payload = nil
            pngBytes = nil
            filePaths = nil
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

    public func readRich(surface: NvSurfaceToken) throws -> RichClipboardPayload? {
        _ = surface
        return lock.withLock { payload }
    }

    public func writeRich(surface: NvSurfaceToken, payload newPayload: RichClipboardPayload) throws {
        _ = surface
        if !validateRichPayload(newPayload).isEmpty {
            throw DirectError.status(ModStatus.invalidArg.rawValue)
        }
        lock.withLock {
            payload = newPayload
            pngBytes = nil
            filePaths = nil
        }
    }

    public func hasFormat(surface: NvSurfaceToken, format: ClipboardFormat) throws -> Bool {
        _ = surface
        return lock.withLock {
            switch format {
            case .plainText:
                return payload?.plainText.map { !$0.isEmpty } ?? false
            case .html:
                return payload?.html.map { !$0.isEmpty } ?? false
            case .rtf:
                return payload?.rtf.map { !$0.isEmpty } ?? false
            case .imagePng:
                return pngBytes.map { $0.count >= ClipboardPolicyLimits.pngSignature.count } ?? false
            case .fileList:
                return filePaths.map { !$0.isEmpty } ?? false
            }
        }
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
        return lock.withLock { pngBytes }
    }

    public func writeImagePng(surface: NvSurfaceToken, png: [UInt8]) throws {
        _ = surface
        if validatePngBytes(png) != nil {
            throw DirectError.status(ModStatus.invalidArg.rawValue)
        }
        lock.withLock {
            payload = nil
            filePaths = nil
            pngBytes = png
        }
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
        return lock.withLock { filePaths }
    }

    public func writeFiles(surface: NvSurfaceToken, paths: [String]) throws {
        _ = surface
        if validateFilePaths(paths) != nil {
            throw DirectError.status(ModStatus.invalidArg.rawValue)
        }
        lock.withLock {
            payload = nil
            pngBytes = nil
            filePaths = paths
        }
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
        guard requestId != 0 else { return }
        lock.withLock {
            if cancelled.insert(requestId).inserted {
                cancelOrder.append(requestId)
                if cancelOrder.count > Self.maxCancelTombstones {
                    let evicted = cancelOrder.removeFirst()
                    cancelled.remove(evicted)
                }
            }
        }
    }
}
