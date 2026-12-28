//! Native responsive (`@media` + `@container`) box-style resolution for
//! [`super::TaffyStoreLayout`]: the tiered patch visitor, O(1) environment hashing, and the
//! stack-resident 5-table responsive style overlay.

pub(crate) mod state_sync;
pub(crate) mod sync;
pub(crate) use crate::responsive::text;
pub(crate) use crate::responsive::{
    PassPatches, env_hash, is_node_show_on_hidden, mix64, visit_node_style_rules,
};

use nativeview_engine::InteractionTracker;
use nativeview_store::{Length, NodeId, NodeStore, NvTable, ResourceId, RowPatchView, Word};
use nativeview_tables::interaction::style_rules_of;
use nativeview_tables::media::{MediaEnv, MediaQuery, cascade_display};
use nativeview_tables::rules::RuleSummaryMask;
use nativeview_tables::tables::{
    BorderStyle, BoxBorders, CalcTable, ContainerType, GridAutoFlow, GridItem, GridLayout,
    GridTracks, Layout as NvLayout, Overflow as NvOverflow, Position as NvPosition, Responsive,
    Scroll, ScrollAxes, Transform as TransformTable, Visual,
};
use super::container::scope::{ContainerRecord, ContainerScope, GenSlots};
use super::transform_cb::transform_words_non_identity;

/// Every width edge (`min`, `max + 1`) of the store's `@media` rules and `show_on` gates, sorted
/// and unique. Within one interval between edges every width query matches identically, so the
/// interval index (plus the non-width media features) is the media part of every responsive
/// cache key: a resize that crosses no breakpoint keeps Taffy's caches warm, in O(log edges).
#[derive(Debug, Default)]
pub(crate) struct MediaBreakpoints {
    edges: Vec<f32>,
}

impl MediaBreakpoints {
    /// Recollects the edges (only when the responsive rule set changed).
    pub(crate) fn rebuild(&mut self, store: &NodeStore) {
        self.edges.clear();
        let mut push = |q: MediaQuery| {
            if let Some(min) = q.min_width_opt() {
                self.edges.push(f32::from(min));
            }
            if let Some(max) = q.max_width_opt() {
                self.edges.push(f32::from(max) + 1.0);
            }
        };
        for i in 0..store.capacity() {
            let Some(id) = store.id_at(i) else { continue };
            let Some(resp) = store.try_row::<Responsive>(id) else {
                continue;
            };
            if let Some(q) = resp.show_on() {
                push(q);
            }
            if let Some(rules) = style_rules_of(store, id)
                && rules.has_any(RuleSummaryMask::HAS_MEDIA)
            {
                for rv in rules.iter() {
                    if let Some(q) = rv.predicate.media {
                        push(q);
                    }
                }
            }
        }
        self.edges.sort_unstable_by(f32::total_cmp);
        self.edges.dedup();
    }

    /// The media signature of `media`: width interval index + color scheme, reduced motion,
    /// pointer, print, orientation, contrast, and forced-colors bits.
    #[inline]
    pub(crate) fn signature(&self, media: &MediaEnv) -> u64 {
        let interval = self.edges.partition_point(|&e| e <= media.width_pt) as u64;
        let is_landscape = media.width_pt > media.height_pt;
        interval
            | (u64::from(media.dark_mode) << 32)
            | (u64::from(media.reduced_motion) << 33)
            | (u64::from(media.coarse_pointer) << 34)
            | (u64::from(media.is_print) << 35)
            | (u64::from(is_landscape) << 36)
            | (u64::from(media.forced_colors) << 37)
            | (u64::from(media.contrast as u8) << 38)
    }
}

const _: () = {
    assert!(NvLayout::DESC.defaults.len() == nativeview_tables::tables::LAYOUT_WORDS);
    assert!(GridItem::DESC.defaults.len() == 2);
    assert!(TransformTable::DESC.defaults.len() == nativeview_tables::tables::TRANSFORM_WORDS);
};

