//! Reload-safe app-attachment and module-swap helpers on [`SurfaceRuntime`] / [`SurfaceRuntimeCore`].

use core::sync::atomic::Ordering;
use std::sync::Arc;

use nativeview_abi::SurfaceToken;

use super::{
    next_global_reload_gen, unbind_and_drop_app_with_direct, AttachAppGuard, DirectSurfaceBinding,
};
use crate::app::RuntimeApp;
use crate::builder::RuntimeError;
use crate::host_router::OwnerBindingHandle;
use crate::surface::SurfaceRuntime;
use crate::control_block::SurfaceRuntimeCore;

pub(crate) struct SwappedAppResources {
    pub(crate) old_app: Option<Box<dyn RuntimeApp>>,
    pub(crate) old_binding: Option<OwnerBindingHandle>,
    pub(crate) old_direct: Option<DirectSurfaceBinding>,
    pub(crate) old_pair: Option<crate::pair::PairSession>,
    pub(crate) should_wake: bool,
    pub(crate) was_non_empty: bool,
}

impl SurfaceRuntimeCore {
    /// Swaps in `app` while the caller ALREADY holds `self.lock.write_guard()` on the owner thread
    /// and a `self.wake.defer_guard()` (used by both single-surface attach and 2PL multi-surface
    /// reload).
    ///
    /// # Safety
    /// Caller holds exclusive write access to `self.lock` on `self.owner_thread`.
    pub(crate) unsafe fn swap_app_under_write_lock(
        &self,
        app: Box<dyn RuntimeApp>,
        replace_module_guard: Option<Option<crate::module::ModuleAttachmentGuard>>,
    ) -> Result<(SwappedAppResources, Option<crate::module::ModuleAttachmentGuard>), RuntimeError>
    {
        let new_binding = self.host_router.new_owner_binding();
        let new_tag = new_binding.owner_tag();
        let new_callbacks = new_binding.callbacks();
        let mut replace_module_guard = replace_module_guard;
        // SAFETY: Caller holds exclusive write guard on owner thread.
        unsafe {
            self.with_write_locked(|inner| {
                let was_non_empty = inner.has_non_empty_scene();
                let old_pair = inner.pair.take();
                if let Some(ref pair) = old_pair {
                    pair.disable_wake();
                    inner.state.metrics.pair_connected = 0;
                }
                inner.reset_for_app_change();
                let next_gen = next_global_reload_gen();
                inner.state.direct_reload_gen = next_gen;
                let new_token = SurfaceToken::new(self.surface_id, next_gen);
                let (new_direct, seeded) = DirectSurfaceBinding::new_with_hub(
                    new_token,
                    Arc::clone(&self.wake),
                    Arc::clone(self.host_router.direct_event_hub()),
                );
                let direct_env = new_direct.env();
                let mut guard = AttachAppGuard {
                    host_binding: Some(new_binding),
                    direct_binding: Some(new_direct),
                    app: Some(app),
                    router: &self.host_router,
                };
                let Some(app_ref) = guard.app.as_mut() else {
                    return Err(RuntimeError::Poisoned);
                };
                app_ref.bind_host(Some(new_callbacks));
                app_ref.bind_direct_host(Some(direct_env));
                app_ref.set_gesture_settings(inner.state.gesture);
                if let Some(ref s) = inner.state.scene {
                    app_ref.set_host_text_measurer(Some(nativeview_engine::HostTextMeasurer::new(
                        Arc::clone(s.text_measurer()),
                    )));
                }
                let app_requested_frame = guard
                    .host_binding
                    .as_ref()
                    .is_some_and(OwnerBindingHandle::take_frame_requested);
                let pending = app_ref.install_wake_bridge(Arc::clone(&self.wake));
                let Some(committed_app) = guard.app.take() else {
                    return Err(RuntimeError::Poisoned);
                };
                let Some(committed_binding) = guard.host_binding.take() else {
                    return Err(RuntimeError::Poisoned);
                };
                let Some(committed_direct) = guard.direct_binding.take() else {
                    return Err(RuntimeError::Poisoned);
                };
                // Commit the whole new generation (app, bindings, module attachment, owner tag)
                // before running app code in `install_app_tick_hooks`; the outgoing generation
                // stays parked in `outgoing`, so an unwinding install still tears it down in
                // order and leaves `inner` consistent for `SurfaceRuntimeCore::drop`.
                let committed_token = committed_direct.token();
                let mut outgoing = AttachAppGuard {
                    app: inner.take_app(),
                    host_binding: inner.host_binding.replace(committed_binding),
                    direct_binding: inner.direct_binding.replace(committed_direct),
                    router: &self.host_router,
                };
                self.cached_surface_token
                    .store(committed_token.to_u64(), Ordering::Release);
                let old_attachment = match replace_module_guard.take() {
                    Some(next_guard) => std::mem::replace(&mut inner.module_attachment, next_guard),
                    None => None,
                };
                inner.state.active_host_owner_tag = new_tag;
                inner.app = Some(committed_app);
                let hooks_wake = inner.install_app_tick_hooks();
                let latched_window = self.host_router.on_app_attached();
                inner.state.needs_render = true;
                inner.state.needs_publish = !inner.state.headless;
                Ok((
                    SwappedAppResources {
                        old_app: outgoing.app.take(),
                        old_binding: outgoing.host_binding.take(),
                        old_direct: outgoing.direct_binding.take(),
                        old_pair,
                        should_wake: pending
                            || hooks_wake
                            || app_requested_frame
                            || seeded > 0
                            || latched_window,
                        was_non_empty,
                    },
                    old_attachment,
                ))
            })
        }
    }

