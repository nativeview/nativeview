#if canImport(AppKit)
import AppKit
public typealias ClipboardPreviewImage = NSImage
#elseif canImport(UIKit)
import UIKit
public typealias ClipboardPreviewImage = UIImage
#endif
import CNvAbi
import Foundation
import NativeViewClipboardApple
import NativeViewHost

/// Formats `DirectError` and Swift errors into readable status feedback.
public func formatClipboardError(_ error: Error) -> String {
    if case let DirectError.status(code) = error {
        switch code {
        case ModStatus.invalidArg.rawValue:
            return "Invalid Argument (status \(code))"
        case ModStatus.unsupported.rawValue:
            return "Unsupported (status \(code))"
        case ModStatus.permissionDenied.rawValue:
            return "Permission Denied (status \(code))"
        case ModStatus.ioError.rawValue:
            return "I/O Error (status \(code))"
        case ModStatus.codec.rawValue:
            return "Codec Error (status \(code))"
        case ModStatus.cancelled.rawValue:
            return "Cancelled (status \(code))"
        default:
            return "Direct Error (status \(code))"
        }
    }
    return error.localizedDescription
}

/// Testable SwiftUI controller driving the Apple clipboard showcase over `HybridClipboardHost`.
@MainActor
public final class ClipboardShowcaseController: ObservableObject {
    @Published public var mode: ClipboardBackendMode
    @Published public var draftPlainText: String = "Hello, Native View! 🚀"
    @Published public var draftRichPlain: String = "NativeView Rich Summary"
    @Published public var draftRichHtml: String = "<strong>NativeView</strong> <em>Rich Summary</em>"
    @Published public var draftRichRtf: String = #"{\rtf1\ansi NativeView Rich Summary}"#
    @Published public var draftFilesText: String = "/tmp/hello world.txt\n/tmp/caf\u{00E9}/notes.md"

    @Published public private(set) var hasText: Bool = false
    @Published public private(set) var formatPresence: [ClipboardFormat: Bool] = [:]
    @Published public private(set) var lastPlainText: String?
    @Published public private(set) var lastRich: RichClipboardPayload?
    @Published public private(set) var lastPngBytes: [UInt8]? {
        didSet {
            if lastPngBytes != oldValue {
                lastPngImage = lastPngBytes.flatMap { ClipboardPreviewImage(data: Data($0)) }
            }
        }
    }
    @Published public private(set) var lastPngImage: ClipboardPreviewImage?
    @Published public private(set) var lastFiles: [String]?
    @Published public private(set) var lastOperation: String = "Ready"
    @Published public private(set) var lastError: String?
    @Published public private(set) var validationErrors: [String] = []
    @Published public private(set) var operationCount: Int = 0

    #if os(iOS)
    public static let defaultDeferSystemPasteboardReads = true
    #else
    public static let defaultDeferSystemPasteboardReads = false
    #endif

    private let surface = NvSurfaceToken(surface_id: 1, reload_gen: 1)
    private let appleHost: any HybridClipboardHost
    private let memoryHost: InMemoryClipboardHost
    private let deferSystemPasteboardReads: Bool
    private var activeHost: any HybridClipboardHost

    public init(
        host: (any HybridClipboardHost)? = nil,
        mode: ClipboardBackendMode = .appleHost,
        appleHost: (any HybridClipboardHost)? = nil,
        memoryHost: InMemoryClipboardHost = InMemoryClipboardHost(),
        deferSystemPasteboardReads: Bool = ClipboardShowcaseController.defaultDeferSystemPasteboardReads
    ) {
        let resolvedApple = appleHost ?? AppleClipboardHost()
        self.appleHost = resolvedApple
        self.memoryHost = memoryHost
        self.deferSystemPasteboardReads = deferSystemPasteboardReads
        self.mode = mode
        if let host {
            self.activeHost = host
        } else {
            self.activeHost = mode == .appleHost ? resolvedApple : memoryHost
        }
        for fmt in allClipboardFormats {
            self.formatPresence[fmt] = false
        }
    }

