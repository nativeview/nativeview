import Foundation
import NveHost

/// Decoded `nve.toggle` table row (`Sendable` value model for SwiftUI & WidgetKit hosts).
public struct NveToggleModel: Hashable, Sendable {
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

    /// Decodes the `nve.toggle` table row attached to `node` in `reader`.
    public static func decode<View: SceneViewABI>(
        reader: SceneReader<View>,
        node: Int
    ) -> NveToggleModel? {
        guard let table = reader.table(key: NveToggleTables.Toggle.key) else { return nil }
        return decode(reader: reader, table: table, node: node)
    }

    /// Decodes the `nve.toggle` row of `node` using an already-resolved `TableReader`.
    public static func decode<View: SceneViewABI>(
        reader: SceneReader<View>,
        table: TableReader,
        node: Int
    ) -> NveToggleModel? {
        guard table.key == NveToggleTables.Toggle.key,
              table.words >= NveToggleTables.Toggle.words,
              let row = reader.tableRow(table, forNode: node)
        else { return nil }
        return decode(table: table, row: row) { reader.text($0) }
    }

    /// Decodes row `row` from a validated `nve.toggle` `TableReader`.
    public static func decode(
        table: TableReader,
        row: Int,
        resolveText: (StrSpan) -> String?
    ) -> NveToggleModel? {
        guard table.key == NveToggleTables.Toggle.key,
              table.words >= NveToggleTables.Toggle.words,
              let checked = table.bool(row, NveToggleTables.Toggle.checked),
              let disabled = table.bool(row, NveToggleTables.Toggle.disabled)
        else { return nil }
        let label = table.str(row, NveToggleTables.Toggle.label).flatMap(resolveText) ?? ""
        let tint = table.color(row, NveToggleTables.Toggle.tint)
        return NveToggleModel(
            checked: checked,
            disabled: disabled,
            label: label,
            tint: tint
        )
    }
}