    /// Finalizes tearing down swapped-out app resources strictly outside the scene write lock.
    pub(crate) fn finish_swapped_app_teardown(
        &self,
        swapped: SwappedAppResources,
        wake_defer: crate::wake::WakeDeferGuard,
    ) {
        unbind_and_drop_app_with_direct(
            swapped.old_app,
            swapped.old_binding,
            swapped.old_direct,
            &self.host_router,
        );
        if let Some(mut pair) = swapped.old_pair {
            pair.shutdown();
            self.pair_connected.store(false, Ordering::Release);
            let _ = self.wake.take_pending();
        }
        if swapped.should_wake {
            self.wake.trigger();
        }
        drop(wake_defer);
        if swapped.was_non_empty {
            self.intrinsic_size.notify();
        }
    }
    pub(crate) fn attach_app_with_module_guard(
        &self,
        app: Box<dyn RuntimeApp>,
        module_guard: Option<crate::module::ModuleAttachmentGuard>,
    ) -> Result<(), RuntimeError> {
        self.check_not_poisoned()?;
        self.check_owner_thread()?;
        let wake_defer = self.wake.defer_guard();
        let (swapped, old_attachment) = {
            let _guard = self.lock.write_guard().ok_or(RuntimeError::SceneBusy)?;
            // SAFETY: `_guard` grants exclusive write access on owner thread.
            unsafe { self.swap_app_under_write_lock(app, Some(module_guard)) }?
        };
        drop(old_attachment);
        self.finish_swapped_app_teardown(swapped, wake_defer);
        Ok(())
    }
}

impl SurfaceRuntime {
    pub(crate) fn attach_app_shared(
        &self,
        app: Box<dyn RuntimeApp>,
    ) -> Result<(), RuntimeError> {
        self.core.attach_app_with_module_guard(app, None)
    }

    pub(crate) fn attach_app_with_module_guard(
        &self,
        app: Box<dyn RuntimeApp>,
        module_guard: Option<crate::module::ModuleAttachmentGuard>,
    ) -> Result<(), RuntimeError> {
        self.core.attach_app_with_module_guard(app, module_guard)
    }
}
