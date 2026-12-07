//! Cross-browser CSS Anchor Positioning (`anchor-name`, `position-anchor`, `position-area`,
//! `position-try-fallbacks`) for `nv.overlay` nodes plus a cleanup-safe `getBoundingClientRect()`
//! and [`nativeview_layout::overlay::compute_overlay_position`] fallback on `wasm32` when native CSS
//! Anchor Positioning is unsupported or `OverlayFlags::AUTO_SIZE` is active.

use nativeview_abi::table::effect;
use nativeview_store::{ChangeSet, NodeId, NodeStore, NvTable, TableStorage};
use nativeview_tables::tables::{
    AnchorFlags, AnchorPlacement, AnchorSizeMatch, DebugId, Layout, Overlay, OverlayFlags,
    OverlayLayer, OverlayPlacement, Responsive, Side, Transform,
};

use crate::css::write_px;

/// Inline CSS properties managed by the JS anchor positioning fallback.
pub const FALLBACK_STYLE_PROPS: [&str; 10] = [
    "position",
    "position-area",
    "margin",
    "left",
    "top",
    "width",
    "height",
    "min-width",
    "max-width",
    "max-height",
];

/// The `data-nv-overlay` attribute value (`open` / `closed`) of an `Overlay` row, shared by SSR
/// and the live DOM; `None` (absent) without a row.
#[inline]
pub fn overlay_state_attr(ov: Option<&nativeview_tables::tables::OverlayRef<'_>>) -> Option<&'static str> {
    ov.map(|ov| if ov.options().contains(OverlayFlags::OPEN) { "open" } else { "closed" })
}

/// Sanitizes an arbitrary DOM `id` into a valid CSS `<dashed-ident>` (`--nv-a-<ident>`).
pub fn write_anchor_ident(raw_id: &str, out: &mut String) {
    crate::document_host::scope::write_scoped_anchor_ident(None, raw_id, out);
}

/// Sanitizes `raw_id` into a surface-scoped CSS `<dashed-ident>` (`--nv-a-[<scope>--]<ident>`).
pub fn write_anchor_ident_scoped(id_scope: Option<&str>, raw_id: &str, out: &mut String) {
    crate::document_host::scope::write_scoped_anchor_ident(id_scope, raw_id, out);
}

/// Maps [`OverlayPlacement`] to its exact CSS Anchor Positioning `position-area` value.
///
/// Centered placements use `span-all` (not `center`): a `center` area limits the containing
/// block to the anchor's own column/row, so content wider than a small trigger (a tooltip on a
/// 50px button) wraps word-by-word. `span-all` gives the whole track and defaults to
/// `anchor-center` alignment, keeping the overlay centered on the anchor.
#[inline]
pub const fn css_position_area(placement: OverlayPlacement) -> &'static str {
    match placement {
        OverlayPlacement::Top => "top span-all",
        OverlayPlacement::TopStart => "top span-right",
        OverlayPlacement::TopEnd => "top span-left",
        OverlayPlacement::Bottom => "bottom span-all",
        OverlayPlacement::BottomStart => "bottom span-right",
        OverlayPlacement::BottomEnd => "bottom span-left",
        OverlayPlacement::Left => "left span-all",
        OverlayPlacement::LeftStart => "left span-bottom",
        OverlayPlacement::LeftEnd => "left span-top",
        OverlayPlacement::Right => "right span-all",
        OverlayPlacement::RightStart => "right span-bottom",
        OverlayPlacement::RightEnd => "right span-top",
    }
}

/// Maps [`AnchorPlacement`] to its CSS `position-area` keyword (`"center"` for `Inset`).
#[inline]
pub const fn css_anchor_position_area(placement: AnchorPlacement) -> &'static str {
    match placement.to_overlay_placement() {
        Some(p) => css_position_area(p),
        None => "center",
    }
}

/// Emits `width:anchor-size(width);` / `height:anchor-size(height);` for `size_match`.
#[inline]
pub fn write_anchor_size_match_css(size_match: AnchorSizeMatch, out: &mut String) {
    if size_match.matches_width() {
        out.push_str("width:anchor-size(width);");
    }
    if size_match.matches_height() {
        out.push_str("height:anchor-size(height);");
    }
}

/// Returns `true` when `id` acts as a CSS `container-type: anchored` container (an open anchored
/// `Overlay` or an in-tree anchored node with `AnchorFlags::FLIP`).
#[inline]
pub fn is_anchored_query_container(store: &NodeStore, id: NodeId) -> bool {
    if let Some(ov) = store.try_row::<Overlay>(id) {
        let opts = ov.options();
        return opts.contains(OverlayFlags::OPEN) && !ov.anchor_id().is_empty();
    }
    store
        .try_row::<Responsive>(id)
        .is_some_and(|r| r.has_anchor_target() && r.anchor_flags().contains(AnchorFlags::FLIP))
}

