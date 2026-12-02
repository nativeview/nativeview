//! Direct-First Hybrid FFI & lean `NVE_IFACE_HOST = 5` host-capability bridge for `hosts/skia-shell`.
//!
//! Registers all 7 OS capability modules (`nve-clipboard`, `nve-filesystem`, `nve-secure-store`,
//! `nve-linking`, `nve-system-env`, `nve-haptics`, `nve-desktop-menu`) into
//! [`nve_abi::DirectHostRegistry::global`]
//! and single-binary [`ServiceSlots`], emits retained theme/locale events into
//! [`nve_runtime::direct::DirectEventHub::global`] and [`TypedEventBus`], and keeps lean
//! `NVE_IFACE_HOST = 5` strictly for [`SERVICE_WINDOW`] and `NveChannelBus`.

use std::any::{Any, TypeId};
use std::collections::BTreeMap;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};

#[cfg(test)]
use nve_abi::NveHostCallbacks;
use nve_abi::{NveHostEventBatchBuilder, SurfaceId, SurfaceToken};
use nve_camera::NativeCamera;
use nve_camera_skia::CameraFrameHub;
use nve_clipboard::{ClipboardBackend, NativeClipboard};
use nve_desktop_menu::{DesktopMenuBackend, NativeDesktopMenu};
use nve_filesystem::{FilesystemBackend, NativeFilesystem};
use nve_haptics::{HapticsBackend, NativeHaptics};
use nve_host_services::{
    pack_typed, HostServiceProvider, HostServiceRegistry, ServiceSlots, TypedEventBus,
};

#[path = "host_services_ffi.rs"]
mod ffi;
use ffi::{
    resolve_surface_token, scale_to_x100, DirectOpsRegistrations, SkiaSystemEnvBackend,
    SkiaWindowBackend,
};
pub use ffi::SkiaSlotHostBinding;
use nve_interop::{WindowCommand, WindowLifecycleEvent};
use nve_linking::{LinkingBackend, NativeLinking};
use nve_runtime::direct::nve_runtime_direct_event_sink;
use nve_secure_store::{NativeSecureStore, SecureStoreBackend};
#[cfg(test)]
use nve_system_env::LocaleSnapshot;
use nve_system_env::{
    emit_system_env_locale_changed, emit_system_env_theme_changed, ColorScheme, NativeSystemEnv,
    RawThemeSnapshot, SystemEnvBackend, SystemEnvBridge, ThemeSnapshot,
};
use winit::event_loop::EventLoopProxy;
use winit::window::Theme as WinitTheme;

use crate::window::HostWakeEvent;

/// Callback invoked whenever an app submits a typed [`WindowCommand`].
pub type WindowCommandSink = Arc<dyn Fn(WindowCommand) + Send + Sync>;

/// Direct typed host event delivered in-process to mounted desktop apps with zero serialization.
#[derive(Debug, Clone, PartialEq)]
pub enum SkiaHostEvent {
    ThemeChanged(ThemeSnapshot),
    #[cfg(test)]
    LocaleChanged(LocaleSnapshot),
    #[cfg(test)]
    SystemEnv {
        theme: ThemeSnapshot,
        locale: LocaleSnapshot,
    },
    WindowLifecycle(Vec<WindowLifecycleEvent>),
}

/// Direct typed in-process backend for [`SERVICE_WINDOW`] (`resolve_typed::<dyn WindowServiceBackend>`).
pub trait WindowServiceBackend: Send + Sync {
    #[cfg(test)]
    fn submit_commands(&self, commands: &[WindowCommand]) -> usize;
}

/// Maps a `winit::window::Theme` to `nve_system_env`'s [`ColorScheme`].
pub const fn winit_theme_to_color_scheme(theme: WinitTheme) -> ColorScheme {
    match theme {
        WinitTheme::Light => ColorScheme::Light,
        WinitTheme::Dark => ColorScheme::Dark,
    }
}

/// Composite host-capability service bound to loaded NVE app modules via `NVE_IFACE_HOST = 5`
/// (`NveHostApi::bind_host`) and directly in-process via [`HostServiceProvider`].
///
type InspectorSink = Arc<dyn Fn(u64, Option<u8>) + Send + Sync>;

