import Foundation
import NativeViewClipboardApple

/// Single-sourced clipboard policy caps read directly from generated `NvClipboardPolicy`.
public enum ClipboardPolicyLimits {
    public static let pngSignature: [UInt8] = NvClipboardPolicy.clipboardPngSignature.map(UInt8.init)
    public static let maxImagePngBytes: Int = NvClipboardPolicy.clipboardMaxImagePngBytes
    public static let maxFileListCount: Int = NvClipboardPolicy.clipboardMaxFileListCount
}

/// All five `ClipboardFormat` variants probed by the showcase inspector.
public let allClipboardFormats: [ClipboardFormat] = [
    .plainText,
    .html,
    .rtf,
    .imagePng,
    .fileList,
]

/// Human-readable label for a `ClipboardFormat`.
public func clipboardFormatLabel(_ format: ClipboardFormat) -> String {
    switch format {
    case .plainText: return "Plain"
    case .html: return "HTML"
    case .rtf: return "RTF"
    case .imagePng: return "PNG"
    case .fileList: return "Files"
    }
}

/// Validates plain-text clipboard input against the shared NV contract (rejects embedded NULs).
public func validatePlainText(_ text: String) -> String? {
    if text.utf8.contains(0) {
        return "Plain text must not contain embedded NUL bytes."
    }
    return nil
}

/// Validates a `RichClipboardPayload` against the shared NV contract.
public func validateRichPayload(_ payload: RichClipboardPayload) -> [String] {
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

/// Validates PNG bytes against `NvClipboardPolicy` (8-byte PNG signature and max byte size cap).
public func validatePngBytes(_ png: [UInt8]) -> String? {
    let sig = ClipboardPolicyLimits.pngSignature
    if png.count < sig.count {
        return "PNG payload must be at least \(sig.count) bytes (got \(png.count))."
    }
    if png.count > ClipboardPolicyLimits.maxImagePngBytes {
        return "PNG payload exceeds \(ClipboardPolicyLimits.maxImagePngBytes) bytes (got \(png.count))."
    }
    for i in 0..<sig.count where png[i] != sig[i] {
        return "PNG payload does not start with the 8-byte PNG signature."
    }
    return nil
}

/// Validates a clipboard file list against `NvClipboardPolicy` count, emptiness, NUL, and local-URI rules.
public func validateFilePaths(_ paths: [String]) -> String? {
    let maxCount = ClipboardPolicyLimits.maxFileListCount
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

private func pngChunk(type: [UInt8], data: [UInt8]) -> [UInt8] {
    var out: [UInt8] = []
    out.reserveCapacity(12 + data.count)
    let len = UInt32(data.count)
    out.append(UInt8((len >> 24) & 0xFF))
    out.append(UInt8((len >> 16) & 0xFF))
    out.append(UInt8((len >> 8) & 0xFF))
    out.append(UInt8(len & 0xFF))
    out.append(contentsOf: type)
    out.append(contentsOf: data)
    var crc: UInt32 = 0xFFFF_FFFF
    for byte in type + data {
        crc ^= UInt32(byte)
        for _ in 0..<8 {
            crc = (crc & 1) != 0 ? (crc >> 1) ^ 0xEDB8_8320 : (crc >> 1)
        }
    }
    crc ^= 0xFFFF_FFFF
    out.append(UInt8((crc >> 24) & 0xFF))
    out.append(UInt8((crc >> 16) & 0xFF))
    out.append(UInt8((crc >> 8) & 0xFF))
    out.append(UInt8(crc & 0xFF))
    return out
}

/// Builds a valid 1x1 opaque RGB PNG starting with `NvClipboardPolicy.clipboardPngSignature`.
public func makeSamplePngBytes(r: UInt8 = 0x25, g: UInt8 = 0x63, b: UInt8 = 0xEB) -> [UInt8] {
    let rawScanline: [UInt8] = [0x00, r, g, b]
    var s1: UInt32 = 1
    var s2: UInt32 = 0
    for byte in rawScanline {
        s1 = (s1 + UInt32(byte)) % 65521
        s2 = (s2 + s1) % 65521
    }
    let adler = (s2 << 16) | s1
    let idatData: [UInt8] = [
        0x78, 0x01, 0x01, 0x04, 0x00, 0xFB, 0xFF,
        rawScanline[0], rawScanline[1], rawScanline[2], rawScanline[3],
        UInt8((adler >> 24) & 0xFF),
        UInt8((adler >> 16) & 0xFF),
        UInt8((adler >> 8) & 0xFF),
        UInt8(adler & 0xFF),
    ]
    let ihdrData: [UInt8] = [
        0x00, 0x00, 0x00, 0x01,
        0x00, 0x00, 0x00, 0x01,
        0x08, 0x02, 0x00, 0x00, 0x00,
    ]
    var png = ClipboardPolicyLimits.pngSignature
    png.append(contentsOf: pngChunk(type: Array("IHDR".utf8), data: ihdrData))
    png.append(contentsOf: pngChunk(type: Array("IDAT".utf8), data: idatData))
    png.append(contentsOf: pngChunk(type: Array("IEND".utf8), data: []))
    return png
}

/// Invalid payload cases exercising `NvClipboardPolicy` and contract rejection feedback.
public enum InvalidPayloadCase: String, CaseIterable, Identifiable, Sendable {
    case embeddedNulText = "NUL in Text"
    case emptyRichPayload = "Empty Rich"
    case badPngSignature = "Bad PNG Signature"
    case oversizedPng = "Oversized PNG"
    case emptyFileList = "Empty File List"
    case nulFilePath = "NUL in File Path"
    case tooManyFiles = "Too Many Files"

    public var id: String { rawValue }
}