/// Returns `true` when `dom_id` is referenced by at least one live [`Overlay::anchor_id`] in
/// `store` (O(1) zero-work fast path when no `Overlay` rows exist).
pub fn is_referenced_overlay_anchor(store: &NodeStore, dom_id: &str) -> bool {
    if dom_id.is_empty() {
        return false;
    }
    let Some(TableStorage {
        owners, row_count, ..
    }) = store.table_storage(Overlay::slot())
    else {
        return false;
    };
    if row_count == 0 {
        return false;
    }
    owners.iter().take(row_count).any(|&oid| {
        !oid.is_null()
            && store.is_live(oid)
            && store
                .try_row::<Overlay>(oid)
                .is_some_and(|ov| ov.anchor_id() == dom_id)
    })
}

/// Emits CSS Anchor Positioning declarations (`anchor-name` on referenced anchors; `position:fixed`,
/// `position-anchor`, `position-area`, `position-try-fallbacks`, anchor-facing offset margin, or
/// closed hiding on [`Overlay`] nodes).
pub fn write_overlay_anchor_css(store: &NodeStore, id: NodeId, out: &mut String) {
    write_overlay_anchor_css_scoped(store, id, None, out);
}

/// Same as [`write_overlay_anchor_css`], prefixing anchor names with `id_scope` when `Some` so
/// sibling/nested surfaces never collide even in browsers lacking `anchor-scope`.
pub fn write_overlay_anchor_css_scoped(
    store: &NodeStore,
    id: NodeId,
    id_scope: Option<&str>,
    out: &mut String,
) {
    let resp = store.try_row::<Responsive>(id);
    let mut emitted_anchor_name = false;
    if let Some(ref r) = resp {
        let aname = r.anchor_name();
        if !aname.is_empty() {
            out.push_str("anchor-name:");
            write_anchor_ident_scoped(id_scope, aname, out);
            out.push(';');
            emitted_anchor_name = true;
        }
        if r.is_anchor_scope_all() {
            out.push_str("anchor-scope:all;");
        }
    }
    if !emitted_anchor_name && let Some(dbg) = store.try_row::<DebugId>(id) {
        let dom_id = dbg.id();
        if is_referenced_overlay_anchor(store, dom_id) {
            out.push_str("anchor-name:");
            write_anchor_ident_scoped(id_scope, dom_id, out);
            out.push(';');
        }
    }
    let Some(ov) = store.try_row::<Overlay>(id) else {
        if let Some(ref r) = resp
            && r.has_anchor_target()
        {
            out.push_str("position-anchor:");
            write_anchor_ident_scoped(id_scope, r.anchor_target(), out);
            out.push_str(";position-area:");
            out.push_str(css_anchor_position_area(r.anchor_placement()));
            out.push(';');
            write_anchor_size_match_css(r.anchor_size_match(), out);
            if let Some(ov_pl) = r.anchor_placement().to_overlay_placement() {
                let off = r.anchor_offset_px();
                if off.is_finite() && off != 0.0 {
                    out.push_str(match ov_pl.side() {
                        Side::Top => "margin-bottom:",
                        Side::Bottom => "margin-top:",
                        Side::Left => "margin-right:",
                        Side::Right => "margin-left:",
                    });
                    write_px(off, out);
                    out.push(';');
                }
            }
            if r.anchor_flags().contains(AnchorFlags::FLIP) {
                out.push_str("position-try-fallbacks:flip-block,flip-inline,flip-block flip-inline;");
            }
        }
        return;
    };
    let opts = ov.options();
    if !opts.contains(OverlayFlags::OPEN) {
        out.push_str("display:none;");
        return;
    }
    out.push_str("position:fixed;");
    let anchor_id = ov.anchor_id();
    if !anchor_id.is_empty() {
        out.push_str("position-anchor:");
        write_anchor_ident_scoped(id_scope, anchor_id, out);
        out.push_str(";position-area:");
        out.push_str(css_position_area(ov.placement()));
        out.push(';');
        write_anchor_size_match_css(ov.size_match(), out);
        let off = ov.offset_px();
        if off.is_finite() && off != 0.0 {
            let prop = match ov.placement().side() {
                Side::Top => "margin-bottom:",
                Side::Bottom => "margin-top:",
                Side::Left => "margin-right:",
                Side::Right => "margin-left:",
            };
            out.push_str(prop);
            write_px(off, out);
            out.push(';');
        }
        if opts.contains(OverlayFlags::FLIP) {
            out.push_str("position-try-fallbacks:flip-block,flip-inline,flip-block flip-inline;");
        }
        let auto_size = opts.contains(OverlayFlags::AUTO_SIZE);
        if auto_size {
            out.push_str("min-width:anchor-size(width);");
        }
        write_viewport_clamped_overlay_bounds(store, id, 16, !auto_size, out);
    } else if ov.layer() == OverlayLayer::Modal {
        let layout = store.try_row::<Layout>(id);
        let has_explicit_inset = layout.as_ref().is_some_and(|l| {
            !l.inset_top().is_auto()
                || !l.inset_right().is_auto()
                || !l.inset_bottom().is_auto()
                || !l.inset_left().is_auto()
        });
        if !has_explicit_inset {
            out.push_str("inset:16px;margin:auto;");
            if layout.as_ref().is_none_or(|l| l.width().is_auto()) {
                out.push_str("width:fit-content;");
            }
            if layout.as_ref().is_none_or(|l| l.height().is_auto()) {
                out.push_str("height:fit-content;");
            }
            write_viewport_clamped_overlay_bounds(store, id, 32, true, out);
        }
    }
}

