//! Cross-browser CSS Anchor Positioning (`anchor-name`, `position-anchor`, `position-area`,
//! `position-try-fallbacks`) for `nv.overlay` nodes plus a cleanup-safe `getBoundingClientRect()`
//! and [`nativeview_layout::overlay::compute_overlay_position`] fallback on `wasm32` when native CSS
//! Anchor Positioning is unsupported or `OverlayFlags::AUTO_SIZE` is active.

use nativeview_abi::table::effect;
use nativeview_layout::AnchoredFallbackSubtreeRules;
use nativeview_store::{ChangeSet, NodeId, NodeStore, NvTable, TableStorage};
use nativeview_tables::tables::{
    AnchorFallbackKind, AnchorFlags, AnchorSizeMatch, DebugId, Display, Layout, Overlay,
    OverlayFlags, OverlayLayer, OverlayPlacement, Position, Responsive, Side, Transform,
};

use crate::css::write_px;

/// Result of synchronizing a node with the Web JS anchor fallback manager.
#[cfg(any(target_arch = "wasm32", test))]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum FallbackSyncState {
    /// Node is not (and was not) positioned by the JS fallback.
    Inactive,
    /// Node just exited the JS fallback (its fallback inline properties were removed).
    Exited,
    /// Node is positioned by the JS fallback (`was_active` is `true` on updates/retargets).
    Active { was_active: bool },
}

/// Last inline positioning values written by the Web JS anchor fallback (pure Rust cache so
/// author `style` rewrites never need DOM readback `[INV:web-no-dom-readback]`).
#[cfg(target_arch = "wasm32")]
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub(crate) struct FallbackInlineCache {
    pub(crate) is_fixed: bool,
    pub(crate) left: f32,
    pub(crate) top: f32,
    pub(crate) width: Option<f32>,
    pub(crate) height: Option<f32>,
    pub(crate) min_width: Option<f32>,
    pub(crate) max_width: Option<f32>,
    pub(crate) max_height: Option<f32>,
}

/// How live DOM sync should handle the `style` attribute for an anchor-fallback node.
#[cfg(any(target_arch = "wasm32", test))]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum FallbackStyleAction {
    /// Author `style` is unchanged while fallback owns inline positioning: leave DOM `style` alone.
    Skip,
    /// Rewrite the whole `style` attribute from author inline CSS.
    RewriteWhole,
    /// Author `style` changed while fallback is active: write author `style`, then re-apply cached
    /// fallback inline properties so `left`/`top`/`width`/`height` are never wiped before Phase 1.
    RewriteAndReapplyFallback,
}

/// Converts viewport `(tx, ty)` into `offsetParent` scrolled padding-box coords (LTR & RTL).
#[inline]
#[allow(clippy::too_many_arguments)]
pub fn offset_parent_local_pos(
    tx: f32, ty: f32, op_l: f32, op_t: f32, cl: f32, ct: f32, sl: f32, st: f32,
) -> (f32, f32) {
    (tx - (op_l + cl - sl), ty - (op_t + ct - st))
}

/// Decides how `element.rs` should sync `CoreAttr::Style` given `state` and whether author `style`
/// changed since the shadow's last write.
#[cfg(any(target_arch = "wasm32", test))]
#[inline]
pub(crate) const fn fallback_style_sync_action(
    state: FallbackSyncState,
    author_style_changed: bool,
) -> FallbackStyleAction {
    match (state, author_style_changed) {
        (FallbackSyncState::Exited, _) => FallbackStyleAction::RewriteWhole,
        (FallbackSyncState::Active { was_active: true }, false) => FallbackStyleAction::Skip,
        (FallbackSyncState::Active { was_active: true }, true) => {
            FallbackStyleAction::RewriteAndReapplyFallback
        }
        (_, false) => FallbackStyleAction::Skip,
        (_, true) => FallbackStyleAction::RewriteWhole,
    }
}

/// Emits explicit CSS `anchor()` inset declarations (`position-area:none!important;` + `top`/
/// `bottom`/`left`/`right` and optional centering `translate`) for an adjacent [`OverlayPlacement`]
/// so CSS `transition: inset` glides smoothly on anchor retargets instead of snapping discrete
/// `position-area`.
pub fn write_adjacent_anchor_inset_css(placement: OverlayPlacement, out: &mut String) {
    out.push_str("position-area:none!important;");
    out.push_str(match placement {
        OverlayPlacement::Top => "bottom:anchor(top);left:anchor(center);translate:-50% 0;",
        OverlayPlacement::TopStart => "bottom:anchor(top);left:anchor(left);",
        OverlayPlacement::TopEnd => "bottom:anchor(top);right:anchor(right);",
        OverlayPlacement::Bottom => "top:anchor(bottom);left:anchor(center);translate:-50% 0;",
        OverlayPlacement::BottomStart => "top:anchor(bottom);left:anchor(left);",
        OverlayPlacement::BottomEnd => "top:anchor(bottom);right:anchor(right);",
        OverlayPlacement::Left => "right:anchor(left);top:anchor(center);translate:0 -50%;",
        OverlayPlacement::LeftStart => "right:anchor(left);top:anchor(top);",
        OverlayPlacement::LeftEnd => "right:anchor(left);bottom:anchor(bottom);",
        OverlayPlacement::Right => "left:anchor(right);top:anchor(center);translate:0 -50%;",
        OverlayPlacement::RightStart => "left:anchor(right);top:anchor(top);",
        OverlayPlacement::RightEnd => "left:anchor(right);bottom:anchor(bottom);",
    });
}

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

