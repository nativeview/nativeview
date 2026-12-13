//! Browser `wasm32` active surface registry (`ACTIVE_SHELLS`), teardown, and frame/async dispatch.

use std::any::Any;
use std::cell::{Cell, RefCell};
use std::collections::BTreeMap;
use std::rc::Rc;

use nativeview_abi::SurfaceId;
use wasm_bindgen::JsValue;

use crate::session::{WebAppSession, DEFAULT_SURFACE_ID};
use crate::session_host::defer_session_unbind_host;
use crate::wasm::color_scheme::ColorSchemeGuard;
use crate::wasm::safe_area::SafeAreaInsetGuard;
#[cfg(feature = "dev")]
use crate::wasm_hotreload::HotReloadSocket;
use crate::wasm_snapshot::{SnapshotPersistenceGuard, SnapshotTrigger};
use crate::wasm_wake::{
    PumpNext, VisibilityMemoryPressureGuard, WebAsyncWakeGuard, WindowResizeListener,
};

pub(crate) struct ActiveShell {
    pub(crate) generation: u64,
    pub(crate) suspended: Rc<Cell<bool>>,
    #[cfg(feature = "multi-window")]
    pub(crate) window_handle: Option<SurfaceId>,
    pub(crate) session: Rc<RefCell<WebAppSession>>,
    pub(crate) snapshot_trigger: Option<SnapshotTrigger>,
    #[cfg(feature = "dev")]
    pub(crate) _hot_reload: Option<HotReloadSocket>,
    pub(crate) _resize_listener: Option<WindowResizeListener>,
    pub(crate) _safe_area_guard: Option<SafeAreaInsetGuard>,
    pub(crate) _color_scheme_guard: Option<ColorSchemeGuard>,
    pub(crate) _visibility_pressure: Option<VisibilityMemoryPressureGuard>,
    pub(crate) _snapshot_guard: Option<SnapshotPersistenceGuard>,
    pub(crate) _async_wake: WebAsyncWakeGuard,
    pub(crate) _guards: Vec<Box<dyn Any>>,
    pub(crate) on_teardown: Option<Box<dyn FnOnce()>>,
}

thread_local! {
    static ACTIVE_SHELLS: RefCell<BTreeMap<SurfaceId, ActiveShell>> = const { RefCell::new(BTreeMap::new()) };
    static PRIMARY_SURFACE_ID: Cell<SurfaceId> = const { Cell::new(DEFAULT_SURFACE_ID) };
    static NEXT_SHELL_GENERATION: Cell<u64> = const { Cell::new(1) };
}

pub(crate) fn next_shell_generation() -> u64 {
    NEXT_SHELL_GENERATION.with(|c| {
        let next = c.get();
        c.set(next.wrapping_add(1));
        next
    })
}

pub(crate) fn insert_active_shell(surface_id: SurfaceId, shell: ActiveShell) -> Option<ActiveShell> {
    ACTIVE_SHELLS.with(|shells| {
        let mut map = shells.borrow_mut();
        if surface_id == DEFAULT_SURFACE_ID {
            PRIMARY_SURFACE_ID.with(|p| p.set(surface_id));
        }
        map.insert(surface_id, shell)
    })
}

pub(crate) fn teardown_active_shell(mut shell: ActiveShell, unregister_window: bool) {
    #[cfg(feature = "multi-window")]
    if unregister_window
        && let Some(handle) = shell.window_handle.take()
    {
        crate::wasm_popup::unregister_surface_window(handle);
    }
    #[cfg(not(feature = "multi-window"))]
    let _ = unregister_window;
    if let Some(cb) = shell.on_teardown.take() {
        cb();
    }
    if let Ok(mut guard) = shell.session.try_borrow_mut() {
        guard.pacer_mut().cancel_all();
        guard.set_tick_wake_callback(None);
        guard.backend_mut().detach_dom();
        guard.unbind_host();
    } else {
        defer_session_unbind_host(Rc::clone(&shell.session), 0);
    }
    drop(shell);
}

