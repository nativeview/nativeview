//! Patched `GridLayout` / `GridItem` declarations.

use nativeview_store::{prop_written, NodeStore};
use nativeview_tables::tables::GridItem;

use super::PatchedTables;
use crate::css::values::{write_auto_tracks_decl, write_line_decl, write_template_tracks_decl};
use crate::css::{write_decl, Keyword};

pub(super) fn emit_grid_decls(
    t: &PatchedTables<'_>,
    store: Option<&NodeStore>,
    out: &mut String,
) {
    if let Some(store) = store {
        for (property, id) in [("grid-template-columns:", t.cols_id), ("grid-template-rows:", t.rows_id)] {
            if let Some(id) = id {
                write_template_tracks_decl(property, store, id, out);
            }
        }
        for (property, id) in [("grid-auto-columns:", t.auto_cols_id), ("grid-auto-rows:", t.auto_rows_id)] {
            if let Some(id) = id {
                write_auto_tracks_decl(property, store, id, out);
            }
        }
    }
    if let Some(flow) = t.auto_flow {
        write_decl("grid-auto-flow:", flow.keyword(), out);
    }
    if !t.has_gi {
        return;
    }
    for (property, line) in [
        ("grid-column-start:", GridItem::COLUMN_START),
        ("grid-column-end:", GridItem::COLUMN_END),
        ("grid-row-start:", GridItem::ROW_START),
        ("grid-row-end:", GridItem::ROW_END),
    ] {
        if prop_written(t.gim, line) {
            write_line_decl(property, line.get(t.giw), out);
        }
    }
}
