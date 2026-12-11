//! Native responsive (`@media` + `@container`) box-style resolution for
//! [`super::TaffyStoreLayout`]: the tiered patch visitor, O(1) environment hashing, and the
//! stack-resident 5-table responsive style overlay.

pub(crate) mod sync;
pub(crate) mod text;

use nativeview_store::{Length, NodeId, NodeStore, NvTable, ResourceId, RowPatchView, Word};
use nativeview_tables::container::{ContainerEnv, ContainerRules};
use nativeview_tables::media::{ConditionalTier, MediaEnv, MediaQuery, cascade_display};
use nativeview_tables::tables::{
    ContainerType, GridItem, GridLayout, Layout as NvLayout, Position as NvPosition,
    Overflow as NvOverflow, Responsive, ResponsiveRules, Scroll, ScrollAxes,
    Transform as TransformTable, Visual,
};
use super::container::scope::{
    ContainerRecord, ContainerScope, GenSlots, resolve_named_container,
};
use super::transform_cb::transform_words_non_identity;

#[inline(always)]
fn canon_f32_bits(v: f32) -> u32 {
    if v == 0.0 {
        0.0f32.to_bits()
    } else {
        v.to_bits()
    }
}

/// Strong 64-bit mix of `seed` and `v` (splitmix64 finalizer): the per-call key mixer of the
/// layout hot path, where a streaming hasher costs more than the lookup it guards.
#[inline(always)]
pub(crate) fn mix64(seed: u64, v: u64) -> u64 {
    let mut z = seed ^ v.wrapping_add(0x9E37_79B9_7F4A_7C15).rotate_left(29);
    z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
    z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
    z ^ (z >> 31)
}

/// Folds `cenv` into `seed` (container chain hashes and committed paragraph env hashes).
#[inline]
pub(crate) fn container_env_hash(seed: u64, cenv: ContainerEnv) -> u64 {
    let bits = |v: Option<f32>| u64::from(canon_f32_bits(v.unwrap_or(0.0)));
    let (sw, sh) = cenv.size_pt.unzip();
    let fb_bits = match cenv.anchored_fallback {
        Some(fb) => {
            let side_bits = match fb.side {
                None => 0u64,
                Some(s) => 1u64 + (s as u64),
            };
            1u64 | ((fb.kind as u64) << 1) | (side_bits << 3)
        }
        None => 0u64,
    };
    let axes = u64::from(cenv.inline_pt.is_some())
        | (u64::from(cenv.size_pt.is_some()) << 1)
        | (fb_bits << 2);
    let seed = mix64(mix64(seed, axes), bits(cenv.inline_pt));
    mix64(seed, bits(sw) | (bits(sh) << 32))
}

/// Deterministic non-zero mix of a [`MediaBreakpoints::signature`] and a container chain hash: the O(1)
/// Taffy cache key of responsive subtrees and the recompile key of responsive paragraphs.
#[inline]
pub(crate) fn env_hash(media_signature: u64, container_chain: u64) -> u64 {
    mix64(mix64(0x4E56_4543_5145_4E56, media_signature), container_chain).max(1)
}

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
            if let Some(rules) = store.resource::<ResponsiveRules>(resp.rules()) {
                for (q, _) in rules.iter() {
                    push(q);
                }
            }
        }
        self.edges.sort_unstable_by(f32::total_cmp);
        self.edges.dedup();
    }

    /// The media signature of `media`: width interval index + color scheme, reduced motion,
    /// and pointer bits.
    #[inline]
    pub(crate) fn signature(&self, media: &MediaEnv) -> u64 {
        let interval = self.edges.partition_point(|&e| e <= media.width_pt) as u64;
        interval
            | (u64::from(media.dark_mode) << 32)
            | (u64::from(media.reduced_motion) << 33)
            | (u64::from(media.coarse_pointer) << 34)
    }
}

const _: () = {
    assert!(NvLayout::DESC.defaults.len() == 28);
    assert!(GridItem::DESC.defaults.len() == 2);
    assert!(TransformTable::DESC.defaults.len() == 7);
};