pub(crate) fn tick_surface_frame(surface_id: SurfaceId, generation: u64, now_ms: u64) {
    let target = ACTIVE_SHELLS.with(|shells| {
        let map = shells.borrow();
        let active = map.get(&surface_id)?;
        if active.generation != generation || active.suspended.get() {
            return None;
        }
        Some((
            Rc::clone(&active.session),
            active.snapshot_trigger.clone(),
            active._async_wake.handle(),
        ))
    });
    let Some((session, snapshot_trigger, async_wake)) = target else {
        return;
    };
    if let Ok(mut guard) = session.try_borrow_mut() {
        match guard.tick_at(now_ms) {
            Ok((Some(_), _)) => {
                if let Some(t) = snapshot_trigger.as_ref() {
                    t.schedule_debounced();
                }
            }
            Ok((None, _)) => {}
            Err(err) => {
                web_sys::console::error_1(&JsValue::from_str(&format!("[NV Web] {err}")));
            }
        }
    } else {
        // Re-entrant borrow contention: defer a microtask retry via the surface wake handle so
        // `pump_surface_async_work` -> `sync_tick_demand` re-arms pacing once the outer borrow drops.
        async_wake.wake();
    }
}

pub(crate) fn pump_surface_async_work(
    surface_id: SurfaceId,
    generation: u64,
    waker: &std::task::Waker,
    on_before_poll: impl FnMut(),
) -> PumpNext {
    let target = ACTIVE_SHELLS.with(|shells| {
        let map = shells.borrow();
        let active = map.get(&surface_id)?;
        if active.generation != generation || active.suspended.get() {
            return None;
        }
        Some((
            Rc::clone(&active.session),
            active.snapshot_trigger.clone(),
            active._safe_area_guard.as_ref().map(SafeAreaInsetGuard::handle),
            active._color_scheme_guard.as_ref().map(ColorSchemeGuard::handle),
        ))
    });
    let Some((session, snapshot_trigger, safe_area_probe, color_scheme_probe)) = target else {
        return PumpNext::Done;
    };
    match session.try_borrow_mut() {
        Ok(mut guard) => {
            if let Some(ref probe) = safe_area_probe {
                probe.flush_pending_reprobe(&mut guard);
            }
            if let Some(ref probe) = color_scheme_probe {
                probe.flush_pending_reprobe(&mut guard);
            }
            let ev_rendered = match guard.pump_events() {
                Ok(timing) => timing.is_some(),
                Err(err) => {
                    web_sys::console::error_1(&JsValue::from_str(&format!("[NV Web] {err}")));
                    false
                }
            };
            let hit_event_cap = guard.has_pending_events();
            match guard.pump_async_work_with(waker, on_before_poll) {
                Ok(outcome) => {
                    if (ev_rendered || outcome.timing.is_some())
                        && let Some(t) = snapshot_trigger.as_ref()
                    {
                        t.schedule_debounced();
                    }
                    let _ = guard.sync_tick_demand(crate::wake::raf::browser_now_ms());
                    crate::wake::next_pump_after(
                        outcome.hit_cap,
                        hit_event_cap,
                        guard.has_pending_events(),
                    )
                }
                Err(err) => {
                    web_sys::console::error_1(&JsValue::from_str(&format!("[NV Web] {err}")));
                    if guard.has_pending_events() {
                        crate::wake::next_pump_after(false, hit_event_cap, true)
                    } else {
                        PumpNext::KeepPending
                    }
                }
            }
        }
        Err(_) => PumpNext::Microtask,
    }
}

#[cfg(feature = "multi-window")]
pub(crate) fn primary_surface_id_if_mounted() -> Option<SurfaceId> {
    let primary = PRIMARY_SURFACE_ID.with(Cell::get);
    ACTIVE_SHELLS.with(|shells| shells.borrow().contains_key(&primary).then_some(primary))
}

/// Removes and tears down the active shell mounted on `surface_id`, if any.
pub fn remove_active_shell(surface_id: SurfaceId) {
    let removed = ACTIVE_SHELLS.with(|shells| shells.borrow_mut().remove(&surface_id));
    if let Some(shell) = removed {
        teardown_active_shell(shell, true);
    }
}

/// Returns the raw `u32` IDs of all currently mounted surfaces.
pub fn active_surface_ids_raw() -> Vec<u32> {
    ACTIVE_SHELLS.with(|shells| shells.borrow().keys().map(|id| id.raw()).collect())
}

/// Returns the count of currently mounted browser surfaces.
pub fn active_shell_count_raw() -> usize {
    ACTIVE_SHELLS.with(|shells| shells.borrow().len())
}

pub(crate) fn remove_active_shell_if_generation(
    surface_id: SurfaceId,
    generation: u64,
) -> Option<ActiveShell> {
    ACTIVE_SHELLS.with(|shells| {
        let mut map = shells.borrow_mut();
        if map.get(&surface_id).is_some_and(|a| a.generation == generation) {
            map.remove(&surface_id)
        } else {
            None
        }
    })
}
