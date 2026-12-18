//! `Interaction::hit_outset_*` in the shared hit walk ([`HitOutset`]): the outset ring of a node
//! is tested at the node's own paint position, but it only claims a point whose exact
//! (outset-free) hit is the node's ancestor, or nothing — real boxes of siblings and every other
//! non-ancestor win. Overlapping rings resolve in paint order. Zero allocations.

use nativeview_store::{NodeId, NodeStore, NvTable, RowPatchView};
use nativeview_tables::container::ContainerRules;
use nativeview_tables::tables::{HitOutset, Interaction, Responsive, ResponsiveRules, StateRules};

use crate::{MAX_TREE_DEPTH, StoreLayoutEngine};

use super::overrides::HitOverrides;
use super::walk::PlanHitWalk;
use super::super::LaidOutScene;
use super::super::stacking::ItemOutsetPads;

/// Outset candidates remembered per walk; rings beyond the topmost eight at one point lose.
const MAX_OUTSET_CANDIDATES: usize = 8;

/// Word mask of the four `Interaction::hit_outset_*` columns.
pub(crate) const HIT_OUTSET_WORDS: u32 = Interaction::HIT_OUTSET_TOP.word_mask()
    | Interaction::HIT_OUTSET_RIGHT.word_mask()
    | Interaction::HIT_OUTSET_BOTTOM.word_mask()
    | Interaction::HIT_OUTSET_LEFT.word_mask();

#[inline]
fn patch_touches_hit_outset(pv: RowPatchView<'_>) -> bool {
    pv.get_prop(Interaction::HIT_OUTSET_TOP).is_some()
        || pv.get_prop(Interaction::HIT_OUTSET_RIGHT).is_some()
        || pv.get_prop(Interaction::HIT_OUTSET_BOTTOM).is_some()
        || pv.get_prop(Interaction::HIT_OUTSET_LEFT).is_some()
}

/// Whether any node of `store` ever had a hit outset written on its base `Interaction` row (O(1)).
#[inline]
pub(crate) fn store_has_hit_outsets(store: &NodeStore) -> bool {
    store.table_words_epoch(Interaction::slot(), HIT_OUTSET_WORDS) != 0
}

/// Whether `store` has any base, `@media`, `@container`, or state-rule hit outset (O(1) steady
/// state: rescans `StateRules` / `Responsive` nodes only when their table epochs advance).
#[inline]
pub(crate) fn scene_has_hit_outsets<L: StoreLayoutEngine>(
    scene: &LaidOutScene<L>,
    store: &NodeStore,
) -> bool {
    if store_has_hit_outsets(store) {
        return true;
    }
    let sr_ep = store.table_words_epoch(Interaction::slot(), Interaction::STATE_RULES.word_mask());
    let resp_ep = store.table_epoch(Responsive::slot());
    let rules_ep = sr_ep.max(resp_ep);
    if rules_ep == 0 {
        return false;
    }
    let sid = store.instance_id();
    let (cached_sid, cached_ep, cached_val) = scene.hit_outset_rules.get();
    if cached_sid == sid && cached_ep == rules_ep {
        return cached_val;
    }
    let mut found = false;
    for id in store.live_nodes() {
        if sr_ep != 0
            && let Some(inter) = store.try_row::<Interaction>(id)
            && !inter.state_rules().is_none()
            && let Some(rules) = store.resource::<StateRules>(inter.state_rules())
            && rules.iter().any(|(_, pv)| patch_touches_hit_outset(pv))
        {
            found = true;
            break;
        }
        if resp_ep != 0
            && let Some(resp) = store.try_row::<Responsive>(id)
        {
            if let Some(rules) = store.resource::<ResponsiveRules>(resp.rules())
                && rules.iter().any(|(_, pv)| patch_touches_hit_outset(pv))
            {
                found = true;
                break;
            }
            if let Some(rules) = store.resource::<ContainerRules>(resp.container_rules())
                && rules.iter().any(|(_, pv)| patch_touches_hit_outset(pv))
            {
                found = true;
                break;
            }
        }
    }
    scene.hit_outset_rules.set((sid, rules_ep, found));
    found
}

/// Effective [`HitOutset`] of `id`, merging base `Interaction` with active `@media`, `@container`,
/// and pseudo-state patches (zero allocations).
#[inline]
pub(crate) fn effective_hit_outset<L: StoreLayoutEngine>(
    scene: &LaidOutScene<L>,
    store: &NodeStore,
    id: NodeId,
) -> HitOutset {
    let mut o = HitOutset::read(store, id);
    let has_rules = store.has::<Responsive>(id)
        || store.try_row::<Interaction>(id).is_some_and(|i| !i.state_rules().is_none());
    if has_rules {
        scene.style_cascade().visit(store, id, |_, pv| {
            if let Some(v) = pv.get_prop(Interaction::HIT_OUTSET_TOP) { o.top = v; }
            if let Some(v) = pv.get_prop(Interaction::HIT_OUTSET_RIGHT) { o.right = v; }
            if let Some(v) = pv.get_prop(Interaction::HIT_OUTSET_BOTTOM) { o.bottom = v; }
            if let Some(v) = pv.get_prop(Interaction::HIT_OUTSET_LEFT) { o.left = v; }
        });
    }
    o
}

