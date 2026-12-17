import Foundation
import NativeViewHost

/// One decoded option entry from `nv.res.select_options`.
public struct NvSelectOption: Hashable, Sendable {
    public let value: String
    public let label: String
    public let disabled: Bool

    public init(value: String, label: String, disabled: Bool = false) {
        self.value = value
        self.label = label
        self.disabled = disabled
    }
}

/// Deterministic little-endian flat-word codec for `nv.res.select_options`.
public enum NvSelectOptionsCodec {
    public static let resourceKind: Key64 = NvSelectTables.Select.optionsResourceKind
    public static let maxOptions: Int = 2048
    public static let maxStrBytes: Int = 1024
    public static let flagDisabled: UInt32 = 1 << 0
    public static let nonePayload: UInt32 = UInt32.max

    /// Decodes a validated `nv.res.select_options` byte buffer (`word[0] = count`, followed by
    /// `[flags, value_len, value_words..., label_len, label_words...]`). Returns `nil` on any
    /// bounds, flag, padding, or UTF-8 violation.
    public static func decode(bytes: [UInt8]) -> [NvSelectOption]? {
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
        guard rawCount <= UInt32(maxOptions) else { return nil }
        let count = Int(rawCount)
        var out: [NvSelectOption] = []
        out.reserveCapacity(count)
        var pos = 1
        for _ in 0..<count {
            guard pos < wordCount else { return nil }
            let flags = readU32(pos)
            guard (flags & ~flagDisabled) == 0 else { return nil }
            pos += 1
            guard let value = readStr(&pos), let label = readStr(&pos) else { return nil }
            out.append(NvSelectOption(value: value, label: label, disabled: (flags & flagDisabled) != 0))
        }
        guard pos == wordCount else { return nil }
        return out
    }

