//! Cold sub-table apply helpers for [`TypedStyle`]: visual resources, `Scroll`,
//! `StyleExtension`, `Transform`, `Interaction`, and `AnchorStyle`.

use std::sync::Arc;

use nativeview_store::{NodeId, Transaction};
use nativeview_tables::filter::{FilterList, FilterListRes};
use nativeview_tables::shape::BoxShapeRes;
use nativeview_tables::tables::{
    AnchorFlags, BackgroundFillRes, BoxShadows,
    Interaction, Overflow, Responsive, Scroll, ScrollAxes, Visual,
};

use crate::mask::S_BG;
use crate::mask::overrides::{
    StyleOverrideMask, OVERRIDE_BACKGROUND_FILL, OVERRIDE_BORDER_SHAPE, OVERRIDE_BOX_BORDERS,
    OVERRIDE_BOX_SHADOWS, OVERRIDE_CLIP_PATH, OVERRIDE_FADING_EDGE_LENGTH,
    OVERRIDE_OVERFLOW_ANCHOR, OVERRIDE_OVERSCROLL_X, OVERRIDE_OVERSCROLL_Y, OVERRIDE_SCROLLBARS,
    OVERRIDE_SCROLL_AXES, OVERRIDE_SCROLL_OWNED, OVERRIDE_SCROLL_PADDING,
    OVERRIDE_SCROLL_SNAP_AXIS, OVERRIDE_SCROLL_SNAP_STRICTNESS,
};
use crate::payload::{scalars, TxTableSink};
use crate::{AnchorStyle, TypedStyle};

/// Writes the four `Interaction::hit_outset_*` sides of `o`.
#[inline]
pub(crate) fn write_hit_outset<'a>(
    inter: nativeview_tables::tables::InteractionMut<'a>,
    o: nativeview_tables::tables::HitOutset,
) -> nativeview_tables::tables::InteractionMut<'a> {
    inter
        .hit_outset_top(o.top)
        .hit_outset_right(o.right)
        .hit_outset_bottom(o.bottom)
        .hit_outset_left(o.left)
}

/// The `Visual` resource of a filter list (`None` for the empty list, `filter: none`).
#[inline]
fn filter_res(list: &FilterList) -> Option<FilterListRes> {
    (!list.is_empty()).then_some(FilterListRes(*list))
}

/// O(1) pointer-identity fast-path equality check for `Arc`-shared slices.
#[inline]
fn arc_slice_eq<T: PartialEq>(a: Option<&Arc<[T]>>, b: &Arc<[T]>) -> bool {
    a.is_some_and(|x| Arc::ptr_eq(x, b) || x == b)
}

fn write_anchor_fields(
    a: &AnchorStyle,
    tx: &mut Transaction<'_>,
    node: NodeId,
    allow_decl: bool,
    allow_pos: bool,
) {
    if !nativeview_tables::usage::anchor_used() {
        return;
    }
    let flag_updates = [
        (
            AnchorFlags::SCOPE_ALL,
            allow_decl.then_some(a.anchor_scope_all).flatten(),
        ),
        (
            AnchorFlags::FLIP,
            allow_pos.then_some(a.anchor_flip).flatten(),
        ),
        (
            AnchorFlags::SHIFT,
            allow_pos.then_some(a.anchor_shift).flatten(),
        ),
    ];
    let existing = flag_updates.iter().any(|(_, v)| v.is_some()).then(|| {
        tx.store()
            .try_row::<Responsive>(node)
            .map_or(AnchorFlags::EMPTY, |r| r.anchor_flags())
    });
    if allow_decl
        && let Some(ref name) = a.anchor_name
    {
        tx.set_str(node, Responsive::ANCHOR_NAME, name.as_ref());
    }
    if allow_pos {
        if let Some(ref target) = a.anchor_target {
            tx.set_str(node, Responsive::ANCHOR_TARGET, target.as_ref());
        }
        if let Some(off) = a.anchor_offset_px {
            tx.set(node, Responsive::ANCHOR_OFFSET_PX, off);
        }
        if let Some(pl) = a.anchor_placement {
            tx.set(node, Responsive::ANCHOR_PLACEMENT, pl);
        }
        if let Some(sm) = a.anchor_size_match {
            tx.set(node, Responsive::ANCHOR_SIZE_MATCH, sm);
        }
    }
    if let Some(mut flags) = existing {
        for (bit, val) in flag_updates {
            if let Some(on) = val {
                flags.set(bit, on);
            }
        }
        tx.set(node, Responsive::ANCHOR_FLAGS, flags);
    }
}

