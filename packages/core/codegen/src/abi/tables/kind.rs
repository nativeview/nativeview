//! `FieldKind` as spelled by each host runtime's enum.

use nativeview_abi::table::FieldKind;

/// `(kind, C, Swift / Dart, TypeScript, Java)`.
type Row = (
    FieldKind,
    &'static str,
    &'static str,
    &'static str,
    &'static str,
);

const NAMES: [Row; 14] = [
    (FieldKind::U32, "NV_FIELD_U32", "u32", "U32", "U32"),
    (FieldKind::I32, "NV_FIELD_I32", "i32", "I32", "I32"),
    (FieldKind::F32, "NV_FIELD_F32", "f32", "F32", "F32"),
    (FieldKind::Bool, "NV_FIELD_BOOL", "bool", "Bool", "BOOL"),
    (
        FieldKind::Enum,
        "NV_FIELD_ENUM",
        "enumeration",
        "Enum",
        "ENUM",
    ),
    (
        FieldKind::Color,
        "NV_FIELD_COLOR",
        "color",
        "Color",
        "COLOR",
    ),
    (
        FieldKind::Length,
        "NV_FIELD_LENGTH",
        "length",
        "Length",
        "LENGTH",
    ),
    (FieldKind::Str, "NV_FIELD_STR", "str", "Str", "STR"),
    (
        FieldKind::Resource,
        "NV_FIELD_RESOURCE",
        "resource",
        "Resource",
        "RESOURCE",
    ),
    (FieldKind::Node, "NV_FIELD_NODE", "node", "Node", "NODE"),
    (FieldKind::U64, "NV_FIELD_U64", "u64", "U64", "U64"),
    (FieldKind::I64, "NV_FIELD_I64", "i64", "I64", "I64"),
    (FieldKind::F64, "NV_FIELD_F64", "f64", "F64", "F64"),
    (
        FieldKind::GridLine,
        "NV_FIELD_GRID_LINE",
        "gridLine",
        "GridLine",
        "GRID_LINE",
    ),
];

fn row(k: FieldKind) -> Row {
    NAMES[k as usize]
}

/// Returns the C `NvFieldKind` enumerator name for `k`.
pub fn c(k: &FieldKind) -> &'static str {
    row(*k).1
}
/// Returns the Swift `FieldKind` case name for `k`.
pub fn swift(k: &FieldKind) -> &'static str {
    row(*k).2
}
/// Returns the Java `FieldKind` constant name for `k`.
pub fn java(k: &FieldKind) -> &'static str {
    row(*k).4
}

/// Returns the Dart `FieldKind` case name for `k`.
pub fn dart(k: &FieldKind) -> &'static str {
    match k {
        FieldKind::Bool => "boolean",
        _ => row(*k).2,
    }
}

/// Returns the TypeScript `FieldKind` member name for `k`.
pub fn ts(k: &FieldKind) -> &'static str {
    row(*k).3
}

#[cfg(test)]
mod tests {
    #[test]
    fn names_are_indexed_by_discriminant() {
        for (i, row) in super::NAMES.iter().enumerate() {
            assert_eq!(row.0 as usize, i);
        }
    }
}
