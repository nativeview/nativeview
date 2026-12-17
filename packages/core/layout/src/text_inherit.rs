//! Typography inheritance: one node's [`ResolvedTextStyle`] from its parent's and its own
//! explicit `Typography` fields, shared by every layout engine.

use nativeview_store::{NodeId, NodeStore};
use nativeview_tables::tables::Typography;

use crate::measure::{ResolvedStr, ResolvedTextStyle};

/// Resolves one node's inherited [`ResolvedTextStyle`] from its parent's resolved typography and
/// any explicit fields on `id`'s [`Typography`] row. Shared by every layout engine so invalid
/// (`< 0` or non-finite) sizes and spacings fall back identically across Taffy and Yoga.
#[inline]
pub fn resolve_inherited_text(
    store: &NodeStore,
    id: NodeId,
    mut parent: ResolvedTextStyle,
) -> ResolvedTextStyle {
    let Some(t) = store.try_row::<Typography>(id) else {
        return parent;
    };
    if t.is_color_explicit() {
        parent.color = store
            .semantic_color_bindings(id)
            .and_then(|b| store.resolve_semantic_color(id, b.text_color))
            .map(nativeview_store::Rgba::from)
            .unwrap_or_else(|| t.color());
    }
    let fs = t.font_size();
    if t.is_font_size_explicit() && fs.is_finite() && fs >= 0.0 {
        parent.font_size = fs;
    }
    if t.is_font_weight_explicit() {
        parent.font_weight = t.font_weight();
    }
    let lh = t.line_height();
    // `NaN` / `inf` / negative heights are invalid CSS: keep the inherited value.
    if t.is_line_height_explicit() && (lh.is_auto() || (lh.value().is_finite() && lh.value() >= 0.0)) {
        parent.line_height = lh;
    }
    let ls = t.letter_spacing();
    if t.is_letter_spacing_explicit() && ls.is_finite() {
        parent.letter_spacing = ls;
    }
    if t.is_font_family_explicit() {
        parent.font_family = ResolvedStr::new(store, t.font_family_span());
    }
    if t.is_max_lines_explicit() {
        parent.max_lines = t.max_lines().map_or(0, |n| u32::from(n.get()));
    }
    if t.is_font_style_explicit() {
        parent.font_style = t.font_style();
    }
    if t.is_white_space_explicit() {
        parent.white_space = t.white_space();
    }
    if t.is_word_break_explicit() {
        parent.word_break = t.word_break();
    }
    if t.is_overflow_wrap_explicit() {
        parent.overflow_wrap = t.overflow_wrap();
    }
    if t.is_text_align_explicit() {
        parent.text_align = t.text_align();
    }
    if t.is_text_decoration_explicit() {
        parent.text_decoration = t.text_decoration();
    }
    if t.is_text_transform_explicit() {
        parent.text_transform = t.text_transform();
    }
    if t.is_vertical_align_explicit() {
        parent.vertical_align = t.vertical_align();
    }
    if t.is_font_variations_explicit() {
        parent.font_variations = t.font_variations();
    }
    if t.is_text_overflow_explicit() {
        parent.text_overflow.mode = t.text_overflow();
    }
    if t.is_text_overflow_token_explicit() {
        parent.text_overflow.token = ResolvedStr::new(store, t.text_overflow_token_span());
    }
    parent.list.inherit(store, &t);
    parent
}