    public func switchMode(_ newMode: ClipboardBackendMode) {
        mode = newMode
        activeHost = newMode == .appleHost ? appleHost : memoryHost
        validationErrors = []
        lastError = nil
        lastPlainText = nil
        lastRich = nil
        lastPngBytes = nil
        lastPngImage = nil
        lastFiles = nil
        hasText = false
        for fmt in allClipboardFormats {
            formatPresence[fmt] = false
        }
        lastOperation = "Switched to \(newMode.rawValue)"
        if deferSystemPasteboardReads && newMode == .appleHost {
            probeFormats()
        } else {
            refreshAll()
            if lastError == nil {
                lastOperation = "Switched to \(newMode.rawValue)"
            }
        }
    }

    public func writePlainText(_ text: String) {
        validationErrors = []
        if let err = validatePlainText(text) {
            validationErrors = [err]
        }
        do {
            try activeHost.writeText(surface: surface, text: text)
            lastError = nil
            lastOperation = "Wrote plain text (\(text.utf8.count) B)"
            operationCount += 1
            lastPlainText = text
            lastRich = nil
            lastPngBytes = nil
            lastFiles = nil
            probeFormats()
        } catch {
            lastError = formatClipboardError(error)
            lastOperation = "Write Plain Text Rejected"
        }
    }

    public func readPlainText() {
        validationErrors = []
        do {
            let text = try activeHost.readText(surface: surface)
            lastPlainText = text
            lastError = nil
            lastOperation = text == nil ? "Read plain text (empty)" : "Read plain text (\(text!.utf8.count) B)"
            operationCount += 1
            probeFormats()
        } catch {
            lastError = formatClipboardError(error)
            lastOperation = "Read Plain Text Failed"
        }
    }

    public func checkHasText() {
        validationErrors = []
        do {
            hasText = try activeHost.hasText(surface: surface)
            lastError = nil
            lastOperation = "Checked hasText: \(hasText)"
            operationCount += 1
        } catch {
            lastError = formatClipboardError(error)
            lastOperation = "Check hasText Failed"
        }
    }

    public func writeRich(_ payload: RichClipboardPayload) {
        validationErrors = validateRichPayload(payload)
        do {
            try activeHost.writeRich(surface: surface, payload: payload)
            lastError = nil
            lastOperation = "Wrote rich payload"
            operationCount += 1
            lastRich = payload
            lastPlainText = payload.plainText
            lastPngBytes = nil
            lastFiles = nil
            probeFormats()
        } catch {
            lastError = formatClipboardError(error)
            lastOperation = "Write Rich Payload Rejected"
        }
    }

    public func writeDraftRich() {
        let payload = RichClipboardPayload(
            plainText: draftRichPlain.isEmpty ? nil : draftRichPlain,
            html: draftRichHtml.isEmpty ? nil : draftRichHtml,
            rtf: draftRichRtf.isEmpty ? nil : draftRichRtf
        )
        writeRich(payload)
    }

    public func readRich() {
        validationErrors = []
        do {
            let rich = try activeHost.readRich(surface: surface)
            lastRich = rich
            lastPlainText = rich?.plainText
            lastError = nil
            lastOperation = rich == nil ? "Read rich payload (empty)" : "Read rich payload"
            operationCount += 1
            probeFormats()
        } catch {
            lastError = formatClipboardError(error)
            lastOperation = "Read Rich Payload Failed"
        }
    }

    public func writeSamplePng() {
        writePng(makeSamplePngBytes())
    }

    public func writePng(_ bytes: [UInt8]) {
        validationErrors = []
        if let err = validatePngBytes(bytes) {
            validationErrors = [err]
        }
        do {
            try activeHost.writeImagePng(surface: surface, png: bytes)
            lastError = nil
            lastOperation = "Wrote PNG (\(bytes.count) B)"
            operationCount += 1
            lastPngBytes = bytes
            lastPlainText = nil
            lastRich = nil
            lastFiles = nil
            probeFormats()
        } catch {
            lastError = formatClipboardError(error)
            lastOperation = "Write PNG Rejected"
        }
    }

