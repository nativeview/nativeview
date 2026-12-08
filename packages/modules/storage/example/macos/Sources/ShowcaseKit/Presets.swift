import Foundation

/// Presets and binary counter helpers matching `packages/modules/storage/example/src/state.rs`.
public enum ShowcasePresets {
    public static let defaultNamespace = "showcase_kv"
    public static let secondaryNamespace = "isolated_ns"

    public static let keyThemePref = "theme_pref"
    public static let keyDraftNote = "draft_note"
    public static let keyCounterBytes = "counter_bytes"

    public static let themePrefCycle: [String] = [
        "dark-ocean",
        "light-sand",
        "high-contrast",
    ]

    public static let draftNoteCycle: [String] = [
        "WAL checkpoint #1",
        "Offline draft #2 — café 🚀",
        "Release checklist #3",
    ]

    public static let binarySample: [UInt8] = [0x00, 0x01, 0x7F, 0x80, 0xFE, 0xFF, 0x2A]

    public static func nextCycleValue(current: String?, cycle: [String]) -> String {
        guard let current, let idx = cycle.firstIndex(of: current) else {
            return cycle[0]
        }
        return cycle[(idx + 1) % cycle.count]
    }

    public static func encodeCounterBytes(_ count: UInt32) -> [UInt8] {
        var le = count.littleEndian
        return withUnsafeBytes(of: &le) { Array($0) }
    }

    public static func decodeCounterBytes(_ raw: [UInt8]) -> UInt32? {
        guard raw.count == 4 else { return nil }
        return UInt32(raw[0])
            | (UInt32(raw[1]) << 8)
            | (UInt32(raw[2]) << 16)
            | (UInt32(raw[3]) << 24)
    }

    public static func formatHex(_ bytes: [UInt8]) -> String {
        if bytes.isEmpty { return "(empty)" }
        return bytes.map { String(format: "%02X", $0) }.joined(separator: " ")
    }

    public static func formatDisplayValue(_ bytes: [UInt8]) -> String {
        if bytes.isEmpty {
            return "(empty, 0 B)"
        }
        if bytes.count == 4, bytes.contains(0) {
            let count = decodeCounterBytes(bytes) ?? 0
            return "\(count) [\(formatHex(bytes))]"
        }
        if !bytes.contains(0), let utf8 = String(bytes: bytes, encoding: .utf8) {
            return utf8
        }
        return "hex: \(formatHex(bytes))"
    }
}
