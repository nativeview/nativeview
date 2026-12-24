//! Engine-agnostic unified [`nativeview_tables::rules::StyleRules`] cascade visitors,
//! query-container scope tables, and responsive typography helpers shared by [`crate::DisplayEnv`],
//! [`crate::ParagraphStore`], [`crate::scene`], and (when `feature = "taffy"` is enabled)
//! `TaffyStoreLayout`.

pub(crate) mod eval;
pub(crate) mod scope;
pub(crate) mod text;

use nativeview_engine::InteractionTracker;
use nativeview_store::{NodeId, NodeStore, RowPatchView};
#[cfg(feature = "taffy")]
use nativeview_tables::container::ContainerEnv;
use nativeview_tables::interaction::{InteractionState, node_selectors_of, style_rules_of};
use nativeview_tables::media::{ConditionalTier, MediaEnv};
use nativeview_tables::rules::{RuleSummaryMask, StructuralFlags};
use nativeview_tables::tables::Responsive;

use eval::{
    matches_group_target, matches_has_child, matches_not_first_child, matches_peer_target,
    resolve_effective_state,
};
use scope::{ContainerRecord, ContainerScope, GenSlots, resolve_named_container};

const STACK_MATCH_CAP: usize = 16;

#[cfg(feature = "taffy")]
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
#[cfg(feature = "taffy")]
#[inline(always)]
pub(crate) fn mix64(seed: u64, v: u64) -> u64 {
    let mut z = seed ^ v.wrapping_add(0x9E37_79B9_7F4A_7C15).rotate_left(29);
    z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
    z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
    z ^ (z >> 31)
}

/// Folds `cenv` into `seed` (container chain hashes and committed paragraph env hashes).
#[cfg(feature = "taffy")]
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

/// Deterministic non-zero mix of a media signature and a container chain hash: the O(1)
/// cache key of responsive subtrees and the recompile key of responsive paragraphs.
#[cfg(feature = "taffy")]
#[inline]
pub(crate) fn env_hash(media_signature: u64, container_chain: u64) -> u64 {
    mix64(mix64(0x4E56_4543_5145_4E56, media_signature), container_chain).max(1)
}

/// Evaluates every unified `StyleRules` entry on `id` across `@media`, `0..=4 @container`,
/// self `InteractionState`, anonymous/named `group`, anonymous/named `peer`, `data-*` attributes,
/// bounded `:has()`, and `NOT_FIRST_CHILD`, visiting matching patches in deterministic
/// `(layer_rank, cascade_sub_order, decl_order)` order with zero heap allocations for `<= 16`
/// matching rules.
///
/// Selects which rule origin(s) [`visit_node_style_rules_scoped`] emits.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RuleVisitScope {
    /// Parent `CHILDREN_NOT_FIRST` (`divide-*`) rules followed by the node's own rules.
    All,
    /// Only parent `CHILDREN_NOT_FIRST` (`divide-*`) rules targeting this node.
    ParentDivideOnly,
    /// Only the node's own `StyleRules` (excluding parent `divide-*`).
    OwnOnly,
}

/// Resolves inherited `Direction::Rtl` accounting for `@media` / `@container` / state `StyleRules`
/// patching `Layout::DIRECTION` on `id` or its ancestors. Zero allocations.
#[cfg(feature = "taffy")]
#[allow(clippy::too_many_arguments)]
pub(crate) fn resolve_responsive_is_rtl(
    store: &NodeStore,
    id: NodeId,
    media_env: Option<&MediaEnv>,
    container_scope: ContainerScope,
    container_records: Option<&GenSlots<ContainerRecord>>,
    interaction: Option<&InteractionTracker>,
) -> bool {
    let mut cur = Some(id);
    for _ in 0..crate::MAX_TREE_DEPTH {
        let Some(nid) = cur else { break };
        let mut dir = store.try_row::<nativeview_tables::tables::Layout>(nid).map_or(
            nativeview_tables::tables::Direction::Inherit,
            |l| l.direction(),
        );
        visit_node_style_rules_scoped(
            store,
            nid,
            media_env,
            container_scope,
            container_records,
            interaction,
            RuleSummaryMask::AFFECTS_LAYOUT,
            RuleVisitScope::OwnOnly,
            |_, pv| {
                if let Some(d) = pv.get_prop(nativeview_tables::tables::Layout::DIRECTION) {
                    dir = d;
                }
            },
        );
        match dir {
            nativeview_tables::tables::Direction::Rtl => return true,
            nativeview_tables::tables::Direction::Ltr => return false,
            nativeview_tables::tables::Direction::Inherit => {
                cur = store.parent(nid).filter(|&p| p != nid);
            }
        }
    }
    false
}