/// Stack-resident 5-table responsive style overlay (`Layout`, `Visual` layout fields,
/// `GridLayout`, `GridItem`, `Transform`) resolved zero-alloc for nodes with active `Responsive`
/// rules (Patch #5).
#[derive(Clone, Copy)]
pub(crate) struct ResolvedResponsiveStyle {
    pub(crate) show_on_hidden: bool,
    pub(crate) layout_words: [Word; nativeview_tables::tables::LAYOUT_WORDS],
    pub(crate) border_width: f32,
    pub(crate) border_style: BorderStyle,
    pub(crate) box_borders: Option<BoxBorders>,
    pub(crate) overflow_x: NvOverflow,
    pub(crate) overflow_y: NvOverflow,
    pub(crate) scroll_axes: Option<ScrollAxes>,
    pub(crate) grid_template_columns: ResourceId,
    pub(crate) grid_template_rows: ResourceId,
    pub(crate) grid_auto_columns: ResourceId,
    pub(crate) grid_auto_rows: ResourceId,
    pub(crate) grid_auto_flow: GridAutoFlow,
    pub(crate) grid_item_words: [Word; 2],
    pub(crate) tf_words: [Word; nativeview_tables::tables::TRANSFORM_WORDS],
    pub(crate) has_transform: bool,
    /// Per-field winning `CalcTable` resource ID for canonical `Layout` calc slots (`0..21`).
    /// Composes arbitrary numbers of matching responsive rules with 0 heap allocs and O(1) lookup.
    pub(crate) calc_slot_res: [ResourceId; nativeview_tables::tables::calc_field::COUNT],
    /// Fallback layer stack for non-canonical calc slots `>= calc_field::COUNT`.
    pub(crate) calc_extra_layers: [ResourceId; 4],
    pub(crate) calc_extra_count: u8,
}

impl ResolvedResponsiveStyle {
    #[inline]
    fn record_calc_table(&mut self, store: &NodeStore, cid: ResourceId) {
        if cid.is_none() {
            return;
        }
        let Some(table) = store.resource::<nativeview_tables::tables::CalcTable>(cid) else {
            return;
        };
        let mut has_extra = false;
        for (slot, _) in table.iter() {
            let idx = usize::from(slot);
            if idx < self.calc_slot_res.len() {
                self.calc_slot_res[idx] = cid;
            } else {
                has_extra = true;
            }
        }
        if has_extra {
            let count = usize::from(self.calc_extra_count);
            if count < self.calc_extra_layers.len() {
                self.calc_extra_layers[count] = cid;
                self.calc_extra_count += 1;
            } else {
                self.calc_extra_layers[self.calc_extra_layers.len() - 1] = cid;
            }
        }
    }

    #[inline]
    fn from_store_base(store: &NodeStore, id: NodeId) -> Self {
        let mut layout_words = [0u32; nativeview_tables::tables::LAYOUT_WORDS];
        store.copy_row_words::<NvLayout>(id, &mut layout_words);
        let vis = store.row::<Visual>(id);
        let (grid_template_columns, grid_template_rows, grid_auto_columns, grid_auto_rows, grid_auto_flow) =
            store.try_row::<GridLayout>(id).map_or(
                (ResourceId::NONE, ResourceId::NONE, ResourceId::NONE, ResourceId::NONE, GridAutoFlow::Row),
                |g| (g.template_columns(), g.template_rows(), g.auto_columns(), g.auto_rows(), g.auto_flow()),
            );
        let mut grid_item_words = [0u32; 2];
        store.copy_row_words::<GridItem>(id, &mut grid_item_words);
        let mut tf_words = [0u32; nativeview_tables::tables::TRANSFORM_WORDS];
        store.copy_row_words::<TransformTable>(id, &mut tf_words);
        let has_transform = transform_words_non_identity(store, &tf_words);
        let base_calc = NvLayout::CALC_EXPRS.get(&layout_words);
        let bb_id = vis.box_borders();
        let box_borders = (!bb_id.is_none())
            .then(|| store.resource::<BoxBorders>(bb_id).map(|v| v.to_owned()))
            .flatten();
        let mut out = Self {
            show_on_hidden: false,
            layout_words,
            border_width: vis.border_width(),
            border_style: vis.border_style(),
            box_borders,
            overflow_x: vis.overflow_x(),
            overflow_y: vis.overflow_y(),
            scroll_axes: store.try_row::<Scroll>(id).map(|s| s.axes()),
            grid_template_columns,
            grid_template_rows,
            grid_auto_columns,
            grid_auto_rows,
            grid_auto_flow,
            grid_item_words,
            tf_words,
            has_transform,
            calc_slot_res: [ResourceId::NONE; nativeview_tables::tables::calc_field::COUNT],
            calc_extra_layers: [ResourceId::NONE; 4],
            calc_extra_count: 0,
        };
        out.record_calc_table(store, base_calc);
        out
    }