/// Reads `node`'s existing [`nativeview_tables::rules::NodeSelectors`] into an owned builder for
/// partial field merge/clear when granular `OVERRIDE_{DATA_ATTRS,GROUP_NAME,PEER_NAME}` bits are set.
pub(crate) fn read_node_selectors(
    tx: &Transaction<'_>,
    node: NodeId,
) -> nativeview_tables::rules::NodeSelectors {
    let mut out = nativeview_tables::rules::NodeSelectors::new();
    let Some(existing) = tx
        .store()
        .try_row::<Responsive>(node)
        .and_then(|r| tx.store().resource::<nativeview_tables::rules::NodeSelectors>(r.selector_meta()))
    else {
        return out;
    };
    if let Some(g) = existing.group_name() {
        out.group_name = Some(std::sync::Arc::from(g));
    }
    if let Some(p) = existing.peer_name() {
        out.peer_name = Some(std::sync::Arc::from(p));
    }
    for a in existing.iter_attrs() {
        out.data_attrs.push(match a.value {
            Some((_, v)) => nativeview_tables::rules::AttrMatch::equals(a.key, v),
            None => nativeview_tables::rules::AttrMatch::exists(a.key),
        });
    }
    out
}

impl TypedStyle {
    #[inline(never)]
    pub(super) fn apply_visual_extras_initial(
        &self,
        tx: &mut Transaction<'_>,
        node: NodeId,
        overrides: Option<&StyleOverrideMask>,
    ) {
        let Some(ref extra) = self.extra else {
            return;
        };
        let ov_sm = overrides.map_or(0, StyleOverrideMask::effective_style_bits);
        let ov_extra = overrides.map_or(0, |o| o.extra);
        if nativeview_tables::usage::box_shadows_used()
            && (ov_extra & OVERRIDE_BOX_SHADOWS == 0)
            && let Some(ref shadows) = extra.box_shadows
        {
            let bs = (!shadows.is_empty()).then(|| BoxShadows(Arc::clone(shadows)));
            tx.set_resource(node, Visual::BOX_SHADOWS, bs.as_ref());
        }
        if nativeview_tables::usage::background_fill_used()
            && (ov_sm & S_BG == 0)
            && (ov_extra & OVERRIDE_BACKGROUND_FILL == 0)
            && let Some(ref fill) = extra.background_fill
        {
            tx.set_resource(node, Visual::BACKGROUND_FILL, Some(&BackgroundFillRes(fill.clone())));
        }
        if nativeview_tables::usage::box_shape_used() {
            if (ov_extra & OVERRIDE_CLIP_PATH == 0)
                && let Some(ref shape) = extra.clip_path
            {
                let res = (!shape.is_none()).then(|| BoxShapeRes(shape.clone()));
                tx.edit_row_writer::<Visual>(node)
                    .put_resource(Visual::CLIP_PATH.word() as usize, res.as_ref());
            }
            if (ov_extra & OVERRIDE_BORDER_SHAPE == 0)
                && let Some(ref shape) = extra.border_shape
            {
                let res = (!shape.is_none()).then(|| BoxShapeRes(shape.clone()));
                tx.edit_row_writer::<Visual>(node)
                    .put_resource(Visual::BORDER_SHAPE.word() as usize, res.as_ref());
            }
        }
        if nativeview_tables::usage::box_borders_used()
            && (ov_extra & OVERRIDE_BOX_BORDERS == 0)
            && let Some(ref borders) = extra.box_borders
        {
            let res = (!borders.is_empty()).then_some(borders);
            tx.set_resource(node, Visual::BOX_BORDERS, res);
        }
        if nativeview_tables::usage::filter_used() {
            if let Some(ref list) = extra.filter {
                tx.set_resource(node, Visual::FILTER, filter_res(list).as_ref());
            }
            if let Some(ref list) = extra.backdrop_filter {
                tx.set_resource(node, Visual::BACKDROP_FILTER, filter_res(list).as_ref());
            }
        }
        if nativeview_tables::usage::mask_image_used()
            && (ov_extra & crate::mask::OVERRIDE_MASK_IMAGE == 0)
            && let Some(ref mask_opt) = extra.mask_image
        {
            let res = mask_opt.as_ref().map(|m| nativeview_tables::tables::MaskImageRes(m.clone()));
            tx.set_resource(node, Visual::MASK_IMAGE, res.as_ref());
        }
    }

