//! [`StoreBackend`] implementation for [`crate::WebBackend`].

use nativeview_abi::{EventBatchBuf, SurfaceId};
use nativeview_engine::{BackendApplyStats, BackendError, StoreBackend, Viewport};
use nativeview_store::{ChangeSet, NodeStore};

use super::DomOverlayCommitCtx;
use crate::WebBackend;

impl WebBackend {
    /// Returns `true` when queued DOM or table-plugin events have not yet been drained.
    #[inline]
    pub fn has_pending_events(&self) -> bool {
        !self.pending_events.borrow().is_empty() || !self.renderer.events.is_empty()
    }
}

impl StoreBackend for WebBackend {
    fn name(&self) -> &'static str {
        "web"
    }

    fn set_viewport(&mut self, surface_id: SurfaceId, viewport: Viewport) {
        self.surface_id.set(surface_id);
        self.viewport = viewport;
    }

    fn commit(
        &mut self,
        store: &NodeStore,
        changes: &ChangeSet,
    ) -> Result<BackendApplyStats, BackendError> {
        #[cfg(all(feature = "hydrate", any(target_arch = "wasm32", feature = "ssr")))]
        let hydration = self.pair_pending_hydration(store);

        #[cfg(not(target_arch = "wasm32"))]
        let stats = {
            let mut m = self.renderer.commit_core(store, changes);
            m += self.renderer.commit_plugins(store, changes, self.id_scope.as_deref());
            BackendApplyStats {
                op_count: m,
                mutation_count: m,
                ..Default::default()
            }
        };
        #[cfg(target_arch = "wasm32")]
        let mut stats = if self.mount_root.is_some() {
            // Live wasm32 mounts reconcile real DOM elements directly in `commit_live_dom`;
            // skip `renderer.commit_core` to avoid allocating dead `RealizedWebNode` String mirrors.
            BackendApplyStats::default()
        } else {
            let m = self.renderer.commit_core(store, changes);
            BackendApplyStats {
                op_count: m,
                mutation_count: m,
                ..Default::default()
            }
        };

        self.sync_event_state(store, changes);

        #[cfg(target_arch = "wasm32")]
        {
            if self.mount_root.is_some() {
                let dom_muts = self.commit_live_dom(store, changes);
                stats.op_count += dom_muts;
                stats.mutation_count += dom_muts;
            } else {
                let plugin_muts = self
                    .renderer
                    .commit_plugins(store, changes, self.id_scope.as_deref(), None, &[]);
                stats.op_count += plugin_muts;
                stats.mutation_count += plugin_muts;
                self.warm_stylesheet(store, changes);
            }
            self.sync_dom_listeners();
        }

        #[cfg(not(target_arch = "wasm32"))]
        {
            // Keep stylesheet rules warm for newly created / non-composite-touched nodes.
            self.warm_stylesheet(store, changes);
            #[cfg(all(feature = "hydrate", feature = "ssr"))]
            self.sync_native_dom(store, changes, hydration.as_ref());
        }

        #[cfg(all(feature = "hydrate", any(target_arch = "wasm32", feature = "ssr")))]
        self.finish_hydration(store, hydration);

        if let Some(slot) = self.overlay_layer.as_deref_mut() {
            let commit_us = stats.mount_us.0.max(stats.layout_us.0);
            let keep = slot.0.on_commit(DomOverlayCommitCtx {
                store,
                changes,
                mutation_count: stats.mutation_count,
                commit_us,
                #[cfg(target_arch = "wasm32")]
                mount_root: self.mount_root.as_ref(),
                #[cfg(target_arch = "wasm32")]
                live_elements: &self.live_elements,
            });
            if !keep {
                self.overlay_layer = None;
            }
        }

        Ok(stats)
    }

    fn drain_events(&mut self, out: &mut EventBatchBuf) {
        {
            let mut pending = self.pending_events.borrow_mut();
            if !pending.is_empty() {
                out.extend_from_validated(pending.as_validated());
                pending.clear();
            }
        }
        if !self.renderer.events.is_empty() {
            out.extend_from_validated(self.renderer.events.as_validated());
            self.renderer.events.clear();
        }
    }

    fn reset(&mut self) {
        self.renderer.reset();
        self.stylesheet.clear();
        self.pending_events.borrow_mut().clear();
        self.event_state.borrow_mut().reset();
        self.sync_dom_listeners();
        #[cfg(target_arch = "wasm32")]
        self.clear_live_dom();
        if let Some(slot) = self.overlay_layer.as_deref_mut() {
            slot.0.on_reset();
        }
    }
}
