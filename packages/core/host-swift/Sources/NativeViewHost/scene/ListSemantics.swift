/// Shared `nv.set_semantics` (`SetSemantics`) reader for Swift hosts (Apple + watchOS).
///
/// Keeps the module table key in `NativeViewHost` so backends carry zero module table string
/// literals while reading explicit `aria-posinset` / `aria-setsize` overrides with zero allocations.
public enum NvSetSemantics {
    /// Sparse table key for `nativeview_accessibility::SetSemantics` (`nv.set_semantics`).
    public static let key = Key64.of("nv.set_semantics")
    /// Word 0: 1-based ARIA `pos_in_set` (`0` = unset).
    public static let posInSetWord = 0
    /// Word 1: ARIA `set_size` (`0` = unset).
    public static let setSizeWord = 1

    /// Reads explicit `(posInSet, setSize)` (1-based ARIA; `0` = unset) from `table` at row `row`.
    @inline(__always)
    public static func read(table: TableReader, row: Int) -> (pos: Int, size: Int) {
        guard table.words >= 2 else { return (0, 0) }
        return (Int(table.word(row, posInSetWord) ?? 0), Int(table.word(row, setSizeWord) ?? 0))
    }

    /// Reads explicit `(posInSet, setSize)` (1-based ARIA; `0` = unset) for node `index` in `scene`.
    @inline(__always)
    public static func read<V: SceneViewABI>(
        scene: SceneReader<V>,
        table: TableReader?,
        index: Int
    ) -> (pos: Int, size: Int) {
        guard let table, let r = scene.tableRow(table, forNode: index) else { return (0, 0) }
        return read(table: table, row: r)
    }
}
