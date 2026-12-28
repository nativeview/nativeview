//! Native responsive (`@media` + `@container`) box-style resolution for
//! [`super::TaffyStoreLayout`]: the tiered patch visitor, O(1) environment hashing, and the
//! stack-resident 5-table responsive style overlay.

pub(crate) mod state_sync;
pub(crate) mod sync;
pub(crate) use crate::responsive::style::{
    MediaBreakpoints, ResolvedResponsiveStyle, RuleLists, node_may_be_container,
    resolve_responsive_style, responsive_rules_any,
};
pub(crate) use crate::responsive::text;
pub(crate) use crate::responsive::{
    PassPatches, env_hash, is_node_show_on_hidden, mix64, visit_node_style_rules,
};

use nativeview_store::{Length, NodeId, NodeStore, NvTable, ResourceId, RowPatchView};
use nativeview_tables::interaction::style_rules_of;
use nativeview_tables::rules::RuleSummaryMask;
use nativeview_tables::tables::{
    CalcTable, ContainerType, GridLayout, GridTracks, Layout as NvLayout, Overflow as NvOverflow,
    Position as NvPosition, Scroll, Visual,
};

/// One memoized responsive overlay: `(env key, resolved style)`; key `0` = empty.
pub(crate) type RespMemo = (u64, Option<ResolvedResponsiveStyle>);

/// Zero-`unsafe` `Sync` wrapper for `Send`-only scratch accessed exclusively via `&mut self`
/// (e.g. `Vec<RefCell<RespMemo>>`). `Mutex::get_mut` compiles to a direct pointer dereference
/// with zero locking or atomic instructions.
#[derive(Debug, Default)]
pub(crate) struct SyncOnlyMut<T>(std::sync::Mutex<T>);

impl<T> SyncOnlyMut<T> {
    #[inline]
    pub(crate) fn new(value: T) -> Self {
        Self(std::sync::Mutex::new(value))
    }

    #[inline(always)]
    pub(crate) fn get_mut(&mut self) -> &mut T {
        self.0
            .get_mut()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
    }
}

/// Dense index of a responsive node's [`RespMemo`] entry (`NONE` = no `Responsive` row).
#[repr(transparent)]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct RespMemoSlot(u32);

impl RespMemoSlot {
    pub(crate) const NONE: Self = Self(u32::MAX);

    #[inline]
    pub(crate) fn new(index: usize) -> Self {
        Self(u32::try_from(index).unwrap_or(u32::MAX))
    }

    #[inline]
    pub(crate) fn index(self) -> Option<usize> {
        (self != Self::NONE).then_some(self.0 as usize)
    }
}

/// Whether `o` establishes a CSS scroll container (`Hidden | Scroll | Auto`), so Taffy treats
/// automatic minimum sizes as `0` instead of content-dependent (`Visible` and `Clip` are NOT
/// scroll containers).
#[inline]
pub(crate) fn is_scroll_container_overflow(o: NvOverflow) -> bool {
    matches!(o, NvOverflow::Hidden | NvOverflow::Scroll | NvOverflow::Auto)
}

/// Whether `id` is, or through a conditional/state rule may become, a relayout containment
/// boundary: either an explicit `ContainerType::Size` container or a box with scroll-container
/// overflow on both axes (`Hidden | Scroll | Auto`, excluding `Visible` and `Clip`, or a `Scroll`
/// row covering both axes).
pub(crate) fn node_may_be_relayout_boundary(store: &NodeStore, id: NodeId) -> bool {
    if !store.is_live(id) || store.is_inline(id) {
        return false;
    }
    if store
        .try_row::<NvLayout>(id)
        .is_some_and(|l| l.container_type() == ContainerType::Size)
    {
        return true;
    }
    if let Some(sc) = store.try_row::<Scroll>(id) {
        let (ox, oy) = sc.axes().to_overflow();
        if is_scroll_container_overflow(ox) && is_scroll_container_overflow(oy) {
            return true;
        }
    } else if let Some(vis) = store.try_row::<Visual>(id)
        && is_scroll_container_overflow(vis.overflow_x())
        && is_scroll_container_overflow(vis.overflow_y())
    {
        return true;
    }
    let may_contain = |pv: RowPatchView<'_>| {
        pv.get_prop(NvLayout::CONTAINER_TYPE) == Some(ContainerType::Size)
            || pv
                .get_prop(Visual::OVERFLOW_X)
                .is_some_and(is_scroll_container_overflow)
            || pv
                .get_prop(Visual::OVERFLOW_Y)
                .is_some_and(is_scroll_container_overflow)
            || pv.get_prop(Scroll::AXES).is_some_and(|axes| {
                let (ox, oy) = axes.to_overflow();
                is_scroll_container_overflow(ox) && is_scroll_container_overflow(oy)
            })
    };
    responsive_rules_any(store, id, RuleLists::All, may_contain)
}