/// Lowercase CSS side keyword (`"top"`, `"bottom"`, `"left"`, `"right"`) for Web attributes.
#[inline]
pub const fn side_css_keyword(side: Side) -> &'static str {
    match side {
        Side::Top => "top",
        Side::Bottom => "bottom",
        Side::Left => "left",
        Side::Right => "right",
    }
}

/// Compact `data-nv-anchor-fallback` DOM attribute token (no spaces).
#[inline]
pub const fn fallback_kind_attr_value(kind: AnchorFallbackKind) -> &'static str {
    match kind {
        AnchorFallbackKind::None => "none",
        AnchorFallbackKind::FlipBlock => "flip-block",
        AnchorFallbackKind::FlipInline => "flip-inline",
        AnchorFallbackKind::FlipBoth => "flip-both",
    }
}

/// Scopes an anchor DOM `id` for the current surface (`[INV:web-multi-surface-isolation]`).
#[inline]
pub fn scoped_anchor_dom_id<'a>(
    id_scope: Option<&str>,
    anchor_id: &'a str,
) -> std::borrow::Cow<'a, str> {
    crate::document_host::scope::scope_dom_id(id_scope, anchor_id)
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

/// Emits anchor-facing offset margin (`margin-top`/`bottom`/`left`/`right`) for `side` when `off`
/// is finite and non-zero (single shared table for both `Overlay` and in-tree `Responsive`).
#[inline]
fn write_anchor_offset_margin(side: Side, off: f32, out: &mut String) {
    if !off.is_finite() || off == 0.0 {
        return;
    }
    out.push_str(match side {
        Side::Top => "margin-bottom:",
        Side::Bottom => "margin-top:",
        Side::Left => "margin-right:",
        Side::Right => "margin-left:",
    });
    write_px(off, out);
    out.push(';');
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
/// `Overlay` or an eligible in-tree positioned anchored node).
#[inline]
pub fn is_anchored_query_container(store: &NodeStore, id: NodeId) -> bool {
    if let Some(ov) = store.try_row::<Overlay>(id) {
        let opts = ov.options();
        return opts.contains(OverlayFlags::OPEN) && !ov.anchor_id().is_empty();
    }
    if store
        .try_row::<Responsive>(id)
        .is_some_and(|r| r.has_anchor_target())
    {
        let layout = store.try_row::<Layout>(id);
        let pos = layout.as_ref().map_or(Position::Static, |l| l.position());
        let disp = layout.as_ref().map_or(Display::Flex, |l| l.display());
        return matches!(pos, Position::Absolute | Position::Fixed)
            && !matches!(disp, Display::None | Display::Contents);
    }
    false
}

/// Returns `true` when `dom_id` is referenced by at least one live [`Overlay::anchor_id`] or
/// [`Responsive::anchor_target`] in `store`.
pub fn is_referenced_overlay_anchor(store: &NodeStore, dom_id: &str) -> bool {
    if dom_id.is_empty() {
        return false;
    }
    let matches_in = |slot, pred: fn(&NodeStore, NodeId, &str) -> bool| {
        store.table_storage(slot).is_some_and(|TableStorage { owners, row_count, .. }| {
            owners.iter().take(row_count).any(|&id| !id.is_null() && store.is_live(id) && pred(store, id, dom_id))
        })
    };
    matches_in(Overlay::slot(), |s, id, target| s.try_row::<Overlay>(id).is_some_and(|ov| ov.anchor_id() == target))
        || matches_in(Responsive::slot(), |s, id, target| s.try_row::<Responsive>(id).is_some_and(|r| r.anchor_target() == target))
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
    let aname = resp.as_ref().map_or("", |r| r.anchor_name());
    let dom_anchor = store
        .try_row::<DebugId>(id)
        .map(|d| d.id())
        .filter(|dom_id| !dom_id.is_empty() && *dom_id != aname && is_referenced_overlay_anchor(store, dom_id));
    if !aname.is_empty() || dom_anchor.is_some() {
        out.push_str("anchor-name:");
        if !aname.is_empty() {
            write_anchor_ident_scoped(id_scope, aname, out);
            if dom_anchor.is_some() {
                out.push(',');
            }
        }
        if let Some(dom_id) = dom_anchor {
            write_anchor_ident_scoped(id_scope, dom_id, out);
        }
        out.push(';');
    }
    if resp.as_ref().is_some_and(|r| r.is_anchor_scope_all()) {
        out.push_str("anchor-scope:all;");
    }
    let Some(ov) = store.try_row::<Overlay>(id) else {
        if let Some(ref r) = resp
            && r.has_anchor_target()
        {
            out.push_str("position-anchor:");
            write_anchor_ident_scoped(id_scope, r.anchor_target(), out);
            out.push(';');
            match r.anchor_placement().adjacent() {
                None => {
                    // Align top-left identically to Native & Web JS even when `size_match != Both`.
                    out.push_str("top:anchor(top);left:anchor(left);");
                }
                Some(ov_pl) => {
                    out.push_str("position-area:");
                    out.push_str(css_position_area(ov_pl));
                    out.push(';');
                    write_anchor_offset_margin(ov_pl.side(), r.anchor_offset_px(), out);
                }
            }
            write_anchor_size_match_css(r.anchor_size_match(), out);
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
        write_anchor_offset_margin(ov.placement().side(), ov.offset_px(), out);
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

/// Pure decision for whether descendant `@container anchored(fallback: ...)` / `Side*` rules
/// require the JS fallback manager to publish `data-nv-anchor-fallback` / `data-nv-anchor-side`:
/// - `Side*` queries always need JS attributes (no native CSS `anchored()` side keyword yet,
///   including Chrome 143+).
/// - Tactic queries (`FlipBlock`, `FlipInline`, `FlipBoth`, `None`, `Any`) need JS attributes ONLY
///   when the browser lacks native `container-type: anchored`.
/// - When no descendant queries fallback at all, CSS Anchor Positioning browsers stay 100% CSS.
#[inline]
pub const fn needs_js_anchored_fallback_state(
    supports_css_anchored_queries: bool,
    fb_rules: AnchoredFallbackSubtreeRules,
) -> bool {
    fb_rules.has_side_rules || (fb_rules.has_tactic_rules && !supports_css_anchored_queries)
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

        // Chrome 143+ (supports_css_anchored_queries = true): tactic-only stays pure CSS, Side* activates JS.
        use nativeview_layout::AnchoredFallbackSubtreeRules;
        let none = AnchoredFallbackSubtreeRules::default();
        let tactic_only = AnchoredFallbackSubtreeRules {
            has_tactic_rules: true,
            has_side_rules: false,
            has_layout_rules: false,
        };
        let side_only = AnchoredFallbackSubtreeRules {
            has_tactic_rules: false,
            has_side_rules: true,
            has_layout_rules: false,
        };
        assert!(!super::needs_js_anchored_fallback_state(true, none));
        assert!(!super::needs_js_anchored_fallback_state(true, tactic_only));
        assert!(super::needs_js_anchored_fallback_state(true, side_only));
        // Chrome 125-142 / Safari 26 (supports_css_anchored_queries = false): no rules stays pure CSS!
        assert!(!super::needs_js_anchored_fallback_state(false, none));
        assert!(super::needs_js_anchored_fallback_state(false, tactic_only));
        assert!(super::needs_js_anchored_fallback_state(false, side_only));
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

    #[test]
    fn fallback_style_sync_preserves_inline_on_retarget_and_reapplies_on_author_change() {
        use super::{
            fallback_style_sync_action, write_adjacent_anchor_inset_css, FallbackStyleAction,
            FallbackSyncState,
        };

        // Active retarget with unchanged author style must NOT touch DOM `style` (prevents snap).
        assert_eq!(
            fallback_style_sync_action(FallbackSyncState::Active { was_active: true }, false),
            FallbackStyleAction::Skip
        );
        // Active retarget with changed author style rewrites author CSS and re-applies cached fallback.
        assert_eq!(
            fallback_style_sync_action(FallbackSyncState::Active { was_active: true }, true),
            FallbackStyleAction::RewriteAndReapplyFallback
        );
        // First enter only writes when author style changed; exit always rewrites whole.
        assert_eq!(
            fallback_style_sync_action(FallbackSyncState::Active { was_active: false }, false),
            FallbackStyleAction::Skip
        );
        assert_eq!(
            fallback_style_sync_action(FallbackSyncState::Active { was_active: false }, true),
            FallbackStyleAction::RewriteWhole
        );
        assert_eq!(
            fallback_style_sync_action(FallbackSyncState::Exited, false),
            FallbackStyleAction::RewriteWhole
        );
        assert_eq!(
            fallback_style_sync_action(FallbackSyncState::Inactive, false),
            FallbackStyleAction::Skip
        );
        assert_eq!(
            fallback_style_sync_action(FallbackSyncState::Inactive, true),
            FallbackStyleAction::RewriteWhole
        );

        // All 12 adjacent placements emit `position-area:none!important;` + explicit `anchor()`.
        for pl in [
            OverlayPlacement::Top, OverlayPlacement::TopStart, OverlayPlacement::TopEnd,
            OverlayPlacement::Bottom, OverlayPlacement::BottomStart, OverlayPlacement::BottomEnd,
            OverlayPlacement::Left, OverlayPlacement::LeftStart, OverlayPlacement::LeftEnd,
            OverlayPlacement::Right, OverlayPlacement::RightStart, OverlayPlacement::RightEnd,
        ] {
            let mut css = String::new();
            write_adjacent_anchor_inset_css(pl, &mut css);
            assert!(css.starts_with("position-area:none!important;"), "{pl:?}: {css}");
            assert!(css.contains("anchor("), "{pl:?}: {css}");
        }
    }
}
