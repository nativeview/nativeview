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
public final class InMemoryClipboardHost: NvInlineClipboardHost, @unchecked Sendable {
    public let cancelTombstones = NvLockedState(NvCancelTombstones())
    private let lock = NSLock()
    private var payload: RichClipboardPayload?
    private var pngBytes: [UInt8]?
    private var filePaths: [String]?

    public init(initialText: String? = nil) {
        if let initialText {
            self.payload = RichClipboardPayload(plainText: initialText, html: nil, rtf: nil)
        }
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
}