/// Heap-pinned inside an `Arc<SkiaHostServices>` so its `NveHostCallbacks::host_ctx` pointer
/// remains valid and immovable across Tier-2 `cdylib` reloads and secondary window spawns.
pub struct SkiaHostServices {
    inner: Arc<dyn HostServiceProvider>,
    #[cfg(test)]
    slots: ServiceSlots,
    _direct_ops: DirectOpsRegistrations,
    typed_events: Arc<TypedEventBus>,
    window_backend: Arc<SkiaWindowBackend>,
    window_backend_typed: (TypeId, Arc<dyn Any + Send + Sync>),
    cached_env: Arc<SkiaSystemEnvBackend>,
    native_clipboard: Option<Arc<NativeClipboard>>,
    native_linking: Option<Arc<NativeLinking>>,
    native_camera: Option<NativeCamera>,
    camera_frame_hub: Arc<CameraFrameHub>,
    pending_external_frame_wake: Arc<AtomicBool>,
    wake_sink: Mutex<Option<Arc<dyn Fn() + Send + Sync>>>,
    pending_app_wake: AtomicBool,
    inspector_sink: Mutex<Option<InspectorSink>>,
    pending_inspector: Mutex<Option<(u64, Option<u8>)>>,
}

impl Drop for SkiaHostServices {
    fn drop(&mut self) {
        if let Some(cam) = &self.native_camera {
            cam.set_frame_handler(None);
            cam.set_session_closed_handler(None);
            cam.set_event_sink(None);
        }
        self.camera_frame_hub.bind_waker(None);
        self.camera_frame_hub.clear();
        if let Some(cs) = self.inner.host_completion_sink() {
            cs.set_on_ready(None);
        }
    }
}

impl SkiaHostServices {
    /// Creates a host service registering all native OS capability modules into
    /// `DirectHostRegistry::global()` + [`ServiceSlots`], seeding retained theme & locale
    /// snapshots onto [`TypedEventBus`] and `DirectEventHub::global()`.
    pub fn new() -> Arc<Self> {
        let native_env = Arc::new(NativeSystemEnv::new());
        let initial_theme = native_env.get_theme().unwrap_or_default();
        let initial_locale = native_env.get_locale().unwrap_or_default();
        let cached_env = Arc::new(SkiaSystemEnvBackend {
            theme: Mutex::new(initial_theme),
            surface_scales: Mutex::new(BTreeMap::new()),
            locale: Mutex::new(initial_locale),
            live_source: Some(native_env),
        });
        let native_clipboard = Arc::new(NativeClipboard::new());
        let sink = nve_runtime_direct_event_sink();
        let native_linking = Arc::new(NativeLinking::with_event_sink(sink));
        let camera_frame_hub = Arc::new(CameraFrameHub::new());
        let native_camera = NativeCamera::with_event_sink(sink);
        let cam_hub = Arc::clone(&camera_frame_hub);
        native_camera.set_frame_handler(Some(Arc::new(move |session_id, lease| {
            let _ = cam_hub.publish_session(session_id, lease);
        })));
        let cam_hub_close = Arc::clone(&camera_frame_hub);
        native_camera.set_session_closed_handler(Some(Arc::new(move |sid| {
            let _ = cam_hub_close.remove_session(sid);
        })));
        let slots = ServiceSlots::builder()
            .set::<dyn ClipboardBackend>(Arc::clone(&native_clipboard) as _)
            .set::<dyn FilesystemBackend>(Arc::new(NativeFilesystem::new()))
            .set::<dyn SecureStoreBackend>(Arc::new(NativeSecureStore::new()))
            .set::<dyn LinkingBackend>(Arc::clone(&native_linking) as _)
            .set::<dyn SystemEnvBackend>(Arc::clone(&cached_env) as _)
            .set::<dyn HapticsBackend>(Arc::new(NativeHaptics::new()))
            .set::<dyn DesktopMenuBackend>(Arc::new(NativeDesktopMenu::with_event_sink(sink)))
            .build();
        Self::assemble(
            Arc::new(HostServiceRegistry::new()),
            slots,
            cached_env,
            Some(native_clipboard),
            Some(native_linking),
            Some(native_camera),
            camera_frame_hub,
            true,
        )
    }