/// Bitmask of `Visual` words whose edits may flip `NodeStyleFlags::{RELAYOUT_BOUNDARY, CONCENTRIC}`.
pub(crate) const VISUAL_OVERFLOW_WORD_MASK: u32 = (1 << Visual::OVERFLOW_X.word())
    | (1 << Visual::OVERFLOW_Y.word())
    | Visual::CORNER_RADIUS_MODE.word_mask();

/// Bitmask of `Layout` words whose edits may flip [`sync::NodeStyleFlags`] (`container_type`,
/// `position`, `calc_exprs`, or any `Length` field that can hold `cqw`–`cqb` or `vw`–`vmax`).
pub(crate) const LAYOUT_FLAG_WORD_MASK: u32 = (1 << NvLayout::CONTAINER_TYPE.word())
    | (1 << NvLayout::POSITION.word())
    | (1 << NvLayout::CALC_EXPRS.word())
    | (1 << NvLayout::WIDTH.word())
    | (1 << NvLayout::HEIGHT.word())
    | (1 << NvLayout::MIN_WIDTH.word())
    | (1 << NvLayout::MIN_HEIGHT.word())
    | (1 << NvLayout::MAX_WIDTH.word())
    | (1 << NvLayout::MAX_HEIGHT.word())
    | (1 << NvLayout::FLEX_BASIS.word())
    | (1 << NvLayout::PADDING_TOP.word())
    | (1 << NvLayout::PADDING_RIGHT.word())
    | (1 << NvLayout::PADDING_BOTTOM.word())
    | (1 << NvLayout::PADDING_LEFT.word())
    | (1 << NvLayout::MARGIN_TOP.word())
    | (1 << NvLayout::MARGIN_RIGHT.word())
    | (1 << NvLayout::MARGIN_BOTTOM.word())
    | (1 << NvLayout::MARGIN_LEFT.word())
    | (1 << NvLayout::INSET_TOP.word())
    | (1 << NvLayout::INSET_RIGHT.word())
    | (1 << NvLayout::INSET_BOTTOM.word())
    | (1 << NvLayout::INSET_LEFT.word())
    | (1 << NvLayout::ROW_GAP.word())
    | (1 << NvLayout::COLUMN_GAP.word());

const LAYOUT_LENGTH_PROPS: &[nativeview_store::Prop<NvLayout, Length>] = &[
    NvLayout::WIDTH, NvLayout::HEIGHT, NvLayout::MIN_WIDTH, NvLayout::MIN_HEIGHT,
    NvLayout::MAX_WIDTH, NvLayout::MAX_HEIGHT, NvLayout::FLEX_BASIS,
    NvLayout::PADDING_TOP, NvLayout::PADDING_RIGHT, NvLayout::PADDING_BOTTOM, NvLayout::PADDING_LEFT,
    NvLayout::MARGIN_TOP, NvLayout::MARGIN_RIGHT, NvLayout::MARGIN_BOTTOM, NvLayout::MARGIN_LEFT,
    NvLayout::INSET_TOP, NvLayout::INSET_RIGHT, NvLayout::INSET_BOTTOM, NvLayout::INSET_LEFT,
    NvLayout::ROW_GAP, NvLayout::COLUMN_GAP,
];

