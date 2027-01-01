//! Browser `wasm32` [`SurfaceRuntimeHooks`] and DOM bootstrap (`start_surface_app_with_mode`).

use std::any::Any;
use std::cell::{Cell, RefCell};
use std::rc::Rc;

use nativeview_abi::SurfaceId;
use nativeview_backend_web::WebBackend;
use nativeview_engine::Viewport;
use wasm_bindgen::prelude::*;

use crate::session::{WebAppSession, DEFAULT_SURFACE_ID};
use crate::wasm_controller::WebSurfaceController;
#[cfg(feature = "multi-window")]
pub(crate) use crate::wasm::registry::primary_surface_id_if_mounted;
pub(crate) use crate::wasm::registry::{
    insert_active_shell, next_shell_generation, pump_surface_async_work,
    remove_active_shell_if_generation, teardown_active_shell, tick_surface_frame, ActiveShell,
};
pub use crate::wasm::registry::{
    active_shell_count_raw, active_surface_ids_raw, remove_active_shell,
};
use crate::wasm::window_env::{EnvSignals, WindowEnvGuard};
#[cfg(feature = "dev")]
use crate::wasm_hotreload::connect_hot_reload;
#[cfg(feature = "multi-window")]
use crate::wasm_popup::{popup_window_for_surface, register_mounted_surface_window};
use crate::wasm_snapshot::{
    clear_persisted_snapshot, load_persisted_state, query_has_reset, query_has_ssr_demo,
    query_has_sync, SnapshotPersistenceGuard, SnapshotTrigger,
};
use crate::wasm_wake::{
    browser_viewport, install_resize_listener, VisibilityMemoryPressureGuard, WebAsyncWakeGuard,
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

/// Proof that a surface's backend is already mounted or hydrated into `container` and that
/// Frame 0 has not rendered yet.
pub struct MountedSurface<'a> {
    session: &'a Rc<RefCell<WebAppSession>>,
    container: &'a web_sys::Element,
    window: &'a web_sys::Window,
    should_hydrate: bool,
}

impl MountedSurface<'_> {
    /// The session of the surface.
    pub fn session(&self) -> &Rc<RefCell<WebAppSession>> {
        self.session
    }

    /// The element that holds the surface.
    pub fn container(&self) -> &web_sys::Element {
        self.container
    }

    /// The window of the container, which is a popup for a surface that was moved into one.
    pub fn window(&self) -> &web_sys::Window {
        self.window
    }

    /// Whether the surface took over markup of the server instead of creating its own.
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
    /// Runs first, before anything is mounted.
    pub on_pre_boot_session: Option<PreBootSessionHook>,
    /// Runs when the backend is mounted, before the first frame.
    pub on_mounted: Option<MountHook>,
    /// Runs right after the first frame.
    pub on_boot_ready: Option<BootReadyHook>,
    /// Runs last and returns what has to live as long as the surface.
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

/// Writes the state of the app into the element `#nv-status` of the page, if it has one.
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
    /// The surface is the page: `?reset`, `?ssr` and `?sync` of the address apply to it.
    Standalone,
    /// The surface is a part of a page that belongs to somebody else.
    Embedded {
        /// The name under which the state is kept between visits. `None` keeps nothing.
        snapshot_key: Option<String>,
        /// Starts without the state that was kept.
        reset: bool,
    },
}