    #[allow(clippy::too_many_arguments)]
    fn assemble(
        inner: Arc<dyn HostServiceProvider>,
        slots: ServiceSlots,
        cached_env: Arc<SkiaSystemEnvBackend>,
        native_clipboard: Option<Arc<NativeClipboard>>,
        native_linking: Option<Arc<NativeLinking>>,
        native_camera: Option<NativeCamera>,
        camera_frame_hub: Arc<CameraFrameHub>,
        register_direct_ops: bool,
    ) -> Arc<Self> {
        let initial_theme = *cached_env.theme.lock().unwrap_or_else(|e| e.into_inner());
        let initial_locale = cached_env.locale.lock().unwrap_or_else(|e| e.into_inner()).clone();
        let typed_events = Arc::new(TypedEventBus::new());
        SystemEnvBridge::publish_theme_snapshot(&typed_events, initial_theme);
        SystemEnvBridge::publish_locale_snapshot(&typed_events, initial_locale.clone());
        let direct_ops = if register_direct_ops {
            let sink = nve_runtime_direct_event_sink();
            let _ = emit_system_env_theme_changed(sink, SurfaceToken::NULL, RawThemeSnapshot::from(initial_theme));
            let _ = emit_system_env_locale_changed(sink, SurfaceToken::NULL, initial_locale);
            DirectOpsRegistrations::register_from_slots(&slots, native_camera.as_ref())
        } else {
            DirectOpsRegistrations::empty()
        };
        let window_backend = Arc::new(SkiaWindowBackend::new());
        let window_backend_typed = pack_typed::<dyn WindowServiceBackend>(window_backend.clone());
        Arc::new(Self {
            inner,
            #[cfg(test)]
            slots,
            _direct_ops: direct_ops,
            typed_events,
            window_backend,
            window_backend_typed,
            cached_env,
            native_clipboard,
            native_linking,
            native_camera,
            camera_frame_hub,
            pending_external_frame_wake: Arc::new(AtomicBool::new(false)),
            wake_sink: Mutex::new(None),
            pending_app_wake: AtomicBool::new(false),
            inspector_sink: Mutex::new(None),
            pending_inspector: Mutex::new(None),
        })
    }

    /// Returns the shared OS [`NativeClipboard`] backend so windowing hosts can bind display handles.
    #[inline]
    pub fn native_clipboard(&self) -> Option<&Arc<NativeClipboard>> { self.native_clipboard.as_ref() }

    /// Returns the shared OS [`NativeLinking`] backend so windowing hosts can install macOS `kAEGetURL`.
    #[inline]
    pub fn native_linking(&self) -> Option<&Arc<NativeLinking>> { self.native_linking.as_ref() }

    /// Returns the shared zero-copy [`CameraFrameHub`] wired to `NativeCamera`.
    #[inline]
    pub fn camera_frame_hub(&self) -> Arc<CameraFrameHub> { Arc::clone(&self.camera_frame_hub) }

    /// Clears the coalesced external-frame wake latch so the next published frame schedules a redraw.
    #[inline]
    pub fn clear_external_frame_wake(&self) {
        self.pending_external_frame_wake.store(false, Ordering::Release);
    }

    /// Lock-free single-binary [`ServiceSlots`] snapshot for in-process typed capability access.
    #[cfg(test)]
    #[inline]
    pub fn slots(&self) -> &ServiceSlots {
        &self.slots
    }

    /// Allocates an owner-scoped C-ABI binding for one [`crate::window::HotAppSlot`] generation.
    pub fn new_slot_binding(self: &Arc<Self>) -> Arc<SkiaSlotHostBinding> {
        SkiaSlotHostBinding::new(Arc::clone(self))
    }

    /// Returns a C-ABI [`NveHostCallbacks`] table whose `host_ctx` points to this `Arc`'s
    /// immovable heap allocation. Valid for as long as at least one `Arc<SkiaHostServices>`
    /// clone remains alive.
    #[cfg(test)]
    pub fn callbacks(self: &Arc<Self>) -> NveHostCallbacks {
        ffi::direct_service_callbacks(self)
    }

    /// Attaches a `winit` [`EventLoopProxy`] as the live window command sink and async frame wake
    /// sink, immediately flushing any commands buffered prior to event-loop startup.
    pub fn attach_event_loop_proxy(&self, proxy: EventLoopProxy<HostWakeEvent>) {
        let wake_proxy = proxy.clone();
        self.attach_wake_sink(Arc::new(move || {
            let _ = wake_proxy.send_event(HostWakeEvent::AppWake);
        }));
        let frame_proxy = proxy.clone();
        let pending_ext = Arc::clone(&self.pending_external_frame_wake);
        self.camera_frame_hub.bind_waker(Some(Arc::new(move || {
            if !pending_ext.swap(true, Ordering::AcqRel) {
                let _ = frame_proxy.send_event(HostWakeEvent::ExternalFrame);
            }
        })));
        let insp_proxy = proxy.clone();
        self.attach_inspector_sink(Arc::new(move |owner_tag, flags| {
            let _ = insp_proxy.send_event(HostWakeEvent::SetInspector { owner_tag, flags });
        }));
        self.attach_window_sink(Arc::new(move |cmd| {
            let _ = proxy.send_event(HostWakeEvent::WindowCommand(cmd));
        }));
    }

