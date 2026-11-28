//! Cross-target Visual Layout & Recomposition Inspector state for [`WebBackend`].
//!
//! When disabled (`WebBackend::inspector` is `None`, 8 B), commits execute a single predicted-not-
//! taken check (`0` allocations, `< 1 ns`). On `wasm32`, enabling attaches an isolated ShadowRoot
//! overlay directly to `document.body` (strictly outside `mount_root`) so `NodeStore`, hydration,
//! and `collect_ancestors` never observe it.

use std::cell::Cell;
use std::rc::Rc;

use nve_abi::table::effect;
use nve_abi::NodeId;
use nve_store::{ChangeSet, NodeStore};
use nve_tables::tables::{
    is_translucent_opacity, Interaction, Isolation, Layout, Overlay, Position, Transform, Visual,
};

pub use nve_layout::{
    InspectorFlags, InspectorHeatTracker, NodeHeat, SceneDirtyKind, DEFAULT_FLASH_TTL,
    MAX_FLASH_RECTS,
};

use crate::WebBackend;

pub(crate) const MAX_SC_CANDIDATES: usize = 64;

fn is_sc_candidate(store: &NodeStore, id: NodeId) -> bool {
    if store.try_row::<Overlay>(id).is_some() || store.try_row::<Transform>(id).is_some() {
        return true;
    }
    if let Some(v) = store.try_row::<Visual>(id)
        && (v.z_index().is_some()
            || is_translucent_opacity(v.opacity())
            || v.isolation() == Isolation::Isolate)
    {
        return true;
    }
    if let Some(l) = store.try_row::<Layout>(id)
        && matches!(l.position(), Position::Fixed | Position::Sticky)
    {
        return true;
    }
    if store.try_row::<Interaction>(id).is_some_and(|i| i.disabled()) {
        return true;
    }
    store
        .node_tables(id)
        .intersects(store.stacking_context_tables())
}

fn collect_sc_candidates(store: &NodeStore, out: &mut Vec<NodeId>, stack: &mut Vec<NodeId>) {
    out.clear();
    stack.clear();
    if !store.is_live(NodeId::ROOT) {
        return;
    }
    stack.push(NodeId::ROOT);
    while let Some(id) = stack.pop() {
        if id != NodeId::ROOT && is_sc_candidate(store, id) {
            out.push(id);
            if out.len() >= MAX_SC_CANDIDATES {
                break;
            }
        }
        for &child in store.children(id).iter().rev() {
            if store.is_live(child) {
                stack.push(child);
            }
        }
    }
}

/// Heap-boxed inspector state owned lazily by [`WebBackend`] (`Option<Box<WebInspectorState>>`).
pub struct WebInspectorState {
    /// Shared with the live ShadowRoot HUD pill so in-overlay flag toggles take effect immediately
    /// without re-entrantly borrowing the host `WebAppSession`.
    pub(crate) flags: Rc<Cell<InspectorFlags>>,
    pub heat: InspectorHeatTracker,
    pub last_node_count: usize,
    pub last_commit_mutations: u32,
    pub last_commit_us: u64,
    pub(crate) sc_candidates: Vec<NodeId>,
    pub(crate) walk_scratch: Vec<NodeId>,
    #[cfg(target_arch = "wasm32")]
    pub(crate) dom: Option<crate::inspector_dom::WebInspectorOverlay>,
}

impl WebInspectorState {
    pub fn new(flags: InspectorFlags) -> Self {
        Self {
            flags: Rc::new(Cell::new(flags)),
            heat: InspectorHeatTracker::new(),
            last_node_count: 0,
            last_commit_mutations: 0,
            last_commit_us: 0,
            sc_candidates: Vec::new(),
            walk_scratch: Vec::new(),
            #[cfg(target_arch = "wasm32")]
            dom: None,
        }
    }

    #[inline]
    pub fn flags(&self) -> InspectorFlags {
        self.flags.get()
    }
}

impl WebBackend {
    /// Returns the currently active [`InspectorFlags`] (`InspectorFlags::NONE` when disabled).
    #[inline]
    pub fn inspector_flags(&self) -> InspectorFlags {
        self.inspector
            .as_deref()
            .map_or(InspectorFlags::NONE, WebInspectorState::flags)
    }

    /// Registers a deferred close hook invoked when the ShadowRoot HUD `×` button disables the
    /// inspector, allowing the host to drop `Box<WebInspectorState>` immediately after the click.
    #[cfg(target_arch = "wasm32")]
    pub fn set_inspector_on_close(&mut self, cb: Option<Rc<dyn Fn()>>) {
        self.inspector_on_close = cb;
    }