    #[inline(never)]
    pub(super) fn apply_visual_extras_diff(
        &self,
        prev: Option<&TypedStyle>,
        prev_overrides: Option<&StyleOverrideMask>,
        tx: &mut Transaction<'_>,
        node: NodeId,
        overrides: Option<&StyleOverrideMask>,
    ) {
        let Some(ref extra) = self.extra else {
            return;
        };
        let prev_ex = prev.and_then(|p| p.extra.as_deref());
        let ov_sm = overrides.map_or(0, StyleOverrideMask::effective_style_bits);
        let ov_extra = overrides.map_or(0, |o| o.extra);
        let prev_ov_sm = prev_overrides.map_or(0, StyleOverrideMask::effective_style_bits);
        let prev_ov_extra = prev_overrides.map_or(0, |o| o.extra);

        if nativeview_tables::usage::box_shadows_used()
            && (ov_extra & OVERRIDE_BOX_SHADOWS == 0)
            && let Some(ref shadows) = extra.box_shadows
            && ((prev_ov_extra & OVERRIDE_BOX_SHADOWS != 0)
                || !prev_ex.is_some_and(|p| arc_slice_eq(p.box_shadows.as_ref(), shadows)))
        {
            let bs = (!shadows.is_empty()).then(|| BoxShadows(Arc::clone(shadows)));
            tx.set_resource(node, Visual::BOX_SHADOWS, bs.as_ref());
        }
        if nativeview_tables::usage::background_fill_used()
            && (ov_sm & S_BG == 0)
            && (ov_extra & OVERRIDE_BACKGROUND_FILL == 0)
            && let Some(ref fill) = extra.background_fill
        {
            let prev_masked =
                (prev_ov_sm & S_BG != 0) || (prev_ov_extra & OVERRIDE_BACKGROUND_FILL != 0);
            if prev_masked || !prev_ex.is_some_and(|p| p.background_fill.as_ref() == Some(fill)) {
                tx.set_resource(node, Visual::BACKGROUND_FILL, Some(&BackgroundFillRes(fill.clone())));
            }
        }
        if nativeview_tables::usage::box_shape_used() {
            if (ov_extra & OVERRIDE_CLIP_PATH == 0)
                && let Some(ref shape) = extra.clip_path
                && ((prev_ov_extra & OVERRIDE_CLIP_PATH != 0)
                    || !prev_ex.is_some_and(|p| p.clip_path.as_ref() == Some(shape)))
            {
                let res = (!shape.is_none()).then(|| BoxShapeRes(shape.clone()));
                tx.edit_row_writer::<Visual>(node)
                    .put_resource(Visual::CLIP_PATH.word() as usize, res.as_ref());
            }
            if (ov_extra & OVERRIDE_BORDER_SHAPE == 0)
                && let Some(ref shape) = extra.border_shape
                && ((prev_ov_extra & OVERRIDE_BORDER_SHAPE != 0)
                    || !prev_ex.is_some_and(|p| p.border_shape.as_ref() == Some(shape)))
            {
                let res = (!shape.is_none()).then(|| BoxShapeRes(shape.clone()));
                tx.edit_row_writer::<Visual>(node)
                    .put_resource(Visual::BORDER_SHAPE.word() as usize, res.as_ref());
            }
        }
        if nativeview_tables::usage::box_borders_used()
            && (ov_extra & OVERRIDE_BOX_BORDERS == 0)
            && let Some(ref borders) = extra.box_borders
            && ((prev_ov_extra & OVERRIDE_BOX_BORDERS != 0)
                || !prev_ex.is_some_and(|p| p.box_borders.as_ref() == Some(borders)))
        {
            let res = (!borders.is_empty()).then_some(borders);
            tx.set_resource(node, Visual::BOX_BORDERS, res);
        }
        if nativeview_tables::usage::filter_used() {
            if let Some(ref list) = extra.filter
                && prev_ex.is_none_or(|p| p.filter.as_deref() != Some(&**list))
            {
                tx.set_resource(node, Visual::FILTER, filter_res(list).as_ref());
            }
            if let Some(ref list) = extra.backdrop_filter
                && prev_ex.is_none_or(|p| p.backdrop_filter.as_deref() != Some(&**list))
            {
                tx.set_resource(node, Visual::BACKDROP_FILTER, filter_res(list).as_ref());
            }
        }
        if nativeview_tables::usage::mask_image_used()
            && (ov_extra & crate::mask::OVERRIDE_MASK_IMAGE == 0)
            && let Some(ref mask_opt) = extra.mask_image
            && ((prev_ov_extra & crate::mask::OVERRIDE_MASK_IMAGE != 0)
                || prev_ex.is_none_or(|p| p.mask_image.as_ref() != Some(mask_opt)))
        {
            let res = mask_opt.as_ref().map(|m| nativeview_tables::tables::MaskImageRes(m.clone()));
            tx.set_resource(node, Visual::MASK_IMAGE, res.as_ref());
        }
    }

