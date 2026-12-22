//! Shared `NV_IFACE_HOST = 5`, `NV_IFACE_DIRECT_HOST = 6`, and `NvSurfaceApi::set_wake_callback`
//! binding lifecycle for retained hosts (`skia-desktop`, `tui-shell`).

use std::ffi::c_void;
use std::sync::Arc;

use nativeview_abi::{
    HostServiceId, NvDirectHostEnv, NvHostCallbacks, NvMapEntry, NvStrSlice, NvSurfaceWakeFn,
    NvValue, SurfaceId, SurfaceToken,
};
use nativeview_engine::WakeBridge;

use crate::direct::{next_global_reload_gen, DirectDrainScratch, DirectSurfaceBinding};
use crate::module::{INITIAL_PROPS_PROP, SURFACE_KEY_PROP};
use crate::retained::services::{CoreHostServices, SlotHostBinding};

/// Builds a temporary `NvMapEntry` slice from optional `surface_key`, `initial_props`, and
/// `launch_props` and passes it to `f` (returning `None` without allocating when all are empty).
pub fn with_mount_prop_entries<R>(
    surface_key: &str,
    initial_props: &[u8],
    launch_props: &[(String, String)],
    f: impl FnOnce(&[NvMapEntry]) -> R,
) -> Option<R> {
    if surface_key.is_empty() && initial_props.is_empty() && launch_props.is_empty() {
        return None;
    }
    let mut entries = Vec::with_capacity(2 + launch_props.len());
    if !surface_key.is_empty() {
        entries.push(NvMapEntry {
            key: NvStrSlice::from_str(SURFACE_KEY_PROP),
            value: NvValue::from_str(surface_key),
        });
    }
    if !initial_props.is_empty() {
        entries.push(NvMapEntry {
            key: NvStrSlice::from_str(INITIAL_PROPS_PROP),
            value: NvValue::from_bytes(initial_props),
        });
    }
    for (k, v) in launch_props {
        entries.push(NvMapEntry {
            key: NvStrSlice::from_str(k),
            value: NvValue::from_str(v),
        });
    }
    Some(f(&entries))
}

unsafe extern "C" fn services_wake_trampoline(ctx: *mut c_void) {
    if !ctx.is_null() {
        let _ = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            // SAFETY: `ctx` is an `Arc::as_ptr` pointing to a live `CoreHostServices` kept alive by
            // `HostBindingState` until `set_wake_callback(None, null_mut())` returns.
            unsafe { &*(ctx as *const CoreHostServices) }.request_frame_wake();
        }));
    }
}

/// Creates a [`DirectSurfaceBinding`] whose [`WakeBridge`] wakes `svc`.
pub fn new_direct_surface_binding(
    surface_id: SurfaceId,
    svc: &Arc<CoreHostServices>,
) -> DirectSurfaceBinding {
    let wake = Arc::new(WakeBridge::new());
    let svc_weak = Arc::downgrade(svc);
    wake.set_sink(Arc::new(move || {
        if let Some(h) = svc_weak.upgrade() {
            h.request_frame_wake();
        }
    }));
    DirectSurfaceBinding::new(
        SurfaceToken::new(surface_id, next_global_reload_gen()),
        wake,
    )
    .0
}

/// Shared `NV_IFACE_HOST = 5`, `NV_IFACE_DIRECT_HOST = 6`, and C-ABI wake callback lifecycle state
/// for retained host shells (`skia-desktop`, `tui-shell`).
///
/// # Drop Order Invariant
/// Callers MUST declare the hosted app/instance **before** [`HostBindingState`] and unbind it
/// before dropping so the app never observes a dangling `host_ctx`, `env_ctx`, or wake `ctx`.
#[derive(Default)]
pub struct HostBindingState {
    direct_binding: Option<DirectSurfaceBinding>,
    direct_scratch: DirectDrainScratch,
    slot_binding: Option<Arc<SlotHostBinding>>,
    host_services: Option<Arc<CoreHostServices>>,
    wake_ctx: Option<Arc<CoreHostServices>>,
}

impl HostBindingState {
    /// Borrows the currently bound [`CoreHostServices`], if any.
    #[inline]
    pub fn services(&self) -> Option<&Arc<CoreHostServices>> {
        self.host_services.as_ref()
    }

    /// Borrows the active [`DirectSurfaceBinding`], if any.
    #[inline]
    pub fn direct_binding(&self) -> Option<&DirectSurfaceBinding> {
        self.direct_binding.as_ref()
    }

    /// Borrows the active [`SlotHostBinding`], if any.
    #[inline]
    pub fn slot_binding(&self) -> Option<&Arc<SlotHostBinding>> {
        self.slot_binding.as_ref()
    }

    /// Returns `true` when a [`DirectSurfaceBinding`] is currently active.
    #[inline]
    pub fn has_direct(&self) -> bool {
        self.direct_binding.is_some()
    }