    public func readPng() {
        validationErrors = []
        do {
            let png = try activeHost.readImagePng(surface: surface)
            lastPngBytes = png
            lastError = nil
            lastOperation = png == nil ? "Read PNG (empty)" : "Read PNG (\(png!.count) B)"
            operationCount += 1
            probeFormats()
        } catch {
            lastError = formatClipboardError(error)
            lastOperation = "Read PNG Failed"
        }
    }

    public func writeFiles(_ paths: [String]) {
        validationErrors = []
        if let err = validateFilePaths(paths) {
            validationErrors = [err]
        }
        do {
            try activeHost.writeFiles(surface: surface, paths: paths)
            lastError = nil
            lastOperation = "Wrote \(paths.count) file path(s)"
            operationCount += 1
            lastFiles = paths
            lastPlainText = nil
            lastRich = nil
            lastPngBytes = nil
            probeFormats()
        } catch {
            lastError = formatClipboardError(error)
            lastOperation = "Write Files Rejected"
        }
    }

    public func writeDraftFiles() {
        let parsed = draftFilesText
            .split(whereSeparator: \.isNewline)
            .map { $0.trimmingCharacters(in: .whitespaces) }
            .filter { !$0.isEmpty }
        writeFiles(parsed)
    }

    public func readFiles() {
        validationErrors = []
        do {
            let files = try activeHost.readFiles(surface: surface)
            lastFiles = files
            lastError = nil
            lastOperation = files == nil ? "Read files (empty)" : "Read \(files!.count) file path(s)"
            operationCount += 1
            probeFormats()
        } catch {
            lastError = formatClipboardError(error)
            lastOperation = "Read Files Failed"
        }
    }

    public func clearClipboard() {
        validationErrors = []
        do {
            try activeHost.clear(surface: surface)
            lastPlainText = nil
            lastRich = nil
            lastPngBytes = nil
            lastFiles = nil
            lastError = nil
            lastOperation = "Cleared clipboard"
            operationCount += 1
            probeFormats()
        } catch {
            lastError = formatClipboardError(error)
            lastOperation = "Clear Failed"
        }
    }

    public func probeFormats() {
        do {
            hasText = try activeHost.hasText(surface: surface)
            var next: [ClipboardFormat: Bool] = [:]
            for fmt in allClipboardFormats {
                next[fmt] = try activeHost.hasFormat(surface: surface, format: fmt)
            }
            formatPresence = next
        } catch {
            lastError = formatClipboardError(error)
        }
    }

    public func refreshAll() {
        validationErrors = []
        probeFormats()
        do {
            lastPlainText = try activeHost.readText(surface: surface)
            lastRich = try activeHost.readRich(surface: surface)
            lastPngBytes = try activeHost.readImagePng(surface: surface)
            lastFiles = try activeHost.readFiles(surface: surface)
            lastError = nil
            lastOperation = "Refreshed clipboard snapshot"
            operationCount += 1
        } catch {
            lastError = formatClipboardError(error)
            lastOperation = "Refresh Failed"
        }
    }

    /// Runs a contract rejection probe exercising `NvClipboardPolicy` validation and host enforcement.
    public func runInvalidPayloadProbe(_ probe: InvalidPayloadCase) {
        switch probe {
        case .embeddedNulText:
            writePlainText("hello\0world")
        case .emptyRichPayload:
            writeRich(RichClipboardPayload(plainText: nil, html: nil, rtf: nil))
        case .badPngSignature:
            writePng([0x47, 0x49, 0x46, 0x38, 0x39, 0x61, 0x00, 0x00])
        case .oversizedPng:
            // Validate against NvClipboardPolicy.clipboardMaxImagePngBytes without allocating 64 MiB twice.
            var oversized = [UInt8](repeating: 0, count: ClipboardPolicyLimits.maxImagePngBytes + 1)
            for (idx, byte) in ClipboardPolicyLimits.pngSignature.enumerated() {
                oversized[idx] = byte
            }
            writePng(oversized)
        case .emptyFileList:
            writeFiles([])
        case .nulFilePath:
            writeFiles(["/tmp/bad\0path.txt"])
        case .tooManyFiles:
            let overCap = (0...ClipboardPolicyLimits.maxFileListCount).map { "/tmp/file-\($0).txt" }
            writeFiles(overCap)
        }
    }
}
