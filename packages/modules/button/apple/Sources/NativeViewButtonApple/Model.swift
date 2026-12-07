import Foundation
import NativeViewHost

/// Resolved logical geometry defaults for one `NvButtonSize`, read from generated `NvButtonPolicy`.
public struct NvButtonMetrics: Equatable, Sendable {
    public let heightPx: Double
    public let paddingXPx: Double
    public let paddingYPx: Double
    public let fontSizePx: Double
    public let cornerRadiusPx: Double
    public let borderWidthPx: Double

    public init(
        heightPx: Double,
        paddingXPx: Double,
        paddingYPx: Double,
        fontSizePx: Double,
        cornerRadiusPx: Double,
        borderWidthPx: Double
    ) {
        self.heightPx = heightPx
        self.paddingXPx = paddingXPx
        self.paddingYPx = paddingYPx
        self.fontSizePx = fontSizePx
        self.cornerRadiusPx = cornerRadiusPx
        self.borderWidthPx = borderWidthPx
    }

    /// Returns the single-sourced `BUTTON_POLICY` metrics for `size`.
    public static func forSize(_ size: NvButtonSize) -> NvButtonMetrics {
        let idx = Int(size.rawValue)
        let h = idx < NvButtonPolicy.buttonHeightPx.count ? NvButtonPolicy.buttonHeightPx[idx] : NvButtonPolicy.buttonHeightPx[1]
        let hx = idx < NvButtonPolicy.buttonHpadPx.count ? NvButtonPolicy.buttonHpadPx[idx] : NvButtonPolicy.buttonHpadPx[1]
        let vy = idx < NvButtonPolicy.buttonVpadPx.count ? NvButtonPolicy.buttonVpadPx[idx] : NvButtonPolicy.buttonVpadPx[1]
        let fs = idx < NvButtonPolicy.buttonFontSizePx.count ? NvButtonPolicy.buttonFontSizePx[idx] : NvButtonPolicy.buttonFontSizePx[1]
        return NvButtonMetrics(
            heightPx: Double(h),
            paddingXPx: Double(hx),
            paddingYPx: Double(vy),
            fontSizePx: Double(fs),
            cornerRadiusPx: Double(NvButtonPolicy.buttonRadiusPx),
            borderWidthPx: Double(NvButtonPolicy.buttonBorderPx)
        )
    }
}

/// Resolved RGBA defaults for one `NvButtonVariant`, read from generated `NvButtonPolicy`.
public struct NvButtonPalette: Equatable, Sendable {
    public let fill: Rgba
    public let foreground: Rgba
    public let border: Rgba

    public init(fill: Rgba, foreground: Rgba, border: Rgba) {
        self.fill = fill
        self.foreground = foreground
        self.border = border
    }

    /// Returns the single-sourced `BUTTON_POLICY` RGBA palette for `variant`.
    public static func forVariant(_ variant: NvButtonVariant) -> NvButtonPalette {
        let idx = Int(variant.rawValue)
        let fillRaw = idx < NvButtonPolicy.buttonVariantFillRgba.count
            ? NvButtonPolicy.buttonVariantFillRgba[idx]
            : NvButtonPolicy.buttonVariantFillRgba[0]
        let fgRaw = idx < NvButtonPolicy.buttonVariantFgRgba.count
            ? NvButtonPolicy.buttonVariantFgRgba[idx]
            : NvButtonPolicy.buttonVariantFgRgba[0]
        let borderRaw = idx < NvButtonPolicy.buttonVariantBorderRgba.count
            ? NvButtonPolicy.buttonVariantBorderRgba[idx]
            : NvButtonPolicy.buttonVariantBorderRgba[0]
        return NvButtonPalette(
            fill: Rgba(packed: UInt32(truncatingIfNeeded: fillRaw)),
            foreground: Rgba(packed: UInt32(truncatingIfNeeded: fgRaw)),
            border: Rgba(packed: UInt32(truncatingIfNeeded: borderRaw))
        )
    }
}

/// Decoded `nv.button` table row (`Sendable` value model for Apple & SwiftUI hosts).
public struct NvButtonModel: Hashable, Sendable {
    public let label: String
    public let variant: NvButtonVariant
    public let size: NvButtonSize
    public let role: NvButtonRole
    public let disabled: Bool
    public let loading: Bool
    public let tint: Rgba?

    public init(
        label: String = "",
        variant: NvButtonVariant = .primary,
        size: NvButtonSize = .md,
        role: NvButtonRole = .button,
        disabled: Bool = false,
        loading: Bool = false,
        tint: Rgba? = nil
    ) {
        self.label = label
        self.variant = variant
        self.size = size
        self.role = role
        self.disabled = disabled
        self.loading = loading
        self.tint = tint
    }

