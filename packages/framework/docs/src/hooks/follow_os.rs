//! Live OS appearance, Dynamic Type, and reduced-motion following for [`DocsState`].

use std::sync::Arc;

use nativeview_interop::traits::reactive::use_trait_store;
use nativeview_interop::traits::{ReducedMotion, TextScale};
use nativeview_reactive::{create_effect, on_cleanup, untrack, SharedSignalHandle};
use nativeview_system_env::SystemEnvBridge;

use super::DocsState;
use crate::state::DocsAppState;
use crate::theme::snapshot_appearance;

/// Synchronizes external [`DocsStateHandle`] mutations (navigation, viewport, search index, and
/// API index swaps) into [`DocsState`]'s fine-grained signals without owning OS appearance events.
pub fn use_sync_docs_state_handle(state: DocsState) {
    let last_search_src =
        std::cell::Cell::new(state.with_untracked(DocsAppState::search_index_source));
    let last_api_ptr =
        std::cell::Cell::new(state.with_untracked(|s| Arc::as_ptr(&s.api_index) as usize));
    let last_viewport = std::cell::Cell::new(state.with_untracked(|s| s.viewport));
    create_effect(move || {
        let _gen = state.handle.with(SharedSignalHandle::generation);
        untrack(|| {
            state.sync_signals_from_shared();
            let (cur_src, cur_api_ptr, cur_vp) = state.with_untracked(|s| {
                (
                    s.search_index_source(),
                    Arc::as_ptr(&s.api_index) as usize,
                    s.viewport,
                )
            });
            if cur_src != last_search_src.get() {
                last_search_src.set(cur_src);
                state.bump_search_index_rev();
            }
            if cur_api_ptr != last_api_ptr.get() {
                last_api_ptr.set(cur_api_ptr);
                state.bump_api_index_rev();
            }
            if cur_vp != last_viewport.get() {
                last_viewport.set(cur_vp);
                state.bump_viewport_rev();
            }
        });
    });
}

/// Follows live OS appearance and Dynamic Type scale changes (`nativeview-system-env` theme events)
/// as well as external [`DocsStateHandle`] mutations into [`DocsState`]'s fine-grained signals and
/// the surface's single [`TextScale`] `ReactiveTraitStore`.
pub fn use_follow_os_appearance(state: DocsState) {
    let (host, fallback_dark, initial_scale, initial_reduced_motion, shared_sig) = state.with_untracked(|s| {
        (
            s.host_services.clone(),
            s.config.default_dark,
            s.text_scale,
            s.reduced_motion,
            state.shared.with(Clone::clone),
        )
    });
    if let Some(store) = use_trait_store() {
        let _ = store.set::<TextScale>(initial_scale);
        let _ = store.set::<ReducedMotion>(initial_reduced_motion);
    }

    use_sync_docs_state_handle(state);

    // Host text scale and reduced motion apply only when the host value itself changes, so a
    // value the user picked in the workbench survives unrelated theme events (e.g. dark mode).
    let last_host = std::sync::Mutex::new((initial_scale, initial_reduced_motion));
    let subscription =
        SystemEnvBridge::subscribe_theme(host.typed_events(), true, move |snapshot| {
            let next = snapshot_appearance(snapshot, fallback_dark);
            let host_now = (snapshot.font_scale(), snapshot.reduced_motion);
            let (scale_changed, motion_changed) = {
                let prev = std::mem::replace(&mut *last_host.lock().unwrap_or_else(std::sync::PoisonError::into_inner), host_now);
                ((prev.0 - host_now.0).abs() > f32::EPSILON, prev.1 != host_now.1)
            };
            let appearance_changed = shared_sig.with(|s| s.appearance != next);
            if appearance_changed || scale_changed || motion_changed {
                shared_sig.with_mut(|s| {
                    s.appearance = next;
                    if scale_changed {
                        s.text_scale = host_now.0;
                    }
                    if motion_changed {
                        s.reduced_motion = host_now.1;
                    }
                });
            }
        });
    // Sync any retained host theme snapshot replayed during mount before children read `state`.
    state.sync_signals_from_shared();
    if let Some(store) = use_trait_store() {
        let (scale, reduced) = state.with_untracked(|s| (s.text_scale, s.reduced_motion));
        let _ = store.set::<TextScale>(scale);
        let _ = store.set::<ReducedMotion>(reduced);
    }
    on_cleanup(move || {
        host.typed_events().unsubscribe(subscription);
    });
}