fn write_clamped_axis(len: Option<nativeview_store::Length>, prop: &str, vp: &str, margin_px: u32, out: &mut String) {
    use core::fmt::Write as _;
    match len {
        Some(l) if l.is_points() => {
            let _ = write!(out, "{prop}:min(");
            write_px(l.value(), out);
            let _ = write!(out, ",calc(100{vp} - {margin_px}px));");
        }
        Some(l) if l.is_percent() => {
            let _ = write!(out, "{prop}:min(");
            crate::css::write_compact_length(l, out);
            let _ = write!(out, ",calc(100{vp} - {margin_px}px));");
        }
        _ => {
            let _ = write!(out, "{prop}:calc(100{vp} - {margin_px}px);");
        }
    }
}

fn write_viewport_clamped_overlay_bounds(store: &NodeStore, id: NodeId, margin_px: u32, clamp_min_width: bool, out: &mut String) {
    use core::fmt::Write as _;
    use nativeview_tables::tables::{Overflow, Visual};

    let layout = store.try_row::<Layout>(id);
    write_clamped_axis(layout.as_ref().map(|l| l.max_width()), "max-width", "vw", margin_px, out);
    write_clamped_axis(layout.as_ref().map(|l| l.max_height()), "max-height", "dvh", margin_px, out);
    if clamp_min_width && let Some(l) = layout.as_ref().map(|l| l.min_width()) && l.is_points() && l.value() > 0.0 {
        out.push_str("min-width:min(");
        write_px(l.value(), out);
        let _ = write!(out, ",calc(100vw - {margin_px}px));");
    }
    if !store.try_row::<Visual>(id).is_some_and(|v| v.overflow_y() != Overflow::Visible) {
        out.push_str("overflow-y:auto;");
    }
}

/// Clamps a computed viewport `max-height` against the node's `NodeStore` `Layout::max_height`
/// without reading computed styles back from the DOM ([INV:web-no-dom-readback]).
pub fn clamp_overlay_max_height(
    computed: Option<f32>,
    author_max_height: nativeview_store::Length,
    viewport_h: f32,
) -> Option<f32> {
    let mh = computed?;
    let author = if author_max_height.is_points() {
        Some(author_max_height.value())
    } else if author_max_height.is_percent() && viewport_h.is_finite() && viewport_h > 0.0 {
        Some((viewport_h * author_max_height.value()) / 100.0)
    } else {
        None
    }
    .filter(|v| v.is_finite() && *v > 0.0);
    Some(author.map_or(mh, |a| mh.min(a)))
}

/// Pure decision for whether an open anchored [`Overlay`] requires the JS
/// `getBoundingClientRect()` + `compute_overlay_position` positioning pass.
#[inline]
pub const fn needs_js_anchor_fallback(
    supports_css_anchor: bool,
    has_anchor: bool,
    opts: OverlayFlags,
) -> bool {
    has_anchor
        && opts.contains(OverlayFlags::OPEN)
        && (!supports_css_anchor || opts.contains(OverlayFlags::AUTO_SIZE))
}

/// Pure gate deciding whether a committed frame can affect anchored overlay fallback geometry.
///
/// Prevents unrelated 120 Hz `COMPOSITE`-only animations (`opacity`, `z_index`, or transforms on
/// non-anchor subtrees) from forcing synchronous `getBoundingClientRect()` reflows.
pub fn should_reposition_overlay_anchors(
    has_fallback_entries: bool,
    fallback_dirty: bool,
    scroll_synced: bool,
    store: &NodeStore,
    changes: &ChangeSet,
    anchor_targets: &nativeview_abi::hash::HashMap<NodeId, NodeId>,
) -> bool {
    if !has_fallback_entries {
        return false;
    }
    if fallback_dirty
        || scroll_synced
        || !changes.created.is_empty()
        || !changes.removed.is_empty()
        || !changes.children.is_empty()
        || (changes.effects_union() & (effect::LAYOUT | effect::MEASURE | effect::REALIZE)) != 0
        || changes.table(Overlay::slot()).is_some()
        || changes.table(Responsive::slot()).is_some()
        || changes.table(DebugId::slot()).is_some()
    {
        return true;
    }
    if let Some(tf_tc) = changes.table(Transform::slot()) {
        let tf_touched =
            |nid: NodeId| tf_tc.nodes.contains(&nid) || tf_tc.detached.contains(&nid);
        for &anchor_id in anchor_targets.values() {
            let mut cur = Some(anchor_id);
            for _ in 0..nativeview_layout::MAX_TREE_DEPTH {
                let Some(nid) = cur else {
                    break;
                };
                if tf_touched(nid) {
                    return true;
                }
                cur = store.parent(nid).filter(|&p| p != nid);
            }
        }
    }
    false
}

