//! `NvRuntimeApi` tick-hook entry points (`set_reduced_motion`, `add_tick_hook`,
//! `remove_tick_hook`), plus the `NvTickHookRegistrar` through which an attached app registers
//! its own tick hooks using the shared [`nativeview_engine::CAbiTickHook`] adapter.

use core::ffi::c_void;

use nativeview_abi::{NvRuntimeHandle, NvRuntimeStatus, NvTickHookRegistrar, NvTickHookVtable};
use nativeview_engine::{read_tick_hook_vtable, tick_hook_priority, CAbiTickHook, TickHookId};

use super::{with_runtime, write_opt};
use crate::builder::RuntimeError;
use crate::state::RuntimeInner;
use crate::surface::SurfaceRuntime;

pub(super) unsafe extern "C" fn rt_set_reduced_motion(
    handle: NvRuntimeHandle,
    reduced: u32,
) -> i32 {
    with_runtime("nv_runtime::set_reduced_motion", handle, |rt| {
        rt.set_reduced_motion_shared(reduced != 0)
    })
}

pub(super) unsafe extern "C" fn rt_set_compositor_anim_caps(
    handle: NvRuntimeHandle,
    caps: u32,
) -> i32 {
    with_runtime("nv_runtime::set_compositor_anim_caps", handle, |rt| {
        rt.set_compositor_anim_caps_shared(caps)
    })
}

/// Registers the C-ABI hook `(hook, ctx)` under the held write lock; `ctx` transfers to the
/// runtime only on `Ok`. Returns the hook id and whether the host must be woken.
///
/// # Safety
/// `hook` follows [`read_tick_hook_vtable`]'s contract and `ctx` is the context its callbacks expect.
unsafe fn push_c_abi_hook_locked(
    inner: &mut RuntimeInner,
    hook: *const NvTickHookVtable,
    ctx: *mut c_void,
) -> Result<(TickHookId, bool), RuntimeError> {
    // SAFETY: Forwarded caller contract.
    let vtable = unsafe { read_tick_hook_vtable(hook) }.map_err(RuntimeError::InvalidArg)?;
    let priority = tick_hook_priority(&vtable);
    // SAFETY: Ownership transfers on `arm_ownership` right before pushing into `FrameTickRegistry`.
    let build = || Box::new(unsafe { CAbiTickHook::new(vtable, ctx) });
    let (id, _slot, wake) =
        SurfaceRuntime::push_scoped_locked(inner, priority, build, CAbiTickHook::arm_ownership);
    Ok((id, wake))
}

pub(super) unsafe extern "C" fn rt_add_tick_hook(
    handle: NvRuntimeHandle,
    hook: *const NvTickHookVtable,
    ctx: *mut c_void,
    out_hook_id: *mut u64,
) -> i32 {
    with_runtime("nv_runtime::add_tick_hook", handle, |rt| {
        // SAFETY: The `add_tick_hook` ABI contract covers `hook` and `ctx`.
        let (id, wake) = rt.with_write(|inner| unsafe { push_c_abi_hook_locked(inner, hook, ctx) })?;
        if wake {
            rt.core.wake.trigger();
        }
        // SAFETY: `out_hook_id` is null or a valid caller out slot.
        unsafe { write_opt(out_hook_id, id.raw()) };
        Ok(())
    })
}

/// The runtime state an app's [`NvTickHookRegistrar`] registers into.
struct AppHookInstaller<'a> {
    inner: &'a mut RuntimeInner,
    wake: bool,
}

unsafe extern "C" fn registrar_add(registrar_ctx: *mut c_void, hook: *const NvTickHookVtable, ctx: *mut c_void) -> i32 {
    if registrar_ctx.is_null() {
        return NvRuntimeStatus::InvalidArg.as_i32();
    }
    super::runtime_catch_unwind("NvTickHookRegistrar::add", NvRuntimeStatus::Panic.as_i32(), || {
        // SAFETY: `install_app_tick_hooks` passes its live installer for the synchronous install.
        let installer = unsafe { &mut *registrar_ctx.cast::<AppHookInstaller<'_>>() };
        // SAFETY: The `NvTickHookAddFn` contract covers `hook` and `ctx`.
        match unsafe { push_c_abi_hook_locked(installer.inner, hook, ctx) } {
            Ok((id, wake)) => {
                installer.inner.app_tick_hooks.push(id);
                installer.wake |= wake;
                NvRuntimeStatus::Ok.as_i32()
            }
            Err(e) => e.status().as_i32(),
        }
    })
}

impl RuntimeInner {
    /// Registers the attached app's own tick hooks ([`crate::app::RuntimeApp::install_tick_hooks`])
    /// right after it is attached, before its first commit; returns whether the host must be
    /// woken. [`Self::take_app`] removes them again before the app is dropped.
    ///
    /// The app is taken out of `self` only while its `install_tick_hooks` runs (the registrar
    /// borrows `self` mutably) and is put back even when that call unwinds, so hooks it
    /// registered before panicking stay recorded in `app_tick_hooks` and are destroyed before
    /// the app, never after it.
    pub(crate) fn install_app_tick_hooks(&mut self) -> bool {
        debug_assert!(self.app_tick_hooks.is_empty(), "previous app's tick hooks still registered");
        let Some(mut app) = self.app.take() else {
            return false;
        };
        let mut installer = AppHookInstaller { inner: self, wake: false };
        let registrar = NvTickHookRegistrar { ctx: (&raw mut installer).cast(), add: registrar_add };
        let installed = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            app.install_tick_hooks(&registrar);
        }));
        let wake = installer.wake;
        self.app = Some(app);
        if let Err(payload) = installed {
            std::panic::resume_unwind(payload);
        }
        wake
    }
}

pub(super) unsafe extern "C" fn rt_remove_tick_hook(
    handle: NvRuntimeHandle,
    hook_id: u64,
) -> i32 {
    with_runtime("nv_runtime::remove_tick_hook", handle, |rt| {
        if hook_id == 0 {
            return Err(RuntimeError::InvalidArg("hook_id must be non-zero"));
        }
        if rt.remove_tick_hook_shared(TickHookId::from_raw(hook_id))? {
            Ok(())
        } else {
            Err(RuntimeError::NotFound("tick hook id not found"))
        }
    })
}