    #[inline]
    fn hidden_only() -> Self {
        let mut layout_words = [0u32; nativeview_tables::tables::LAYOUT_WORDS];
        layout_words.copy_from_slice(NvLayout::DESC.defaults);
        let mut grid_item_words = [0u32; 2];
        grid_item_words.copy_from_slice(GridItem::DESC.defaults);
        let mut tf_words = [0u32; nativeview_tables::tables::TRANSFORM_WORDS];
        tf_words.copy_from_slice(TransformTable::DESC.defaults);
        Self {
            show_on_hidden: true,
            layout_words,
            border_width: 0.0,
            border_style: BorderStyle::Solid,
            box_borders: None,
            overflow_x: NvOverflow::Visible,
            overflow_y: NvOverflow::Visible,
            scroll_axes: None,
            grid_template_columns: ResourceId::NONE,
            grid_template_rows: ResourceId::NONE,
            grid_auto_columns: ResourceId::NONE,
            grid_auto_rows: ResourceId::NONE,
            grid_auto_flow: GridAutoFlow::Row,
            grid_item_words,
            tf_words,
            has_transform: false,
            calc_slot_res: [ResourceId::NONE; nativeview_tables::tables::calc_field::COUNT],
            calc_extra_layers: [ResourceId::NONE; 4],
            calc_extra_count: 0,
        }
    }

    #[inline]
    fn apply_patch(&mut self, store: &NodeStore, pv: RowPatchView<'_>, is_rtl: bool) {
        if pv.has_table::<NvLayout>()
            && let Some(cid) = pv.get_res_id(NvLayout::CALC_EXPRS)
        {
            self.record_calc_table(store, cid);
        }
        pv.apply_table::<NvLayout>(&mut self.layout_words);
        if pv.has_table::<Visual>() {
            if let Some(bw) = pv.get_prop(Visual::BORDER_WIDTH) {
                self.border_width = bw;
                if let Some(ref mut bb) = self.box_borders {
                    bb.clear_side_widths();
                }
            }
            if let Some(bs) = pv.get_prop(Visual::BORDER_STYLE) {
                self.border_style = bs;
                if let Some(ref mut bb) = self.box_borders {
                    bb.clear_side_styles();
                }
            }
            if let Some(rid) = pv.get_res_id(Visual::BOX_BORDERS) {
                if rid.is_none() {
                    self.box_borders = None;
                } else if let Some(view) = store.resource::<BoxBorders>(rid) {
                    let patch_bb = view.to_owned();
                    match self.box_borders {
                        Some(ref mut acc) => acc.merge_from(&patch_bb, is_rtl),
                        None => self.box_borders = Some(patch_bb),
                    }
                }
            }
            if let Some(ox) = pv.get_prop(Visual::OVERFLOW_X) {
                self.overflow_x = ox;
            }
            if let Some(oy) = pv.get_prop(Visual::OVERFLOW_Y) {
                self.overflow_y = oy;
            }
        }
        if pv.has_table::<Scroll>()
            && let Some(axes) = pv.get_prop(Scroll::AXES)
        {
            self.scroll_axes = Some(axes);
        }
        if pv.has_table::<GridLayout>() {
            if let Some(cols) = pv.get_res_id(GridLayout::TEMPLATE_COLUMNS) {
                self.grid_template_columns = cols;
            }
            if let Some(rows) = pv.get_res_id(GridLayout::TEMPLATE_ROWS) {
                self.grid_template_rows = rows;
            }
            if let Some(acols) = pv.get_res_id(GridLayout::AUTO_COLUMNS) {
                self.grid_auto_columns = acols;
            }
            if let Some(arows) = pv.get_res_id(GridLayout::AUTO_ROWS) {
                self.grid_auto_rows = arows;
            }
            if let Some(flow) = pv.get_prop(GridLayout::AUTO_FLOW) {
                self.grid_auto_flow = flow;
            }
        }
        pv.apply_table::<GridItem>(&mut self.grid_item_words);
        if pv.apply_table::<TransformTable>(&mut self.tf_words) {
            self.has_transform = transform_words_non_identity(store, &self.tf_words);
        }
    }
}

