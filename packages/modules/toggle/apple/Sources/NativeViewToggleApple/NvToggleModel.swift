import Foundation
import NativeViewHost

/// Decoded `nv.toggle` table row (`Sendable` value model for SwiftUI & WidgetKit hosts).
public struct NvToggleModel: Hashable, Sendable {
    public let checked: Bool
    public let disabled: Bool
    public let label: String
    public let tint: Rgba?

    public init(
        checked: Bool = false,
        disabled: Bool = false,
        label: String = "",
        tint: Rgba? = nil
    ) {
        self.checked = checked
        self.disabled = disabled
        self.label = label
        self.tint = tint
    }

    /// Target boolean value when a user toggles this control (always `!checked`).
    public var toggledTargetValue: Bool { !checked }

    /// Decodes the `nv.toggle` table row attached to `node` in `reader`.
    public static func decode<View: SceneViewABI>(
        reader: SceneReader<View>,
        node: Int
    ) -> NvToggleModel? {
        guard let table = reader.table(key: NvToggleTables.Toggle.key) else { return nil }
        return decode(reader: reader, table: table, node: node)
    }

    /// Decodes the `nv.toggle` row of `node` using an already-resolved `TableReader`.
    public static func decode<View: SceneViewABI>(
        reader: SceneReader<View>,
        table: TableReader,
        node: Int
    ) -> NvToggleModel? {
        guard table.key == NvToggleTables.Toggle.key,
              table.words >= NvToggleTables.Toggle.words,
              let row = reader.tableRow(table, forNode: node)
        else { return nil }
        return decode(table: table, row: row) { reader.text($0) }
    }

    /// Decodes row `row` from a validated `nv.toggle` `TableReader`.
    public static func decode(
        table: TableReader,
        row: Int,
        resolveText: (StrSpan) -> String?
    ) -> NvToggleModel? {
        guard table.key == NvToggleTables.Toggle.key,
              table.words >= NvToggleTables.Toggle.words,
              let checked = table.bool(row, NvToggleTables.Toggle.checked),
              let disabled = table.bool(row, NvToggleTables.Toggle.disabled)
        else { return nil }
        let label = table.str(row, NvToggleTables.Toggle.label).flatMap(resolveText) ?? ""
        let tint = table.color(row, NvToggleTables.Toggle.tint)
        return NvToggleModel(
            checked: checked,
            disabled: disabled,
            label: label,
            tint: tint
        )
    }
}