    /// Attaches an async frame wake callback invoked when an app calls
    /// `NveHostCallbacks::invoke(SERVICE_WINDOW, METHOD_WINDOW_REQUEST_FRAME)` or when any
    /// asynchronous host-service [`CompletionSink`] record becomes ready.
    pub fn attach_wake_sink(&self, sink: Arc<dyn Fn() + Send + Sync>) {
        let mut fire_now = {
            let mut guard = self.wake_sink.lock().unwrap_or_else(|e| e.into_inner());
            *guard = Some(Arc::clone(&sink));
            self.pending_app_wake.load(Ordering::Acquire)
        };
        if let Some(cs) = self.inner.host_completion_sink() {
            let cb = Arc::clone(&sink);
            cs.set_on_ready(Some(Arc::new(move || {
                cb();
            })));
            if cs.queued_count() > 0 {
                fire_now = true;
            }
        }
        if let Some(link) = &self.native_linking {
            link.set_wake_callback(Some(Arc::clone(&sink)));
        }
        if fire_now {
            sink();
        }
    }

    /// Drains unscoped `Push` and `Channel` broadcasts into a reusable `builder`, returning the
    /// number of encoded records (so multi-window hosts can broadcast them to every open window).
    pub fn drain_broadcasts_into(&self, builder: &mut NveHostEventBatchBuilder) -> usize {
        let Some(cs) = self.inner.host_completion_sink() else {
            return 0;
        };
        if cs.queued_count() == 0 {
            return 0;
        }
        cs.drain_broadcasts_into(builder).unwrap_or(0)
    }

    /// Drains queued async responses owned strictly by `owner_tag` into a reusable `builder`,
    /// returning the number of encoded records.
    pub fn drain_batch_for_owner_into(
        &self,
        owner_tag: u64,
        builder: &mut NveHostEventBatchBuilder,
    ) -> usize {
        let Some(cs) = self.inner.host_completion_sink() else {
            return 0;
        };
        if cs.queued_count() == 0 {
            return 0;
        }
        cs.drain_batch_for_owner_into(owner_tag, builder)
            .unwrap_or(0)
    }

    /// Marks an asynchronous frame wake pending and invokes the attached wake sink once per
    /// coalesced burst until [`Self::take_pending_app_wake`] consumes it.
    pub fn request_frame_wake(&self) {
        if !self.pending_app_wake.swap(true, Ordering::AcqRel) {
            let sink = self
                .wake_sink
                .lock()
                .unwrap_or_else(|e| e.into_inner())
                .clone();
            if let Some(cb) = sink {
                cb();
            }
        }
    }

    /// Consumes and returns whether an async app frame wake was requested via `SERVICE_WINDOW`.
    pub fn take_pending_app_wake(&self) -> bool {
        self.pending_app_wake.swap(false, Ordering::AcqRel)
    }

    /// Attaches a custom window command sink and flushes any previously queued commands in FIFO order.
    pub fn attach_window_sink(&self, sink: WindowCommandSink) {
        let pending: Vec<WindowCommand> = {
            let mut sink_guard = self
                .window_backend
                .window_sink
                .lock()
                .unwrap_or_else(|e| e.into_inner());
            *sink_guard = Some(Arc::clone(&sink));
            let mut q = self
                .window_backend
                .queued_commands
                .lock()
                .unwrap_or_else(|e| e.into_inner());
            q.drain(..).collect()
        };
        for cmd in pending {
            sink(cmd);
        }
    }

    /// Submits a single typed [`WindowCommand`] directly with zero serialization.
    #[cfg(test)]
    pub fn submit_window_command(&self, cmd: WindowCommand) {
        let _ = self.window_backend.submit_iter(std::iter::once(cmd));
    }

    /// Submits a batch of typed [`WindowCommand`]s directly with zero serialization.
    #[cfg(test)]
    pub fn submit_window_commands(&self, commands: &[WindowCommand]) -> usize {
        self.window_backend.submit_commands(commands)
    }

    /// Drains all buffered window commands (used by headless hosts and unit tests).
    #[cfg(test)]
    pub fn drain_queued_window_commands(&self) -> Vec<WindowCommand> {
        self.window_backend
            .queued_commands
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .drain(..)
            .collect()
    }