    /// Encodes `options` into the canonical `nv.res.select_options` little-endian byte buffer.
    public static func encode(_ options: [NvSelectOption]) -> [UInt8]? {
        guard options.count <= maxOptions else { return nil }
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

/// Decoded `nv.select` table row (`Sendable` value model for Apple & SwiftUI hosts).
public struct NvSelectModel: Hashable, Sendable {
    public let options: [NvSelectOption]
    public let selectedIndex: Int32
    public let placeholder: String
    public let disabled: Bool
    public let label: String
    public let tint: Rgba?

    public init(
        options: [NvSelectOption] = [],
        selectedIndex: Int32 = -1,
        placeholder: String = "",
        disabled: Bool = false,
        label: String = "",
        tint: Rgba? = nil
    ) {
        self.options = options
        self.selectedIndex = selectedIndex
        self.placeholder = placeholder
        self.disabled = disabled
        self.label = label
        self.tint = tint
    }

    /// Valid zero-based index into `options`, or `nil` when unselected / out of bounds.
    public var validSelectedIndex: Int? {
        let i = Int(selectedIndex)
        return i >= 0 && i < options.count ? i : nil
    }

    /// Currently selected option, or `nil` when unselected / out of bounds.
    public var selectedOption: NvSelectOption? {
        validSelectedIndex.map { options[$0] }
    }

    /// Text displayed in the trigger box (selected option's label, else `placeholder`).
    public var displayText: String {
        selectedOption?.label ?? placeholder
    }

    /// `true` when displaying `placeholder` rather than a selected option.
    public var isShowingPlaceholder: Bool {
        selectedOption == nil
    }

    /// Single-sourced `SELECT_POLICY` geometry, colors, and alpha.
    public static var defaultHeightPx: Double { Double(NvSelectPolicy.selectDefaultHeightPx) }
    public static var minWidthPx: Double { Double(NvSelectPolicy.selectMinWidthPx) }
    public static var cornerRadiusPx: Double { Double(NvSelectPolicy.selectCornerRadiusPx) }
    public static var popupMaxRadiusPx: Double { Double(NvSelectPolicy.selectPopupMaxRadiusPx) }
    public static var paddingXPx: Double { Double(NvSelectPolicy.selectPaddingXPx) }
    public static var chevronSizePx: Double { Double(NvSelectPolicy.selectChevronSizePx) }
    public static var chevronGapPx: Double { Double(NvSelectPolicy.selectChevronGapPx) }
    public static var fontSizePx: Double { Double(NvSelectPolicy.selectFontSizePx) }
    public static var defaultBgColor: Rgba { Rgba(packed: UInt32(truncatingIfNeeded: NvSelectPolicy.selectBgRgba)) }
    public static var defaultBorderColor: Rgba { Rgba(packed: UInt32(truncatingIfNeeded: NvSelectPolicy.selectBorderRgba)) }
    public static var defaultTextColor: Rgba { Rgba(packed: UInt32(truncatingIfNeeded: NvSelectPolicy.selectTextRgba)) }
    public static var defaultPlaceholderColor: Rgba { Rgba(packed: UInt32(truncatingIfNeeded: NvSelectPolicy.selectPlaceholderRgba)) }
    public static var defaultDarkBgColor: Rgba { Rgba(packed: UInt32(truncatingIfNeeded: NvSelectPolicy.selectDarkBgRgba)) }
    public static var defaultDarkBorderColor: Rgba { Rgba(packed: UInt32(truncatingIfNeeded: NvSelectPolicy.selectDarkBorderRgba)) }
    public static var defaultDarkTextColor: Rgba { Rgba(packed: UInt32(truncatingIfNeeded: NvSelectPolicy.selectDarkTextRgba)) }
    public static var defaultDarkPlaceholderColor: Rgba { Rgba(packed: UInt32(truncatingIfNeeded: NvSelectPolicy.selectDarkPlaceholderRgba)) }
    public static var defaultTintColor: Rgba { Rgba(packed: UInt32(truncatingIfNeeded: NvSelectPolicy.selectTintRgba)) }
    public static var disabledAlpha: Double { Double(NvSelectPolicy.selectDisabledAlphaPct) / 100.0 }

    /// Preferred border-box trigger width for a label `textWidth` wide: the label, chevron, gap and
    /// default padding (topped up past explicit `paddingX`), plus explicit padding and border,
    /// floored at `minWidthPx`. Mirrors Rust `nativeview_select::policy::select_preferred_width`.
    public static func preferredTriggerWidth(textWidth: Double, paddingX: Double, borderWidth: Double) -> Double {
        let toppedUpPadding = Swift.max(0, paddingXPx * 2 - paddingX)
        let chrome = chevronSizePx + chevronGapPx + toppedUpPadding
        return Swift.max(Swift.max(0, textWidth) + chrome + paddingX + borderWidth * 2, minWidthPx)
    }

    /// Light/dark trigger background color from `SELECT_POLICY`.
    public static func defaultBgColor(dark: Bool) -> Rgba {
        dark ? defaultDarkBgColor : defaultBgColor
    }

    /// Light/dark trigger border stroke color from `SELECT_POLICY`.
    public static func defaultBorderColor(dark: Bool) -> Rgba {
        dark ? defaultDarkBorderColor : defaultBorderColor
    }

    /// Light/dark selected option text color from `SELECT_POLICY`.
    public static func defaultTextColor(dark: Bool) -> Rgba {
        dark ? defaultDarkTextColor : defaultTextColor
    }

    /// Light/dark placeholder text color from `SELECT_POLICY`.
    public static func defaultPlaceholderColor(dark: Bool) -> Rgba {
        dark ? defaultDarkPlaceholderColor : defaultPlaceholderColor
    }

    /// Clamps a trigger corner radius to `[0, popupMaxRadiusPx]` for popup menu presentation so
    /// pill-shaped triggers never over-round or clip popup menu rows.
    public static func clampedPopupCornerRadius(_ triggerRadius: Double) -> Double {
        guard triggerRadius.isFinite, triggerRadius > 0 else { return 0 }
        return Swift.min(triggerRadius, popupMaxRadiusPx)
    }

    /// Decodes the `nv.select` table row attached to `node` in `reader`.
    public static func decode<View: SceneViewABI>(
        reader: SceneReader<View>,
        node: Int,
        resolveResource: (UInt32, Key64) -> [UInt8]? = { _, _ in nil }
    ) -> NvSelectModel? {
        guard let table = reader.table(key: NvSelectTables.Select.key) else { return nil }
        return decode(reader: reader, table: table, node: node, resolveResource: resolveResource)
    }

    /// Decodes the `nv.select` row of `node` using an already-resolved `TableReader`.
    public static func decode<View: SceneViewABI>(
        reader: SceneReader<View>,
        table: TableReader,
        node: Int,
        resolveResource: (UInt32, Key64) -> [UInt8]? = { _, _ in nil }
    ) -> NvSelectModel? {
        guard table.key == NvSelectTables.Select.key,
              table.words >= NvSelectTables.Select.words,
              let row = reader.tableRow(table, forNode: node)
        else { return nil }
        return decode(table: table, row: row, resolveText: { reader.text($0) }, resolveResource: resolveResource)
    }

    /// Decodes row `row` from a validated `nv.select` `TableReader`.
    public static func decode(
        table: TableReader,
        row: Int,
        resolveText: (StrSpan) -> String?,
        resolveResource: (UInt32, Key64) -> [UInt8]? = { _, _ in nil }
    ) -> NvSelectModel? {
        guard table.key == NvSelectTables.Select.key,
              table.words >= NvSelectTables.Select.words,
              let selectedIndex = table.i32(row, NvSelectTables.Select.selectedIndex),
              let disabled = table.bool(row, NvSelectTables.Select.disabled)
        else { return nil }
        let resId = table.resource(row, NvSelectTables.Select.options) ?? 0
        let options: [NvSelectOption]
        if resId != 0, let bytes = resolveResource(resId, NvSelectOptionsCodec.resourceKind),
           let decoded = NvSelectOptionsCodec.decode(bytes: bytes)
        {
            options = decoded
        } else {
            options = []
        }
        let placeholder = table.str(row, NvSelectTables.Select.placeholder).flatMap(resolveText) ?? ""
        let label = table.str(row, NvSelectTables.Select.label).flatMap(resolveText) ?? ""
        let tint = table.color(row, NvSelectTables.Select.tint)
        return NvSelectModel(
            options: options,
            selectedIndex: selectedIndex,
            placeholder: placeholder,
            disabled: disabled,
            label: label,
            tint: tint
        )
    }
}