#[cfg(target_arch = "wasm32")]
pub(crate) use crate::wasm::anchor_fallback::OverlayAnchorFallbackManager;

#[cfg(test)]
mod tests {
    use nativeview_store::{ChangeSet, NodeId, NodeStore};
    use nativeview_tables::tables::{Overlay, OverlayFlags, OverlayLayer, OverlayPlacement};

    use super::{clamp_overlay_max_height, needs_js_anchor_fallback, write_overlay_anchor_css};

    #[test]
    fn clamp_overlay_max_height_respects_author_cap_and_handles_none() {
        use nativeview_store::Length;
        // Author point cap tighter than viewport space -> author cap wins.
        assert_eq!(clamp_overlay_max_height(Some(500.0), Length::points(280.0), 840.0), Some(280.0));
        // Viewport space tighter than author percent cap (`80%` of 840px = 672px).
        assert_eq!(clamp_overlay_max_height(Some(320.0), Length::percent(80.0), 840.0), Some(320.0));
        // Author percent cap tighter than viewport space (`30%` of 800px = 240px).
        assert_eq!(clamp_overlay_max_height(Some(410.0), Length::percent(30.0), 800.0), Some(240.0));
        // Author `AUTO` or zero falls back to computed viewport clamp.
        assert_eq!(clamp_overlay_max_height(Some(410.0), Length::AUTO, 840.0), Some(410.0));
        assert_eq!(clamp_overlay_max_height(Some(410.0), Length::points(0.0), 840.0), Some(410.0));
        // Non-AUTO_SIZE (`None`) stays `None`.
        assert_eq!(clamp_overlay_max_height(None, Length::points(280.0), 840.0), None);
        // AUTO_SIZE always engages fallback even when CSS Anchor Positioning is supported.
        assert!(needs_js_anchor_fallback(
            true,
            true,
            OverlayFlags::OPEN | OverlayFlags::AUTO_SIZE
        ));
        assert!(!needs_js_anchor_fallback(true, true, OverlayFlags::OPEN));
    }

    #[test]
    fn auto_size_anchored_overlay_emits_min_width_anchor_size_css() {
        let mut store = NodeStore::new();
        let mut changes = ChangeSet::default();
        let (auto_node, plain_node) = {
            let mut tx = store.tx();
            let auto_node = tx.create();
            tx.edit::<Overlay>(auto_node)
                .layer(OverlayLayer::Popover)
                .placement(OverlayPlacement::BottomStart)
                .anchor_id("cb-input")
                .options(OverlayFlags::OPEN | OverlayFlags::FLIP | OverlayFlags::AUTO_SIZE);
            let plain_node = tx.create();
            tx.edit::<Overlay>(plain_node)
                .layer(OverlayLayer::Popover)
                .placement(OverlayPlacement::BottomStart)
                .anchor_id("pop-trig")
                .options(OverlayFlags::OPEN | OverlayFlags::FLIP);
            tx.set_children(NodeId::ROOT, &[auto_node, plain_node]);
            tx.commit_into(&mut changes);
            (auto_node, plain_node)
        };

        let mut css_auto = String::new();
        write_overlay_anchor_css(&store, auto_node, &mut css_auto);
        assert!(
            css_auto.contains("min-width:anchor-size(width);"),
            "AUTO_SIZE anchored overlay must emit min-width:anchor-size(width), got: {css_auto}"
        );

        let mut css_plain = String::new();
        write_overlay_anchor_css(&store, plain_node, &mut css_plain);
        assert!(
            !css_plain.contains("min-width:anchor-size(width);"),
            "non-AUTO_SIZE overlay must not emit min-width:anchor-size(width), got: {css_plain}"
        );
        assert!(
            css_plain.contains("max-width:calc(100vw - 16px);")
                && css_plain.contains("max-height:calc(100dvh - 16px);")
                && css_plain.contains("overflow-y:auto;"),
            "anchored overlay must emit viewport max-width/max-height/overflow-y clamps, got: {css_plain}"
        );
    }
}