    /// `true` when user interaction must be blocked (`disabled || loading`).
    public var isEffectivelyDisabled: Bool { disabled || loading }

    /// Single-sourced `BUTTON_POLICY` geometry defaults for `size`.
    public var metrics: NvButtonMetrics { NvButtonMetrics.forSize(size) }

    /// Single-sourced `BUTTON_POLICY` RGBA defaults for `variant`.
    public var palette: NvButtonPalette { NvButtonPalette.forVariant(variant) }

    /// Decodes the `nv.button` table row attached to `node` in `reader`.
    public static func decode<View: SceneViewABI>(
        reader: SceneReader<View>,
        node: Int
    ) -> NvButtonModel? {
        guard let table = reader.table(key: NvButtonTables.Button.key) else { return nil }
        return decode(reader: reader, table: table, node: node)
    }

    /// Decodes the `nv.button` row of `node` using an already-resolved `TableReader`.
    public static func decode<View: SceneViewABI>(
        reader: SceneReader<View>,
        table: TableReader,
        node: Int
    ) -> NvButtonModel? {
        guard table.key == NvButtonTables.Button.key,
              table.words >= NvButtonTables.Button.words,
              let row = reader.tableRow(table, forNode: node)
        else { return nil }
        return decode(table: table, row: row) { reader.text($0) }
    }

    /// Decodes row `row` from a validated `nv.button` `TableReader`.
    public static func decode(
        table: TableReader,
        row: Int,
        resolveText: (StrSpan) -> String?
    ) -> NvButtonModel? {
        guard table.key == NvButtonTables.Button.key,
              table.words >= NvButtonTables.Button.words,
              let variantRaw = table.enumValue(row, NvButtonTables.Button.variant),
              let sizeRaw = table.enumValue(row, NvButtonTables.Button.size),
              let roleRaw = table.enumValue(row, NvButtonTables.Button.role),
              let disabled = table.bool(row, NvButtonTables.Button.disabled),
              let loading = table.bool(row, NvButtonTables.Button.loading)
        else { return nil }
        let label = table.str(row, NvButtonTables.Button.label).flatMap(resolveText) ?? ""
        let tint = table.color(row, NvButtonTables.Button.tint)
        return NvButtonModel(
            label: label,
            variant: NvButtonVariant(rawValue: variantRaw) ?? .primary,
            size: NvButtonSize(rawValue: sizeRaw) ?? .md,
            role: NvButtonRole(rawValue: roleRaw) ?? .button,
            disabled: disabled,
            loading: loading,
            tint: tint
        )
    }
}

/// Decoded `nv.pressable` table row (`Sendable` value model for Apple & SwiftUI hosts).
public struct NvPressableModel: Hashable, Sendable {
    public let role: NvButtonRole
    public let disabled: Bool
    public let loading: Bool

    public init(
        role: NvButtonRole = .button,
        disabled: Bool = false,
        loading: Bool = false
    ) {
        self.role = role
        self.disabled = disabled
        self.loading = loading
    }

    /// `true` when user interaction must be blocked (`disabled || loading`).
    public var isEffectivelyDisabled: Bool { disabled || loading }

    /// Decodes the `nv.pressable` table row attached to `node` in `reader`.
    public static func decode<View: SceneViewABI>(
        reader: SceneReader<View>,
        node: Int
    ) -> NvPressableModel? {
        guard let table = reader.table(key: NvButtonTables.Pressable.key) else { return nil }
        return decode(reader: reader, table: table, node: node)
    }

    /// Decodes the `nv.pressable` row of `node` using an already-resolved `TableReader`.
    public static func decode<View: SceneViewABI>(
        reader: SceneReader<View>,
        table: TableReader,
        node: Int
    ) -> NvPressableModel? {
        guard table.key == NvButtonTables.Pressable.key,
              table.words >= NvButtonTables.Pressable.words,
              let row = reader.tableRow(table, forNode: node)
        else { return nil }
        return decode(table: table, row: row)
    }

    /// Decodes row `row` from a validated `nv.pressable` `TableReader`.
    public static func decode(
        table: TableReader,
        row: Int
    ) -> NvPressableModel? {
        guard table.key == NvButtonTables.Pressable.key,
              table.words >= NvButtonTables.Pressable.words,
              let roleRaw = table.enumValue(row, NvButtonTables.Pressable.role),
              let disabled = table.bool(row, NvButtonTables.Pressable.disabled),
              let loading = table.bool(row, NvButtonTables.Pressable.loading)
        else { return nil }
        return NvPressableModel(
            role: NvButtonRole(rawValue: roleRaw) ?? .button,
            disabled: disabled,
            loading: loading
        )
    }
}
