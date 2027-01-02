//! Outlined cold sub-table diff-clearing helpers for [`TypedStyle`]: semantic colors, `Scroll`,
//! `StyleExtension`, `Interaction`, and `Responsive` / `AnchorStyle`.

use nativeview_store::{NodeId, NvTable, Transaction};
use nativeview_tables::interaction::CursorKind;
use nativeview_tables::tables::{
    AnchorFlags, AnchorPlacement, AnchorSizeMatch, Interaction, Overflow, OverflowAnchor,
    OverscrollBehavior, PointerCaptureMode, Responsive, Scroll, ScrollAxes, Scrollbars,
    TouchAction,
};

use crate::mask::{S_BG, S_BORDER_COLOR, S_OUTLINE_COLOR, S_TEXT_COLOR};
use crate::mask::overrides::{
    StyleOverrideMask, OVERRIDE_CAPTURE_MODE, OVERRIDE_CURSOR, OVERRIDE_FADING_EDGE_LENGTH,
    OVERRIDE_HIT_OUTSET, OVERRIDE_IS_GROUP, OVERRIDE_IS_PEER, OVERRIDE_OVERFLOW_ANCHOR,
    OVERRIDE_OVERSCROLL_X, OVERRIDE_OVERSCROLL_Y, OVERRIDE_POINTER_EVENTS, OVERRIDE_SCROLLBARS,
    OVERRIDE_SCROLL_AXES, OVERRIDE_SCROLL_EXTRA_BITS, OVERRIDE_SCROLL_OWNED,
    OVERRIDE_SCROLL_PADDING, OVERRIDE_SCROLL_SNAP_AXIS, OVERRIDE_SCROLL_SNAP_STRICTNESS,
    OVERRIDE_SELECTOR_META, OVERRIDE_STYLE_RULES, OVERRIDE_TOUCH_ACTION,
};
use crate::apply::extras::write_hit_outset;
use crate::TypedStyle;
use nativeview_tables::tables::HitOutset;

/// Detaches the `Scroll` row once nothing but its axes is in it. The style is not the only one who
/// writes there: listeners, requested positions and the spacers of virtual lists have to outlive it.
pub(crate) fn detach_unused_scroll(tx: &mut Transaction<'_>, node: NodeId) {
    let is_unused = tx.store().words(node, Scroll::slot()).is_some_and(|row| {
        row.iter().zip(Scroll::DESC.defaults).enumerate().all(|(at, (word, default))| {
            let axes = if at == Scroll::AXES.word() as usize { Scroll::AXES.mask() } else { 0 };
            (word ^ default) & !axes == 0
        })
    });
    if is_unused {
        tx.detach::<Scroll>(node);
    }
}

impl TypedStyle {
    #[inline(never)]
    pub(super) fn clear_semantic_colors_diff(
        &self,
        next: Option<&TypedStyle>,
        tx: &mut Transaction<'_>,
        node: NodeId,
        overrides: Option<&StyleOverrideMask>,
    ) {
        if !nativeview_tables::usage::token_palette_used() {
            return;
        }
        let Some(mut cur) = tx.store().semantic_color_bindings(node) else {
            return;
        };
        let ov_sm = overrides.map_or(0, StyleOverrideMask::effective_style_bits);
        let next_sem = next.map_or(
            nativeview_store::SemanticColorBindings::EMPTY,
            |n| n.semantic_colors,
        );
        let mut changed = false;
        if self.semantic_colors.background.is_some()
            && next_sem.background.is_none()
            && ov_sm & S_BG == 0
        {
            cur.background = nativeview_store::SemanticColorSlot::NONE;
            changed = true;
        }
        if self.semantic_colors.text_color.is_some()
            && next_sem.text_color.is_none()
            && ov_sm & S_TEXT_COLOR == 0
        {
            cur.text_color = nativeview_store::SemanticColorSlot::NONE;
            changed = true;
        }
        if self.semantic_colors.border_color.is_some()
            && next_sem.border_color.is_none()
            && ov_sm & S_BORDER_COLOR == 0
        {
            cur.border_color = nativeview_store::SemanticColorSlot::NONE;
            changed = true;
        }
        if self.semantic_colors.outline_color.is_some()
            && next_sem.outline_color.is_none()
            && ov_sm & S_OUTLINE_COLOR == 0
        {
            cur.outline_color = nativeview_store::SemanticColorSlot::NONE;
            changed = true;
        }
        if changed {
            tx.set_semantic_colors(node, cur);
        }
    }

