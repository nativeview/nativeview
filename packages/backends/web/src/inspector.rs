//! Cross-target Visual Layout & Recomposition Inspector state for [`WebBackend`].
//!
//! When disabled (`WebBackend::inspector` is `None`, 8 B), commits execute a single predicted-not-
//! taken check (`0` allocations, `< 1 ns`). On `wasm32`, enabling attaches an isolated ShadowRoot
//! overlay directly to `document.body` (strictly outside `mount_root`) so `NodeStore`, hydration,
//! and `collect_ancestors` never observe it.

use std::cell::Cell;
use std::rc::Rc;

use nve_abi::table::effect;
use nve_store::{ChangeSet, NodeStore};

pub use nve_layout::{
    InspectorFlags, InspectorHeatTracker, NodeHeat, SceneDirtyKind, DEFAULT_FLASH_TTL,
    MAX_FLASH_RECTS,
};

use crate::WebBackend;

/// Heap-boxed inspector state owned lazily by [`WebBackend`] (`Option<Box<WebInspectorState>>`).
pub struct WebInspectorState {
    /// Shared with the live ShadowRoot HUD pill so in-overlay flag toggles take effect immediately
    /// without re-entrantly borrowing the host `WebAppSession`.
    pub(crate) flags: Rc<Cell<InspectorFlags>>,
    pub heat: InspectorHeatTracker,
    pub last_node_count: usize,
    pub last_commit_mutations: u32,
    pub last_commit_us: u64,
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

    /// Enables, reconfigures, or disables the live Visual Layout Inspector on this [`WebBackend`].
    ///
    /// Passing `InspectorFlags::NONE` tears down the isolated ShadowRoot overlay (removing it from
    /// `document.body`) and frees `Box<WebInspectorState>`.
    pub fn set_inspector_flags(&mut self, flags: InspectorFlags) {
        if flags.is_empty() {
            self.inspector = None;
            return;
        }
        let insp = self
            .inspector
            .get_or_insert_with(|| Box::new(WebInspectorState::new(flags)));
        insp.flags.set(flags);
        #[cfg(target_arch = "wasm32")]
        if let Some(ref mount_root) = self.mount_root {
            let live_count = self.live_elements.len();
            insp.last_node_count = live_count;
            let overlay = insp.dom.get_or_insert_with(|| {
                crate::inspector_dom::WebInspectorOverlay::attach(
                    mount_root.clone(),
                    Rc::clone(&insp.flags),
                )
            });
            overlay.sync_flags_and_view(
                flags,
                &self.live_elements,
                &self.renderer,
                &insp.heat,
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

        #[cfg(target_arch = "wasm32")]
        if let Some(ref mount_root) = self.mount_root {
            let overlay = insp.dom.get_or_insert_with(|| {
                crate::inspector_dom::WebInspectorOverlay::attach(
                    mount_root.clone(),
                    Rc::clone(&insp.flags),
                )
            });
            overlay.sync_after_commit(
                flags,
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