    pub(super) fn apply_tail_scalars(
        &self,
        tx: &mut Transaction<'_>,
        node: NodeId,
        overrides: Option<&StyleOverrideMask>,
    ) {
        let ex = self.extra.as_deref();
        if nativeview_tables::usage::scroll_used() {
            let has_scroll_extras = ex.is_some_and(|e| {
                e.scrollbars.is_some()
                    || e.overscroll_behavior_x.is_some()
                    || e.overscroll_behavior_y.is_some()
                    || e.overflow_anchor.is_some()
                    || e.fading_edge_length.is_some()
                    || e.scroll_snap_axis.is_some()
                    || e.scroll_snap_strictness.is_some()
                    || e.scroll_padding_top.is_some()
                    || e.scroll_padding_right.is_some()
                    || e.scroll_padding_bottom.is_some()
                    || e.scroll_padding_left.is_some()
            });
            let has_conditional_scroll_rule = overrides
                .is_none_or(|o| o.extra & (OVERRIDE_SCROLL_AXES | OVERRIDE_SCROLL_OWNED) == 0)
                && ex.is_some_and(|e| {
                    e.style_rules.as_ref().is_some_and(|rules| {
                        rules.iter().any(|r| r.patch.patch.has_table::<Scroll>())
                    })
                });
            let has_overflow_axes_sync = self.overflow.is_some()
                && overrides.is_none_or(|o| o.extra & (OVERRIDE_SCROLL_AXES | OVERRIDE_SCROLL_OWNED) == 0)
                && tx.store().has::<Scroll>(node);
            if has_scroll_extras || has_conditional_scroll_rule || has_overflow_axes_sync {
                self.apply_scroll_extras(tx, node, overrides, has_conditional_scroll_rule);
            }
        }
        if let Some(e) = ex
            && let Some(tf) = e.transform
            && overrides.is_none_or(|o| !o.has_transform())
        {
            let mut sink = TxTableSink::<nativeview_tables::tables::Transform>::new(
                tx.edit_row_writer::<nativeview_tables::tables::Transform>(node),
            );
            scalars::lower_transform_scalars(tf, &mut sink);
        }
        if scalars::has_interaction_scalar_writes(self, overrides) {
            self.apply_interaction_scalars(tx, node, overrides);
        }
        if nativeview_tables::usage::show_on_used()
            && let Some(q) = ex.and_then(|e| e.show_on)
            && overrides.is_none_or(|o| !o.has_show_on())
        {
            let mut sink = TxTableSink::<Responsive>::new(tx.edit_row_writer::<Responsive>(node));
            scalars::lower_responsive_show_on(q, &mut sink);
        }
        if nativeview_tables::usage::selector_meta_used()
            && let Some(meta) = ex.and_then(|e| e.selector_meta.as_deref())
        {
            let ov_extra = overrides.map_or(0, |o| o.extra);
            let sel_ov = ov_extra & crate::OVERRIDE_SELECTOR_META;
            if sel_ov == 0 {
                tx.set_resource(node, Responsive::SELECTOR_META, (!meta.is_empty()).then_some(meta));
            } else if sel_ov != crate::OVERRIDE_SELECTOR_META {
                let mut merged = read_node_selectors(tx, node);
                if (ov_extra & crate::OVERRIDE_GROUP_NAME) == 0 && meta.group_name.is_some() {
                    merged.group_name = meta.group_name.clone();
                }
                if (ov_extra & crate::OVERRIDE_PEER_NAME) == 0 && meta.peer_name.is_some() {
                    merged.peer_name = meta.peer_name.clone();
                }
                if (ov_extra & crate::OVERRIDE_DATA_ATTRS) == 0 && !meta.data_attrs.is_empty() {
                    merged.data_attrs.clone_from(&meta.data_attrs);
                }
                tx.set_resource(node, Responsive::SELECTOR_META, (!merged.is_empty()).then_some(&merged));
            }
        }
    }