/// Stack-resident 5-table responsive style overlay (`Layout`, `Visual` layout fields,
/// `GridLayout`, `GridItem`, `Transform`) resolved zero-alloc for nodes with active `Responsive`
/// rules (Patch #5).
#[derive(Clone, Copy)]
pub(crate) struct ResolvedResponsiveStyle {
    pub(crate) show_on_hidden: bool,
    pub(crate) layout_words: [Word; 28],
    pub(crate) border_width: f32,
    pub(crate) overflow_x: NvOverflow,
    pub(crate) overflow_y: NvOverflow,
    pub(crate) scroll_axes: Option<ScrollAxes>,
    pub(crate) grid_template_columns: ResourceId,
    pub(crate) grid_template_rows: ResourceId,
    pub(crate) grid_item_words: [Word; 2],
    pub(crate) tf_words: [Word; 7],
    pub(crate) has_transform: bool,
}

impl ResolvedResponsiveStyle {
    #[inline]
    fn from_store_base(store: &NodeStore, id: NodeId) -> Self {
        let mut layout_words = [0u32; 28];
        store.copy_row_words::<NvLayout>(id, &mut layout_words);
        let vis = store.row::<Visual>(id);
        let (grid_template_columns, grid_template_rows) = store
            .try_row::<GridLayout>(id)
            .map_or((ResourceId::NONE, ResourceId::NONE), |g| {
                (g.template_columns(), g.template_rows())
            });
        let mut grid_item_words = [0u32; 2];
        store.copy_row_words::<GridItem>(id, &mut grid_item_words);
        let mut tf_words = [0u32; 7];
        store.copy_row_words::<TransformTable>(id, &mut tf_words);
        let has_transform = transform_words_non_identity(store, &tf_words);
        Self {
            show_on_hidden: false,
            layout_words,
            border_width: vis.border_width(),
            overflow_x: vis.overflow_x(),
            overflow_y: vis.overflow_y(),
            scroll_axes: store.try_row::<Scroll>(id).map(|s| s.axes()),
            grid_template_columns,
            grid_template_rows,
            grid_item_words,
            tf_words,
            has_transform,
        }
    }

    #[inline]
    fn hidden_only() -> Self {
        let mut layout_words = [0u32; 28];
        layout_words.copy_from_slice(NvLayout::DESC.defaults);
        let mut grid_item_words = [0u32; 2];
        grid_item_words.copy_from_slice(GridItem::DESC.defaults);
        let mut tf_words = [0u32; 7];
        tf_words.copy_from_slice(TransformTable::DESC.defaults);
        Self {
            show_on_hidden: true,
            layout_words,
            border_width: 0.0,
            overflow_x: NvOverflow::Visible,
            overflow_y: NvOverflow::Visible,
            scroll_axes: None,
            grid_template_columns: ResourceId::NONE,
            grid_template_rows: ResourceId::NONE,
            grid_item_words,
            tf_words,
            has_transform: false,
        }
    }