    /// Enables, reconfigures, or disables the live Visual Layout Inspector on this [`WebBackend`].
    ///
    /// Passing `InspectorFlags::NONE` tears down the isolated ShadowRoot overlay (removing it from
    /// `document.body`) and frees `Box<WebInspectorState>`.
    pub fn set_inspector_flags(&mut self, flags: InspectorFlags) {
        self.set_inspector_flags_inner(None, flags);
    }

    /// Like [`Self::set_inspector_flags`], immediately filtering stacking-context candidates from
    /// `store` in deterministic pre-order so toggling on an idle page avoids full-DOM style reads.
    pub fn set_inspector_flags_with_store(&mut self, store: &NodeStore, flags: InspectorFlags) {
        self.set_inspector_flags_inner(Some(store), flags);
    }

    fn set_inspector_flags_inner(&mut self, store: Option<&NodeStore>, flags: InspectorFlags) {
        if flags.is_empty() {
            self.inspector = None;
            return;
        }
        // If HUD `×` closed the overlay (`flags == NONE`) or the host was detached from the DOM
        // before the deferred `on_close` microtask ran, drop the stale box so re-enabling
        // attaches a fresh connected ShadowRoot overlay and listeners.
        let stale = self.inspector.as_deref().is_some_and(|insp| {
            let detached = {
                #[cfg(target_arch = "wasm32")]
                {
                    insp.dom.as_ref().is_some_and(|d| !d.is_connected())
                }
                #[cfg(not(target_arch = "wasm32"))]
                {
                    false
                }
            };
            insp.flags.get().is_empty() || detached
        });
        if stale {
            self.inspector = None;
        }
        let insp = self
            .inspector
            .get_or_insert_with(|| Box::new(WebInspectorState::new(flags)));
        insp.flags.set(flags);
        if let Some(store) = store {
            collect_sc_candidates(store, &mut insp.sc_candidates, &mut insp.walk_scratch);
        }
        #[cfg(target_arch = "wasm32")]
        if let Some(ref mount_root) = self.mount_root {
            if store.is_none() && insp.sc_candidates.is_empty() {
                insp.sc_candidates.extend(
                    self.live_elements
                        .keys()
                        .copied()
                        .filter(|&id| id != NodeId::ROOT),
                );
                insp.sc_candidates.sort_unstable_by_key(|id| id.index());
            }
            let live_count = self.live_elements.len();
            insp.last_node_count = live_count;
            let on_close = self.inspector_on_close.clone();
            let overlay = insp.dom.get_or_insert_with(|| {
                crate::inspector_dom::WebInspectorOverlay::attach(
                    mount_root.clone(),
                    Rc::clone(&insp.flags),
                    on_close,
                )
            });
            overlay.sync_flags_and_view(
                flags,
                &insp.sc_candidates,
                &self.live_elements,
                live_count,
                insp.last_commit_us,
            );
        }
    }

    /// Toggles the Visual Layout Inspector between `InspectorFlags::ALL` and `InspectorFlags::NONE`.
    pub fn toggle_inspector(&mut self) -> InspectorFlags {
        let next = if self.inspector_flags().is_enabled() {
            InspectorFlags::NONE
        } else {
            InspectorFlags::ALL
        };
        self.set_inspector_flags(next);
        next
    }

    /// Like [`Self::toggle_inspector`], using `store` to filter stacking-context candidates.
    pub fn toggle_inspector_with_store(&mut self, store: &NodeStore) -> InspectorFlags {
        let next = if self.inspector_flags().is_enabled() {
            InspectorFlags::NONE
        } else {
            InspectorFlags::ALL
        };
        self.set_inspector_flags_with_store(store, next);
        next
    }

    #[inline]
    pub fn inspector_state(&self) -> Option<&WebInspectorState> {
        self.inspector.as_deref()
    }

