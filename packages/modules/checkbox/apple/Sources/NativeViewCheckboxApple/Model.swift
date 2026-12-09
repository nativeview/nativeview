import Foundation
import NativeViewHost

/// Decoded `nv.checkbox` table row (`Sendable` value model for Apple & SwiftUI hosts).
public struct NvCheckboxModel: Hashable, Sendable {
    public let state: NvCheckboxState
    public let disabled: Bool
    public let label: String
    public let tint: Rgba?

    public init(
        state: NvCheckboxState = .unchecked,
        disabled: Bool = false,
        label: String = "",
        tint: Rgba? = nil
    ) {
        self.state = state
        self.disabled = disabled
        self.label = label
        self.tint = tint
    }

    /// `true` only when `state == .checked`.
    public var isChecked: Bool { state == .checked }

    /// `true` only when `state == .indeterminate`.
    public var isIndeterminate: Bool { state == .indeterminate }

    /// Canonical next boolean state on user activation (`indeterminate` and `unchecked` -> `true`).
    public var toggledTargetValue: Bool { state != .checked }

    /// Canonical next tri-state value on user activation.
    public var toggledState: NvCheckboxState { toggledTargetValue ? .checked : .unchecked }

    /// ARIA `aria-checked` token (`"false"`, `"true"`, or `"mixed"`).
    public var ariaCheckedToken: String {
        switch state {
        case .unchecked: "false"
        case .checked: "true"
        case .indeterminate: "mixed"
        }
    }

    /// Default checkbox square box width and height in logical px from generated `NvCheckboxPolicy`.
    public static var defaultBoxSizePx: Double { Double(NvCheckboxPolicy.checkboxBoxSizePx) }
    /// Default checkbox box corner radius in logical px from generated `NvCheckboxPolicy`.
    public static var cornerRadiusPx: Double { Double(NvCheckboxPolicy.checkboxRadiusPx) }
    /// Default unchecked box border width in logical px from generated `NvCheckboxPolicy`.
    public static var borderWidthPx: Double { Double(NvCheckboxPolicy.checkboxBorderPx) }
    /// Default accent color from generated `NvCheckboxPolicy`.
    public static var defaultAccentColor: Rgba { Rgba(packed: UInt32(truncatingIfNeeded: NvCheckboxPolicy.checkboxAccentRgba)) }
    /// Default unchecked border color from generated `NvCheckboxPolicy`.
    public static var defaultBorderColor: Rgba { Rgba(packed: UInt32(truncatingIfNeeded: NvCheckboxPolicy.checkboxBorderRgba)) }
    /// Default check / indeterminate dash color from generated `NvCheckboxPolicy`.
    public static var defaultCheckColor: Rgba { Rgba(packed: UInt32(truncatingIfNeeded: NvCheckboxPolicy.checkboxCheckRgba)) }
    /// Default unchecked interior fill color from generated `NvCheckboxPolicy`.
    public static var defaultFillColor: Rgba { Rgba(packed: UInt32(truncatingIfNeeded: NvCheckboxPolicy.checkboxFillRgba)) }
    /// Default disabled muted tint color from generated `NvCheckboxPolicy`.
    public static var defaultDisabledColor: Rgba { Rgba(packed: UInt32(truncatingIfNeeded: NvCheckboxPolicy.checkboxDisabledRgba)) }

    /// Resolved active box fill color for checked/indeterminate states, applying
    /// ``defaultDisabledColor`` when disabled and otherwise `tint ?? defaultAccentColor`.
    public func effectiveFillColor(disabled: Bool? = nil) -> Rgba {
        (disabled ?? self.disabled) ? Self.defaultDisabledColor : (tint ?? Self.defaultAccentColor)
    }

    /// Resolved unchecked box border color, applying ``defaultDisabledColor`` when disabled.
    public func effectiveBorderColor(disabled: Bool? = nil) -> Rgba {
        (disabled ?? self.disabled) ? Self.defaultDisabledColor : Self.defaultBorderColor
    }

    /// Decodes the `nv.checkbox` table row attached to `node` in `reader`.
    public static func decode<View: SceneViewABI>(
        reader: SceneReader<View>,
        node: Int
    ) -> NvCheckboxModel? {
        guard let table = reader.table(key: NvCheckboxTables.Checkbox.key) else { return nil }
        return decode(reader: reader, table: table, node: node)
    }

    /// Decodes the `nv.checkbox` row of `node` using an already-resolved `TableReader`.
    public static func decode<View: SceneViewABI>(
        reader: SceneReader<View>,
        table: TableReader,
        node: Int
    ) -> NvCheckboxModel? {
        guard table.key == NvCheckboxTables.Checkbox.key,
              table.words >= NvCheckboxTables.Checkbox.words,
              let row = reader.tableRow(table, forNode: node)
        else { return nil }
        return decode(table: table, row: row) { reader.text($0) }
    }

    /// Decodes row `row` from a validated `nv.checkbox` `TableReader`.
    public static func decode(
        table: TableReader,
        row: Int,
        resolveText: (StrSpan) -> String?
    ) -> NvCheckboxModel? {
        guard table.key == NvCheckboxTables.Checkbox.key,
              table.words >= NvCheckboxTables.Checkbox.words,
              let rawState = table.enumValue(row, NvCheckboxTables.Checkbox.state),
              let disabled = table.bool(row, NvCheckboxTables.Checkbox.disabled)
        else { return nil }
        let label = table.str(row, NvCheckboxTables.Checkbox.label).flatMap(resolveText) ?? ""
        let tint = table.color(row, NvCheckboxTables.Checkbox.tint)
        return NvCheckboxModel(
            state: NvCheckboxState(rawValue: rawState) ?? .unchecked,
            disabled: disabled,
            label: label,
            tint: tint
        )
    }
}
