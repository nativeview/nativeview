//! Re-exports the single-source [`TextHighlights`] flat resource codec and highlight color policy
//! from `nativeview-tables` (stored on core `Visual::text_highlights`), plus a zero-alloc write-side
//! helper for updating a node's selection span without dropping non-selection highlights.

use nativeview_store::{NodeId, ResourceId, Transaction};
use nativeview_tables::tables::Visual;

pub use nativeview_tables::tables::{
    FIND_ACTIVE_FILL_DARK, FIND_ACTIVE_FILL_LIGHT, FIND_PASSIVE_FILL_DARK, FIND_PASSIVE_FILL_LIGHT,
    MAX_TEXT_HIGHLIGHT_SPANS, SELECTION_FILL_DARK, SELECTION_FILL_LIGHT, SELECTION_HANDLE_DARK,
    SELECTION_HANDLE_LIGHT, TEXT_HIGHLIGHT_FLAG_DARK_SCHEME, TEXT_HIGHLIGHT_FLAG_END_HANDLE,
    TEXT_HIGHLIGHT_FLAG_START_HANDLE, TextHighlightKind, TextHighlightSpan,
    TextHighlights, TextHighlightsView, resolve_highlight_color, selection_handle_color,
};

/// Updates `nid`'s `Visual::TEXT_HIGHLIGHTS` resource inside write transaction `tx`, replacing any
/// prior [`TextHighlightKind::Selection`] span with `sel_span` while preserving authored
/// non-selection spans (e.g. find-in-page matches). Reuses `scratch` for zero steady-state allocs.
pub fn update_selection_highlight(
    tx: &mut Transaction<'_>,
    nid: NodeId,
    sel_span: Option<TextHighlightSpan>,
    scratch: &mut Vec<TextHighlightSpan>,
) {
    scratch.clear();
    let existing_hl = tx
        .store()
        .try_row::<Visual>(nid)
        .map_or(ResourceId::NONE, |row| row.text_highlights());
    if !existing_hl.is_none()
        && let Some(view) = tx.store().resource::<TextHighlights>(existing_hl)
    {
        for sp in view.iter() {
            if sp.kind != TextHighlightKind::Selection {
                scratch.push(sp);
            }
        }
    }
    if let Some(sp) = sel_span {
        scratch.push(sp);
    }
    if scratch.is_empty() {
        if !existing_hl.is_none() {
            tx.edit::<Visual>(nid).text_highlights(None);
        }
    } else {
        tx.set_resource_with(nid, Visual::TEXT_HIGHLIGHTS, |out| {
            out.reserve(1 + scratch.len() * 4);
            out.push(scratch.len() as u32);
            for sp in scratch.iter() {
                out.push(sp.start_byte);
                out.push(sp.end_byte);
                out.push(u32::from(sp.kind as u8) | (u32::from(sp.flags) << 8));
                out.push(sp.color);
            }
            true
        });
    }
}
