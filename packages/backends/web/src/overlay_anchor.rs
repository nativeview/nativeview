//! Cross-browser CSS Anchor Positioning (`anchor-name`, `position-anchor`, `position-area`,
//! `position-try-fallbacks`) for `nv.overlay` nodes plus a cleanup-safe `getBoundingClientRect()`
//! and [`nativeview_layout::overlay::compute_overlay_position`] fallback on `wasm32` when native CSS
//! Anchor Positioning is unsupported or `OverlayFlags::AUTO_SIZE` is active.

use nativeview_abi::table::effect;
use nativeview_layout::AnchoredFallbackSubtreeRules;
use nativeview_layout::overlay::{Rect, Size};
use nativeview_store::{ChangeSet, Length, NodeId, NodeStore, NvTable, TableStorage};
use nativeview_tables::tables::{
    AnchorFallbackKind, AnchorFlags, AnchorSizeMatch, DebugId, Display, Layout, LayoutRef, Overlay,
    OverlayFlags, OverlayLayer, OverlayPlacement, Position, Responsive, Side, Transform,
};

use crate::css::{stacked, write_px};

/// Result of synchronizing a node with the Web JS anchor fallback manager.
#[cfg(any(target_arch = "wasm32", test))]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum FallbackSyncState {
    /// Node is not (and was not) positioned by the JS fallback.
    Inactive,
    /// Its inline properties were removed: the node left the JS fallback, or begins anew with others.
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
pub const FALLBACK_STYLE_PROPS: [&str; 12] = [
    "position",
    "position-area",
    "margin",
    "left",
    "top",
    "right",
    "bottom",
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
    let is_stacked = resp.as_ref().is_some_and(|r| r.has_anchor_target())
        && stacked::is_stacked(store, id)
        && !store.has::<Overlay>(id);
    let is_named_for_stack = is_stacked || stacked::holds_stack(store, id);
    if !aname.is_empty() || dom_anchor.is_some() || is_named_for_stack {
        out.push_str("anchor-name:");
        for name in [Some(aname).filter(|name| !name.is_empty()), dom_anchor].into_iter().flatten() {
            write_anchor_ident_scoped(id_scope, name, out);
            out.push(',');
        }
        if is_named_for_stack {
            stacked::write_name(id, out);
        } else {
            out.pop();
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
                None if is_stacked => stacked::write_top(store, id, r.anchor_offset_px(), out),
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
    } else if let Some(layout) = layout_on_surface(store, id) {
        // `position:fixed` alone would take the window, and a surface can be anywhere in a page.
        out.push_str("position-anchor:--nv-surface;position-area:center;justify-self:");
        out.push_str(area_side(layout.inset_left().is_auto(), layout.inset_right().is_auto(), ["unsafe left", "unsafe right"]));
        out.push_str(";align-self:");
        out.push_str(area_side(layout.inset_top().is_auto(), layout.inset_bottom().is_auto(), ["unsafe start", "unsafe end"]));
        out.push(';');
    }
}

/// The layout of an open overlay without an anchor whose insets are those of its surface, as on every other host.
pub fn layout_on_surface(store: &NodeStore, id: NodeId) -> Option<LayoutRef<'_>> {
    let overlay = store.try_row::<Overlay>(id)?;
    let has_own_place = overlay.layer() == OverlayLayer::Modal || !overlay.anchor_id().is_empty();
    let is_open = overlay.options().contains(OverlayFlags::OPEN);
    store.try_row::<Layout>(id).filter(|layout| is_open && !has_own_place && layout.position() == Position::Absolute)
}

/// The insets and the size of such an overlay, on both axes: `[left, right, width]` and `[top, bottom, height]`.
pub type SurfaceBox = [[Length; 3]; 2];

/// Its [`SurfaceBox`].
pub fn surface_box(layout: &LayoutRef<'_>) -> SurfaceBox {
    [
        [layout.inset_left(), layout.inset_right(), layout.width()],
        [layout.inset_top(), layout.inset_bottom(), layout.height()],
    ]
}

/// Where it stands in the window, for a browser without CSS anchor positioning: its left top corner, and its width and
/// height where they follow the surface. `size` is how large it is now.
pub fn place_on_surface(surface: Rect, size: Size, of: SurfaceBox) -> ((f32, f32), [Option<f32>; 2]) {
    let place = |at: f32, room: f32, size: f32, [start, end, len]: [Length; 3]| {
        let own = match (start.resolve(room), end.resolve(room)) {
            (Some(start), Some(end)) if len.is_auto() => Some((room - start - end).max(0.0)),
            _ if len.is_percent() => len.resolve(room),
            _ => None,
        };
        let from_start = match (start.resolve(room), end.resolve(room)) {
            (None, Some(end)) => room - end - own.unwrap_or(size),
            (start, _) => start.unwrap_or(0.0),
        };
        (at + from_start, own)
    };
    let (x, width) = place(surface.x, surface.width, size.width, of[0]);
    let (y, height) = place(surface.y, surface.height, size.height, of[1]);
    ((x, y), [width, height])
}

/// Where a box stands on one axis of its `position-area`, which takes an inset that is `auto` as zero.
const fn area_side(is_start_auto: bool, is_end_auto: bool, [start, end]: [&'static str; 2]) -> &'static str {
    match (is_start_auto, is_end_auto) {
        (false, false) => "stretch",
        (true, false) => end,
        _ => start,
    }
}

/// Writes how large an overlay may become on one axis: as large as the author allows, and never larger than the
/// viewport (`vp`).
///
/// A percentage is one of the viewport, as in the layout of the other hosts. Written as `%`, a browser would take it of
/// the room beside the anchor: an overlay near an edge would be squashed into what is left there. It would always fit,
/// and never flip to the side with more room.
fn write_clamped_axis(len: Option<Length>, prop: &str, vp: &str, margin_px: u32, out: &mut String) {
    use core::fmt::Write as _;
    let is_cap = |l: &Length| {
        l.is_points() || l.is_percent() || l.container_unit().is_some() || l.viewport_unit().is_some()
    };
    let Some(cap) = len.filter(is_cap) else {
        let _ = write!(out, "{prop}:calc(100{vp} - {margin_px}px);");
        return;
    };
    let _ = write!(out, "{prop}:min(");
    if cap.is_percent() {
        nativeview_abi::num::write_f32(out, crate::css::canonical_f32(cap.value()));
        out.push_str(vp);
    } else {
        crate::css::write_compact_length(cap, out);
    }
    let _ = write!(out, ",calc(100{vp} - {margin_px}px));");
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
    author_max_height: Length,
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
mod tests;
