//! Native responsive (`@media` + `@container`) box-style resolution for
//! [`super::TaffyStoreLayout`]: the tiered patch visitor, O(1) environment hashing, and the
//! stack-resident 5-table responsive style overlay.

use nve_store::{NodeId, NodeStore, NveTable, ResourceId, RowPatchView, Word};
use nve_tables::container::{ContainerEnv, ContainerRules};
use nve_tables::media::{ConditionalTier, MediaEnv, MediaQuery, cascade_display};
use nve_tables::tables::{
    ContainerType, Display as NveDisplay, GridItem, GridLayout, Layout as NveLayout,
    Overflow as NveOverflow, Position as NvePosition, Responsive, ResponsiveRules,
    Transform as TransformTable, Visual, is_closed_overlay, is_hidden_text_input,
};
use nve_tables::transform::Transform2D;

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
fn mix64(seed: u64, v: u64) -> u64 {
    let mut z = seed ^ v.wrapping_add(0x9E37_79B9_7F4A_7C15).rotate_left(29);
    z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
    z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
    z ^ (z >> 31)
}

/// Folds `cenv` into `seed` (container chain hashes and committed paragraph env hashes).
#[inline]
pub(super) fn container_env_hash(seed: u64, cenv: ContainerEnv) -> u64 {
    let bits = |v: Option<f32>| u64::from(canon_f32_bits(v.unwrap_or(0.0)));
    let (sw, sh) = cenv.size_pt.unzip();
    let axes = u64::from(cenv.inline_pt.is_some()) | (u64::from(cenv.size_pt.is_some()) << 1);
    let seed = mix64(mix64(seed, axes), bits(cenv.inline_pt));
    mix64(seed, bits(sw) | (bits(sh) << 32))
}

/// Deterministic non-zero mix of a [`MediaBreakpoints::signature`] and a container chain hash: the O(1)
/// Taffy cache key of responsive subtrees and the recompile key of responsive paragraphs.
#[inline]
pub(super) fn env_hash(media_signature: u64, container_chain: u64) -> u64 {
    mix64(mix64(0x4E56_4543_5145_4E56, media_signature), container_chain).max(1)
}

/// Every width edge (`min`, `max + 1`) of the store's `@media` rules and `show_on` gates, sorted
/// and unique. Within one interval between edges every width query matches identically, so the
/// interval index (plus the non-width media features) is the media part of every responsive
/// cache key: a resize that crosses no breakpoint keeps Taffy's caches warm, in O(log edges).
#[derive(Debug, Default)]
pub(super) struct MediaBreakpoints {
    edges: Vec<f32>,
}

impl MediaBreakpoints {
    /// Recollects the edges (only when the responsive rule set changed).
    pub(super) fn rebuild(&mut self, store: &NodeStore) {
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
    pub(super) fn signature(&self, media: &MediaEnv) -> u64 {
        let interval = self.edges.partition_point(|&e| e <= media.width_pt) as u64;
        interval
            | (u64::from(media.dark_mode) << 32)
            | (u64::from(media.reduced_motion) << 33)
            | (u64::from(media.coarse_pointer) << 34)
    }
}

const _: () = {
    assert!(NveLayout::DESC.defaults.len() == 26);
    assert!(GridItem::DESC.defaults.len() == 2);
    assert!(TransformTable::DESC.defaults.len() == 7);
};

/// Stack-resident 5-table responsive style overlay (`Layout`, `Visual` layout fields,
/// `GridLayout`, `GridItem`, `Transform`) resolved zero-alloc for nodes with active `Responsive`
/// rules (Patch #5).
#[derive(Clone, Copy)]
pub(super) struct ResolvedResponsiveStyle {
    pub(super) show_on_hidden: bool,
    pub(super) layout_words: [Word; 26],
    pub(super) border_width: f32,
    pub(super) overflow_x: NveOverflow,
    pub(super) overflow_y: NveOverflow,
    pub(super) grid_template_columns: ResourceId,
    pub(super) grid_template_rows: ResourceId,
    pub(super) grid_item_words: [Word; 2],
    pub(super) has_transform: bool,
}

impl ResolvedResponsiveStyle {
    #[inline]
    fn from_store_base(store: &NodeStore, id: NodeId) -> (Self, [Word; 7]) {
        let mut layout_words = [0u32; 26];
        store.copy_row_words::<NveLayout>(id, &mut layout_words);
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
        (
            Self {
                show_on_hidden: false,
                layout_words,
                border_width: vis.border_width(),
                overflow_x: vis.overflow_x(),
                overflow_y: vis.overflow_y(),
                grid_template_columns,
                grid_template_rows,
                grid_item_words,
                has_transform,
            },
            tf_words,
        )
    }