    /// Returns `true` if an app queued `WindowCommand::RespondCloseRequest` for `surface_id`.
    pub fn has_pending_close_response(&self, surface_id: SurfaceId) -> bool {
        self.window_backend
            .pending_close_responses
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .contains(&surface_id)
    }

    /// Clears and returns whether `surface_id` had a pending `RespondCloseRequest` queued.
    pub fn take_pending_close_response(&self, surface_id: SurfaceId) -> bool {
        self.window_backend
            .pending_close_responses
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .remove(&surface_id)
    }

    #[cfg(test)]
    pub fn typed_events(&self) -> &Arc<TypedEventBus> {
        &self.typed_events
    }

    pub fn current_theme(&self) -> ThemeSnapshot {
        *self
            .cached_env
            .theme
            .lock()
            .unwrap_or_else(|e| e.into_inner())
    }

    #[cfg(test)]
    pub fn current_locale(&self) -> LocaleSnapshot {
        self.cached_env
            .locale
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .clone()
    }

    /// Builds an initial typed [`SkiaHostEvent::SystemEnv`] carrying the current theme & locale.
    #[cfg(test)]
    pub fn initial_env_event(&self) -> SkiaHostEvent {
        SkiaHostEvent::SystemEnv {
            theme: self.current_theme(),
            locale: self.current_locale(),
        }
    }

    /// Returns the composed [`ThemeSnapshot`] for `surface_id` using shared global OS theme fields
    /// and that surface's own `scale_factor_x100` (falling back to `fallback_scale` if unregistered).
    pub fn theme_for_surface(&self, surface_id: SurfaceId, fallback_scale: f32) -> ThemeSnapshot {
        let mut snap = *self
            .cached_env
            .theme
            .lock()
            .unwrap_or_else(|e| e.into_inner());
        let scale_x100 = self
            .cached_env
            .surface_scales
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .get(&surface_id)
            .copied()
            .unwrap_or_else(|| scale_to_x100(fallback_scale));
        snap.scale_factor_x100 = scale_x100;
        snap
    }

    /// Records the initial `scale_factor` for `surface_id` without mutating global or sibling
    /// window scale state, returning its composed [`ThemeSnapshot`].
    pub fn register_surface_scale(
        &self,
        surface_id: SurfaceId,
        scale_factor: f32,
    ) -> ThemeSnapshot {
        let scale_x100 = scale_to_x100(scale_factor);
        self.cached_env
            .surface_scales
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .insert(surface_id, scale_x100);
        self.theme_for_surface(surface_id, scale_factor)
    }

    /// Removes per-window scale state when `surface_id` closes.
    pub fn remove_surface_scale(&self, surface_id: SurfaceId) {
        self.cached_env
            .surface_scales
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .remove(&surface_id);
    }

    /// Publishes a surface-scoped retained `theme_changed` event into `DirectEventHub::global()`
    /// addressed strictly to `surface_id` / `token` (never clobbering sibling windows).
    pub fn publish_theme_for_surface(
        &self,
        surface_id: SurfaceId,
        token: SurfaceToken,
        fallback_scale: f32,
    ) -> ThemeSnapshot {
        let snap = self.theme_for_surface(surface_id, fallback_scale);
        let _ = emit_system_env_theme_changed(
            nve_runtime_direct_event_sink(),
            resolve_surface_token(surface_id, token),
            RawThemeSnapshot::from(snap),
        );
        snap
    }

    /// Publishes the shared global theme snapshot with `SurfaceToken::NULL` (used when no
    /// per-window surfaces are open yet).
    pub fn publish_global_theme_direct(&self, updated: ThemeSnapshot) {
        let _ = emit_system_env_theme_changed(
            nve_runtime_direct_event_sink(),
            SurfaceToken::NULL,
            RawThemeSnapshot::from(updated),
        );
    }

    /// Updates ONLY shared OS theme fields (`color_scheme`, accessibility, `font_scale_x1000`)
    /// from a live `winit` `ThemeChanged` event without mutating any window's `scale_factor_x100`.
    /// Returns `(updated_global_theme, changed)`.
    pub fn update_global_theme_from_winit(&self, theme: WinitTheme) -> (ThemeSnapshot, bool) {
        let live = self
            .cached_env
            .live_source
            .as_ref()
            .and_then(|s| s.get_theme().ok());
        let next_scheme = Some(winit_theme_to_color_scheme(theme));
        let (updated, changed) = {
            let mut g = self
                .cached_env
                .theme
                .lock()
                .unwrap_or_else(|e| e.into_inner());
            let prev = *g;
            if let Some(os) = live {
                g.contrast = os.contrast;
                g.reduced_motion = os.reduced_motion;
                g.reduced_transparency = os.reduced_transparency;
                g.accent_rgba = os.accent_rgba;
                g.font_scale_x1000 = os.font_scale_x1000;
            }
            g.color_scheme = next_scheme;
            (*g, *g != prev)
        };
        SystemEnvBridge::publish_theme_snapshot(&self.typed_events, updated);
        (updated, changed)
    }