    pub(crate) fn record_inspector_commit(
        &mut self,
        store: &NodeStore,
        changes: &ChangeSet,
        mutations: u32,
        commit_us: u64,
    ) {
        let Some(insp) = self.inspector.as_deref_mut() else {
            return;
        };
        let flags = insp.flags.get();
        if flags.is_empty() {
            // Closed from inside the ShadowRoot HUD × button: release box & DOM cleanly.
            self.inspector = None;
            return;
        }

        let fx_union = changes.effects_union();
        let commit_kind = if !changes.created.is_empty()
            || !changes.removed.is_empty()
            || !changes.children.is_empty()
            || (fx_union & (effect::LAYOUT | effect::MEASURE | effect::REALIZE)) != 0
        {
            SceneDirtyKind::LayoutOrTree
        } else if (fx_union & effect::PAINT) != 0 || !changes.commands.is_empty() {
            SceneDirtyKind::PaintOnly
        } else if (fx_union & effect::COMPOSITE) != 0 {
            SceneDirtyKind::CompositeOnly
        } else {
            SceneDirtyKind::None
        };

        insp.heat.begin_commit(store.capacity(), commit_kind);
        insp.last_commit_mutations = mutations;
        insp.last_commit_us = commit_us;
        insp.last_node_count = store.live_nodes().count();

        for &id in &changes.removed {
            insp.heat.record_removed(id);
        }
        for &id in &changes.created {
            if store.is_live(id) {
                insp.heat.record_dirty(id, SceneDirtyKind::LayoutOrTree);
                insp.heat
                    .record_paint_reemit(id, SceneDirtyKind::LayoutOrTree);
            }
        }
        for (&id, &fx) in changes.touched.iter().zip(changes.effects.iter()) {
            if !store.is_live(id) {
                continue;
            }
            let node_kind = if (fx & (effect::LAYOUT | effect::MEASURE | effect::REALIZE)) != 0 {
                SceneDirtyKind::LayoutOrTree
            } else if fx == effect::COMPOSITE {
                SceneDirtyKind::CompositeOnly
            } else if (fx & effect::PAINT) != 0 || fx != 0 {
                SceneDirtyKind::PaintOnly
            } else {
                continue;
            };
            insp.heat.record_dirty(id, node_kind);
            if node_kind != SceneDirtyKind::CompositeOnly {
                insp.heat.record_paint_reemit(id, node_kind);
            }
        }

        collect_sc_candidates(store, &mut insp.sc_candidates, &mut insp.walk_scratch);

        #[cfg(target_arch = "wasm32")]
        if let Some(ref mount_root) = self.mount_root {
            if insp.dom.as_ref().is_some_and(|d| !d.is_connected()) {
                insp.dom = None;
            }
            let on_close = self.inspector_on_close.clone();
            let overlay = insp.dom.get_or_insert_with(|| {
                crate::inspector_dom::WebInspectorOverlay::attach(
                    mount_root.clone(),
                    Rc::clone(&insp.flags),
                    on_close,
                )
            });
            overlay.sync_after_commit(
                flags,
                &insp.sc_candidates,
                &self.live_elements,
                &self.renderer,
                &insp.heat,
                insp.last_node_count,
                commit_us,
            );
            // Browser compositor drives flash fade-out; clear active list so subsequent commits
            // only flash newly dirty nodes while keeping cumulative heat counts intact.
            insp.heat.clear_active_flashes();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use nve_engine::StoreBackend;
    use nve_tables::tables::register_core_tables;

    #[test]
    fn reenable_after_hud_close_replaces_stale_inspector_state() {
        register_core_tables();
        let mut store = NodeStore::new();
        let mut changes = ChangeSet::default();
        let child = {
            let mut tx = store.tx();
            let _ = tx.create_at(NodeId::ROOT);
            let n = tx.create();
            tx.edit::<Visual>(n).opacity(0.5);
            tx.set_children(NodeId::ROOT, &[n]);
            tx.commit_into(&mut changes);
            n
        };

        let mut backend = WebBackend::new();
        backend.commit(&store, &changes).expect("initial commit");
        backend.set_inspector_flags_with_store(&store, InspectorFlags::ALL);
        assert_eq!(backend.inspector_flags(), InspectorFlags::ALL);
        assert_eq!(backend.inspector_state().expect("active").sc_candidates, vec![child]);

        // Mutate child so cumulative heat > 0 on the current inspector box.
        {
            let mut tx = store.tx();
            tx.edit::<Visual>(child).opacity(0.6);
            tx.commit_into(&mut changes);
        }
        backend.commit(&store, &changes).expect("second commit");
        assert!(
            backend
                .inspector_state()
                .expect("active")
                .heat
                .heat_of(child)
                .is_some_and(|h| h.dirty_commits > 0)
        );

        // Simulate HUD `×` click clearing shared `flags` BEFORE deferred `on_close` drops the box.
        backend
            .inspector_state()
            .expect("box still allocated before microtask")
            .flags
            .set(InspectorFlags::NONE);
        assert_eq!(backend.inspector_flags(), InspectorFlags::NONE);

        // Re-enabling immediately must drop the stale box and allocate a fresh inspector state.
        backend.set_inspector_flags_with_store(&store, InspectorFlags::ALL);
        let fresh = backend.inspector_state().expect("fresh inspector state");
        assert_eq!(fresh.flags(), InspectorFlags::ALL);
        assert!(fresh.heat.heat_of(child).is_none(), "stale heat must be dropped on re-enable");
        assert_eq!(fresh.sc_candidates, vec![child]);
    }
}