    #[inline(never)]
    pub(super) fn clear_scroll_diff(
        &self,
        next: Option<&TypedStyle>,
        tx: &mut Transaction<'_>,
        node: NodeId,
        ov_extra: u64,
    ) {
        if !nativeview_tables::usage::scroll_used() || !tx.store().has::<Scroll>(node) {
            return;
        }
        let next_scrollable_overflow = next.is_some_and(|n| {
            n.overflow.is_some_and(|(ox, oy)| {
                matches!(ox, Overflow::Auto | Overflow::Scroll)
                    || matches!(oy, Overflow::Auto | Overflow::Scroll)
            })
        });
        let next_ex = next.and_then(|n| n.extra.as_deref());
        let next_has_scroll_extras = next_ex.is_some_and(|n| {
            n.scrollbars.is_some()
                || n.overscroll_behavior_x.is_some()
                || n.overscroll_behavior_y.is_some()
                || n.overflow_anchor.is_some()
                || n.fading_edge_length.is_some()
                || n.scroll_snap_axis.is_some()
                || n.scroll_snap_strictness.is_some()
                || n.scroll_padding_top.is_some()
                || n.scroll_padding_right.is_some()
                || n.scroll_padding_bottom.is_some()
                || n.scroll_padding_left.is_some()
                || n.style_rules
                    .as_ref()
                    .is_some_and(|r| r.iter().any(|rule| rule.patch.patch.has_table::<Scroll>()))
        });
        let self_scrollable_overflow = self.overflow.is_some_and(|(ox, oy)| {
            matches!(ox, Overflow::Auto | Overflow::Scroll)
                || matches!(oy, Overflow::Auto | Overflow::Scroll)
        });
        let extra = self.extra.as_deref();
        let drop_axes = (ov_extra & (OVERRIDE_SCROLL_AXES | OVERRIDE_SCROLL_OWNED) == 0)
            && self_scrollable_overflow
            && !next_scrollable_overflow;
        let drop_sb = (ov_extra & OVERRIDE_SCROLLBARS == 0)
            && extra.is_some_and(|e| e.scrollbars.is_some())
            && next_ex.is_none_or(|n| n.scrollbars.is_none());
        let drop_ox = (ov_extra & OVERRIDE_OVERSCROLL_X == 0)
            && extra.is_some_and(|e| e.overscroll_behavior_x.is_some())
            && next_ex.is_none_or(|n| n.overscroll_behavior_x.is_none());
        let drop_oy = (ov_extra & OVERRIDE_OVERSCROLL_Y == 0)
            && extra.is_some_and(|e| e.overscroll_behavior_y.is_some())
            && next_ex.is_none_or(|n| n.overscroll_behavior_y.is_none());
        let drop_oa = (ov_extra & OVERRIDE_OVERFLOW_ANCHOR == 0)
            && extra.is_some_and(|e| e.overflow_anchor.is_some())
            && next_ex.is_none_or(|n| n.overflow_anchor.is_none());
        let drop_fe = (ov_extra & OVERRIDE_FADING_EDGE_LENGTH == 0)
            && extra.is_some_and(|e| e.fading_edge_length.is_some())
            && next_ex.is_none_or(|n| n.fading_edge_length.is_none());
        let drop_sa = (ov_extra & OVERRIDE_SCROLL_SNAP_AXIS == 0)
            && extra.is_some_and(|e| e.scroll_snap_axis.is_some())
            && next_ex.is_none_or(|n| n.scroll_snap_axis.is_none());
        let drop_ss = (ov_extra & OVERRIDE_SCROLL_SNAP_STRICTNESS == 0)
            && extra.is_some_and(|e| e.scroll_snap_strictness.is_some())
            && next_ex.is_none_or(|n| n.scroll_snap_strictness.is_none());
        let allow_sp = ov_extra & OVERRIDE_SCROLL_PADDING == 0;
        let drop_spt = allow_sp && extra.is_some_and(|e| e.scroll_padding_top.is_some()) && next_ex.is_none_or(|n| n.scroll_padding_top.is_none());
        let drop_spr = allow_sp && extra.is_some_and(|e| e.scroll_padding_right.is_some()) && next_ex.is_none_or(|n| n.scroll_padding_right.is_none());
        let drop_spb = allow_sp && extra.is_some_and(|e| e.scroll_padding_bottom.is_some()) && next_ex.is_none_or(|n| n.scroll_padding_bottom.is_none());
        let drop_spl = allow_sp && extra.is_some_and(|e| e.scroll_padding_left.is_some()) && next_ex.is_none_or(|n| n.scroll_padding_left.is_none());
        if drop_axes || drop_sb || drop_ox || drop_oy || drop_oa || drop_fe || drop_sa || drop_ss || drop_spt || drop_spr || drop_spb || drop_spl {
            let mut sc = tx.edit_unmarked::<Scroll>(node);
            if drop_axes { sc = sc.axes(ScrollAxes::None); }
            if drop_sb { sc = sc.scrollbars(Scrollbars::Auto); }
            if drop_ox { sc = sc.overscroll_behavior_x(OverscrollBehavior::Auto); }
            if drop_oy { sc = sc.overscroll_behavior_y(OverscrollBehavior::Auto); }
            if drop_oa { sc = sc.overflow_anchor(OverflowAnchor::Auto); }
            if drop_fe { sc = sc.fading_edge_length(0.0); }
            if drop_sa { sc = sc.scroll_snap_axis(nativeview_tables::tables::ScrollSnapAxis::None); }
            if drop_ss { sc = sc.scroll_snap_strictness(nativeview_tables::tables::ScrollSnapStrictness::Proximity); }
            if drop_spt { sc = sc.scroll_padding_top(0); }
            if drop_spr { sc = sc.scroll_padding_right(0); }
            if drop_spb { sc = sc.scroll_padding_bottom(0); }
            if drop_spl { sc = sc.scroll_padding_left(0); }
            let _ = sc;
        }
        if (ov_extra & OVERRIDE_SCROLL_EXTRA_BITS == 0)
            && !next_scrollable_overflow
            && !next_has_scroll_extras
        {
            detach_unused_scroll(tx, node);
        }
    }