    #[inline(never)]
    fn apply_scroll_extras(
        &self,
        tx: &mut Transaction<'_>,
        node: NodeId,
        overrides: Option<&StyleOverrideMask>,
        materialize_for_rules: bool,
    ) {
        let extra = self.extra.as_deref();
        let ov_extra = overrides.map_or(0, |o| o.extra);
        let write_sb = extra.and_then(|e| e.scrollbars).filter(|_| ov_extra & OVERRIDE_SCROLLBARS == 0);
        let write_ox = extra.and_then(|e| e.overscroll_behavior_x).filter(|_| ov_extra & OVERRIDE_OVERSCROLL_X == 0);
        let write_oy = extra.and_then(|e| e.overscroll_behavior_y).filter(|_| ov_extra & OVERRIDE_OVERSCROLL_Y == 0);
        let write_oa = extra.and_then(|e| e.overflow_anchor).filter(|_| ov_extra & OVERRIDE_OVERFLOW_ANCHOR == 0);
        let write_fe = extra.and_then(|e| e.fading_edge_length).filter(|_| ov_extra & OVERRIDE_FADING_EDGE_LENGTH == 0);
        let write_sa = extra.and_then(|e| e.scroll_snap_axis).filter(|_| ov_extra & OVERRIDE_SCROLL_SNAP_AXIS == 0);
        let write_ss = extra.and_then(|e| e.scroll_snap_strictness).filter(|_| ov_extra & OVERRIDE_SCROLL_SNAP_STRICTNESS == 0);
        let allow_sp = ov_extra & OVERRIDE_SCROLL_PADDING == 0;
        let write_spt = extra.and_then(|e| e.scroll_padding_top).filter(|_| allow_sp);
        let write_spr = extra.and_then(|e| e.scroll_padding_right).filter(|_| allow_sp);
        let write_spb = extra.and_then(|e| e.scroll_padding_bottom).filter(|_| allow_sp);
        let write_spl = extra.and_then(|e| e.scroll_padding_left).filter(|_| allow_sp);
        let has_any_extra = write_sb.is_some()
            || write_ox.is_some()
            || write_oy.is_some()
            || write_oa.is_some()
            || write_fe.is_some()
            || write_sa.is_some()
            || write_ss.is_some()
            || write_spt.is_some()
            || write_spr.is_some()
            || write_spb.is_some()
            || write_spl.is_some();
        let allow_axes = ov_extra & (OVERRIDE_SCROLL_AXES | OVERRIDE_SCROLL_OWNED) == 0;
        let has_scroll = tx.store().has::<Scroll>(node);
        let derived_axes = (allow_axes && (!has_scroll || self.overflow.is_some()))
            .then(|| {
                tx.store().try_row::<Visual>(node).and_then(|v| {
                    let sx = matches!(v.overflow_x(), Overflow::Scroll | Overflow::Auto);
                    let sy = matches!(v.overflow_y(), Overflow::Scroll | Overflow::Auto);
                    match (sx, sy) {
                        (true, true) => Some(ScrollAxes::Both),
                        (true, false) => Some(ScrollAxes::Horizontal),
                        (false, true) => Some(ScrollAxes::Vertical),
                        (false, false) => None,
                    }
                })
            })
            .flatten();
        if allow_axes && has_scroll && self.overflow.is_some() && derived_axes.is_none() {
            if !has_any_extra && (ov_extra & crate::OVERRIDE_SCROLL_EXTRA_BITS == 0) {
                tx.detach::<Scroll>(node);
                return;
            }
            tx.edit_unmarked::<Scroll>(node).axes(ScrollAxes::None);
        }
        if !has_any_extra && !materialize_for_rules && !(has_scroll && derived_axes.is_some()) {
            return;
        }
        if has_scroll || derived_axes.is_some() {
            let mut sc = tx.edit_unmarked::<Scroll>(node);
            if let Some(axes) = derived_axes { sc = sc.axes(axes); }
            if let Some(sb) = write_sb { sc = sc.scrollbars(sb); }
            if let Some(ox) = write_ox { sc = sc.overscroll_behavior_x(ox); }
            if let Some(oy) = write_oy { sc = sc.overscroll_behavior_y(oy); }
            if let Some(oa) = write_oa { sc = sc.overflow_anchor(oa); }
            if let Some(fe) = write_fe { sc = sc.fading_edge_length(fe); }
            if let Some(sa) = write_sa { sc = sc.scroll_snap_axis(sa); }
            if let Some(ss) = write_ss { sc = sc.scroll_snap_strictness(ss); }
            if let Some(v) = write_spt { sc = sc.scroll_padding_top(v); }
            if let Some(v) = write_spr { sc = sc.scroll_padding_right(v); }
            if let Some(v) = write_spb { sc = sc.scroll_padding_bottom(v); }
            if let Some(v) = write_spl { sc = sc.scroll_padding_left(v); }
            let _ = sc;
        }
    }