/// Mounts an app into the element `mount_id` and returns the controller of its surface.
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
    super::view_host::install();
    let mut session_val = build_session(surface_id, WebBackend::new(), deferred_vp);
    let snapshot_key = match embedded_key {
        Some(explicit) => explicit,
        None => session_val.app_slug().map(str::to_owned),
    };
    // Fail-safe generation gate: a fresh tab or F5 refresh starts at generation 1 and skips
    // remap if the next DylibReload has a higher base_generation, then syncs on reload.
    #[cfg(feature = "dev")]
    let (restored_from_dev_reload, active_dev_gen) = if let Some(ref url) = ws_url
        && let Ok(Some(storage)) = window.session_storage()
    {
        let key = crate::session::hot_reload::reload_state_slot_key(url, surface_id, mount_id);
        let raw = storage.get_item(&key).ok().flatten();
        // Always remove the one-shot reload payload (including on `?reset`) so stale state never lingers.
        let _ = storage.remove_item(&key);
        if is_reset {
            (false, 1u64)
        } else if let Some(raw) = raw {
            match crate::session::hot_reload::decode_reload_state(&raw) {
                Ok((reload_gen, bytes)) => (session_val.try_restore_state(&bytes), reload_gen.max(1)),
                Err(err) => {
                    web_sys::console::warn_1(&JsValue::from_str(&format!(
                        "[NV Web] ignoring corrupt dev reload state: {err}"
                    )));
                    (false, 1u64)
                }
            }
        } else {
            (false, 1u64)
        }
    } else {
        (false, 1u64)
    };
    #[cfg(not(feature = "dev"))]
    let restored_from_dev_reload = false;

    let restored_from_snapshot = if restored_from_dev_reload {
        true
    } else if let Some(ref key) = snapshot_key {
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

    #[cfg(feature = "hydrate")]
    let should_hydrate = if has_restored_dom {
        restored_from_snapshot
    } else {
        !restored_from_snapshot && hydrate
    };
    #[cfg(not(feature = "hydrate"))]
    let should_hydrate = {
        let _ = hydrate;
        false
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
    session_val.backend_mut().sync_browser_media_env(&window);
    if let Some(pre_boot) = hooks.on_pre_boot_session.take() {
        pre_boot(&mut session_val, should_hydrate);
    }

    let generation = next_shell_generation();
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

    // Seed the detected browser `DeviceTier` (`document.__nvHost.deviceTier` / `data-nv-tier`)
    // before Frame 1 so `use_trait::<DeviceTier>()` sees the live tier immediately.
    if let Some(doc) = window.document() {
        let tier = crate::wasm::device_tier::browser_device_tier(&doc);
        if let Ok(mut guard) = session.try_borrow_mut() {
            let _ = guard.seed_device_tier(tier);
        }
    }

    // Install the window environment before `run_boot_pump` so Frame 1 mounts with the real
    // safe-area and keyboard insets (no `ZERO` Frame 1 and reflow on Frame 2). CSR seeds the
    // color scheme too (no light flash); SSR hydration defers it past Frame 1 so the hydrated tree
    // matches the server HTML.
    let window_env = WindowEnvGuard::install(
        &window,
        &session,
        Rc::clone(&suspended),
        async_wake.handle(),
        if should_hydrate {
            EnvSignals::COLOR_SCHEME
                .union(EnvSignals::POINTER)
                .union(EnvSignals::REDUCED_MOTION)
                .union(EnvSignals::HIGH_CONTRAST)
        } else {
            EnvSignals::NONE
        },
    );
    let window_env_handle = window_env.handle();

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
    window_env_handle.release_deferred(&session, &async_wake.handle());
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
        Some(url) => connect_hot_reload(&url, surface_id, mount_id, active_dev_gen, Rc::downgrade(&session)).ok(),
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

    let replaced = insert_active_shell(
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
            window_env,
            _visibility_pressure: visibility_pressure,
            _snapshot_guard: snapshot_guard,
            _async_wake: async_wake,
            _guards: guards,
            on_teardown,
        },
    );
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
        window_env: window_env_handle,
        async_wake: wake_for_ctrl,
        session,
        snapshot_trigger,
    })
}

fn start_reactive_app_mode<V: nativeview_view::View + 'static>(
    app_name: &'static str,
    mount_id: &str,
    hydrate: bool,
    register: fn(&mut nativeview_backend_web::WebTableRegistry),
    hooks: SurfaceRuntimeHooks,
    root: impl FnOnce() -> V + 'static,
) -> Result<WebSurfaceController, JsValue> {
    start_surface_app_with_mode(
        app_name, DEFAULT_SURFACE_ID, mount_id, None, hydrate, MountMode::Standalone,
        move |sid, backend, vp| WebAppSession::new_reactive(sid, nativeview_app::ReactiveRuntimeApp::from_view(sid, root), register, backend, vp),
        hooks,
    )
}

