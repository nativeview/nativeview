//! Browser `wasm32` multi-surface registry (`ACTIVE_SHELLS`), [`SurfaceRuntimeHooks`], and
//! DOM bootstrap (`start_surface_app_with_mode`).

use std::any::Any;
use std::cell::{Cell, RefCell};
use std::collections::BTreeMap;
use std::rc::Rc;

use nativeview_abi::SurfaceId;
use nativeview_backend_web::WebBackend;
use nativeview_engine::Viewport;
use wasm_bindgen::prelude::*;

use crate::session::{WebAppSession, DEFAULT_SURFACE_ID};
use crate::session_host::defer_session_unbind_host;
use crate::wasm_controller::WebSurfaceController;
use crate::wasm::color_scheme::ColorSchemeGuard;
use crate::wasm::safe_area::SafeAreaInsetGuard;
#[cfg(feature = "dev")]
use crate::wasm_hotreload::{connect_hot_reload, HotReloadSocket};
#[cfg(feature = "multi-window")]
use crate::wasm_popup::{popup_window_for_surface, register_mounted_surface_window};
use crate::wasm_snapshot::{
    clear_persisted_snapshot, load_persisted_state, query_has_reset, query_has_ssr_demo,
    query_has_sync, SnapshotPersistenceGuard, SnapshotTrigger,
};
use crate::wasm_wake::{
    browser_viewport, install_resize_listener, PumpNext, VisibilityMemoryPressureGuard,
    WebAsyncWakeGuard, WindowResizeListener,
};

#[cfg(any(feature = "dev", feature = "multi-window"))]
#[wasm_bindgen(inline_js = "export function nv_extract_binary_message(data) {
  if (data instanceof ArrayBuffer) return new Uint8Array(data);
  if (ArrayBuffer.isView(data)) return new Uint8Array(data.buffer, data.byteOffset, data.byteLength);
  return new Uint8Array(0);
}")]
extern "C" {
    pub(crate) fn nv_extract_binary_message(data: &JsValue) -> Vec<u8>;
}

pub(crate) struct ActiveShell {
    generation: u64,
    suspended: Rc<Cell<bool>>,
    #[cfg(feature = "multi-window")]
    pub(crate) window_handle: Option<SurfaceId>,
    session: Rc<RefCell<WebAppSession>>,
    snapshot_trigger: Option<SnapshotTrigger>,
    #[cfg(feature = "dev")]
    _hot_reload: Option<HotReloadSocket>,
    _resize_listener: Option<WindowResizeListener>,
    _safe_area_guard: Option<SafeAreaInsetGuard>,
    _color_scheme_guard: Option<ColorSchemeGuard>,
    _visibility_pressure: Option<VisibilityMemoryPressureGuard>,
    _snapshot_guard: Option<SnapshotPersistenceGuard>,
    _async_wake: WebAsyncWakeGuard,
    _guards: Vec<Box<dyn Any>>,
    on_teardown: Option<Box<dyn FnOnce()>>,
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

/// Proof that a surface's backend is already mounted or hydrated into `container` and that
/// Frame 0 has not rendered yet.
pub struct MountedSurface<'a> {
    session: &'a Rc<RefCell<WebAppSession>>,
    container: &'a web_sys::Element,
    window: &'a web_sys::Window,
    should_hydrate: bool,
}

impl MountedSurface<'_> {
    pub fn session(&self) -> &Rc<RefCell<WebAppSession>> {
        self.session
    }

    pub fn container(&self) -> &web_sys::Element {
        self.container
    }

    pub fn window(&self) -> &web_sys::Window {
        self.window
    }

    pub fn should_hydrate(&self) -> bool {
        self.should_hydrate
    }
}

