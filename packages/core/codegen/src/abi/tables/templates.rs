//! Askama table templates (`CTables`, `SwiftTables`, `JavaTables`, `DartTables`, `TsTables`).

use askama::Template;
use nativeview_abi::table::ValueSetDesc;

use crate::abi::spell::{self, dart, swift};
use crate::abi::tables::{self, TableModel};

/// The C11 / C++20 table header: the core one (`module: None`, adds `NV_TABLE_COUNT` /
/// `NV_TABLE_LIST`) or a capability module's (`NV_<MODULE>_TABLES_GENERATED_H`).
#[derive(Template)]
#[template(path = "c/nv/generated/tables.h", escape = "none")]
pub(crate) struct CTables<'a> {
    pub(crate) tables: &'a [TableModel<'a>],
    pub(crate) value_sets: &'a [&'static ValueSetDesc],
    pub(crate) guard: String,
    pub(crate) table_word: &'a str,
    pub(crate) core: bool,
}

impl<'a> CTables<'a> {
    pub(crate) fn new(
        tables: &'a [TableModel<'a>],
        value_sets: &'a [&'static ValueSetDesc],
        module: Option<&str>,
    ) -> Self {
        let guard = match module {
            Some(m) => format!("NV_{}_TABLES_GENERATED_H", spell::screaming(m)),
            None => "NV_TABLES_GENERATED_H".to_owned(),
        };
        let table_word = if module.is_some() {
            "<nv/host/table_word.h>"
        } else {
            "\"../host/table_word.h\""
        };
        Self {
            tables,
            value_sets,
            guard,
            table_word,
            core: module.is_none(),
        }
    }

    fn uses_nonfinite_float(&self) -> bool {
        self.tables.iter().flat_map(|t| &t.fields).any(|f| {
            matches!(f.default, tables::DefaultVal::F32(v) if !v.is_finite())
                || matches!(f.default, tables::DefaultVal::F64(v) if !v.is_finite())
        })
    }
}

/// Swift table mirror: field specs plus one `Nv<Set>` enum (variants) or namespace (flags) per
/// value set (or nested under `Values` for per-module mirrors).
#[derive(Template)]
#[template(path = "swift/Tables.swift", escape = "none")]
pub(crate) struct SwiftTables<'a> {
    pub(crate) namespace: &'a str,
    pub(crate) core: bool,
    pub(crate) import_host: bool,
    pub(crate) nest_value_sets: bool,
    pub(crate) tables: &'a [TableModel<'a>],
    pub(crate) value_sets: &'a [&'static ValueSetDesc],
}

/// Java word-table mirror (`NvTables`, `NvModuleTables`, or per-module `Nv<Mod>Tables`): field
/// specs, default rows, `Info` / `all()`, and one `Values.<Set>` class per value set.
#[derive(Template)]
#[template(path = "java/NvTables.java", escape = "none")]
pub(crate) struct JavaTables<'a> {
    pub(crate) package: &'a str,
    pub(crate) class: &'a str,
    pub(crate) doc: &'a str,
    pub(crate) tables: &'a [TableModel<'a>],
    pub(crate) value_sets: &'a [&'static ValueSetDesc],
}

/// Dart word-table mirror: field specs plus one `Nv<Set>` constant class per value set.
#[derive(Template)]
#[template(path = "dart/tables.dart", escape = "none")]
pub(crate) struct DartTables<'a> {
    pub(crate) core: bool,
    pub(crate) namespace: &'a str,
    pub(crate) list_name: &'a str,
    pub(crate) tables: &'a [TableModel<'a>],
    pub(crate) value_sets: &'a [&'static ValueSetDesc],
}

fn tables_use_kind(tables: &[TableModel<'_>], k: nativeview_abi::table::FieldKind) -> bool {
    tables
        .iter()
        .flat_map(|t| &t.fields)
        .any(|f| f.desc.kind == k)
}

impl DartTables<'_> {
    fn uses_kind(&self, k: nativeview_abi::table::FieldKind) -> bool {
        tables_use_kind(self.tables, k)
    }

    fn uses_rgba(&self) -> bool {
        self.uses_kind(nativeview_abi::table::FieldKind::Color)
    }

    fn uses_length(&self) -> bool {
        self.uses_kind(nativeview_abi::table::FieldKind::Length)
    }

    fn uses_grid_line(&self) -> bool {
        self.uses_kind(nativeview_abi::table::FieldKind::GridLine)
    }
}

/// TypeScript word-table mirror (core `host-ts` or per-module leaf importing `@nativeview/host`).
#[derive(Template)]
#[template(path = "ts/tables.ts", escape = "none")]
pub(crate) struct TsTables<'a> {
    pub(crate) core: bool,
    pub(crate) list_name: &'a str,
    pub(crate) tables: &'a [TableModel<'a>],
    pub(crate) value_sets: &'a [&'static ValueSetDesc],
}

impl TsTables<'_> {
    fn uses_kind(&self, k: nativeview_abi::table::FieldKind) -> bool {
        tables_use_kind(self.tables, k)
    }

    fn uses_length(&self) -> bool {
        self.uses_kind(nativeview_abi::table::FieldKind::Length)
    }

    fn uses_grid_line(&self) -> bool {
        self.uses_kind(nativeview_abi::table::FieldKind::GridLine)
    }
}
