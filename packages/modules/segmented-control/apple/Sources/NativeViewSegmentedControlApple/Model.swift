import Foundation
import NativeViewHost

/// One decoded segment entry from `nv.res.segmented_options`.
public struct NvSegmentOption: Hashable, Sendable {
    public let value: String
    public let label: String
    public let disabled: Bool

    public init(value: String, label: String, disabled: Bool = false) {
        self.value = value
        self.label = label
        self.disabled = disabled
    }
}

/// Deterministic little-endian flat-word codec for `nv.res.segmented_options`.
public enum NvSegmentedOptionsCodec {
    public static let resourceKind: Key64 = NvSegmentedControlTables.SegmentedControl.optionsResourceKind
    public static let maxSegments: Int = 32
    public static let maxStrBytes: Int = 1024
    public static let flagDisabled: UInt32 = 1 << 0
    public static let nonePayload: UInt32 = UInt32.max

    /// Decodes a validated `nv.res.segmented_options` byte buffer (`word[0] = count`, followed by
    /// `[flags, value_len, value_words..., label_len, label_words...]`). Returns `nil` on any
    /// bounds, flag, padding, or UTF-8 violation.
    public static func decode(bytes: [UInt8]) -> [NvSegmentOption]? {
        guard bytes.count >= 4, bytes.count % 4 == 0 else { return nil }
        let wordCount = bytes.count / 4

        func readU32(_ wordIndex: Int) -> UInt32 {
            let off = wordIndex * 4
            return UInt32(bytes[off])
                | (UInt32(bytes[off + 1]) << 8)
                | (UInt32(bytes[off + 2]) << 16)
                | (UInt32(bytes[off + 3]) << 24)
        }

        func readStr(_ pos: inout Int) -> String? {
            guard pos < wordCount else { return nil }
            let rawByteLen = readU32(pos)
            guard rawByteLen <= UInt32(maxStrBytes) else { return nil }
            let byteLen = Int(rawByteLen)
            pos += 1
            let strWords = (byteLen + 3) / 4
            guard strWords <= wordCount - pos else { return nil }
            let startByte = pos * 4
            let endByte = startByte + byteLen
            let paddedEnd = startByte + strWords * 4
            for i in endByte..<paddedEnd where bytes[i] != 0 {
                return nil
            }
            let slice = Array(bytes[startByte..<endByte])
            guard let text = String(bytes: slice, encoding: .utf8) else { return nil }
            pos += strWords
            return text
        }

        let rawCount = readU32(0)
        guard rawCount <= UInt32(maxSegments) else { return nil }
        let count = Int(rawCount)
        var out: [NvSegmentOption] = []
        out.reserveCapacity(count)
        var pos = 1
        for _ in 0..<count {
            guard pos < wordCount else { return nil }
            let flags = readU32(pos)
            guard (flags & ~flagDisabled) == 0 else { return nil }
            pos += 1
            guard let value = readStr(&pos), let label = readStr(&pos) else { return nil }
            out.append(NvSegmentOption(value: value, label: label, disabled: (flags & flagDisabled) != 0))
        }
        guard pos == wordCount else { return nil }
        return out
    }

    /// Encodes `options` into the canonical `nv.res.segmented_options` little-endian byte buffer.
    public static func encode(_ options: [NvSegmentOption]) -> [UInt8]? {
        guard options.count <= maxSegments else { return nil }
        var out: [UInt8] = []
        func pushU32(_ v: UInt32) {
            out.append(UInt8(truncatingIfNeeded: v))
            out.append(UInt8(truncatingIfNeeded: v >> 8))
            out.append(UInt8(truncatingIfNeeded: v >> 16))
            out.append(UInt8(truncatingIfNeeded: v >> 24))
        }
        func pushStr(_ s: String) -> Bool {
            let utf8 = Array(s.utf8)
            guard utf8.count <= maxStrBytes else { return false }
            pushU32(UInt32(utf8.count))
            out.append(contentsOf: utf8)
            let rem = utf8.count % 4
            if rem != 0 {
                for _ in 0..<(4 - rem) { out.append(0) }
            }
            return true
        }
        pushU32(UInt32(options.count))
        for opt in options {
            pushU32(opt.disabled ? flagDisabled : 0)
            guard pushStr(opt.value), pushStr(opt.label) else { return nil }
        }
        return out
    }
}

/// Decoded `nv.segmented_control` table row (`Sendable` value model for Apple & SwiftUI hosts).
public struct NvSegmentedControlModel: Hashable, Sendable {
    public let options: [NvSegmentOption]
    public let selectedIndex: Int32
    public let disabled: Bool
    public let label: String
    public let tint: Rgba?

    public init(
        options: [NvSegmentOption] = [],
        selectedIndex: Int32 = -1,
        disabled: Bool = false,
        label: String = "",
        tint: Rgba? = nil
    ) {
        self.options = options
        self.selectedIndex = selectedIndex
        self.disabled = disabled
        self.label = label
        self.tint = tint
    }

    /// Valid zero-based index into `options`, or `nil` when unselected / out of bounds.
    public var validSelectedIndex: Int? {
        let i = Int(selectedIndex)
        return i >= 0 && i < options.count ? i : nil
    }