/// Returns `(has_cq_unit, has_vp_unit)` for `id`, inspecting direct `Length` fields AND
/// `Layout::calc_exprs` opcodes across the base row and all conditional/state rules.
pub(crate) fn node_unit_flags(store: &NodeStore, id: NodeId) -> (bool, bool) {
    if !store.is_live(id) || store.is_inline(id) {
        return (false, false);
    }
    let mut has_cq = false;
    let mut has_vp = false;
    let inspect_calc = |rid: ResourceId, cq: &mut bool, vp: &mut bool| {
        if !rid.is_none()
            && let Some(tbl) = store.resource::<CalcTable>(rid)
        {
            if !*cq && tbl.has_container_unit() {
                *cq = true;
            }
            if !*vp && tbl.has_viewport_or_env_unit() {
                *vp = true;
            }
        }
    };
    let inspect_tracks = |rid: ResourceId, cq: &mut bool, vp: &mut bool| {
        if !rid.is_none()
            && let Some(tracks) = store.resource::<GridTracks>(rid)
        {
            if !*cq && tracks.uses_container_unit() {
                *cq = true;
            }
            if !*vp && tracks.uses_viewport_unit() {
                *vp = true;
            }
        }
    };
    if let Some(words) = store.words(id, NvLayout::slot()) {
        for &p in LAYOUT_LENGTH_PROPS {
            let l = p.get(words);
            has_cq |= l.is_container_relative();
            has_vp |= l.is_viewport_relative();
        }
        inspect_calc(NvLayout::CALC_EXPRS.get(words), &mut has_cq, &mut has_vp);
        if has_cq && has_vp {
            return (true, true);
        }
    }
    if let Some(gl) = store.try_row::<GridLayout>(id) {
        inspect_tracks(gl.template_columns(), &mut has_cq, &mut has_vp);
        inspect_tracks(gl.template_rows(), &mut has_cq, &mut has_vp);
        inspect_tracks(gl.auto_columns(), &mut has_cq, &mut has_vp);
        inspect_tracks(gl.auto_rows(), &mut has_cq, &mut has_vp);
        if has_cq && has_vp {
            return (true, true);
        }
    }
    let inspect_patch = |pv: RowPatchView<'_>, cq: &mut bool, vp: &mut bool| {
        if pv.has_table::<NvLayout>() {
            for &p in LAYOUT_LENGTH_PROPS {
                if let Some(l) = pv.get_prop(p) {
                    *cq |= l.is_container_relative();
                    *vp |= l.is_viewport_relative();
                }
            }
            if let Some(rid) = pv.get_res_id(NvLayout::CALC_EXPRS) {
                inspect_calc(rid, cq, vp);
            }
        }
        if pv.has_table::<GridLayout>() {
            for rid in [
                pv.get_res_id(GridLayout::TEMPLATE_COLUMNS),
                pv.get_res_id(GridLayout::TEMPLATE_ROWS),
                pv.get_res_id(GridLayout::AUTO_COLUMNS),
                pv.get_res_id(GridLayout::AUTO_ROWS),
            ]
            .into_iter()
            .flatten()
            {
                inspect_tracks(rid, cq, vp);
            }
        }
    };
    if let Some(rules) = style_rules_of(store, id)
        && rules.has_any(RuleSummaryMask::AFFECTS_LAYOUT)
    {
        for rv in rules.iter() {
            inspect_patch(rv.patch, &mut has_cq, &mut has_vp);
            if has_cq && has_vp {
                return (true, true);
            }
        }
    }
    (has_cq, has_vp)
}

/// Whether Taffy may lay `id` out under a containing block instead of its flat-tree parent
/// (`position: absolute | fixed` from its base row or any `StyleRules` rule), so its
/// `@container` scope must be looked up from its flat-tree ancestors. Hoisting is checked live
/// (`TopLayerIndex`); this static part is precomputed per node.
pub(crate) fn node_may_be_out_of_flow(store: &NodeStore, id: NodeId) -> bool {
    let out_of_flow = |p: NvPosition| matches!(p, NvPosition::Absolute | NvPosition::Fixed);
    let patches_position = |pv: RowPatchView<'_>| pv.get_prop(NvLayout::POSITION).is_some();
    store.is_live(id)
        && !store.is_inline(id)
        && (store.try_row::<NvLayout>(id).is_some_and(|l| out_of_flow(l.position()))
            || responsive_rules_any(store, id, RuleLists::All, patches_position))
}
