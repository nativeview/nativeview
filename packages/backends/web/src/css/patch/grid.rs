//! Patched `GridLayout` / `GridItem` declarations.

use nativeview_store::NodeStore;
use nativeview_tables::tables::GridItem;

use super::{Patched, PatchedTables, PatchNodeCtx};
use crate::css::values::{write_auto_tracks_decl, write_placement_decl, write_template_tracks_decl};
use crate::css::{write_decl, Keyword};

pub(super) fn emit_grid_decls(
    t: &PatchedTables<'_>,
    store: Option<&NodeStore>,
    node: PatchNodeCtx<'_>,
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
    let item = Patched::<GridItem>::over(t.giw, t.gim, store, node.node_id);
    for (property, start, end) in [
        ("grid-column:", GridItem::COLUMN_START, GridItem::COLUMN_END),
        ("grid-row:", GridItem::ROW_START, GridItem::ROW_END),
    ] {
        if item.written(start).is_some() || item.written(end).is_some() {
            write_placement_decl(property, item.effective(start), item.effective(end), out);
        }
    }
}