/// Boot step run with a [`MountedSurface`] strictly before the Frame 0 boot pump.
pub type MountHook = Box<dyn FnOnce(&MountedSurface<'_>)>;

/// Post-Frame-0 hook run inside the initial session borrow lock.
pub type BootReadyHook =
    Box<dyn FnOnce(&mut WebAppSession, &web_sys::Window, bool) -> Result<(), JsValue>>;

/// Hook attaching host-owned guards/listeners that live until surface unmount.
pub type AttachGuardsHook = Box<
    dyn FnOnce(
        &web_sys::Window,
        &web_sys::Element,
        &Rc<RefCell<WebAppSession>>,
        Rc<Cell<bool>>,
        Option<SnapshotTrigger>,
    ) -> (Vec<Box<dyn Any>>, Option<Box<dyn FnOnce()>>),
>;

/// Pre-boot hook run on the freshly constructed [`WebAppSession`] before wrapping in `Rc<RefCell>`.
pub type PreBootSessionHook = Box<dyn FnOnce(&mut WebAppSession, bool)>;

/// Optional host-supplied lifecycle hooks injected into [`start_surface_app_with_mode`].
#[derive(Default)]
pub struct SurfaceRuntimeHooks {
    pub on_pre_boot_session: Option<PreBootSessionHook>,
    pub on_mounted: Option<MountHook>,
    pub on_boot_ready: Option<BootReadyHook>,
    pub on_attach_guards: Option<AttachGuardsHook>,
}

pub(crate) fn run_initial_frame_and_events(guard: &mut WebAppSession) -> Result<bool, JsValue> {
    guard
        .render_initial()
        .map_err(|e| JsValue::from_str(&format!("initial frame failed: {e}")))?;
    guard
        .pump_events()
        .map_err(|e| JsValue::from_str(&format!("post-hydration event pump failed: {e}")))
        .map(|f| f.is_some())
}

thread_local! {
    static ACTIVE_SHELLS: RefCell<BTreeMap<SurfaceId, ActiveShell>> = const { RefCell::new(BTreeMap::new()) };
    static PRIMARY_SURFACE_ID: Cell<SurfaceId> = const { Cell::new(DEFAULT_SURFACE_ID) };
    static NEXT_SHELL_GENERATION: Cell<u64> = const { Cell::new(1) };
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

pub fn active_surface_ids_raw() -> Vec<u32> {
    ACTIVE_SHELLS.with(|shells| shells.borrow().keys().map(|id| id.raw()).collect())
}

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

pub fn set_hud_status(state: &str, text: &str) {
    if let Some(el) = web_sys::window()
        .and_then(|w| w.document())
        .and_then(|d| d.get_element_by_id("nv-status"))
    {
        el.set_text_content(Some(text));
        let _ = el.set_attribute("data-state", state);
    }
}

#[cfg_attr(not(feature = "multi-window"), allow(unused_variables))]
fn find_mount_container(
    surface_id: SurfaceId,
    mount_id: &str,
) -> Result<(web_sys::Window, web_sys::Element), JsValue> {
    #[cfg(feature = "multi-window")]
    if let Some(popup_win) = popup_window_for_surface(surface_id)
        && let Some(doc) = popup_win.document()
        && let Some(el) = doc.get_element_by_id(mount_id)
    {
        return Ok((popup_win, el));
    }
    let window = web_sys::window().ok_or_else(|| JsValue::from_str("missing global window"))?;
    let document = window
        .document()
        .ok_or_else(|| JsValue::from_str("missing window.document"))?;
    let container = document
        .get_element_by_id(mount_id)
        .ok_or_else(|| JsValue::from_str(&format!("root element '#{mount_id}' not found")))?;
    Ok((window, container))
}

/// Mount mode: standalone page (reads `window.location` flags) vs embedded/scoped surface
/// (isolated from host `window.location`, keyed by caller-supplied `snapshot_key`).
pub enum MountMode {
    Standalone,
    Embedded {
        snapshot_key: Option<String>,
        reset: bool,
    },
}

#[allow(clippy::too_many_arguments)]
pub fn start_surface_app_with_mode<F>(
    app_name: &'static str,
    surface_id: SurfaceId,
    mount_id: &str,
    ws_url: Option<String>,
    hydrate: bool,
    mode: MountMode,
    build_session: F,
    mut hooks: SurfaceRuntimeHooks,
) -> Result<WebSurfaceController, JsValue>
where
    F: FnOnce(SurfaceId, WebBackend, Viewport) -> WebAppSession,
{
    if surface_id.is_null() {
        return Err(JsValue::from_str("surface_id must be non-zero"));
    }
    let (window, container) = find_mount_container(surface_id, mount_id)?;
    let viewport = browser_viewport(&container);
    let container_for_resize = container.clone();
    let container_for_snapshot = container.clone();

    let (is_reset, is_ssr_demo, is_sync_session, embedded_key) = match mode {
        MountMode::Standalone => (
            query_has_reset(&window),
            query_has_ssr_demo(&window),
            query_has_sync(&window),
            None,
        ),
        MountMode::Embedded {
            snapshot_key,
            reset,
        } => (reset, false, ws_url.is_some(), Some(snapshot_key)),
    };
    let enable_persistence =
        !is_ssr_demo && !is_sync_session && (surface_id == DEFAULT_SURFACE_ID || embedded_key.is_some());
    let has_restored_dom = container.get_attribute("data-nv-restored").as_deref() == Some("1");

    let deferred_vp = Viewport {
        width: 0.0,
        height: 0.0,
        scale_factor: 1.0,
    };
    let mut session_val = build_session(surface_id, WebBackend::new(), deferred_vp);
    let snapshot_key = match embedded_key {
        Some(explicit) => explicit,
        None => session_val.app_slug().map(str::to_owned),
    };
    let restored_from_snapshot = if let Some(ref key) = snapshot_key {
        let schema_version = session_val.schema_version();
        let restored = if is_reset {
            clear_persisted_snapshot(key, schema_version);
            false
        } else if enable_persistence {
            load_persisted_state(key, schema_version, false)
                .as_deref()
                .is_some_and(|bytes| session_val.try_restore_state(bytes))
        } else {
            false
        };
        if enable_persistence && has_restored_dom && !restored {
            clear_persisted_snapshot(key, schema_version);
        }
        restored
    } else {
        false
    };

    let should_hydrate = if has_restored_dom {
        restored_from_snapshot
    } else {
        !restored_from_snapshot && hydrate
    };

    let backend = {
        #[cfg(feature = "hydrate")]
        {
            if should_hydrate {
                WebBackend::hydrate_into(container.clone())
            } else {
                WebBackend::mount_into(container.clone())
            }
        }
        #[cfg(not(feature = "hydrate"))]
        {
            WebBackend::mount_into(container.clone())
        }
    };
    session_val.replace_backend_with_viewport(backend, viewport);
    if let Some(pre_boot) = hooks.on_pre_boot_session.take() {
        pre_boot(&mut session_val, should_hydrate);
    }

    let generation = NEXT_SHELL_GENERATION.with(|c| {
        let next = c.get();
        c.set(next.wrapping_add(1));
        next
    });
    let session = Rc::new(RefCell::new(session_val));

    if let Some(hook) = hooks.on_mounted.take() {
        hook(&MountedSurface {
            session: &session,
            container: &container,
            window: &window,
            should_hydrate,
        });
    }

    let (snapshot_guard, snapshot_trigger) = if enable_persistence
        && let Some(key) = snapshot_key
    {
        match SnapshotPersistenceGuard::install(
            &window,
            &session,
            container_for_snapshot,
            key,
            !is_reset,
        ) {
            Some((guard, trigger)) => (Some(guard), Some(trigger)),
            None => (None, None),
        }
    } else {
        (None, None)
    };

    let suspended = Rc::new(Cell::new(false));
    let async_wake = WebAsyncWakeGuard::new(surface_id, generation);
    let wake_for_events = async_wake.handle();
    let wake_for_ctrl = async_wake.handle();
    let wake_for_ticks = async_wake.handle();
    {
        let mut guard = session.borrow_mut();
        guard.set_pacer(crate::wake::RafVsyncPacer::for_browser_surface(
            surface_id, generation,
        ));
        guard.set_tick_wake_callback(Some(std::sync::Arc::new(move || {
            wake_for_ticks.wake();
        })));
    }

    let session_for_events = Rc::downgrade(&session);
    let trigger_for_events = snapshot_trigger.clone();
    let suspended_for_events = Rc::clone(&suspended);
    session.borrow_mut().backend_mut().set_on_event(move || {
        if let Some(session_for_events) = session_for_events.upgrade() {
            if let Ok(mut guard) = session_for_events.try_borrow_mut() {
                if suspended_for_events.get() {
                    guard.backend_mut().with_pending_events(|q| q.clear());
                    return;
                }
                let rendered = wake_for_events.run_event_pump(&mut guard);
                let _ = guard.sync_tick_demand(crate::wake::raf::browser_now_ms());
                if rendered && let Some(t) = trigger_for_events.as_ref() {
                    t.schedule_debounced();
                }
            } else if !suspended_for_events.get() {
                wake_for_events.wake();
            }
        }
    });

    // Install the safe-area probe before `run_boot_pump` so Frame 1 mounts/hydrates with the
    // real browser `env(safe-area-inset-*)` values instead of rendering `ZERO` and reflowing on Frame 2.
    let safe_area_guard = SafeAreaInsetGuard::install(
        &window,
        &session,
        Rc::clone(&suspended),
        async_wake.handle(),
    );
    let safe_area_probe = safe_area_guard.as_ref().map(SafeAreaInsetGuard::handle);

    // For CSR boots, seed `(prefers-color-scheme: dark)` before Frame 1 to avoid a light flash.
    // For SSR hydration, install immediately after `run_boot_pump` so the hydrated tree matches
    // server-rendered HTML before applying the client's dark/light preference.
    let mut color_scheme_guard = if !should_hydrate {
        ColorSchemeGuard::install(
            &window,
            &session,
            Rc::clone(&suspended),
            async_wake.handle(),
        )
    } else {
        None
    };

    {
        let mut guard = session.borrow_mut();
        let boot_rendered = async_wake.run_boot_pump(&mut guard)?;
        let _ = guard.sync_tick_demand(crate::wake::raf::browser_now_ms());
        if let Some(boot_ready) = hooks.on_boot_ready.take() {
            boot_ready(&mut guard, &window, should_hydrate)?;
        }
        if boot_rendered && let Some(t) = snapshot_trigger.as_ref() {
            t.schedule_debounced();
        }
    }
    if color_scheme_guard.is_none() {
        color_scheme_guard = ColorSchemeGuard::install(
            &window,
            &session,
            Rc::clone(&suspended),
            async_wake.handle(),
        );
    }
    let _ = container.set_attribute("data-nv-live", "1");

    let (guards, on_teardown) = if let Some(attach) = hooks.on_attach_guards.take() {
        attach(
            &window,
            &container,
            &session,
            Rc::clone(&suspended),
            snapshot_trigger.clone(),
        )
    } else {
        (Vec::new(), None)
    };

    let session_for_resize = Rc::downgrade(&session);
    let suspended_for_resize = Rc::clone(&suspended);
    let resize_listener = install_resize_listener(&window, container_for_resize, move |next_vp| {
        if suspended_for_resize.get() {
            return;
        }
        if let Some(session_for_resize) = session_for_resize.upgrade()
            && let Ok(mut guard) = session_for_resize.try_borrow_mut()
            && let Err(err) = guard.resize_viewport(next_vp)
        {
            web_sys::console::error_1(&JsValue::from_str(&format!("[NV Web] {err}")));
        }
    });
    let visibility_pressure = VisibilityMemoryPressureGuard::install(&window, &session);

    #[cfg(feature = "dev")]
    let hot_reload = match ws_url.filter(|u| !u.trim().is_empty()) {
        Some(url) => connect_hot_reload(&url, Rc::downgrade(&session)).ok(),
        None => {
            if surface_id == DEFAULT_SURFACE_ID {
                set_hud_status("disabled", "Hot reload: disabled");
            }
            None
        }
    };
    #[cfg(not(feature = "dev"))]
    {
        let _ = ws_url;
        if surface_id == DEFAULT_SURFACE_ID {
            set_hud_status("ready", "Live");
        }
    }

    #[cfg(feature = "multi-window")]
    let window_handle =
        register_mounted_surface_window(surface_id, app_name, viewport.width, viewport.height);

    let replaced = ACTIVE_SHELLS.with(|shells| {
        let mut map = shells.borrow_mut();
        if surface_id == DEFAULT_SURFACE_ID {
            PRIMARY_SURFACE_ID.with(|p| p.set(surface_id));
        }
        map.insert(
            surface_id,
            ActiveShell {
                generation,
                suspended: Rc::clone(&suspended),
                #[cfg(feature = "multi-window")]
                window_handle,
                session: Rc::clone(&session),
                snapshot_trigger: snapshot_trigger.clone(),
                #[cfg(feature = "dev")]
                _hot_reload: hot_reload,
                _resize_listener: resize_listener,
                _safe_area_guard: safe_area_guard,
                _color_scheme_guard: color_scheme_guard,
                _visibility_pressure: visibility_pressure,
                _snapshot_guard: snapshot_guard,
                _async_wake: async_wake,
                _guards: guards,
                on_teardown,
            },
        )
    });
    if let Some(old) = replaced {
        teardown_active_shell(old, false);
    }

    Ok(WebSurfaceController {
        app_name,
        mount_id: mount_id.to_string(),
        surface_id,
        generation,
        restored_from_snapshot,
        suspended,
        safe_area_probe,
        async_wake: wake_for_ctrl,
        session,
        snapshot_trigger,
    })
}

/// Mounts a standalone reactive root [`nativeview_view::View`] into `#nv-root` on `SurfaceId::ROOT`.
pub fn mount_reactive_app<V: nativeview_view::View + 'static>(root: impl FnOnce() -> V + 'static) {
    if let Err(err) = mount_reactive_app_with(root, "nv-root", |_| {}) { web_sys::console::error_1(&err); }
}

/// Mounts a standalone reactive root [`nativeview_view::View`] into `mount_id` with a web table registrar.
pub fn mount_reactive_app_with<V: nativeview_view::View + 'static>(
    root: impl FnOnce() -> V + 'static,
    mount_id: &str,
    register: fn(&mut nativeview_backend_web::WebTableRegistry),
) -> Result<WebSurfaceController, JsValue> {
    start_surface_app_with_mode(
        "app", DEFAULT_SURFACE_ID, mount_id, None, false, MountMode::Standalone,
        move |sid, backend, vp| WebAppSession::new_reactive(sid, nativeview_app::ReactiveRuntimeApp::from_view(sid, root), register, backend, vp),
        SurfaceRuntimeHooks::default(),
    )
}

/// Hydrates a standalone reactive root [`nativeview_view::View`] into `mount_id` with a web table
/// registrar, adopting matching server-rendered DOM nodes and stylesheets without replacing them.
#[cfg(feature = "hydrate")]
pub fn hydrate_reactive_app_with<V: nativeview_view::View + 'static>(
    root: impl FnOnce() -> V + 'static,
    mount_id: &str,
    register: fn(&mut nativeview_backend_web::WebTableRegistry),
) -> Result<WebSurfaceController, JsValue> {
    start_surface_app_with_mode(
        "app", DEFAULT_SURFACE_ID, mount_id, None, true, MountMode::Standalone,
        move |sid, backend, vp| WebAppSession::new_reactive(sid, nativeview_app::ReactiveRuntimeApp::from_view(sid, root), register, backend, vp),
        SurfaceRuntimeHooks::default(),
    )
}
