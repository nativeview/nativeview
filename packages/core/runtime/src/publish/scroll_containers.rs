//! Incremental scroll-container index for `FrameTickHook::on_scroll` delivery.
//!
//! Maintains the exact sorted [`NvScrollContainer`] list without scanning `0..node_capacity` on
//! every commit:
//! - **O(1) skip** on paint-only commits (`Visual::background`, `Typography::color`, text edits
//!   without relayout, semantic token updates) when no scroll-relevant epoch moved.
//! - **O(dirty + |scroll containers|)** incremental candidate tracking + container evaluation when
//!   layout, overflow, `Scroll`, `Layout::{display,direction}`, `Overlay`, or cascade epochs move.
//! - **Zero steady-state heap allocations** once warm.

use nativeview_abi::{NodeId, NvScrollContainer, NV_BOX_KIND_BOX};
use nativeview_layout::{DynLayoutEngine, LaidOutScene};
use nativeview_store::{ChangeSet, NodeSlotTable, NodeStore, NvTable, RowPatchView};
use nativeview_tables::tables::{
    ContainerRules, Interaction, Layout, Overflow, Overlay, Responsive, ResponsiveRules, Scroll,
    StateRules, Visual,
};

use super::shadow::advance_epoch;

const VISUAL_OVERFLOW_MASK: u32 =
    (1u32 << Visual::OVERFLOW_X.word()) | (1u32 << Visual::OVERFLOW_Y.word());
const VISUAL_SCROLL_MASK: u32 = VISUAL_OVERFLOW_MASK | (1u32 << Visual::BORDER_WIDTH.word());
const LAYOUT_SCROLL_MASK: u32 =
    (1u32 << Layout::DISPLAY.word()) | (1u32 << Layout::DIRECTION.word());
const INTERACTION_STATE_RULES_MASK: u32 = 1u32 << Interaction::STATE_RULES.word();

#[derive(Clone, Copy, PartialEq, Eq)]
struct ScrollRefreshKey {
    store_id: u64,
    rects_epoch: u64,
    box_kinds_epoch: u64,
    layout_presence_epoch: u64,
    structure_epoch: u64,
    scroll_epoch: u64,
    visual_scroll_epoch: u64,
    layout_scroll_epoch: u64,
    overlay_epoch: u64,
    responsive_table_epoch: u64,
    interaction_rules_epoch: u64,
    ephemeral_resource_epoch: u64,
    responsive_epoch: u64,
    interaction_epoch: u64,
}

impl ScrollRefreshKey {
    #[inline]
    fn of(
        store: &NodeStore,
        scene: &LaidOutScene<DynLayoutEngine>,
        rects_epoch: u64,
        box_kinds_epoch: u64,
        layout_presence_epoch: u64,
    ) -> Self {
        Self {
            store_id: store.instance_id(),
            rects_epoch,
            box_kinds_epoch,
            layout_presence_epoch,
            structure_epoch: store.structure_epoch(),
            scroll_epoch: store.table_epoch(Scroll::slot()),
            visual_scroll_epoch: store.table_words_epoch(Visual::slot(), VISUAL_SCROLL_MASK),
            layout_scroll_epoch: store.table_words_epoch(Layout::slot(), LAYOUT_SCROLL_MASK),
            overlay_epoch: store.table_epoch(Overlay::slot()),
            responsive_table_epoch: store.table_epoch(Responsive::slot()),
            interaction_rules_epoch: store
                .table_words_epoch(Interaction::slot(), INTERACTION_STATE_RULES_MASK),
            ephemeral_resource_epoch: store.ephemeral_resource_epoch(),
            responsive_epoch: scene.responsive_epoch(),
            interaction_epoch: scene.interaction_epoch(),
        }
    }
}

#[inline]
fn patch_touches_scroll_axes(pv: RowPatchView<'_>) -> bool {
    pv.get_prop(Scroll::AXES).is_some()
        || pv.get_prop(Visual::OVERFLOW_X).is_some()
        || pv.get_prop(Visual::OVERFLOW_Y).is_some()
}

/// Returns `true` when `id` may allow scrolling via `Visual::overflow_{x,y}` or a `Responsive` /
/// `Interaction` cascade rule (nodes with a `Scroll` row are always visited directly via
/// `store.row_owners::<Scroll>()`).
fn is_non_scroll_table_candidate(store: &NodeStore, id: NodeId) -> bool {
    if !store.is_live(id) {
        return false;
    }
    if let Some(v) = store.try_row::<Visual>(id)
        && (matches!(v.overflow_x(), Overflow::Scroll | Overflow::Auto)
            || matches!(v.overflow_y(), Overflow::Scroll | Overflow::Auto))
    {
        return true;
    }
    if let Some(resp) = store.try_row::<Responsive>(id) {
        if !resp.rules().is_none()
            && let Some(rules) = store.resource::<ResponsiveRules>(resp.rules())
            && rules.iter().any(|(_, pv)| patch_touches_scroll_axes(pv))
        {
            return true;
        }
        if !resp.container_rules().is_none()
            && let Some(rules) = store.resource::<ContainerRules>(resp.container_rules())
            && rules.iter().any(|(_, pv)| patch_touches_scroll_axes(pv))
        {
            return true;
        }
    }
    if let Some(inter) = store.try_row::<Interaction>(id)
        && !inter.state_rules().is_none()
        && let Some(rules) = store.resource::<StateRules>(inter.state_rules())
        && rules.iter().any(|(_, pv)| patch_touches_scroll_axes(pv))
    {
        return true;
    }
    false
}