/// The hit outset of `id` as band / spatial-grid pads, so culling never drops a ring.
#[inline]
pub(crate) fn hit_outset_pads<L: StoreLayoutEngine>(
    scene: &LaidOutScene<L>,
    store: &NodeStore,
    id: NodeId,
) -> ItemOutsetPads {
    let o = effective_hit_outset(scene, store, id);
    ItemOutsetPads {
        left: f32::from(o.left),
        top: f32::from(o.top),
        right: f32::from(o.right),
        bottom: f32::from(o.bottom),
    }
}

/// The band / spatial-grid pad source of one hit plan: hit outsets when the store has any.
#[inline]
pub(crate) fn hit_pads_of<'a, L: StoreLayoutEngine>(
    scene: &'a LaidOutScene<L>,
    store: &'a NodeStore,
) -> impl Fn(NodeId) -> ItemOutsetPads + 'a {
    let any = scene_has_hit_outsets(scene, store);
    move |id| if any { hit_outset_pads(scene, store, id) } else { ItemOutsetPads::ZERO }
}

/// The outset rings containing the point, topmost first.
pub(super) struct OutsetCandidates {
    ids: [NodeId; MAX_OUTSET_CANDIDATES],
    len: usize,
}

impl OutsetCandidates {
    #[inline]
    pub(super) const fn new() -> Self {
        Self { ids: [NodeId::NULL; MAX_OUTSET_CANDIDATES], len: 0 }
    }

    #[inline]
    fn push(&mut self, id: NodeId) {
        if self.len < MAX_OUTSET_CANDIDATES {
            self.ids[self.len] = id;
            self.len += 1;
        }
    }

    /// The topmost candidate, when the walk found no exact box at all.
    #[inline]
    pub(super) fn first(&self) -> Option<NodeId> {
        (self.len > 0).then(|| self.ids[0])
    }

    /// The final hit for exact box hit `exact` (pre paragraph-run refinement `resolved`): the
    /// topmost ring whose node descends from `exact`, else `resolved`.
    #[inline]
    pub(super) fn resolve(&self, store: &NodeStore, exact: NodeId, resolved: NodeId) -> NodeId {
        self.ids[..self.len]
            .iter()
            .copied()
            .find(|&c| is_strict_ancestor(store, exact, c))
            .unwrap_or(resolved)
    }
}

/// Whether `anc` is a strict DOM ancestor of `id`.
#[inline]
fn is_strict_ancestor(store: &NodeStore, anc: NodeId, id: NodeId) -> bool {
    let mut cur = store.parent(id);
    for _ in 0..MAX_TREE_DEPTH {
        let Some(p) = cur else { return false };
        if p == anc {
            return true;
        }
        cur = store.parent(p).filter(|&q| q != p);
    }
    false
}

impl<L: StoreLayoutEngine, O: HitOverrides> PlanHitWalk<'_, L, O> {
    /// Records `id` as a candidate when `point` lies in its outset ring at `offset` (the caller
    /// already verified `id`'s clip chain, visibility and `pointer-events`).
    #[inline]
    pub(super) fn note_outset(
        &self,
        cands: &mut OutsetCandidates,
        id: NodeId,
        is_top_layer: bool,
        is_sticky: bool,
        point: (f32, f32),
        offset: (f32, f32),
    ) {
        if !self.outsets {
            return;
        }
        let o = effective_hit_outset(self.scene, self.store, id);
        if o.is_zero() {
            return;
        }
        let Some((rect, delta)) = self.box_rect_and_delta(id, is_top_layer, is_sticky) else {
            return;
        };
        if !(rect.width >= 0.0 && rect.height >= 0.0) {
            return;
        }
        let x0 = rect.x + offset.0 + delta.0 - f32::from(o.left);
        let y0 = rect.y + offset.1 + delta.1 - f32::from(o.top);
        let x1 = rect.x + offset.0 + delta.0 + rect.width + f32::from(o.right);
        let y1 = rect.y + offset.1 + delta.1 + rect.height + f32::from(o.bottom);
        if point.0 >= x0 && point.0 <= x1 && point.1 >= y0 && point.1 <= y1 {
            cands.push(id);
        }
    }
}