    /// Allocates a fresh `(SlotHostBinding, DirectSurfaceBinding)` pair for a reload candidate.
    pub fn next_bindings(
        &self,
        sid: SurfaceId,
    ) -> (Option<Arc<SlotHostBinding>>, Option<DirectSurfaceBinding>) {
        self.next_bindings_with_caps(sid, true, true)
    }

    /// Allocates only the bindings supported by the reload candidate (`need_slot`, `need_direct`).
    pub fn next_bindings_with_caps(
        &self,
        sid: SurfaceId,
        need_slot: bool,
        need_direct: bool,
    ) -> (Option<Arc<SlotHostBinding>>, Option<DirectSurfaceBinding>) {
        let Some(svc) = self.host_services.as_ref() else {
            return (None, None);
        };
        (
            need_slot.then(|| svc.new_slot_binding()),
            need_direct.then(|| new_direct_surface_binding(sid, svc)),
        )
    }

    /// Deactivates and discards an inactive `(SlotHostBinding, DirectSurfaceBinding)` pair.
    pub fn discard_pair(
        svc: Option<&Arc<CoreHostServices>>,
        slot: Option<Arc<SlotHostBinding>>,
        direct: Option<DirectSurfaceBinding>,
    ) {
        if let Some(db) = direct {
            db.deactivate_and_invalidate();
            drop(db);
        }
        if let (Some(svc), Some(b)) = (svc, slot.as_ref()) {
            let _ = svc.discard_pending_for_owner(b.owner_tag());
        }
    }

    /// Deactivates the active [`DirectSurfaceBinding`] and cancels its in-flight async calls.
    #[inline]
    pub fn deactivate_direct(&self) {
        if let Some(ref db) = self.direct_binding {
            db.deactivate_and_invalidate();
        }
    }

    /// Takes and discards all bound services, slots, direct bindings, and wake handles.
    pub fn take_and_discard(&mut self) {
        let (db, slot, svc) = (
            self.direct_binding.take(),
            self.slot_binding.take(),
            self.host_services.take(),
        );
        self.wake_ctx = None;
        Self::discard_pair(svc.as_ref(), slot, db);
    }

    /// Swaps in a new `(SlotHostBinding, DirectSurfaceBinding)` pair and discards the old pair.
    pub fn replace_active(
        &mut self,
        slot: Option<Arc<SlotHostBinding>>,
        direct: Option<DirectSurfaceBinding>,
    ) {
        let old_db = std::mem::replace(&mut self.direct_binding, direct);
        let old_slot = std::mem::replace(&mut self.slot_binding, slot);
        Self::discard_pair(self.host_services.as_ref(), old_slot, old_db);
    }

    /// Swaps in new `(SlotHostBinding, DirectSurfaceBinding, wake_ctx)` and returns the previous
    /// `(slot, direct)` pair so the caller can keep them alive across old-instance `Drop` and then
    /// release them via [`Self::discard_pair`].
    ///
    /// Any previously installed wake callback MUST be cleared via [`Self::clear_wake`] first.
    pub fn swap_active(
        &mut self,
        slot: Option<Arc<SlotHostBinding>>,
        direct: Option<DirectSurfaceBinding>,
        wake: Option<Arc<CoreHostServices>>,
    ) -> (Option<Arc<SlotHostBinding>>, Option<DirectSurfaceBinding>) {
        debug_assert!(
            self.wake_ctx.is_none(),
            "clear_wake must run before HostBindingState::swap_active"
        );
        let old_db = std::mem::replace(&mut self.direct_binding, direct);
        let old_slot = std::mem::replace(&mut self.slot_binding, slot);
        self.wake_ctx = wake;
        (old_slot, old_db)
    }

    /// Binds (or unbinds when `services` is `None`) both `NV_IFACE_HOST = 5` and
    /// `NV_IFACE_DIRECT_HOST = 6` onto `target`.
    ///
    /// Any previously installed wake callback MUST be cleared via [`Self::clear_wake`] before
    /// rebinding or unbinding.
    pub fn bind<T>(
        &mut self,
        sid: SurfaceId,
        services: Option<Arc<CoreHostServices>>,
        target: Option<&mut T>,
        bind_fn: impl FnOnce(&mut T, Option<NvHostCallbacks>, Option<NvDirectHostEnv>) -> bool,
    ) -> bool {
        self.bind_with_caps(sid, services, true, true, target, bind_fn)
    }