/// When `media_env` is `None`, rules carrying `@media` or `@container` predicates do not match
/// while pure state/selector rules still evaluate. When `filter_mask` is non-empty, nodes whose
/// `summary_mask` does not intersect `filter_mask` skip in O(1) without decoding any rule.
#[allow(clippy::too_many_arguments)]
#[inline]
pub(crate) fn visit_node_style_rules<'a>(
    store: &'a NodeStore,
    id: NodeId,
    media_env: Option<&MediaEnv>,
    container_scope: ContainerScope,
    container_records: Option<&GenSlots<ContainerRecord>>,
    interaction: Option<&InteractionTracker>,
    filter_mask: RuleSummaryMask,
    f: impl FnMut(Option<ConditionalTier>, RowPatchView<'a>),
) {
    visit_node_style_rules_inner(
        store,
        id,
        media_env,
        container_scope,
        container_records,
        interaction,
        filter_mask,
        true,
        RuleVisitScope::All,
        f,
    );
}

/// Visits matching `StyleRules` patches restricted to `scope` (parent `divide-*` vs own rules).
#[allow(clippy::too_many_arguments)]
#[inline]
pub(crate) fn visit_node_style_rules_scoped<'a>(
    store: &'a NodeStore,
    id: NodeId,
    media_env: Option<&MediaEnv>,
    container_scope: ContainerScope,
    container_records: Option<&GenSlots<ContainerRecord>>,
    interaction: Option<&InteractionTracker>,
    filter_mask: RuleSummaryMask,
    scope: RuleVisitScope,
    f: impl FnMut(Option<ConditionalTier>, RowPatchView<'a>),
) {
    visit_node_style_rules_inner(
        store,
        id,
        media_env,
        container_scope,
        container_records,
        interaction,
        filter_mask,
        true,
        scope,
        f,
    );
}

#[allow(clippy::too_many_arguments)]
pub(crate) fn visit_node_style_rules_inner<'a>(
    store: &'a NodeStore,
    id: NodeId,
    media_env: Option<&MediaEnv>,
    container_scope: ContainerScope,
    container_records: Option<&GenSlots<ContainerRecord>>,
    interaction: Option<&InteractionTracker>,
    filter_mask: RuleSummaryMask,
    allow_not_first_child: bool,
    scope: RuleVisitScope,
    mut f: impl FnMut(Option<ConditionalTier>, RowPatchView<'a>),
) {
    // 0. Parent-authored `CHILDREN_NOT_FIRST` (`divide-*`) rules targeting `id` as a non-first
    //    visible direct child of `parent` (emitted before `id`'s own rules so child overrides win).
    if allow_not_first_child
        && !matches!(scope, RuleVisitScope::OwnOnly)
        && let Some(parent) = store.parent(id).filter(|&p| p != id)
        && let Some(parent_rules) = style_rules_of(store, parent)
        && parent_rules.has_any(RuleSummaryMask::HAS_CHILD_DIVIDE)
        && (filter_mask.is_empty() || parent_rules.has_any(filter_mask))
        && matches_not_first_child(
            store,
            id,
            media_env,
            container_scope,
            container_records,
            interaction,
        )
    {
        visit_rules_for_owner(
            store,
            parent,
            parent_rules,
            media_env,
            container_scope,
            container_records,
            interaction,
            false,
            true,
            &mut f,
        );
    }
    if matches!(scope, RuleVisitScope::ParentDivideOnly) {
        return;
    }

    let Some(rules) = style_rules_of(store, id) else {
        return;
    };
    if rules.is_empty() || (!filter_mask.is_empty() && !rules.has_any(filter_mask)) {
        return;
    }

    visit_rules_for_owner(
        store,
        id,
        rules,
        media_env,
        container_scope,
        container_records,
        interaction,
        allow_not_first_child,
        false,
        &mut f,
    );
}