    #[inline]
    fn hidden_only() -> Self {
        let mut layout_words = [0u32; 26];
        layout_words.copy_from_slice(NveLayout::DESC.defaults);
        let mut grid_item_words = [0u32; 2];
        grid_item_words.copy_from_slice(GridItem::DESC.defaults);
        Self {
            show_on_hidden: true,
            layout_words,
            border_width: 0.0,
            overflow_x: NveOverflow::Visible,
            overflow_y: NveOverflow::Visible,
            grid_template_columns: ResourceId::NONE,
            grid_template_rows: ResourceId::NONE,
            grid_item_words,
            has_transform: false,
        }
    }

    #[inline]
    fn apply_patch(&mut self, store: &NodeStore, pv: RowPatchView<'_>, tf_words: &mut [Word; 7]) {
        pv.apply_table::<NveLayout>(&mut self.layout_words);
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
        if pv.has_table::<GridLayout>() {
            if let Some(cols) = pv.get_res_id(GridLayout::TEMPLATE_COLUMNS) {
                self.grid_template_columns = cols;
            }
            if let Some(rows) = pv.get_res_id(GridLayout::TEMPLATE_ROWS) {
                self.grid_template_rows = rows;
            }
        }
        pv.apply_table::<GridItem>(&mut self.grid_item_words);
        if pv.apply_table::<TransformTable>(tf_words) {
            self.has_transform = transform_words_non_identity(store, tf_words);
        }
    }
}

#[inline]
fn transform_words_non_identity(store: &NodeStore, tf_words: &[Word; 7]) -> bool {
    let t = store.row_from_words::<TransformTable>(tf_words);
    !Transform2D {
        translate_x: t.translate_x(),
        translate_y: t.translate_y(),
        scale_x: t.scale_x(),
        scale_y: t.scale_y(),
        rotate_deg: t.rotate_deg(),
        origin_x: t.origin_x(),
        origin_y: t.origin_y(),
    }
    .is_identity()
}

/// Visits every matching `@media` rule followed by every matching `@container` rule on `id`
/// in deterministic cascade order (`@layer nve-m` then `@layer nve-cq`), zero allocations.
#[inline]
pub(crate) fn visit_node_responsive_patches<'a>(
    store: &'a NodeStore,
    id: NodeId,
    media_env: &MediaEnv,
    container_env: ContainerEnv,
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
    if container_env.is_none() {
        return;
    }
    if let Some(crules) = store.resource::<ContainerRules>(resp.container_rules()) {
        for (q, pv) in crules.iter() {
            if q.matches(&container_env) {
                f(ConditionalTier::Container, pv);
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
pub(super) fn resolve_responsive_style(
    store: &NodeStore,
    id: NodeId,
    media_env: &MediaEnv,
    container_env: ContainerEnv,
) -> Option<ResolvedResponsiveStyle> {
    let resp = store.try_row::<Responsive>(id)?;
    if resp.show_on().is_some_and(|q| !q.matches(media_env)) {
        return Some(ResolvedResponsiveStyle::hidden_only());
    }
    let mut state: Option<(ResolvedResponsiveStyle, [Word; 7])> = None;
    visit_node_responsive_patches(store, id, media_env, container_env, |tier, pv| {
        let (r, tf) =
            state.get_or_insert_with(|| ResolvedResponsiveStyle::from_store_base(store, id));
        let word = NveLayout::DISPLAY.word() as usize;
        let saved = r.layout_words[word];
        let before = NveLayout::DISPLAY.get(&r.layout_words);
        r.apply_patch(store, pv, tf);
        let after = NveLayout::DISPLAY.get(&r.layout_words);
        if cascade_display(store, id, before, Some(tier), after) != after {
            let bits = NveLayout::DISPLAY.mask();
            r.layout_words[word] = (r.layout_words[word] & !bits) | (saved & bits);
        }
    });
    state.map(|(r, _)| r)
}

/// Fast-path effective `(display, position, container_type, show_on_hidden)` for `round_stack`,
/// OOF lookup, and `display: contents` checks without copying full 26-word `Layout` rows.
#[inline]
pub(super) fn resolve_effective_box_flags(
    store: &NodeStore,
    id: NodeId,
    media_env: &MediaEnv,
    container_env: ContainerEnv,
) -> (NveDisplay, NvePosition, ContainerType, bool) {
    let (mut disp, mut pos, mut ct) = store.try_row::<NveLayout>(id).map_or(
        (NveDisplay::Flex, NvePosition::Static, ContainerType::Normal),
        |l| (l.display(), l.position(), l.container_type()),
    );
    if is_hidden_text_input(store, id) || is_closed_overlay(store, id) {
        return (NveDisplay::None, pos, ContainerType::Normal, true);
    }
    if is_node_show_on_hidden(store, id, media_env) {
        return (NveDisplay::None, pos, ContainerType::Normal, true);
    }
    visit_node_responsive_patches(store, id, media_env, container_env, |tier, pv| {
        if let Some(d) = pv.get_prop(NveLayout::DISPLAY) {
            disp = cascade_display(store, id, disp, Some(tier), d);
        }
        if let Some(p) = pv.get_prop(NveLayout::POSITION) {
            pos = p;
        }
        if let Some(c) = pv.get_prop(NveLayout::CONTAINER_TYPE) {
            ct = c;
        }
    });
    (disp, pos, ct, false)
}

/// One memoized responsive overlay: `(env key, resolved style)`; key `0` = empty.
pub(super) type RespMemo = (u64, Option<ResolvedResponsiveStyle>);

/// Dense index of a responsive node's [`RespMemo`] entry (`NONE` = no `Responsive` row).
#[repr(transparent)]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) struct RespMemoSlot(u32);

impl RespMemoSlot {
    pub(super) const NONE: Self = Self(u32::MAX);

    #[inline]
    pub(super) fn new(index: usize) -> Self {
        Self(u32::try_from(index).unwrap_or(u32::MAX))
    }

    #[inline]
    pub(super) fn index(self) -> Option<usize> {
        (self != Self::NONE).then_some(self.0 as usize)
    }
}

/// Returns `true` if one of `id`'s `@media` rules patches `Layout::display`.
pub(super) fn media_rules_patch_display(store: &NodeStore, id: NodeId) -> bool {
    store
        .try_row::<Responsive>(id)
        .filter(|r| !r.rules().is_none())
        .and_then(|r| store.resource::<ResponsiveRules>(r.rules()))
        .is_some_and(|rules| {
            rules
                .iter()
                .any(|(_, pv)| pv.get_prop(NveLayout::DISPLAY).is_some())
        })
}

/// Returns `true` if `id` currently has `Layout::container_type != Normal` OR carries a
/// `Responsive` rule that may set `Layout::container_type != Normal`.
pub(super) fn node_may_be_container(store: &NodeStore, id: NodeId) -> bool {
    if !store.is_live(id) || store.is_inline(id) {
        return false;
    }
    if store
        .try_row::<NveLayout>(id)
        .is_some_and(|l| l.container_type() != ContainerType::Normal)
    {
        return true;
    }
    let Some(resp) = store.try_row::<Responsive>(id) else {
        return false;
    };
    let check_patch = |pv: RowPatchView<'_>| {
        pv.get_prop(NveLayout::CONTAINER_TYPE)
            .is_some_and(|c| c != ContainerType::Normal)
    };
    if !resp.rules().is_none()
        && let Some(mrules) = store.resource::<ResponsiveRules>(resp.rules())
        && mrules.iter().any(|(_, pv)| check_patch(pv))
    {
        return true;
    }
    if !resp.container_rules().is_none()
        && let Some(crules) = store.resource::<ContainerRules>(resp.container_rules())
        && crules.iter().any(|(_, pv)| check_patch(pv))
    {
        return true;
    }
    false
}
