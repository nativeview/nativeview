//! Reload-safe app-attachment and module-swap helpers on [`SurfaceRuntime`].

use core::sync::atomic::Ordering;
use std::sync::Arc;

use nve_abi::SurfaceToken;

use super::{
    next_global_reload_gen, unbind_and_drop_app_with_direct, AttachAppGuard, DirectSurfaceBinding,
};
use crate::app::RuntimeApp;
use crate::builder::RuntimeError;
use crate::host_router::OwnerBindingHandle;
use crate::surface::SurfaceRuntime;

pub(crate) struct SwappedAppResources {
    pub(crate) old_app: Option<Box<dyn RuntimeApp>>,
    pub(crate) old_binding: Option<OwnerBindingHandle>,
    pub(crate) old_direct: Option<DirectSurfaceBinding>,
    pub(crate) old_pair: Option<crate::pair::PairSession>,
    pub(crate) should_wake: bool,
    pub(crate) was_non_empty: bool,
}

impl SurfaceRuntime {
    pub(crate) fn attach_app_shared(
        &self,
        app: Box<dyn RuntimeApp>,
    ) -> Result<(), RuntimeError> {
        self.attach_app_with_module_guard(app, None)
    }

    pub(crate) fn attach_app_with_module_guard(
        &self,
        app: Box<dyn RuntimeApp>,
        module_guard: Option<crate::module::ModuleAttachmentGuard>,
    ) -> Result<(), RuntimeError> {
        let _attach_defer = self.wake.defer_guard();
        let (swapped, old_attachment) = self.swap_app_inner(app, Some(module_guard))?;
        drop(old_attachment);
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
        drop(_attach_defer);
        if swapped.was_non_empty {
            self.intrinsic_size.notify();
        }
        Ok(())
    }

    /// Swaps in a reloaded Gen `N+1` app while preserving `module_attachment` and returning the
    /// Gen `N` handles for caller-coordinated teardown (so `RuntimeModule::reload` destroys every
    /// Gen `N` surface handle before dropping Gen `N`'s `Arc<StagedDylib>`).
    pub(crate) fn swap_app_for_module_reload(
        &self,
        app: Box<dyn RuntimeApp>,
    ) -> Result<SwappedAppResources, RuntimeError> {
        let (swapped, _none) = self.swap_app_inner(app, None)?;
        Ok(swapped)
    }

    fn swap_app_inner(
        &self,
        app: Box<dyn RuntimeApp>,
        replace_module_guard: Option<Option<crate::module::ModuleAttachmentGuard>>,
    ) -> Result<(SwappedAppResources, Option<crate::module::ModuleAttachmentGuard>), RuntimeError> {
        let new_binding = self.host_router.new_owner_binding();
        let new_tag = new_binding.owner_tag();
        let new_callbacks = new_binding.callbacks();
        let mut replace_module_guard = replace_module_guard;
        self.with_write(|inner| {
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
            let (new_direct, seeded) =
                DirectSurfaceBinding::new(new_token, Arc::clone(&self.wake));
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
            let old_app = inner.app.replace(committed_app);
            let old_binding = inner.host_binding.replace(committed_binding);
            let old_direct = inner.direct_binding.replace(committed_direct);
            let old_attachment = match replace_module_guard.take() {
                Some(next_guard) => std::mem::replace(&mut inner.module_attachment, next_guard),
                None => None,
            };
            inner.state.active_host_owner_tag = new_tag;
            let latched_window = self.host_router.on_app_attached();
            inner.state.needs_render = true;
            inner.state.needs_publish = !inner.state.headless;
            Ok((
                SwappedAppResources {
                    old_app,
                    old_binding,
                    old_direct,
                    old_pair,
                    should_wake: pending || app_requested_frame || seeded > 0 || latched_window,
                    was_non_empty,
                },
                old_attachment,
            ))
        })
    }
}