/// Mounts a standalone reactive root [`nativeview_view::View`] into `#nv-root` on `SurfaceId::ROOT`.
pub fn mount_reactive_app<V: nativeview_view::View + 'static>(root: impl FnOnce() -> V + 'static) {
    if let Err(err) = mount_reactive_app_with(root, "nv-root", |_| {}) { web_sys::console::error_1(&err); }
}

/// Mounts a standalone reactive root [`nativeview_view::View`] into `mount_id` with a web table registrar.
pub fn mount_reactive_app_with<V: nativeview_view::View + 'static>(
    root: impl FnOnce() -> V + 'static, mount_id: &str, register: fn(&mut nativeview_backend_web::WebTableRegistry),
) -> Result<WebSurfaceController, JsValue> {
    start_reactive_app_mode("app", mount_id, false, register, SurfaceRuntimeHooks::default(), root)
}

/// Hydrates a standalone reactive root [`nativeview_view::View`] into `mount_id` with a web table
/// registrar, adopting matching server-rendered DOM nodes and stylesheets without replacing them.
#[cfg(feature = "hydrate")]
pub fn hydrate_reactive_app_with<V: nativeview_view::View + 'static>(
    root: impl FnOnce() -> V + 'static, mount_id: &str, register: fn(&mut nativeview_backend_web::WebTableRegistry),
) -> Result<WebSurfaceController, JsValue> {
    start_reactive_app_mode("app", mount_id, true, register, SurfaceRuntimeHooks::default(), root)
}

struct DirectSurfaceBridge {
    // Field order: drop the event subscription before dropping `WebDirectState`.
    guard: Option<Box<dyn Any>>,
    direct: std::sync::Arc<crate::WebDirectState>,
    on_register_systems: Option<fn(&mut WebBackend)>,
}

impl crate::OwnedHostBridge for DirectSurfaceBridge {
    fn cancel_before_drop(&mut self) { self.guard = None; self.direct.teardown(); }
    fn register_web_systems(&self, backend: &mut WebBackend) { if let Some(f) = self.on_register_systems { f(backend); } }
}

/// Mounts a standalone reactive root [`nativeview_view::View`] wired to Direct-FFI `ops`, an
/// optional event-subscription guard, and an optional `WebBackend` systems registrar.
pub fn mount_direct_reactive_app<V: nativeview_view::View + 'static>(
    app_name: &'static str,
    mount_id: &str,
    ops: Vec<Box<dyn crate::DirectOpsEntry>>,
    subscribe: impl FnOnce(nativeview_abi::SurfaceToken, &std::sync::Arc<crate::WebDirectState>) -> Result<Option<Box<dyn Any>>, nativeview_abi::NvModStatus>,
    on_register_systems: Option<fn(&mut WebBackend)>,
    root: impl FnOnce() -> V + 'static,
) -> Result<(WebSurfaceController, std::sync::Arc<crate::WebDirectState>), JsValue> {
    let surface = nativeview_abi::SurfaceToken::new(DEFAULT_SURFACE_ID, crate::next_web_surface_gen());
    let direct = crate::WebDirectState::new(surface, ops);
    let guard = subscribe(surface, &direct).map_err(|s| JsValue::from_str(&format!("{app_name} subscribe failed: {s:?}")))?;
    let (direct_pre, direct_guard) = (std::sync::Arc::clone(&direct), std::sync::Arc::clone(&direct));
    let hooks = SurfaceRuntimeHooks {
        on_pre_boot_session: Some(Box::new(move |session, _| {
            let callbacks = nativeview_abi::NvHostCallbacks { host_ctx: core::ptr::null_mut(), invoke: None, channel_publish: None };
            session.bind_owned_host_bridge(callbacks, direct_pre.direct_env(), Box::new(DirectSurfaceBridge { guard, direct: direct_pre, on_register_systems }));
        })),
        on_attach_guards: Some(Box::new(move |_win, _el, session, _suspended, _snap| {
            (vec![Box::new(crate::WebHostDrainGuard::install(Rc::new(direct_guard), Rc::downgrade(session)))], None)
        })),
        ..SurfaceRuntimeHooks::default()
    };
    let controller = start_reactive_app_mode(app_name, mount_id, false, |_| {}, hooks, root)?;
    Ok((controller, direct))
}