    #[inline(never)]
    fn apply_interaction_scalars(
        &self,
        tx: &mut Transaction<'_>,
        node: NodeId,
        overrides: Option<&StyleOverrideMask>,
    ) {
        let mut sink = TxTableSink::<Interaction>::new(tx.edit_row_writer::<Interaction>(node));
        scalars::lower_interaction_scalars(self, overrides, &mut sink);
    }

    #[inline(never)]
    pub(super) fn apply_extensions_initial(
        &self,
        tx: &mut Transaction<'_>,
        node: NodeId,
        overrides: Option<&StyleOverrideMask>,
    ) {
        let ov_channels = overrides.map_or(0, StyleOverrideMask::effective_color_channels);
        for ext in self.extension.as_slice() {
            ext.0.apply_to_tx(None, tx, node, ov_channels);
        }
    }

    #[inline(never)]
    pub(super) fn apply_extensions_diff(
        &self,
        prev: Option<&TypedStyle>,
        prev_overrides: Option<&StyleOverrideMask>,
        tx: &mut Transaction<'_>,
        node: NodeId,
        overrides: Option<&StyleOverrideMask>,
    ) {
        let ov_channels = overrides.map_or(0, StyleOverrideMask::effective_color_channels);
        let prev_ov_channels =
            prev_overrides.map_or(0, StyleOverrideMask::effective_color_channels);
        let newly_unmasked = prev_ov_channels & !ov_channels;
        for ext in self.extension.as_slice() {
            let prev_match = prev.and_then(|p| p.extension.find_by_type_id(ext.ext_type_id()));
            let same_ext_arc = prev_match.is_some_and(|pe| Arc::ptr_eq(&pe.0, &ext.0));
            if newly_unmasked != 0 || !same_ext_arc {
                let prev_ext = if newly_unmasked != 0 {
                    None
                } else {
                    prev_match.map(|e| e.0.as_ref())
                };
                ext.0.apply_to_tx(prev_ext, tx, node, ov_channels);
            }
        }
    }

    #[inline(never)]
    pub(super) fn apply_anchor_initial(
        &self,
        tx: &mut Transaction<'_>,
        node: NodeId,
        overrides: Option<&StyleOverrideMask>,
    ) {
        let Some(a) = self.anchor_value() else { return; };
        let ov_extra = overrides.map_or(0, |o| o.extra);
        let allow_decl = (ov_extra & crate::OVERRIDE_ANCHOR_DECL) == 0;
        let allow_pos = (ov_extra & crate::OVERRIDE_ANCHOR_POS) == 0;
        if allow_decl || allow_pos {
            write_anchor_fields(a, tx, node, allow_decl, allow_pos);
        }
    }

    #[inline(never)]
    pub(super) fn apply_anchor_diff(
        &self,
        prev: Option<&TypedStyle>,
        prev_overrides: Option<&StyleOverrideMask>,
        tx: &mut Transaction<'_>,
        node: NodeId,
        overrides: Option<&StyleOverrideMask>,
    ) {
        let Some(a) = self.anchor_value() else { return; };
        let ov_extra = overrides.map_or(0, |o| o.extra);
        let prev_ov_extra = prev_overrides.map_or(0, |o| o.extra);
        let allow_decl = (ov_extra & crate::OVERRIDE_ANCHOR_DECL) == 0;
        let allow_pos = (ov_extra & crate::OVERRIDE_ANCHOR_POS) == 0;
        let unmasked = (allow_decl && (prev_ov_extra & crate::OVERRIDE_ANCHOR_DECL != 0))
            || (allow_pos && (prev_ov_extra & crate::OVERRIDE_ANCHOR_POS != 0));
        if (allow_decl || allow_pos)
            && (unmasked || !prev.is_some_and(|p| p.anchor_value() == Some(a)))
        {
            write_anchor_fields(a, tx, node, allow_decl, allow_pos);
        }
    }
}