    #[inline(never)]
    pub(super) fn clear_extensions_diff(
        &self,
        next: Option<&TypedStyle>,
        tx: &mut Transaction<'_>,
        node: NodeId,
        overrides: Option<&StyleOverrideMask>,
    ) {
        let ov_channels = overrides.map_or(0, StyleOverrideMask::effective_color_channels);
        for ext in self.extension.as_slice() {
            if next.is_none_or(|n| !n.extension.contains_type_id(ext.ext_type_id())) {
                ext.0.clear_from(tx, node, ov_channels);
            }
        }
    }

    #[inline(never)]
    pub(super) fn clear_interaction_diff(
        &self,
        next: Option<&TypedStyle>,
        tx: &mut Transaction<'_>,
        node: NodeId,
        ov_extra: u64,
    ) {
        if !tx.store().has::<Interaction>(node) {
            return;
        }
        let ex = self.extra.as_deref();
        let next_ex = next.and_then(|n| n.extra.as_deref());
        let drop_cursor = (ov_extra & OVERRIDE_CURSOR == 0)
            && self.cursor.is_some()
            && next.is_none_or(|n| n.cursor.is_none());
        let drop_cap = (ov_extra & OVERRIDE_CAPTURE_MODE == 0)
            && ex.is_some_and(|e| e.capture_mode.is_some())
            && next_ex.is_none_or(|n| n.capture_mode.is_none());
        let drop_ta = (ov_extra & OVERRIDE_TOUCH_ACTION == 0)
            && ex.is_some_and(|e| e.touch_action.is_some())
            && next_ex.is_none_or(|n| n.touch_action.is_none());
        let drop_ho = (ov_extra & OVERRIDE_HIT_OUTSET == 0)
            && ex.is_some_and(|e| e.hit_outset.is_some())
            && next_ex.is_none_or(|n| n.hit_outset.is_none());
        let drop_pe = (ov_extra & OVERRIDE_POINTER_EVENTS == 0)
            && self.pointer_events.is_some()
            && next.is_none_or(|n| n.pointer_events.is_none());
        let drop_group = (ov_extra & OVERRIDE_IS_GROUP == 0)
            && ex.is_some_and(|e| e.is_group.is_some())
            && next_ex.is_none_or(|n| n.is_group.is_none());
        let drop_peer = (ov_extra & OVERRIDE_IS_PEER == 0)
            && ex.is_some_and(|e| e.is_peer.is_some())
            && next_ex.is_none_or(|n| n.is_peer.is_none());
        if !(drop_cursor || drop_cap || drop_ta || drop_ho || drop_pe || drop_group || drop_peer) {
            return;
        }
        let mut inter = tx.edit::<Interaction>(node);
        if drop_cursor { inter = inter.cursor(CursorKind::Auto); }
        if drop_cap { inter = inter.capture_mode(PointerCaptureMode::None); }
        if drop_ta { inter = inter.touch_action(TouchAction::AUTO); }
        if drop_ho { inter = write_hit_outset(inter, HitOutset::ZERO); }
        if drop_pe { inter = inter.pointer_events(None); }
        if drop_group { inter = inter.is_group(false); }
        if drop_peer { inter = inter.is_peer(false); }
        let _ = inter;
    }

