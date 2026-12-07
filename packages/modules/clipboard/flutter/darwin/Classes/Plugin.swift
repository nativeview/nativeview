import Foundation

#if os(iOS)
import Flutter
import UIKit
#elseif os(macOS)
import AppKit
import FlutterMacOS
#endif

private enum ClipboardModStatus {
    static let unsupported = -2
    static let permissionDenied = -3
    static let invalidArg = -4
    static let ioError = -7
    static let internalError = -8
    static let nullHandle = -10
    static let codec = -11
}

/// Native Darwin (iOS & macOS) Flutter plugin implementing `io.github.nativeview.clipboard/flutter`
/// over `NSPasteboard` (macOS) and `UIPasteboard` (iOS) for UTF-8 plain text, HTML, RTF, PNG
/// images, file lists, format presence queries, and clearing.
@objc(NvClipboardFlutterPlugin)
public final class NvClipboardFlutterPlugin: NSObject, FlutterPlugin {
    public static let channelName = "io.github.nativeview.clipboard/flutter"

    private weak var channel: FlutterMethodChannel?
    private var detached = false

    #if os(macOS)
    private let pasteboard: NSPasteboard

    public override convenience init() {
        self.init(channel: nil, pasteboard: .general)
    }

    public init(channel: FlutterMethodChannel?, pasteboard: NSPasteboard = .general) {
        self.channel = channel
        self.pasteboard = pasteboard
        super.init()
    }
    #elseif os(iOS)
    private let pasteboard: UIPasteboard

    public override convenience init() {
        self.init(channel: nil, pasteboard: .general)
    }

    public init(channel: FlutterMethodChannel?, pasteboard: UIPasteboard = .general) {
        self.channel = channel
        self.pasteboard = pasteboard
        super.init()
    }
    #endif

    deinit {
        let currentChannel = channel
        if Thread.isMainThread {
            detached = true
            currentChannel?.setMethodCallHandler(nil)
        } else if let currentChannel {
            DispatchQueue.main.async {
                currentChannel.setMethodCallHandler(nil)
            }
        }
    }

    public static func register(with registrar: FlutterPluginRegistrar) {
        #if os(iOS)
        let messenger = registrar.messenger()
        #elseif os(macOS)
        let messenger = registrar.messenger
        #endif
        let channel = FlutterMethodChannel(name: channelName, binaryMessenger: messenger)
        let instance = NvClipboardFlutterPlugin(channel: channel)
        registrar.addMethodCallDelegate(instance, channel: channel)
        registrar.publish(instance)
    }

    #if os(iOS)
    public func detachFromEngine(for registrar: FlutterPluginRegistrar) {
        runOnMain { self.detachOnMain() }
    }
    #endif

    public func detach() {
        runOnMain { self.detachOnMain() }
    }

    private func detachOnMain() {
        detached = true
        channel?.setMethodCallHandler(nil)
        channel = nil
    }

    public func handle(_ call: FlutterMethodCall, result: @escaping FlutterResult) {
        runOnMain {
            self.handleOnMain(call, result: result)
        }
    }

    private func handleOnMain(_ call: FlutterMethodCall, result: @escaping FlutterResult) {
        if detached {
            result(Self.makeError(ClipboardModStatus.nullHandle, "Clipboard plugin detached"))
            return
        }
        let args = call.arguments as? [String: Any] ?? [:]
        switch call.method {
        case "readText":
            result(readText())
        case "writeText":
            handleWriteText(args, result: result)
        case "hasText":
            result(hasText())
        case "clear":
            clearPasteboard()
            result(nil)
        case "readRich":
            result(readRich())
        case "writeRich":
            handleWriteRich(args, result: result)
        case "readImagePng":
            handleReadImagePng(result: result)
        case "writeImagePng":
            handleWriteImagePng(args, result: result)
        case "readFiles":
            handleReadFiles(result: result)
        case "writeFiles":
            handleWriteFiles(args, result: result)
        case "hasFormat":
            handleHasFormat(args, result: result)
        default:
            result(FlutterMethodNotImplemented)
        }
    }

    // MARK: - Plain Text

