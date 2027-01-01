//! [`StoreBackend`] implementation for [`crate::WebBackend`].

use nativeview_abi::{EventBatchBuf, SurfaceId};
use nativeview_engine::{
    BackendApplyStats, BackendError, BackendExtensionRegistrar, StoreBackend, Viewport,
};
use nativeview_store::{ChangeSet, NodeStore};

use super::{DomOverlayCommitCtx, WebTableRegistry};
use crate::WebBackend;

/// Queues a one-shot lazy [`WebTableRegistry`] registration on `cx` keyed by `key`.
///
/// The closure runs via [`StoreBackend::apply_extension`] on [`WebBackend`] right after
/// reconciliation and strictly before [`StoreBackend::commit`] on the same frame, so split
/// chunks can register chunk-exclusive `*-web` table systems without pulling them into Primary.
/// Subsequent calls with the same `key` return `false` with zero allocations.
#[inline]
pub fn register_lazy_web_systems<R: BackendExtensionRegistrar>(
    cx: &mut R,
    key: &'static str,
    f: impl FnOnce(&mut WebTableRegistry) + 'static,
) -> bool {
    cx.register_backend_extension_once(key, move |any| {
        if let Some(backend) = any.downcast_mut::<WebBackend>() {
            f(backend.table_registry_mut());
        }
    })
}

/// Clears `states` and cancels any pending browser microtasks owned by `states` on `wasm32`.
#[inline]
pub fn reset_committed_states<T>(states: &nativeview_store::SharedNodeSlotTable<T>) {
    states.clear();
    #[cfg(target_arch = "wasm32")]
    crate::microtask::cancel_owner_microtasks(states.owner_key());
}

/// Returns `existing` if it is already an HTML bitmap drawing surface, otherwise creates one.
#[cfg(target_arch = "wasm32")]
pub fn ensure_surface_element(
    existing: Option<web_sys::Element>,
) -> Option<web_sys::HtmlCanvasElement> {
    use wasm_bindgen::JsCast;
    if let Some(el) = existing
        && let Ok(canvas) = el.dyn_into::<web_sys::HtmlCanvasElement>()
    {
        return Some(canvas);
    }
    let doc = web_sys::window()?.document()?;
    let el = doc.create_element("canvas").ok()?;
    el.dyn_into::<web_sys::HtmlCanvasElement>().ok()
}

impl WebBackend {
    /// Returns `true` when queued DOM or table-plugin events have not yet been drained.
    #[inline]
    pub fn has_pending_events(&self) -> bool {
        !self.pending_events.borrow().is_empty() || !self.renderer.events.is_empty()
    }
}

impl WebBackend {
    /// Replaces the full pure-Rust [`nativeview_tables::media::MediaEnv`] (`width_pt`, `height_pt`,
    /// `dark_mode`, `reduced_motion`, `coarse_pointer`, `device_tier`, `is_print`, `contrast`,
    /// `forced_colors`) used for zero-DOM-readback `@media` style evaluation.
    #[inline]
    pub fn set_media_env(&mut self, env: nativeview_tables::media::MediaEnv) {
        self.media_env = env;
    }

    /// Returns the active [`nativeview_tables::media::MediaEnv`].
    #[inline]
    pub fn media_env(&self) -> &nativeview_tables::media::MediaEnv {
        &self.media_env
    }

    /// Returns mutable access to the active [`nativeview_tables::media::MediaEnv`].
    #[inline]
    pub fn media_env_mut(&mut self) -> &mut nativeview_tables::media::MediaEnv {
        &mut self.media_env
    }

    /// Borrows the live [`nativeview_engine::InteractionTracker`] consulted by pure-Rust
    /// style-rule evaluation (`:hover`, `:active`, `:focus`, `:focus-visible`).
    #[inline]
    pub fn interaction_tracker(&self) -> std::cell::Ref<'_, nativeview_engine::InteractionTracker> {
        self.interaction_tracker.borrow()
    }

    /// Mutably accesses the live [`nativeview_engine::InteractionTracker`].
    #[inline]
    pub fn with_interaction_tracker_mut<R>(
        &mut self,
        f: impl FnOnce(&mut nativeview_engine::InteractionTracker) -> R,
    ) -> R {
        f(&mut self.interaction_tracker.borrow_mut())
    }

    /// Re-evaluates `LayoutEvent::Visibility` style transitions against `store` using the current
    /// [`Self::media_env`] and [`Self::interaction_tracker`] with zero DOM readbacks — used
    /// after viewport, media-query, or interaction-state changes when no store mutation occurred.
    pub fn refresh_visibility(&mut self, _store: &NodeStore) {
        #[cfg(target_arch = "wasm32")]
        if let Some(obs) = self.layout_observer.as_deref_mut() {
            {
                let st = self.event_state.borrow();
                let tr = self.interaction_tracker.borrow();
                obs.refresh_style_visibility(_store, &st, crate::wasm::layout_observer::ShownWhen { media: &self.media_env, interaction: Some(&tr) });
            }
            obs.flush_visibility_transitions();
        }
    }
}

impl StoreBackend for WebBackend {
    fn name(&self) -> &'static str {
        "web"
    }

    fn set_viewport(&mut self, surface_id: SurfaceId, viewport: Viewport) {
        self.surface_id.set(surface_id);
        self.viewport = viewport;
        if viewport.width.is_finite() && viewport.width > 0.0 {
            self.media_env.width_pt = viewport.width;
        }
        if viewport.height.is_finite() && viewport.height > 0.0 {
            self.media_env.height_pt = viewport.height;
        }
        #[cfg(target_arch = "wasm32")]
        if nativeview_tables::usage::list_style_used()
            && let Some(root) = self.mount_root.as_ref()
        {
            crate::wasm::list_markers::sync(root);
        }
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
                self.sync_dom_listeners();
            }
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
        #[cfg(target_arch = "wasm32")]
        self.held_scrolls.shared.deliver(self.pending_events.borrow().len() + self.renderer.events.len());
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

    fn apply_extension(&mut self, ext: &mut dyn FnMut(&mut dyn core::any::Any)) {
        ext(self);
    }

    fn reset(&mut self) {
        self.renderer.reset();
        #[cfg(not(target_arch = "wasm32"))]
        self.stylesheet.clear();
        #[cfg(target_arch = "wasm32")]
        if let Some(sheet) = self.stylesheet.as_deref_mut() {
            sheet.clear();
        }
        self.pending_events.borrow_mut().clear();
        self.event_state.borrow_mut().reset();
        self.interaction_tracker.borrow_mut().clear();
        self.sync_dom_listeners();
        #[cfg(target_arch = "wasm32")]
        self.clear_live_dom();
        if let Some(slot) = self.overlay_layer.as_deref_mut() {
            slot.0.on_reset();
        }
    }
}
