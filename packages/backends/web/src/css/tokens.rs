//! Web CSS custom property (`--nv-*`) emission for store-native [`nativeview_store::TokenTable`]
//! palettes (`:root` and nested `[data-nv-theme="<id>"]`) and `var(--nv-*)` / `color-mix(...)`
//! lowering for bound [`SemanticColorSlot`] channels.

use core::fmt::Write as _;

use nativeview_abi::ColorRgba;
use nativeview_store::{
    sanitize_theme_attr_id, NodeStore, SemanticColorSlot, SEMANTIC_COLOR_COUNT,
};
use nativeview_tables::style::semantic::SemanticColor;

use super::WriteCss;

/// Writes `var(--nv-<role>)` (or `color-mix(in srgb,var(--nv-<role>) <pct>%,transparent)` when an
/// alpha multiplier is encoded) into `out`. Returns `false` when `slot` is unbound.
#[inline]
pub(crate) fn write_semantic_color_var(slot: SemanticColorSlot, out: &mut String) -> bool {
    let Some(idx) = slot.role_index() else {
        return false;
    };
    let name = SemanticColor::NAMES[idx as usize];
    if let Some(alpha_u8) = slot.alpha_u8() {
        let pct = (u32::from(alpha_u8) * 100 + 127) / 255;
        out.push_str("color-mix(in srgb,var(--nv-");
        out.push_str(name);
        let _ = write!(out, ") {pct}%,transparent)");
    } else {
        out.push_str("var(--nv-");
        out.push_str(name);
        out.push(')');
    }
    true
}

/// Appends `--nv-<role>:<css-color>;` declarations for every role in `colors` that differs from
/// `parent` (or every role when `parent` is `None`). Returns `true` when at least one declaration
/// was emitted.
pub(crate) fn write_palette_decls(
    colors: &[ColorRgba; SEMANTIC_COLOR_COUNT],
    parent: Option<&[ColorRgba; SEMANTIC_COLOR_COUNT]>,
    out: &mut String,
) -> bool {
    let mut wrote = false;
    for (idx, &color) in colors.iter().enumerate() {
        if parent.is_some_and(|p| p[idx] == color) {
            continue;
        }
        out.push_str("--nv-");
        out.push_str(SemanticColor::NAMES[idx]);
        out.push(':');
        color.write_css(out);
        out.push(';');
        wrote = true;
    }
    wrote
}

/// Formats `(selector, declarations)` rules for the root palette (`:root`) and every live nested
/// scoped palette (`[data-nv-theme="<sanitized-id>"]`, emitting only tokens differing from its
/// parent palette).
pub(crate) fn format_token_palette_rules(store: &NodeStore) -> Vec<(String, String)> {
    let tokens = store.tokens();
    let mut out = Vec::new();
    if let Some(root) = tokens.root_palette() {
        let mut decls = String::with_capacity(SEMANTIC_COLOR_COUNT * 24);
        if write_palette_decls(&root.colors, None, &mut decls) {
            out.push((String::from(":root"), decls));
        }
    }
    for scoped in tokens.scoped_palettes() {
        let Some(clean_id) = sanitize_theme_attr_id(&scoped.attr_id) else {
            continue;
        };
        let parent_colors = scoped
            .parent
            .and_then(|pid| tokens.palette(pid))
            .map(|p| &p.colors);
        let mut decls = String::with_capacity(256);
        if write_palette_decls(&scoped.colors, parent_colors, &mut decls) {
            let mut selector = String::with_capacity(clean_id.len() + 18);
            selector.push_str("[data-nv-theme=\"");
            selector.push_str(&clean_id);
            selector.push_str("\"]");
            out.push((selector, decls));
        }
    }
    out
}