    private func readText() -> String? {
        #if os(macOS)
        return pasteboard.string(forType: .string)
        #elseif os(iOS)
        guard pasteboard.hasStrings else { return nil }
        return pasteboard.string
        #endif
    }

    private func handleWriteText(_ args: [String: Any], result: @escaping FlutterResult) {
        guard let text = args["text"] as? String else {
            result(Self.makeError(ClipboardModStatus.invalidArg, "writeText requires string argument 'text'"))
            return
        }
        guard Self.isValidText(text) else {
            result(Self.makeError(ClipboardModStatus.invalidArg, "clipboard text must not contain NUL bytes"))
            return
        }
        #if os(macOS)
        pasteboard.clearContents()
        guard pasteboard.setString(text, forType: .string) else {
            result(Self.makeError(ClipboardModStatus.ioError, "NSPasteboard.setString failed"))
            return
        }
        #elseif os(iOS)
        pasteboard.string = text
        #endif
        result(nil)
    }

    private func hasText() -> Bool {
        #if os(macOS)
        guard let str = pasteboard.string(forType: .string) else { return false }
        return !str.isEmpty
        #elseif os(iOS)
        // Inspect metadata only so iOS 16+ never triggers a system paste privacy prompt.
        return pasteboard.hasStrings
        #endif
    }

    private func clearPasteboard() {
        #if os(macOS)
        pasteboard.clearContents()
        #elseif os(iOS)
        pasteboard.items = []
        #endif
    }

    // MARK: - Rich Text (Plain + HTML + RTF)

    private func readRich() -> [String: Any]? {
        let plainText = readText()
        let html = readUtf8Representation(html: true)
        let rtf = readUtf8Representation(html: false)
        if plainText == nil && html == nil && rtf == nil {
            return nil
        }
        var out: [String: Any] = [:]
        if let plainText { out["plainText"] = plainText }
        if let html { out["html"] = html }
        if let rtf { out["rtf"] = rtf }
        return out
    }

    private func readUtf8Representation(html: Bool) -> String? {
        #if os(macOS)
        let type: NSPasteboard.PasteboardType = html ? .html : .rtf
        if html, let str = pasteboard.string(forType: type) {
            return str
        }
        if let data = pasteboard.data(forType: type), let decoded = String(data: data, encoding: .utf8) {
            return decoded
        }
        return pasteboard.string(forType: type)
        #elseif os(iOS)
        let uti = html ? "public.html" : "public.rtf"
        guard pasteboard.contains(pasteboardTypes: [uti]) else { return nil }
        if let data = pasteboard.data(forPasteboardType: uti), let decoded = String(data: data, encoding: .utf8) {
            return decoded
        }
        if let str = pasteboard.value(forPasteboardType: uti) as? String {
            return str
        }
        return nil
        #endif
    }

    private func handleWriteRich(_ args: [String: Any], result: @escaping FlutterResult) {
        let plainText = Self.optionalStringArg(args, "plainText")
        let html = Self.optionalStringArg(args, "html")
        let rtf = Self.optionalStringArg(args, "rtf")

        guard plainText.valid, html.valid, rtf.valid else {
            result(Self.makeError(ClipboardModStatus.invalidArg, "writeRich fields must be strings or null"))
            return
        }
        guard plainText.value != nil || html.value != nil || rtf.value != nil else {
            result(
                Self.makeError(
                    ClipboardModStatus.invalidArg,
                    "rich clipboard payload must contain at least one representation"
                )
            )
            return
        }
        for candidate in [plainText.value, html.value, rtf.value] {
            if let s = candidate, !Self.isValidText(s) {
                result(Self.makeError(ClipboardModStatus.invalidArg, "clipboard text must not contain NUL bytes"))
                return
            }
        }

        #if os(macOS)
        let item = NSPasteboardItem()
        if let plain = plainText.value, !item.setString(plain, forType: .string) {
            result(Self.makeError(ClipboardModStatus.ioError, "NSPasteboardItem failed to set plain text"))
            return
        }
        if let htmlValue = html.value, !item.setString(htmlValue, forType: .html) {
            result(Self.makeError(ClipboardModStatus.ioError, "NSPasteboardItem failed to set HTML"))
            return
        }
        if let rtfValue = rtf.value, !item.setData(Data(rtfValue.utf8), forType: .rtf) {
            result(Self.makeError(ClipboardModStatus.ioError, "NSPasteboardItem failed to set RTF"))
            return
        }
        pasteboard.clearContents()
        guard pasteboard.writeObjects([item]) else {
            result(Self.makeError(ClipboardModStatus.ioError, "NSPasteboard.writeObjects failed"))
            return
        }
        #elseif os(iOS)
        var dict: [String: Any] = [:]
        if let plain = plainText.value {
            dict["public.utf8-plain-text"] = plain
        }
        if let htmlValue = html.value {
            dict["public.html"] = Data(htmlValue.utf8)
        }
        if let rtfValue = rtf.value {
            dict["public.rtf"] = Data(rtfValue.utf8)
        }
        pasteboard.items = [dict]
        #endif
        result(nil)
    }