#[allow(clippy::too_many_arguments)]
fn visit_rules_for_owner<'a>(
    store: &'a NodeStore,
    id: NodeId,
    rules: nativeview_tables::rules::StyleRulesView<'a>,
    media_env: Option<&MediaEnv>,
    container_scope: ContainerScope,
    container_records: Option<&GenSlots<ContainerRecord>>,
    interaction: Option<&InteractionTracker>,
    allow_not_first_child: bool,
    children_divide_only: bool,
    f: &mut impl FnMut(Option<ConditionalTier>, RowPatchView<'a>),
) {
    let summary = rules.summary_mask();
    // Lazily compute self + unnamed-group state at most once per visit.
    let mut self_state_cache: Option<InteractionState> = None;
    let mut selectors_cache: Option<Option<nativeview_tables::tables::NodeSelectorsView<'_>>> = None;

    let mut stack = [(0u64, None::<ConditionalTier>, RowPatchView::EMPTY); STACK_MATCH_CAP];
    let mut count = 0usize;
    let mut overflow: Option<Vec<(u64, Option<ConditionalTier>, RowPatchView<'a>)>> = None;

    for rv in rules.iter() {
        if rv.patch.is_empty() {
            continue;
        }
        let pred = rv.predicate;
        let is_child_divide = pred.structural.contains(StructuralFlags::CHILDREN_NOT_FIRST);
        if children_divide_only != is_child_divide {
            continue;
        }

        // 1. `@media` atom.
        if let Some(mq) = pred.media {
            if !media_env.is_some_and(|env| mq.matches(env)) {
                continue;
            }
        }

        // 2. `0..=4 @container` atoms (all must match).
        if pred.container_count > 0 {
            if media_env.is_none() || container_scope.env.is_none() {
                continue;
            }
            let mut all_containers_ok = true;
            for atom in pred.containers_iter() {
                let matched = if atom.name_key.0 != 0 {
                    container_records
                        .and_then(|recs| {
                            resolve_named_container(
                                recs,
                                container_scope.nearest,
                                atom.name_key,
                                atom.query.queries_height(),
                            )
                        })
                        .is_some_and(|(w, h)| {
                            atom.query.matches_container_with_fallback(
                                w,
                                h,
                                container_scope.env.anchored_fallback,
                            )
                        })
                } else {
                    atom.query.matches(&container_scope.env)
                };
                if !matched {
                    all_containers_ok = false;
                    break;
                }
            }
            if !all_containers_ok {
                continue;
            }
        }

        // 3. Self state (and legacy shorthand `GROUP_*` bits on `self_mask`).
        if !pred.self_mask.is_empty() {
            let st = *self_state_cache.get_or_insert_with(|| {
                let needed = if summary.contains(RuleSummaryMask::HAS_GROUP) {
                    InteractionState::ALL
                } else {
                    InteractionState::SEMANTIC_MASK | InteractionState::LIVE_MASK
                };
                resolve_effective_state(store, id, interaction, needed)
            });
            if !pred.self_mask.matches(st) {
                continue;
            }
        }

        // 4. Explicit `group` / `group/<name>` predicate.
        if let Some(g) = pred.group
            && !matches_group_target(store, id, interaction, g)
        {
            continue;
        }

        // 5. Explicit `peer` / `peer/<name>` predicate.
        if let Some(p) = pred.peer
            && !matches_peer_target(store, id, interaction, p)
        {
            continue;
        }

        // 6. `0..=4 data-*` attribute match atoms.
        if pred.attr_count > 0 {
            let sel = *selectors_cache.get_or_insert_with(|| node_selectors_of(store, id));
            let Some(sel) = sel else {
                continue;
            };
            let mut all_attrs_ok = true;
            for attr in pred.attrs_iter() {
                if !sel.matches_attr(attr.key_hash, attr.value.map(|(vh, _)| vh)) {
                    all_attrs_ok = false;
                    break;
                }
            }
            if !all_attrs_ok {
                continue;
            }
        }

        // 7. Bounded `:has(...)` child/descendant predicate.
        if let Some(hc) = pred.has_child
            && !matches_has_child(store, id, interaction, hc)
        {
            continue;
        }

        // 8. Structural pseudo-classes (`NOT_FIRST_CHILD`).
        if pred.structural.contains(StructuralFlags::NOT_FIRST_CHILD)
            && (!allow_not_first_child
                || !matches_not_first_child(
                    store,
                    id,
                    media_env,
                    container_scope,
                    container_records,
                    interaction,
                ))
        {
            continue;
        }

        let sort_key = pred.cascade_sort_key();
        let tier = if pred.container_count > 0 {
            Some(ConditionalTier::Container)
        } else if pred.media.is_some() && !pred.has_state() {
            Some(ConditionalTier::Media)
        } else {
            None
        };
        let item = (sort_key, tier, rv.patch);
        if let Some(ref mut vec) = overflow {
            vec.push(item);
        } else if count < STACK_MATCH_CAP {
            stack[count] = item;
            count += 1;
        } else {
            let mut vec = Vec::with_capacity(STACK_MATCH_CAP * 2);
            vec.extend_from_slice(&stack);
            vec.push(item);
            overflow = Some(vec);
        }
    }

    if let Some(mut vec) = overflow {
        vec.sort_by_key(|&(ord, _, _)| ord);
        for (_, tier, patch) in vec {
            f(tier, patch);
        }
    } else {
        let matched = &mut stack[..count];
        for i in 1..matched.len() {
            let cur = matched[i];
            let mut j = i;
            while j > 0 && matched[j - 1].0 > cur.0 {
                matched[j] = matched[j - 1];
                j -= 1;
            }
            matched[j] = cur;
        }
        for &(_, tier, patch) in matched.iter() {
            f(tier, patch);
        }
    }
}

/// Returns `true` when `id` has a `Responsive::show_on` media gate that fails under `media_env`
/// (Patch #17: matches Web's `display:none!important;`, beating every conditional rule).
#[inline]
pub(crate) fn is_node_show_on_hidden(store: &NodeStore, id: NodeId, media_env: &MediaEnv) -> bool {
    store
        .try_row::<Responsive>(id)
        .and_then(|r| r.show_on())
        .is_some_and(|q| !q.matches(media_env))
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
    fn visit_style_rules<'a>(
        &self,
        store: &'a NodeStore,
        id: NodeId,
        interaction: Option<&InteractionTracker>,
        f: &mut dyn FnMut(Option<ConditionalTier>, RowPatchView<'a>),
    ) {
        visit_node_style_rules(
            store,
            id,
            Some(self.media),
            self.container_scope,
            self.container_records,
            interaction,
            RuleSummaryMask::NONE,
            f,
        );
    }

    #[inline]
    fn is_show_on_hidden(&self, store: &NodeStore, id: NodeId) -> bool {
        is_node_show_on_hidden(store, id, self.media)
    }
}