    #[inline]
    fn apply_patch(&mut self, store: &NodeStore, pv: RowPatchView<'_>) {
        pv.apply_table::<NvLayout>(&mut self.layout_words);
        if pv.has_table::<Visual>() {
            if let Some(bw) = pv.get_prop(Visual::BORDER_WIDTH) {
                self.border_width = bw;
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
        }
        pv.apply_table::<GridItem>(&mut self.grid_item_words);
        if pv.apply_table::<TransformTable>(&mut self.tf_words) {
            self.has_transform = transform_words_non_identity(store, &self.tf_words);
        }
    }
}

/// Visits every matching `@media` rule followed by every matching `@container` rule (both
/// unnamed and named `@container <name> (...)`) on `id` in deterministic cascade order
/// (`@layer nv-m` then `@layer nv-cq`), zero allocations.
#[inline]
pub(crate) fn visit_node_responsive_patches<'a>(
    store: &'a NodeStore,
    id: NodeId,
    media_env: &MediaEnv,
    container_scope: ContainerScope,
    container_records: Option<&GenSlots<ContainerRecord>>,
    mut f: impl FnMut(ConditionalTier, RowPatchView<'a>),
) {
    let Some(resp) = store.try_row::<Responsive>(id) else {
        return;
    };
    if let Some(mrules) = store.resource::<ResponsiveRules>(resp.rules()) {
        for (q, pv) in mrules.iter() {
            if q.matches(media_env) {
                f(ConditionalTier::Media, pv);
            }
        }
    }
    if container_scope.env.is_none() {
        return;
    }
    if let Some(crules) = store.resource::<ContainerRules>(resp.container_rules()) {
        for rule in crules.iter_named() {
            let matched = if rule.name_key.0 != 0 {
                container_records
                    .and_then(|recs| {
                        resolve_named_container(
                            recs,
                            container_scope.nearest,
                            rule.name_key,
                            rule.query.queries_height(),
                        )
                    })
                    .is_some_and(|(w, h)| {
                        rule.query.matches_container_with_fallback(
                            w,
                            h,
                            container_scope.env.anchored_fallback,
                        )
                    })
            } else {
                rule.query.matches(&container_scope.env)
            };
            if matched {
                f(ConditionalTier::Container, rule.patch);
            }
        }
    }
}

/// Returns `true` when `id` has a `Responsive::show_on` media gate that fails under `media_env`
/// (Patch #17: matches Web's `display:none!important;`, beating `@media`, `@container`, and
/// `StateRules`).
#[inline]
pub(crate) fn is_node_show_on_hidden(store: &NodeStore, id: NodeId, media_env: &MediaEnv) -> bool {
    store
        .try_row::<Responsive>(id)
        .and_then(|r| r.show_on())
        .is_some_and(|q| !q.matches(media_env))
}

/// Resolves the 5-table responsive overlay for `id`, returning `None` (zero 104-byte copy) when
/// `id` has no `Responsive` row or no rule matches and `show_on` passes.
#[inline]
pub(crate) fn resolve_responsive_style(
    store: &NodeStore,
    id: NodeId,
    media_env: &MediaEnv,
    container_scope: ContainerScope,
    container_records: Option<&GenSlots<ContainerRecord>>,
) -> Option<ResolvedResponsiveStyle> {
    let resp = store.try_row::<Responsive>(id)?;
    if resp.show_on().is_some_and(|q| !q.matches(media_env)) {
        return Some(ResolvedResponsiveStyle::hidden_only());
    }
    let mut state: Option<ResolvedResponsiveStyle> = None;
    visit_node_responsive_patches(
        store,
        id,
        media_env,
        container_scope,
        container_records,
        |tier, pv| {
            let r = state.get_or_insert_with(|| ResolvedResponsiveStyle::from_store_base(store, id));
            let word = NvLayout::DISPLAY.word() as usize;
            let saved = r.layout_words[word];
            let before = NvLayout::DISPLAY.get(&r.layout_words);
            r.apply_patch(store, pv);
            let after = NvLayout::DISPLAY.get(&r.layout_words);
            if cascade_display(store, id, before, Some(tier), after) != after {
                let bits = NvLayout::DISPLAY.mask();
                r.layout_words[word] = (r.layout_words[word] & !bits) | (saved & bits);
            }
        },
    );
    state
}

/// One node's in-pass responsive input of the shared [`crate::StyleCascade`]: the `@media`
/// env plus the `@container` scope and container records that node queries in this layout pass.
pub(crate) struct PassPatches<'a> {
    pub(crate) media: &'a MediaEnv,
    pub(crate) container_scope: ContainerScope,
    pub(crate) container_records: Option<&'a GenSlots<ContainerRecord>>,
}

impl crate::scene::ResponsivePatches for PassPatches<'_> {
    #[inline]
    fn visit_responsive_patches<'a>(
        &self,
        store: &'a NodeStore,
        id: NodeId,
        f: &mut dyn FnMut(ConditionalTier, RowPatchView<'a>),
    ) {
        visit_node_responsive_patches(
            store,
            id,
            self.media,
            self.container_scope,
            self.container_records,
            f,
        );
    }

    #[inline]
    fn is_show_on_hidden(&self, store: &NodeStore, id: NodeId) -> bool {
        is_node_show_on_hidden(store, id, self.media)
    }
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

/// Which conditional rule lists [`responsive_rules_any`] scans.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum RuleLists {
    Media,
    MediaAndContainer,
}

/// Whether any of `id`'s `@media` (and, with [`RuleLists::MediaAndContainer`], `@container`)
/// rules matches `pred`, regardless of whether the rule currently applies: the one scan behind
/// every "may a rule change this?" question (position, display, container type).
pub(crate) fn responsive_rules_any(
    store: &NodeStore,
    id: NodeId,
    lists: RuleLists,
    pred: impl Fn(RowPatchView<'_>) -> bool,
) -> bool {
    let Some(resp) = store.try_row::<Responsive>(id) else {
        return false;
    };
    let media = !resp.rules().is_none()
        && store
            .resource::<ResponsiveRules>(resp.rules())
            .is_some_and(|r| r.iter().any(|(_, pv)| pred(pv)));
    media
        || (lists == RuleLists::MediaAndContainer
            && !resp.container_rules().is_none()
            && store
                .resource::<ContainerRules>(resp.container_rules())
                .is_some_and(|r| r.iter().any(|(_, pv)| pred(pv))))
}

/// Whether `id` is, or through a conditional/state rule may become, a query container.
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
            || responsive_rules_any(store, id, RuleLists::MediaAndContainer, is_container)
            || crate::scene::state_rules_of(store, id)
                .is_some_and(|r| r.iter().any(|(_, pv)| is_container(pv))))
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
    responsive_rules_any(store, id, RuleLists::MediaAndContainer, may_contain)
        || crate::scene::state_rules_of(store, id)
            .is_some_and(|r| r.iter().any(|(_, pv)| may_contain(pv)))
}

