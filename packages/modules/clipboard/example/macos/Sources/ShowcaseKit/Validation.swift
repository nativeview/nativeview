import Foundation
import NativeViewClipboardApple

/// Single-sourced clipboard policy caps forwarded from `NativeViewClipboardApple.ClipboardValidation`.
public enum ClipboardPolicyLimits {
    public static let pngSignature: [UInt8] = ClipboardValidation.pngSignature
    public static let maxImagePngBytes: Int = ClipboardValidation.maxImagePngBytes
    public static let maxFileListCount: Int = ClipboardValidation.maxFileListCount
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

/// Validates plain-text clipboard input via `NativeViewClipboardApple.ClipboardValidation`.
public func validatePlainText(_ text: String) -> String? {
    ClipboardValidation.validatePlainText(text)
}

/// Validates a `RichClipboardPayload` via `NativeViewClipboardApple.ClipboardValidation`.
public func validateRichPayload(_ payload: RichClipboardPayload) -> [String] {
    ClipboardValidation.validateRichPayload(payload)
}

/// Validates PNG bytes via `NativeViewClipboardApple.ClipboardValidation`.
public func validatePngBytes(_ png: [UInt8]) -> String? {
    ClipboardValidation.validatePngBytes(png)
}

/// Validates a clipboard file list via `NativeViewClipboardApple.ClipboardValidation`.
public func validateFilePaths(_ paths: [String]) -> String? {
    ClipboardValidation.validateFilePaths(paths)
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