    // MARK: - PNG Image

    private func handleReadImagePng(result: @escaping FlutterResult) {
        let pngData: Data
        #if os(macOS)
        if let directPng = pasteboard.data(forType: .png) {
            pngData = directPng
        } else if let tiff = pasteboard.data(forType: .tiff) {
            guard tiff.count <= NvClipboardPolicy.clipboardMaxImagePngBytes else {
                result(
                    Self.makeError(
                        ClipboardModStatus.codec,
                        "clipboard TIFF image exceeded \(NvClipboardPolicy.clipboardMaxImagePngBytes) bytes"
                    )
                )
                return
            }
            guard let converted = NSBitmapImageRep(data: tiff)?.representation(using: .png, properties: [:]) else {
                result(Self.makeError(ClipboardModStatus.codec, "failed to convert clipboard TIFF image to PNG"))
                return
            }
            pngData = converted
        } else {
            result(nil)
            return
        }
        #elseif os(iOS)
        guard pasteboard.hasImages || pasteboard.contains(pasteboardTypes: ["public.png"]) else {
            result(nil)
            return
        }
        if pasteboard.contains(pasteboardTypes: ["public.png"]),
           let directPng = pasteboard.data(forPasteboardType: "public.png") {
            pngData = directPng
        } else {
            if pasteboard.contains(pasteboardTypes: ["public.tiff"]),
               let tiff = pasteboard.data(forPasteboardType: "public.tiff"),
               tiff.count > NvClipboardPolicy.clipboardMaxImagePngBytes {
                result(
                    Self.makeError(
                        ClipboardModStatus.codec,
                        "clipboard TIFF image exceeded \(NvClipboardPolicy.clipboardMaxImagePngBytes) bytes"
                    )
                )
                return
            }
            guard let image = pasteboard.image else {
                result(Self.makeError(ClipboardModStatus.codec, "clipboard image could not be decoded"))
                return
            }
            guard let converted = image.pngData() else {
                result(Self.makeError(ClipboardModStatus.codec, "failed to convert clipboard UIImage to PNG"))
                return
            }
            pngData = converted
        }
        #endif
        guard Self.isValidPngData(pngData) else {
            result(
                Self.makeError(
                    ClipboardModStatus.codec,
                    "clipboard PNG image failed signature or size cap validation"
                )
            )
            return
        }
        result(FlutterStandardTypedData(bytes: pngData))
    }

    private func handleWriteImagePng(_ args: [String: Any], result: @escaping FlutterResult) {
        guard let typed = args["png"] as? FlutterStandardTypedData else {
            result(Self.makeError(ClipboardModStatus.invalidArg, "writeImagePng requires Uint8List 'png'"))
            return
        }
        let data = typed.data
        guard Self.isValidPngData(data) else {
            result(
                Self.makeError(
                    ClipboardModStatus.invalidArg,
                    "clipboard PNG must start with 8-byte PNG signature and be <= \(NvClipboardPolicy.clipboardMaxImagePngBytes) bytes"
                )
            )
            return
        }
        #if os(macOS)
        pasteboard.clearContents()
        guard pasteboard.setData(data, forType: .png) else {
            result(Self.makeError(ClipboardModStatus.ioError, "NSPasteboard.setData(png) failed"))
            return
        }
        #elseif os(iOS)
        pasteboard.items = [["public.png": data]]
        #endif
        result(nil)
    }