    #[inline(never)]
    pub(super) fn clear_responsive_diff(
        &self,
        next: Option<&TypedStyle>,
        tx: &mut Transaction<'_>,
        node: NodeId,
        overrides: Option<&StyleOverrideMask>,
        ov_extra: u64,
    ) {
        let Some(ref extra) = self.extra else {
            return;
        };
        if !tx.store().has::<Responsive>(node) {
            return;
        }
        let next_ex = next.and_then(|n| n.extra.as_deref());
        let drop_show = extra.show_on.is_some()
            && next_ex.is_none_or(|n| n.show_on.is_none())
            && overrides.is_none_or(|o| !o.has_show_on());
        let drop_rules = (ov_extra & OVERRIDE_STYLE_RULES == 0)
            && !self.style_rules().is_empty()
            && next.is_none_or(|n| n.style_rules().is_empty());
        let drop_cname = extra.container_name.is_some()
            && next_ex.is_none_or(|n| n.container_name.is_none());
        let drop_meta_full = (ov_extra & OVERRIDE_SELECTOR_META == 0)
            && extra.selector_meta.is_some()
            && next_ex.is_none_or(|n| n.selector_meta.is_none());
        if drop_show || drop_rules || drop_cname || drop_meta_full {
            let mut row = tx.edit::<Responsive>(node);
            if drop_show { row = row.show_on_widths(0).show_on_env(0); }
            if drop_rules { row = row.style_rules(None); }
            if drop_cname { row = row.container_name(""); }
            if drop_meta_full { row = row.selector_meta(None); }
            let _ = row;
        }
        if nativeview_tables::usage::selector_meta_used()
            && !drop_meta_full
            && (ov_extra & OVERRIDE_SELECTOR_META) != OVERRIDE_SELECTOR_META
            && let Some(prev_meta) = extra.selector_meta.as_deref()
        {
            let next_meta = next_ex.and_then(|n| n.selector_meta.as_deref());
            let clear_group = (ov_extra & crate::OVERRIDE_GROUP_NAME == 0)
                && prev_meta.group_name.is_some()
                && next_meta.is_none_or(|n| n.group_name.is_none());
            let clear_peer = (ov_extra & crate::OVERRIDE_PEER_NAME == 0)
                && prev_meta.peer_name.is_some()
                && next_meta.is_none_or(|n| n.peer_name.is_none());
            let clear_attrs = (ov_extra & crate::OVERRIDE_DATA_ATTRS == 0)
                && !prev_meta.data_attrs.is_empty()
                && next_meta.is_none_or(|n| n.data_attrs.is_empty());
            if clear_group || clear_peer || clear_attrs {
                let mut cur = crate::apply::read_node_selectors(tx, node);
                if clear_group { cur.group_name = None; }
                if clear_peer { cur.peer_name = None; }
                if clear_attrs { cur.data_attrs.clear(); }
                tx.set_resource(node, Responsive::SELECTOR_META, (!cur.is_empty()).then_some(&cur));
            }
        }
        if nativeview_tables::usage::anchor_used() && let Some(ref a) = extra.anchor {
            let allow_decl = (ov_extra & crate::OVERRIDE_ANCHOR_DECL) == 0;
            let allow_pos = (ov_extra & crate::OVERRIDE_ANCHOR_POS) == 0;
            if allow_decl || allow_pos {
                let next_a = next_ex.and_then(|n| n.anchor.as_deref());
                let drop_scope = allow_decl
                    && a.anchor_scope_all.is_some()
                    && next_a.is_none_or(|n| n.anchor_scope_all.is_none());
                let drop_flip = allow_pos
                    && a.anchor_flip.is_some()
                    && next_a.is_none_or(|n| n.anchor_flip.is_none());
                let drop_shift = allow_pos
                    && a.anchor_shift.is_some()
                    && next_a.is_none_or(|n| n.anchor_shift.is_none());
                let cur_flags = (drop_scope || drop_flip || drop_shift).then(|| {
                    tx.store()
                        .try_row::<Responsive>(node)
                        .map_or(AnchorFlags::EMPTY, |r| r.anchor_flags())
                });
                if allow_decl
                    && a.anchor_name.is_some()
                    && next_a.is_none_or(|n| n.anchor_name.is_none())
                {
                    tx.set_str(node, Responsive::ANCHOR_NAME, "");
                }
                if allow_pos {
                    if a.anchor_target.is_some()
                        && next_a.is_none_or(|n| n.anchor_target.is_none())
                    {
                        tx.set_str(node, Responsive::ANCHOR_TARGET, "");
                    }
                    if a.anchor_offset_px.is_some()
                        && next_a.is_none_or(|n| n.anchor_offset_px.is_none())
                    {
                        tx.set(node, Responsive::ANCHOR_OFFSET_PX, 0.0);
                    }
                    if a.anchor_placement.is_some()
                        && next_a.is_none_or(|n| n.anchor_placement.is_none())
                    {
                        tx.set(node, Responsive::ANCHOR_PLACEMENT, AnchorPlacement::Inset);
                    }
                    if a.anchor_size_match.is_some()
                        && next_a.is_none_or(|n| n.anchor_size_match.is_none())
                    {
                        tx.set(node, Responsive::ANCHOR_SIZE_MATCH, AnchorSizeMatch::None);
                    }
                }
                if let Some(mut flags) = cur_flags {
                    if drop_scope { flags.set(AnchorFlags::SCOPE_ALL, false); }
                    if drop_flip { flags.set(AnchorFlags::FLIP, false); }
                    if drop_shift { flags.set(AnchorFlags::SHIFT, false); }
                    tx.set(node, Responsive::ANCHOR_FLAGS, flags);
                }
            }
        }
    }
}