    /// Like [`Self::bind`], allocating only the interfaces (`need_slot`, `need_direct`) exposed
    /// by `target` while still retaining `services` for wake callbacks and future reloads.
    pub fn bind_with_caps<T>(
        &mut self,
        sid: SurfaceId,
        services: Option<Arc<CoreHostServices>>,
        need_slot: bool,
        need_direct: bool,
        target: Option<&mut T>,
        bind_fn: impl FnOnce(&mut T, Option<NvHostCallbacks>, Option<NvDirectHostEnv>) -> bool,
    ) -> bool {
        debug_assert!(
            self.wake_ctx.is_none(),
            "clear_wake must run before rebinding or unbinding HostBindingState"
        );
        match services {
            Some(svc) => {
                let next_slot = need_slot.then(|| svc.new_slot_binding());
                let next_db = need_direct.then(|| new_direct_surface_binding(sid, &svc));
                let next_cbs = next_slot.as_ref().map(SlotHostBinding::callbacks);
                let next_env = next_db.as_ref().map(DirectSurfaceBinding::env);
                // Install new bindings into `self` BEFORE invoking `bind_fn` so that if `bind_fn`
                // unwinds after storing `host_ctx`/`env_ctx` on `target`, `self` already owns them
                // and keeps them alive until `target` finishes dropping.
                let (prev_db, prev_slot, prev_svc) = (
                    std::mem::replace(&mut self.direct_binding, next_db),
                    std::mem::replace(&mut self.slot_binding, next_slot),
                    self.host_services.replace(svc),
                );
                let bound = target.is_some_and(|t| bind_fn(t, next_cbs, next_env));
                Self::discard_pair(prev_svc.as_ref(), prev_slot, prev_db);
                bound
            }
            None => {
                self.deactivate_direct();
                let had = target.is_some_and(|t| bind_fn(t, None, None));
                self.take_and_discard();
                had
            }
        }
    }

    /// Prepares a wake-callback `Arc<CoreHostServices>` for a candidate instance by invoking
    /// `install(Some(trampoline), ctx)`. Returns `Some(arc)` only if `install` returned `true`.
    pub fn prepare_wake(
        &self,
        install: impl FnOnce(Option<NvSurfaceWakeFn>, *mut c_void) -> bool,
    ) -> Option<Arc<CoreHostServices>> {
        let svc = Arc::clone(self.host_services.as_ref()?);
        let ctx = Arc::as_ptr(&svc).cast_mut().cast();
        if install(Some(services_wake_trampoline), ctx) {
            Some(svc)
        } else {
            None
        }
    }

    /// Installs the C-ABI wake callback on the active instance and retains its context `Arc`,
    /// clearing any previously installed callback before dropping its `Arc`.
    pub fn install_wake(
        &mut self,
        mut set_cb: impl FnMut(Option<NvSurfaceWakeFn>, *mut c_void) -> bool,
    ) {
        if self.wake_ctx.is_some() {
            let _ = set_cb(None, std::ptr::null_mut());
            self.wake_ctx = None;
        }
        self.wake_ctx = self.prepare_wake(set_cb);
    }

    /// Clears the C-ABI wake callback on the active instance before dropping its context `Arc`.
    pub fn clear_wake(&mut self, clear: impl FnOnce(Option<NvSurfaceWakeFn>, *mut c_void)) {
        if self.wake_ctx.is_some() {
            clear(None, std::ptr::null_mut());
            self.wake_ctx = None;
        }
    }

    /// Deactivates the active direct binding, clears any installed wake callback, and runs
    /// `unbind_target` while the slot and direct bindings are still alive.
    pub fn unbind_active<T>(
        &mut self,
        target: &mut T,
        clear_wake: impl FnOnce(&mut T, Option<NvSurfaceWakeFn>, *mut c_void),
        unbind_target: impl FnOnce(&mut T),
    ) {
        self.deactivate_direct();
        self.clear_wake(|cb, ctx| clear_wake(target, cb, ctx));
        unbind_target(target);
    }

    /// Drains queued Direct-FFI completions and push events into `target`, scheduling a follow-up
    /// wake if more items remain queued.
    pub fn drain_direct<T>(
        &mut self,
        target: Option<&mut T>,
        on_comp: impl FnMut(&mut T, u64, i32, &[u8]) -> bool,
        on_ev: impl FnMut(&mut T, HostServiceId, u32, u32, &[u8]) -> bool,
    ) -> bool {
        let (Some(db), Some(target)) = (self.direct_binding.as_ref(), target) else {
            return false;
        };
        let (dirtied, has_more) = db
            .queue()
            .drain_with(&mut self.direct_scratch, target, on_comp, on_ev);
        if has_more
            && let Some(svc) = self.host_services.as_ref()
        {
            svc.request_frame_wake();
        }
        dirtied
    }

    /// Returns the active legacy host-slot owner tag (`0` if unbound).
    #[inline]
    pub fn owner_tag(&self) -> u64 {
        self.slot_binding.as_ref().map_or(0, |b| b.owner_tag())
    }

    /// Returns the active [`SurfaceToken`] (`SurfaceToken::NULL` if unbound).
    #[inline]
    pub fn surface_token(&self) -> SurfaceToken {
        self.direct_binding
            .as_ref()
            .map_or(SurfaceToken::NULL, DirectSurfaceBinding::token)
    }
}

impl Drop for HostBindingState {
    fn drop(&mut self) {
        self.take_and_discard();
    }
}