    // MARK: - File Lists

    private func handleReadFiles(result: @escaping FlutterResult) {
        var paths: [String] = []
        #if os(macOS)
        let objects = pasteboard.readObjects(
            forClasses: [NSURL.self],
            options: [.urlReadingFileURLsOnly: true]
        ) ?? []
        for obj in objects {
            guard let url = obj as? URL else { continue }
            guard let path = Self.validatedLocalFilePath(from: url) else {
                result(Self.makeError(ClipboardModStatus.codec, "clipboard contained invalid or remote file URL"))
                return
            }
            if paths.count >= NvClipboardPolicy.clipboardMaxFileListCount {
                result(
                    Self.makeError(
                        ClipboardModStatus.codec,
                        "clipboard file list exceeded \(NvClipboardPolicy.clipboardMaxFileListCount) entries"
                    )
                )
                return
            }
            paths.append(path)
        }
        #elseif os(iOS)
        guard pasteboard.contains(pasteboardTypes: ["public.file-url"]) else {
            result(nil)
            return
        }
        for item in pasteboard.items {
            guard let raw = item["public.file-url"] else { continue }
            let url: URL?
            if let existing = raw as? URL {
                url = existing
            } else if let data = raw as? Data, let str = String(data: data, encoding: .utf8) {
                url = URL(string: str)
            } else if let str = raw as? String {
                url = URL(string: str)
            } else {
                url = nil
            }
            guard let resolved = url else {
                result(Self.makeError(ClipboardModStatus.codec, "clipboard contained malformed public.file-url entry"))
                return
            }
            guard let path = Self.validatedLocalFilePath(from: resolved) else {
                result(Self.makeError(ClipboardModStatus.codec, "clipboard contained invalid or remote file URL"))
                return
            }
            if paths.count >= NvClipboardPolicy.clipboardMaxFileListCount {
                result(
                    Self.makeError(
                        ClipboardModStatus.codec,
                        "clipboard file list exceeded \(NvClipboardPolicy.clipboardMaxFileListCount) entries"
                    )
                )
                return
            }
            paths.append(path)
        }
        #endif
        result(paths.isEmpty ? nil : paths)
    }

    private func handleWriteFiles(_ args: [String: Any], result: @escaping FlutterResult) {
        guard let rawPaths = args["paths"] as? [String],
              !rawPaths.isEmpty,
              rawPaths.count <= NvClipboardPolicy.clipboardMaxFileListCount
        else {
            result(
                Self.makeError(
                    ClipboardModStatus.invalidArg,
                    "clipboard file list must contain 1..=\(NvClipboardPolicy.clipboardMaxFileListCount) paths"
                )
            )
            return
        }

        var urls: [URL] = []
        urls.reserveCapacity(rawPaths.count)
        for entry in rawPaths {
            guard let url = Self.fileUrlForWrite(entry) else {
                result(Self.makeError(ClipboardModStatus.invalidArg, "invalid clipboard file path or file:// URI"))
                return
            }
            urls.append(url)
        }

        #if os(macOS)
        pasteboard.clearContents()
        guard pasteboard.writeObjects(urls as [NSURL]) else {
            result(Self.makeError(ClipboardModStatus.ioError, "NSPasteboard.writeObjects(files) failed"))
            return
        }
        #elseif os(iOS)
        var items: [[String: Any]] = []
        items.reserveCapacity(urls.count)
        for url in urls {
            items.append(["public.file-url": Data(url.absoluteString.utf8)])
        }
        pasteboard.items = items
        #endif
        result(nil)
    }

    // MARK: - Format Presence