    /// Re-queries live OS accessibility & font-scale state on window focus-regain without
    /// mutating per-window `scale_factor_x100`. Returns `Some(global_theme)` only when a shared
    /// field actually changed so focus switches remain zero-repaint in the common case.
    pub fn refresh_os_theme_on_focus(&self) -> Option<ThemeSnapshot> {
        let os = self.cached_env.live_source.as_ref()?.get_theme().ok()?;
        let updated = {
            let mut g = self
                .cached_env
                .theme
                .lock()
                .unwrap_or_else(|e| e.into_inner());
            if g.font_scale_x1000 == os.font_scale_x1000
                && g.contrast == os.contrast
                && g.reduced_motion == os.reduced_motion
                && g.reduced_transparency == os.reduced_transparency
                && g.accent_rgba == os.accent_rgba
            {
                return None;
            }
            g.font_scale_x1000 = os.font_scale_x1000;
            g.contrast = os.contrast;
            g.reduced_motion = os.reduced_motion;
            g.reduced_transparency = os.reduced_transparency;
            g.accent_rgba = os.accent_rgba;
            *g
        };
        SystemEnvBridge::publish_theme_snapshot(&self.typed_events, updated);
        Some(updated)
    }

    /// Updates ONLY `surface_id`'s `scale_factor_x100` if it changed, emitting a retained
    /// surface-scoped `theme_changed` event via `token` without touching global or sibling scales.
    pub fn update_scale_factor_for_surface(
        &self,
        surface_id: SurfaceId,
        token: SurfaceToken,
        scale_factor: f32,
    ) -> Option<ThemeSnapshot> {
        let next_x100 = scale_to_x100(scale_factor);
        {
            let mut scales = self
                .cached_env
                .surface_scales
                .lock()
                .unwrap_or_else(|e| e.into_inner());
            if scales.get(&surface_id).copied() == Some(next_x100) {
                return None;
            }
            scales.insert(surface_id, next_x100);
        }
        Some(self.publish_theme_for_surface(surface_id, token, scale_factor))
    }

    /// Replaces the cached locale snapshot and publishes a retained [`LocaleSnapshot`] onto
    /// [`TypedEventBus`] and `DirectEventHub::global()`.
    #[cfg(test)]
    pub fn update_locale(&self, locale: LocaleSnapshot) -> LocaleSnapshot {
        {
            let mut guard = self
                .cached_env
                .locale
                .lock()
                .unwrap_or_else(|e| e.into_inner());
            *guard = locale.clone();
        }
        SystemEnvBridge::publish_locale_snapshot(&self.typed_events, locale.clone());
        let _ = emit_system_env_locale_changed(
            nve_runtime_direct_event_sink(),
            SurfaceToken::NULL,
            locale.clone(),
        );
        locale
    }

    /// Attaches a sink invoked whenever an app calls `SERVICE_WINDOW::METHOD_WINDOW_SET_INSPECTOR`.
    pub fn attach_inspector_sink(&self, sink: InspectorSink) {
        *self.inspector_sink.lock().unwrap_or_else(|e| e.into_inner()) = Some(Arc::clone(&sink));
        let pending = self.pending_inspector.lock().unwrap_or_else(|e| e.into_inner()).take();
        if let Some((owner_tag, bits)) = pending {
            sink(owner_tag, bits);
        }
    }

    /// Consumes a queued `(owner_tag, flags)` `METHOD_WINDOW_SET_INSPECTOR` request (tests).
    #[cfg(test)]
    pub fn take_pending_inspector(&self) -> Option<(u64, Option<u8>)> {
        self.pending_inspector.lock().unwrap_or_else(|e| e.into_inner()).take()
    }

    /// Discards in-flight asynchronous requests and queued responses belonging ONLY to `owner_tag`
    /// without queuing `Cancelled` records or touching sibling windows.
    pub fn discard_pending_for_owner(&self, owner_tag: u64) -> usize {
        self.inner.discard_pending_for_owner(owner_tag)
    }
}