/// Reusable grow-only incremental index of published [`NvScrollContainer`] descriptors.
#[derive(Default)]
pub(crate) struct ScrollContainerIndex {
    containers: Vec<NvScrollContainer>,
    /// Live nodes that can scroll via `Visual::overflow_{x,y}` or `Responsive`/`Interaction` rules.
    candidates: NodeSlotTable<()>,
    hydrated_store: u64,
    key: Option<ScrollRefreshKey>,
    stamp: Vec<u32>,
    stamp_epoch: u32,
}

impl ScrollContainerIndex {
    #[inline]
    pub(crate) fn as_slice(&self) -> &[NvScrollContainer] {
        &self.containers
    }

    /// Clears published containers and drops cached candidates (scene epoch reset / store swap).
    #[inline]
    pub(crate) fn reset(&mut self) {
        self.containers.clear();
        self.candidates.clear();
        self.hydrated_store = 0;
        self.key = None;
    }

    /// Marks the candidate cache stale so the next refresh hydrates once (used when a tick hook is
    /// registered after frames that ran while `tick_hooks` was empty).
    #[inline]
    pub(crate) fn invalidate(&mut self) {
        self.hydrated_store = 0;
        self.key = None;
    }

    #[inline]
    fn sync_candidate(&mut self, store: &NodeStore, id: NodeId) {
        if is_non_scroll_table_candidate(store, id) {
            self.candidates.insert(id, ());
        } else {
            self.candidates.remove(id);
        }
    }

    /// Synchronizes `self.containers` to match `scene.scroll_container_state` for every live box
    /// node in sorted `node_id.raw()` order.
    ///
    /// Pass `changes = Some(cs)` on incremental publish frames (O(1) skip on paint-only commits,
    /// O(dirty + |scroll containers|) on layout/scroll/cascade changes), or `None` to force a
    /// one-time full candidate hydration (e.g. initial hook seeding).
    pub(crate) fn refresh(
        &mut self,
        store: &NodeStore,
        scene: &LaidOutScene<DynLayoutEngine>,
        box_kinds: &[u8],
        rects_epoch: u64,
        box_kinds_epoch: u64,
        layout_presence_epoch: u64,
        changes: Option<&ChangeSet>,
    ) {
        let key = ScrollRefreshKey::of(
            store,
            scene,
            rects_epoch,
            box_kinds_epoch,
            layout_presence_epoch,
        );
        if self.hydrated_store == key.store_id && key.store_id != 0 && self.key == Some(key) {
            return;
        }

        let prev_key = self.key;
        let can_incremental = self.hydrated_store == key.store_id
            && key.store_id != 0
            && changes.is_some()
            && prev_key.is_some_and(|p| p.ephemeral_resource_epoch == key.ephemeral_resource_epoch);

        if can_incremental {
            let cs = changes.expect("checked is_some");
            let prev = prev_key.expect("checked is_some");
            for &id in &cs.removed {
                self.candidates.remove(id);
            }
            for &id in &cs.created {
                self.sync_candidate(store, id);
            }
            if prev.visual_scroll_epoch != key.visual_scroll_epoch
                && let Some(tc) = cs.table(Visual::slot())
            {
                for (&id, &mask) in tc.nodes.iter().zip(&tc.masks) {
                    if (mask & VISUAL_OVERFLOW_MASK) != 0 {
                        self.sync_candidate(store, id);
                    }
                }
                for &id in &tc.detached {
                    self.sync_candidate(store, id);
                }
            }
            if prev.responsive_table_epoch != key.responsive_table_epoch
                && let Some(tc) = cs.table(Responsive::slot())
            {
                for &id in tc.nodes.iter().chain(&tc.detached) {
                    self.sync_candidate(store, id);
                }
            }
            if prev.interaction_rules_epoch != key.interaction_rules_epoch
                && let Some(tc) = cs.table(Interaction::slot())
            {
                for (&id, &mask) in tc.nodes.iter().zip(&tc.masks) {
                    if (mask & INTERACTION_STATE_RULES_MASK) != 0 {
                        self.sync_candidate(store, id);
                    }
                }
                for &id in &tc.detached {
                    self.sync_candidate(store, id);
                }
            }
        } else {
            self.candidates.clear();
            for (idx, row) in store.node_rows().iter().enumerate() {
                if !row.is_live() {
                    continue;
                }
                if let Some(id) = NodeId::try_new(idx as u32, row.generation)
                    && is_non_scroll_table_candidate(store, id)
                {
                    self.candidates.insert(id, ());
                }
            }
            self.hydrated_store = key.store_id;
        }

        self.containers.clear();
        let cap = store.capacity();
        let epoch = advance_epoch(&mut self.stamp, &mut self.stamp_epoch, cap);
        let scroll_owners = store.row_owners::<Scroll>();
        for id in scroll_owners
            .iter()
            .copied()
            .chain(self.candidates.iter().map(|(id, _)| id))
        {
            let idx = id.index();
            if idx >= cap || self.stamp[idx] == epoch {
                continue;
            }
            self.stamp[idx] = epoch;
            if !store.is_live(id) || store.is_inline(id) {
                continue;
            }
            if box_kinds.get(idx).copied() != Some(NV_BOX_KIND_BOX) {
                continue;
            }
            if let Some(sc) = scene.scroll_container_state(store, id) {
                self.containers.push(sc);
            }
        }
        self.containers.sort_unstable_by_key(|c| c.node_id.raw());
        self.key = Some(key);
    }
}