/// Bitmask of `Visual` words whose edits may flip [`sync::NodeStyleFlags::RELAYOUT_BOUNDARY`].
pub(crate) const VISUAL_OVERFLOW_WORD_MASK: u32 =
    (1 << Visual::OVERFLOW_X.word()) | (1 << Visual::OVERFLOW_Y.word());

/// Bitmask of `Layout` words whose edits may flip [`sync::NodeStyleFlags`] (`container_type`,
/// `position`, or any `Length` field that can hold `cqw`/`cqh`/`cqi`/`cqb`).
pub(crate) const LAYOUT_FLAG_WORD_MASK: u32 = (1 << NvLayout::CONTAINER_TYPE.word())
    | (1 << NvLayout::POSITION.word())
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

/// Whether `id`'s base `Layout` row or any conditional/state rule uses a container-relative
/// length unit (`cqw`/`cqh`/`cqi`/`cqb`).
pub(crate) fn node_has_cq_unit(store: &NodeStore, id: NodeId) -> bool {
    const LENGTH_PROPS: &[nativeview_store::Prop<NvLayout, Length>] = &[
        NvLayout::WIDTH, NvLayout::HEIGHT, NvLayout::MIN_WIDTH, NvLayout::MIN_HEIGHT,
        NvLayout::MAX_WIDTH, NvLayout::MAX_HEIGHT, NvLayout::FLEX_BASIS,
        NvLayout::PADDING_TOP, NvLayout::PADDING_RIGHT, NvLayout::PADDING_BOTTOM, NvLayout::PADDING_LEFT,
        NvLayout::MARGIN_TOP, NvLayout::MARGIN_RIGHT, NvLayout::MARGIN_BOTTOM, NvLayout::MARGIN_LEFT,
        NvLayout::INSET_TOP, NvLayout::INSET_RIGHT, NvLayout::INSET_BOTTOM, NvLayout::INSET_LEFT,
        NvLayout::ROW_GAP, NvLayout::COLUMN_GAP,
    ];
    if !store.is_live(id) || store.is_inline(id) {
        return false;
    }
    if let Some(words) = store.words(id, NvLayout::slot()) {
        for &p in LENGTH_PROPS {
            if p.get(words).is_container_relative() {
                return true;
            }
        }
    }
    let patch_has = |pv: RowPatchView<'_>| {
        pv.has_table::<NvLayout>()
            && LENGTH_PROPS
                .iter()
                .any(|&p| pv.get_prop(p).is_some_and(Length::is_container_relative))
    };
    responsive_rules_any(store, id, RuleLists::MediaAndContainer, patch_has)
        || crate::scene::state_rules_of(store, id)
            .is_some_and(|r| r.iter().any(|(_, pv)| patch_has(pv)))
}

/// Whether Taffy may lay `id` out under a containing block instead of its flat-tree parent
/// (`position: absolute | fixed` from its base row, an `@media` / `@container` rule, or a state
/// rule), so its `@container` scope must be looked up from its flat-tree ancestors. Hoisting is
/// checked live (`TopLayerIndex`); this static part is precomputed per node.
pub(crate) fn node_may_be_out_of_flow(store: &NodeStore, id: NodeId) -> bool {
    let out_of_flow = |p: NvPosition| matches!(p, NvPosition::Absolute | NvPosition::Fixed);
    let patches_position = |pv: RowPatchView<'_>| pv.get_prop(NvLayout::POSITION).is_some();
    store.is_live(id)
        && !store.is_inline(id)
        && (store.try_row::<NvLayout>(id).is_some_and(|l| out_of_flow(l.position()))
            || responsive_rules_any(store, id, RuleLists::MediaAndContainer, patches_position)
            || crate::scene::state_rules_of(store, id)
                .is_some_and(|r| r.iter().any(|(_, pv)| patches_position(pv))))
}