    /// Currently selected segment, or `nil` when unselected / out of bounds.
    public var selectedOption: NvSegmentOption? {
        validSelectedIndex.map { options[$0] }
    }

    /// Text describing the active selection (`selectedOption?.label ?? ""`).
    public var displayText: String {
        selectedOption?.label ?? ""
    }

    /// Single-sourced `SEGMENTED_CONTROL_POLICY` geometry and light/dark colors.
    public static var defaultHeightPx: Double { Double(NvSegmentedControlPolicy.segmentedControlDefaultHeightPx) }
    public static var minSegmentWidthPx: Double { Double(NvSegmentedControlPolicy.segmentedControlMinSegmentWidthPx) }
    public static var segmentPaddingXPx: Double { Double(NvSegmentedControlPolicy.segmentedControlSegmentPaddingXPx) }
    public static var outerRadiusPx: Double { Double(NvSegmentedControlPolicy.segmentedControlOuterRadiusPx) }
    public static var pillRadiusPx: Double { Double(NvSegmentedControlPolicy.segmentedControlPillRadiusPx) }
    public static var innerInsetPx: Double { Double(NvSegmentedControlPolicy.segmentedControlInnerInsetPx) }

    public static func defaultTrackColor(dark: Bool = false) -> Rgba {
        Rgba(packed: UInt32(truncatingIfNeeded: NvSegmentedControlPolicy.segmentedControlTrackRgba[dark ? 1 : 0]))
    }

    public static func defaultPillColor(dark: Bool = false) -> Rgba {
        Rgba(packed: UInt32(truncatingIfNeeded: NvSegmentedControlPolicy.segmentedControlPillRgba[dark ? 1 : 0]))
    }

    public static func defaultBorderColor(dark: Bool = false) -> Rgba {
        Rgba(packed: UInt32(truncatingIfNeeded: NvSegmentedControlPolicy.segmentedControlBorderRgba[dark ? 1 : 0]))
    }

    public static func defaultTextColor(dark: Bool = false) -> Rgba {
        Rgba(packed: UInt32(truncatingIfNeeded: NvSegmentedControlPolicy.segmentedControlTextRgba[dark ? 1 : 0]))
    }

    public static func defaultAccentColor(dark: Bool = false) -> Rgba {
        Rgba(packed: UInt32(truncatingIfNeeded: NvSegmentedControlPolicy.segmentedControlAccentRgba[dark ? 1 : 0]))
    }

    public static var disabledAlpha: Double {
        Double(NvSegmentedControlPolicy.segmentedControlDisabledAlphaPct) / 100.0
    }

    /// Decodes the `nv.segmented_control` table row attached to `node` in `reader`.
    public static func decode<View: SceneViewABI>(
        reader: SceneReader<View>,
        node: Int,
        resolveResource: (UInt32, Key64) -> [UInt8]? = { _, _ in nil }
    ) -> NvSegmentedControlModel? {
        guard let table = reader.table(key: NvSegmentedControlTables.SegmentedControl.key) else { return nil }
        return decode(reader: reader, table: table, node: node, resolveResource: resolveResource)
    }

    /// Decodes the `nv.segmented_control` row of `node` using an already-resolved `TableReader`.
    public static func decode<View: SceneViewABI>(
        reader: SceneReader<View>,
        table: TableReader,
        node: Int,
        resolveResource: (UInt32, Key64) -> [UInt8]? = { _, _ in nil }
    ) -> NvSegmentedControlModel? {
        guard table.key == NvSegmentedControlTables.SegmentedControl.key,
              table.words >= NvSegmentedControlTables.SegmentedControl.words,
              let row = reader.tableRow(table, forNode: node)
        else { return nil }
        return decode(table: table, row: row, resolveText: { reader.text($0) }, resolveResource: resolveResource)
    }

    /// Decodes row `row` from a validated `nv.segmented_control` `TableReader`.
    public static func decode(
        table: TableReader,
        row: Int,
        resolveText: (StrSpan) -> String?,
        resolveResource: (UInt32, Key64) -> [UInt8]? = { _, _ in nil }
    ) -> NvSegmentedControlModel? {
        guard table.key == NvSegmentedControlTables.SegmentedControl.key,
              table.words >= NvSegmentedControlTables.SegmentedControl.words,
              let selectedIndex = table.i32(row, NvSegmentedControlTables.SegmentedControl.selectedIndex),
              let disabled = table.bool(row, NvSegmentedControlTables.SegmentedControl.disabled)
        else { return nil }
        let resId = table.resource(row, NvSegmentedControlTables.SegmentedControl.options) ?? 0
        let options: [NvSegmentOption]
        if resId != 0,
           let bytes = resolveResource(resId, NvSegmentedOptionsCodec.resourceKind),
           let decoded = NvSegmentedOptionsCodec.decode(bytes: bytes)
        {
            options = decoded
        } else {
            options = []
        }
        let label = table.str(row, NvSegmentedControlTables.SegmentedControl.label).flatMap(resolveText) ?? ""
        let tint = table.color(row, NvSegmentedControlTables.SegmentedControl.tint)
        return NvSegmentedControlModel(
            options: options,
            selectedIndex: selectedIndex,
            disabled: disabled,
            label: label,
            tint: tint
        )
    }
}