/// Resolves the 5-table style overlay for `id` across ALL matching `StyleRules` (media,
/// container, state, compound, `data-*`, `:has()`, `NOT_FIRST_CHILD`), returning `None` (zero
/// 104-byte copy) when `id` has no `Responsive` row or no layout/transform rule matches and
/// `show_on` passes.
#[inline]
pub(crate) fn resolve_responsive_style(
    store: &NodeStore,
    id: NodeId,
    media_env: &MediaEnv,
    container_scope: ContainerScope,
    container_records: Option<&GenSlots<ContainerRecord>>,
    interaction: Option<&InteractionTracker>,
) -> Option<ResolvedResponsiveStyle> {
    let own_resp = store.try_row::<Responsive>(id);
    if let Some(resp) = own_resp
        && resp.show_on().is_some_and(|q| !q.matches(media_env))
    {
        return Some(ResolvedResponsiveStyle::hidden_only());
    }
    let parent_has_divide = store
        .parent(id)
        .filter(|&p| p != id)
        .and_then(|p| style_rules_of(store, p))
        .is_some_and(|r| r.has_any(RuleSummaryMask::HAS_CHILD_DIVIDE));
    if own_resp.is_none() && !parent_has_divide {
        return None;
    }
    let is_rtl = crate::responsive::resolve_responsive_is_rtl(
        store, id, Some(media_env), container_scope, container_records, interaction,
    );
    let mut state: Option<ResolvedResponsiveStyle> = None;
    let mask = RuleSummaryMask::AFFECTS_LAYOUT
        | RuleSummaryMask::AFFECTS_BOX
        | RuleSummaryMask::AFFECTS_TRANSFORM;
    if parent_has_divide {
        let mut divide_bb: Option<BoxBorders> = None;
        crate::responsive::visit_node_style_rules_scoped(
            store, id, Some(media_env), container_scope, container_records, interaction,
            mask, crate::responsive::RuleVisitScope::ParentDivideOnly,
            |_, pv| {
                if let Some(rid) = pv.get_res_id(Visual::BOX_BORDERS)
                    && !rid.is_none()
                    && let Some(view) = store.resource::<BoxBorders>(rid)
                {
                    let pb = view.to_owned();
                    match divide_bb {
                        Some(ref mut acc) => acc.merge_from(&pb, is_rtl),
                        None => divide_bb = Some(pb),
                    }
                }
            },
        );
        if let Some(mut dbb) = divide_bb {
            let mut base = ResolvedResponsiveStyle::from_store_base(store, id);
            if base.border_width > 0.0 { dbb.clear_side_widths(); }
            if base.border_style != BorderStyle::Solid { dbb.clear_side_styles(); }
            if let Some(ref own_bb) = base.box_borders { dbb.merge_from(own_bb, is_rtl); }
            base.box_borders = (!dbb.is_empty()).then_some(dbb);
            state = Some(base);
        }
    }
    crate::responsive::visit_node_style_rules_scoped(
        store, id, Some(media_env), container_scope, container_records, interaction,
        mask, crate::responsive::RuleVisitScope::OwnOnly,
        |tier, pv| {
            let r = state.get_or_insert_with(|| ResolvedResponsiveStyle::from_store_base(store, id));
            let word = NvLayout::DISPLAY.word() as usize;
            let saved = r.layout_words[word];
            let before = NvLayout::DISPLAY.get(&r.layout_words);
            r.apply_patch(store, pv, is_rtl);
            let after = NvLayout::DISPLAY.get(&r.layout_words);
            if cascade_display(store, id, before, tier, after) != after {
                let bits = NvLayout::DISPLAY.mask();
                r.layout_words[word] = (r.layout_words[word] & !bits) | (saved & bits);
            }
        },
    );
    state
}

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

/// Which conditional rule subsets [`responsive_rules_any`] scans.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum RuleLists {
    Media,
    All,
}

/// Whether any of `id`'s `StyleRules` (filtered to `HAS_MEDIA` when [`RuleLists::Media`])
/// matches `pred`, regardless of whether the rule currently applies.
pub(crate) fn responsive_rules_any(
    store: &NodeStore,
    id: NodeId,
    lists: RuleLists,
    pred: impl Fn(RowPatchView<'_>) -> bool,
) -> bool {
    let Some(rules) = style_rules_of(store, id) else {
        return false;
    };
    if lists == RuleLists::Media && !rules.has_any(RuleSummaryMask::HAS_MEDIA) {
        return false;
    }
    rules.iter().any(|rv| {
        (lists == RuleLists::All || rv.predicate.media.is_some()) && pred(rv.patch)
    })
}

/// Whether `id` is, or through any `StyleRules` rule may become, a query container.
pub(crate) fn node_may_be_container(store: &NodeStore, id: NodeId) -> bool {
    let is_container = |pv: RowPatchView<'_>| {
        pv.get_prop(NvLayout::CONTAINER_TYPE)
            .is_some_and(|c| c != ContainerType::Normal)
    };
    store.is_live(id)
        && !store.is_inline(id)
        && (store
            .try_row::<NvLayout>(id)
            .is_some_and(|l| l.container_type() != ContainerType::Normal)
            || responsive_rules_any(store, id, RuleLists::All, is_container))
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