    private func handleHasFormat(_ args: [String: Any], result: @escaping FlutterResult) {
        guard let format = args["format"] as? String else {
            result(Self.makeError(ClipboardModStatus.invalidArg, "hasFormat requires string argument 'format'"))
            return
        }
        switch format {
        case "plainText":
            result(hasText())
        case "html":
            #if os(macOS)
            result(pasteboard.data(forType: .html)?.isEmpty == false)
            #elseif os(iOS)
            result(pasteboard.contains(pasteboardTypes: ["public.html"]))
            #endif
        case "rtf":
            #if os(macOS)
            result(pasteboard.data(forType: .rtf)?.isEmpty == false)
            #elseif os(iOS)
            result(pasteboard.contains(pasteboardTypes: ["public.rtf"]))
            #endif
        case "imagePng":
            #if os(macOS)
            result(pasteboard.availableType(from: [.png, .tiff]) != nil)
            #elseif os(iOS)
            result(pasteboard.hasImages || pasteboard.contains(pasteboardTypes: ["public.png"]))
            #endif
        case "fileList":
            #if os(macOS)
            result(
                pasteboard.canReadObject(
                    forClasses: [NSURL.self],
                    options: [.urlReadingFileURLsOnly: true]
                )
            )
            #elseif os(iOS)
            result(pasteboard.contains(pasteboardTypes: ["public.file-url"]))
            #endif
        default:
            result(Self.makeError(ClipboardModStatus.invalidArg, "unknown clipboard format '\(format)'"))
        }
    }

    // MARK: - Validation Helpers

    private func runOnMain(_ work: @escaping () -> Void) {
        if Thread.isMainThread {
            work()
        } else {
            DispatchQueue.main.async(execute: work)
        }
    }

    static func isValidText(_ text: String) -> Bool {
        !text.utf8.contains(0)
    }

    static func isValidPngData(_ data: Data) -> Bool {
        let sig = NvClipboardPolicy.clipboardPngSignature
        guard data.count >= sig.count, data.count <= NvClipboardPolicy.clipboardMaxImagePngBytes else {
            return false
        }
        for (idx, expected) in sig.enumerated() {
            if Int(data[data.startIndex + idx]) != expected {
                return false
            }
        }
        return true
    }

    private static func isHexDigit(_ byte: UInt8) -> Bool {
        (byte >= 0x30 && byte <= 0x39) || (byte >= 0x41 && byte <= 0x46) || (byte >= 0x61 && byte <= 0x66)
    }

    private static func isStrictFileUri(_ uri: String) -> Bool {
        let bytes = Array(uri.utf8)
        var i = 0
        while i < bytes.count {
            let c = bytes[i]
            if c <= 0x20 || c >= 0x7F { return false }
            if c == 0x25 { // '%'
                guard i + 2 < bytes.count, isHexDigit(bytes[i + 1]), isHexDigit(bytes[i + 2]) else {
                    return false
                }
                if bytes[i + 1] == 0x30 && bytes[i + 2] == 0x30 {
                    return false // %00 NUL escape
                }
                i += 3
            } else {
                i += 1
            }
        }
        return true
    }

    static func fileUrlForWrite(_ entry: String) -> URL? {
        guard !entry.isEmpty, isValidText(entry) else { return nil }
        if entry.count >= 7, entry.prefix(7).caseInsensitiveCompare("file://") == .orderedSame {
            guard isStrictFileUri(entry), let url = URL(string: entry), url.isFileURL else {
                return nil
            }
            if let host = url.host, !host.isEmpty, host.caseInsensitiveCompare("localhost") != .orderedSame {
                return nil
            }
            let path = url.path
            guard !path.isEmpty, isValidText(path) else { return nil }
            return url
        }
        return URL(fileURLWithPath: entry)
    }

    static func validatedLocalFilePath(from url: URL) -> String? {
        guard url.isFileURL else { return nil }
        if let host = url.host, !host.isEmpty, host.caseInsensitiveCompare("localhost") != .orderedSame {
            return nil
        }
        if url.absoluteString.range(of: "%00", options: .caseInsensitive) != nil {
            return nil
        }
        let path = url.path.precomposedStringWithCanonicalMapping
        guard !path.isEmpty, isValidText(path) else { return nil }
        return path
    }

    private static func optionalStringArg(_ args: [String: Any], _ key: String) -> (valid: Bool, value: String?) {
        guard let raw = args[key], !(raw is NSNull) else {
            return (true, nil)
        }
        guard let str = raw as? String else {
            return (false, nil)
        }
        return (true, str)
    }

    private static func makeError(_ status: Int, _ message: String) -> FlutterError {
        FlutterError(code: "NV_\(status)", message: message, details: nil)
    }
}
