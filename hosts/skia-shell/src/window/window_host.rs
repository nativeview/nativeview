//! Live `winit` multi-window desktop host with per-window GPU/softbuffer presenters,
//! independent [`DesktopSession`]s, strict `WindowId` event routing, `WindowManager` close veto &
//! cascading child cleanup, IME positioning, hot reload, and Frame-0 snapshot persistence.

use std::collections::{BTreeMap, HashMap};
use std::path::PathBuf;
use std::sync::Arc;

use nve_abi::{NveHostEventBatchBuilder, SurfaceId};
use nve_engine::{Frame0Meta, Viewport};
use nve_interop::{SurfacePresentation, WindowDescriptor, WindowFlags, WindowManager};
use nve_runtime::PairReplicaClient;
use nve_wire::PairConnectConfig;
use winit::application::ApplicationHandler;
use winit::event::WindowEvent;
use winit::event_loop::{ActiveEventLoop, EventLoop, EventLoopProxy};
use winit::keyboard::ModifiersState;
use nve_clipboard::{FallbackClipboard, NativeClipboard, NativeDisplayHandle};
use nve_linking::NativeLinking;
use winit::raw_window_handle::{HasDisplayHandle, RawDisplayHandle};
use winit::window::WindowId;
use super::hot_reload_client::HotReloadClient;
use super::macos_observers::MacOsSystemObservers;
use super::multi_window::{
    CloseVetoHandler, HostWakeEvent, SecondaryAppFactory, SurfaceWindow, WindowPresenter,
    apply_window_state, build_window_attributes, create_presenter,
};
use super::recovery::PresenterRecoveryState;
use super::scroll_input::CoalescedWheel;
use super::session::{DesktopSession, OffscreenMode, prewarm_frame0_into_replica};
use super::vsync::WindowVsyncPacer;
use super::{DesktopApp, DesktopHostError, DesktopPreviewOptions, HotAppSlot};
use crate::host_services::{SkiaHostEvent, SkiaHostServices};

/// Live multi-window `winit` desktop host supporting direct hardware GPU swapchains (`skia-metal`,
/// `skia-vulkan`, `skia-d3d`) with `softbuffer` fallback, optional Frame-0 `frame0.nve2` pre-warm,
/// `WindowManager` lifecycle/modal/veto rules, `NVE_IFACE_HOST = 5` host services, and thin-client
/// `NveWireFrame` pairing.
pub struct DesktopWindowHost<A: DesktopApp = HotAppSlot> {
    pub(crate) options: DesktopPreviewOptions,
    pub(crate) primary_session: Option<DesktopSession<A>>,
    pub(crate) primary_window_id: Option<WindowId>,
    primary_surface: Option<SurfaceId>,
    pub(crate) windows: HashMap<WindowId, SurfaceWindow<A>>,
    pub(crate) surface_to_window: BTreeMap<SurfaceId, WindowId>,
    pub(crate) window_manager: WindowManager,
    pub(crate) host_services: Arc<SkiaHostServices>,
    pub(crate) host_batch_builder: NveHostEventBatchBuilder,
    exit_on_primary_close: bool,
    pub(crate) close_veto_handler: Option<CloseVetoHandler>,
    pub(crate) secondary_app_factory: Option<SecondaryAppFactory<A>>,
    pub(crate) hot_reload: Option<HotReloadClient>,
    macos_observers: Option<MacOsSystemObservers>,
    pub(crate) wheel_scratch: Vec<CoalescedWheel>,
    pub(crate) proxy: Option<EventLoopProxy<HostWakeEvent>>,
}

impl DesktopWindowHost<HotAppSlot> {
    pub fn new(
        dylib_path: PathBuf,
        options: DesktopPreviewOptions,
    ) -> Result<Self, DesktopHostError> {
        let scale = if options.scale_factor.is_finite() && options.scale_factor > 0.0 {
            options.scale_factor
        } else {
            1.0
        };
        let initial_viewport = Viewport {
            width: options.width,
            height: options.height,
            scale_factor: scale,
        };

        let meta = Frame0Meta::default_core();
        let prewarmed = options.frame0_path.as_deref().and_then(|path| {
            prewarm_frame0_into_replica(
                path,
                meta,
                options.surface_id,
                initial_viewport,
                options.clear_color,
                options.layout_engine,
            )
            .ok()
        });

        let host_services = SkiaHostServices::new();
        let mut app = HotAppSlot::load(&dylib_path, options.surface_id)?;
        let _ = app.bind_host_services(Some(Arc::clone(&host_services)));
        let mut session = if let Some((replica, pixel_buffer, _footer)) = prewarmed {
            DesktopSession::from_parts(
                app,
                replica,
                pixel_buffer,
                Vec::new(),
                options.surface_id,
                initial_viewport,
                options.clear_color,
                options.show_hud,
            )
            .with_layout_choice(options.layout_engine)
        } else {
            DesktopSession::new_with_layout(
                app,
                options.surface_id,
                initial_viewport,
                options.clear_color,
                options.show_hud,
                options.layout_engine,
            )?
        };
        let _ = session.notify_viewport_resize();
        if options.inspector {
            session.set_inspector_flags(nve_inspector_skia::InspectorFlags::ALL);
        }
        session.ingest_frame()?;

        let factory_dylib = dylib_path;
        let factory_host = Arc::clone(&host_services);
        let factory: SecondaryAppFactory<HotAppSlot> = Box::new(move |surface_id, _desc| {
            let mut app = HotAppSlot::load(&factory_dylib, surface_id)?;
            let _ = app.bind_host_services(Some(Arc::clone(&factory_host)));
            Ok(app)
        });

        let mut host =
            Self::from_primary_session_with_host_services(options, session, host_services);
        host.secondary_app_factory = Some(factory);
        Ok(host)
    }
}

impl DesktopWindowHost<PairReplicaClient> {
    pub fn new_paired(
        pair_config: PairConnectConfig,
        options: DesktopPreviewOptions,
    ) -> Result<Self, DesktopHostError> {
        let scale = if options.scale_factor.is_finite() && options.scale_factor > 0.0 {
            options.scale_factor
        } else {
            1.0
        };
        let initial_viewport = Viewport {
            width: options.width,
            height: options.height,
            scale_factor: scale,
        };
        // Register all 6 Direct-FFI OS host ops and seed retained theme/locale snapshots BEFORE
        // connecting so Frame 1 calls and initial `DirectEventHub` replay see live capabilities.
        let host_services = SkiaHostServices::new();
        let initial_timeout = pair_config.initial_frame_timeout;
        let app = PairReplicaClient::connect_for_surface(
            pair_config,
            "nve-skia-shell",
            options.surface_id,
        )
        .map_err(|e| DesktopHostError::Pairing(e.to_string()))?;
        let mut session = DesktopSession::new_with_layout(
            app,
            options.surface_id,
            initial_viewport,
            options.clear_color,
            options.show_hud,
            options.layout_engine,
        )?;
        let _ = session
            .app_mut()
            .bind_host_services(Some(Arc::clone(&host_services)));
        let _ = session.notify_viewport_resize();
        session
            .app_mut()
            .wait_for_frame(initial_timeout)
            .map_err(|e| DesktopHostError::Pairing(e.to_string()))?;
        session.set_status_banner(Some(session.app().remote_status_banner()));
        if options.inspector { session.set_inspector_flags(nve_inspector_skia::InspectorFlags::ALL); }
        session.ingest_frame()?;
        Ok(Self::from_primary_session_with_host_services(
            options,
            session,
            host_services,
        ))
    }
}

impl<A: DesktopApp> DesktopWindowHost<A> {
    pub(crate) fn from_primary_session(options: DesktopPreviewOptions, mut session: DesktopSession<A>) -> Self {
        let host_services = SkiaHostServices::new();
        let _ = session.app_mut().bind_host_services(Some(Arc::clone(&host_services)));
        Self::from_primary_session_with_host_services(options, session, host_services)
    }

    pub(crate) fn from_primary_session_with_host_services(
        options: DesktopPreviewOptions,
        mut session: DesktopSession<A>,
        host_services: Arc<SkiaHostServices>,
    ) -> Self {
        if let Some(cb) = host_services.native_clipboard() {
            session.clipboard = Box::new(FallbackClipboard::new(Arc::clone(cb)));
        }
        session.register_camera_preview_hub(host_services.camera_frame_hub());
        Self {
            options,
            primary_session: Some(session),
            primary_window_id: None,
            primary_surface: None,
            windows: HashMap::new(),
            surface_to_window: BTreeMap::new(),
            window_manager: WindowManager::new(),
            host_services,
            host_batch_builder: NveHostEventBatchBuilder::with_capacity(4096),
            exit_on_primary_close: true,
            close_veto_handler: None,
            secondary_app_factory: None,
            hot_reload: None,
            macos_observers: None,
            wheel_scratch: Vec::new(),
            proxy: None,
        }
    }

    #[cfg(test)]
    pub fn session(&self) -> &DesktopSession<A> {
        if let Some(wid) = self.primary_window_id
            && let Some(win) = self.windows.get(&wid)
        {
            return &win.session;
        }
        self.primary_session
            .as_ref()
            .or_else(|| self.windows.values().next().map(|w| &w.session))
            .expect("DesktopWindowHost has no active session")
    }

    pub fn session_mut(&mut self) -> &mut DesktopSession<A> {
        if let Some(wid) = self.primary_window_id
            && self.windows.contains_key(&wid)
        {
            return &mut self
                .windows
                .get_mut(&wid)
                .expect("primary_window_id verified present in self.windows")
                .session;
        }
        if let Some(primary) = self.primary_session.as_mut() {
            return primary;
        }
        &mut self
            .windows
            .values_mut()
            .next()
            .expect("DesktopWindowHost has no active session")
            .session
    }

    pub fn save_frame0_if_configured(&mut self) {
        let Some(frame0_path) = self.options.frame0_path.clone() else {
            return;
        };
        let meta = Frame0Meta::default_core();
        let saved = if let Some(wid) = self.primary_window_id
            && let Some(win) = self.windows.get(&wid)
        {
            Some(win.session.save_frame0(&frame0_path, meta))
        } else {
            self.primary_session
                .as_ref()
                .map(|s| s.save_frame0(&frame0_path, meta))
        };
        if let Some(Err(err)) = saved {
            eprintln!(
                "[nve-skia-shell] Warning: failed to save frame0.nve2 to '{}': {err}",
                frame0_path.display()
            );
        }
    }

    pub fn run(mut self) -> Result<(), DesktopHostError> {
        let event_loop = EventLoop::<HostWakeEvent>::with_user_event()
            .build()
            .map_err(|e| DesktopHostError::EventLoop(e.to_string()))?;
        let _clip_guard = self.host_services.native_clipboard().and_then(|cb| {
            let handle = match event_loop.display_handle().ok()?.as_raw() {
                RawDisplayHandle::Wayland(h) => NativeDisplayHandle::Wayland(h.display.as_ptr()),
                RawDisplayHandle::Xlib(_) | RawDisplayHandle::Xcb(_) => NativeDisplayHandle::X11,
                _ => return None,
            };
            // SAFETY: `_clip_guard` drops before `event_loop`, detaching before display teardown.
            Some(unsafe { NativeClipboard::bind_display_guard(cb, handle) })
        });
        let _linking_guard = self
            .host_services
            .native_linking()
            .map(NativeLinking::install_macos_get_url_guard);
        let proxy = event_loop.create_proxy();
        self.proxy = Some(proxy.clone());
        self.host_services.attach_event_loop_proxy(proxy.clone());

        if let Some(ws_url) = self.options.ws_url.clone() {
            let wake_proxy = proxy.clone();
            self.hot_reload = Some(HotReloadClient::spawn(ws_url, move || {
                let _ = wake_proxy.send_event(HostWakeEvent::HotReload);
            }));
        }

        let obs_proxy = proxy.clone();
        self.macos_observers = Some(MacOsSystemObservers::install(Arc::new(move |ev| {
            let _ = obs_proxy.send_event(ev);
        })));

        let img_proxy = proxy.clone();
        nve_backend_skia::ImageCache::shared().set_wake_sink(Some(Arc::new(move || {
            let _ = img_proxy.send_event(HostWakeEvent::ImageDecoded);
        })));

        if let Some(primary) = self.primary_session.as_mut() {
            let remote_proxy = proxy;
            primary.app_mut().install_wake_callback(Arc::new(move || {
                let _ = remote_proxy.send_event(HostWakeEvent::RemoteFrame);
            }));
        }

        let res = event_loop
            .run_app(&mut self)
            .map_err(|e| DesktopHostError::EventLoop(e.to_string()));
        nve_backend_skia::ImageCache::shared().set_wake_sink(None);
        self.macos_observers.take();
        self.save_frame0_if_configured();
        res
    }

    pub(crate) fn window_id_for_surface(&self, surface_id: SurfaceId) -> Option<WindowId> {
        self.surface_to_window.get(&surface_id).copied()
    }

    pub(crate) fn spawn_os_window(
        &mut self,
        event_loop: &ActiveEventLoop,
        surface_id: SurfaceId,
        presentation: SurfacePresentation,
        mut session: DesktopSession<A>,
    ) -> Result<WindowId, DesktopHostError> {
        if let Some(cb) = self.host_services.native_clipboard() {
            session.clipboard = Box::new(FallbackClipboard::new(Arc::clone(cb)));
        }
        session.register_camera_preview_hub(self.host_services.camera_frame_hub());
        let desc = presentation
            .descriptor()
            .ok_or_else(|| DesktopHostError::Window("cannot spawn Embedded presentation".into()))?
            .clone();
        let is_primary = presentation.is_primary();
        let _opened = self
            .window_manager
            .open_window(surface_id, presentation)
            .map_err(|e| DesktopHostError::Window(e.to_string()))?;

        let window = match event_loop.create_window(build_window_attributes(&desc)) {
            Ok(w) => Arc::new(w),
            Err(err) => {
                let _ = self.window_manager.close_window(surface_id);
                return Err(DesktopHostError::Window(err.to_string()));
            }
        };
        let proxy = match self.proxy.clone() {
            Some(p) => p,
            None => {
                let _ = self.window_manager.close_window(surface_id);
                return Err(DesktopHostError::EventLoop("event loop proxy unavailable".into()));
            }
        };
        let a11y_adapter =
            accesskit_winit::Adapter::with_event_loop_proxy(event_loop, &window, proxy.clone());
        window.set_visible(true);
        let presenter =
            match create_presenter(&window, self.options.preferred_backend, self.options.vsync) {
                Ok(p) => p,
                Err(err) => {
                    let _ = self.window_manager.close_window(surface_id);
                    return Err(err);
                }
            };
        session.set_offscreen_mode(if matches!(presenter, WindowPresenter::Hardware(_)) {
            OffscreenMode::HardwareWindow
        } else {
            OffscreenMode::CpuOnly
        });

        let size = window.inner_size();
        let scale = window.scale_factor() as f32;
        if let Err(err) = session.resize(size.width.max(1), size.height.max(1), scale) {
            eprintln!(
                "[nve-skia-shell] initial resize/render failed for surface {surface_id}: {err}"
            );
        }
        apply_window_state(&window, desc.state);

        let global_changed = window
            .theme()
            .is_some_and(|t| self.host_services.update_global_theme_from_winit(t).1);
        if global_changed && !self.windows.is_empty() {
            self.dispatch_per_window_theme();
        }
        let _ = self.host_services.register_surface_scale(surface_id, scale);
        let window_id = window.id();
        let vsync_pacer = WindowVsyncPacer::new(&window, window_id, proxy);
        let store_gen = session.store_generation();
        let mut sw = SurfaceWindow {
            presenter,
            a11y_adapter,
            vsync_pacer,
            window: window.clone(),
            session,
            recovery: PresenterRecoveryState::new(
                self.options.preferred_backend,
                self.options.vsync,
            ),
            occluded: false,
            scale_reconcile: super::physical_size::ScaleReconcile::Idle,
            surface_id,
            base_title: desc.title,
            modifiers: ModifiersState::empty(),
            ime_allowed: false,
            last_ime_cursor_rect: None,
            last_cursor: nve_backend_skia::CursorKind::Auto,
            last_telemetry: None,
            a11y_bridge: nve_accessibility::AccessKitTreeBridge::new(),
            a11y_synced_store_gen: store_gen,
            redraw_pending: false,
            animating: false,
            last_frame_time: None,
            pending_input: Default::default(),
        };
        let initial_theme = self.host_services.publish_theme_for_surface(
            surface_id,
            sw.session.direct_surface_token(),
            scale,
        );
        if sw
            .session
            .dispatch_host_event(&SkiaHostEvent::ThemeChanged(initial_theme))
        {
            let _ = sw.session.render_and_rasterize();
        }
        sw.sync_title();
        sw.sync_ime_state();
        sw.request_redraw();
        self.surface_to_window.insert(surface_id, window_id);
        self.windows.insert(window_id, sw);
        if is_primary || self.primary_window_id.is_none() {
            self.primary_window_id = Some(window_id);
            self.primary_surface = Some(surface_id);
        }
        let _ = self.flush_window_lifecycle_events();
        Ok(window_id)
    }

    /// Composes and dispatches a per-window `ThemeChanged` snapshot for every open window using
    /// shared global OS theme state paired with each window's own `scale_factor_x100` and
    /// `SurfaceToken` so multi-monitor windows never clobber sibling scales.
    pub(crate) fn dispatch_per_window_theme(&mut self) -> bool {
        if self.windows.is_empty() {
            let global = self.host_services.current_theme();
            self.host_services.publish_global_theme_direct(global);
            if let Some(primary) = self.primary_session.as_mut()
                && primary.dispatch_host_event(&SkiaHostEvent::ThemeChanged(global))
            {
                let _ = primary.render_and_rasterize();
                return true;
            }
            return false;
        }
        let mut any_handled = false;
        for sw in self.windows.values_mut() {
            let scale = sw.session.viewport().scale_factor;
            let snap = self.host_services.publish_theme_for_surface(
                sw.surface_id,
                sw.session.direct_surface_token(),
                scale,
            );
            if sw.session.dispatch_host_event(&SkiaHostEvent::ThemeChanged(snap)) {
                any_handled = true;
                if let Err(err) = sw.session.render_and_rasterize() {
                    eprintln!("[nve-skia-shell] per-window theme render error: {err}");
                }
                sw.sync_ime_state();
                sw.sync_a11y_state(false);
                sw.request_redraw();
            }
        }
        any_handled
    }

    pub(crate) fn broadcast_host_event(&mut self, event: &SkiaHostEvent) -> bool {
        let mut any_handled = false;
        for sw in self.windows.values_mut() {
            if sw.session.dispatch_host_event(event) {
                any_handled = true;
                if let Err(err) = sw.session.render_and_rasterize() {
                    eprintln!("[nve-skia-shell] host event render error: {err}");
                }
                sw.sync_ime_state();
                sw.sync_a11y_state(false);
                sw.request_redraw();
            }
        }
        if let Some(primary) = self.primary_session.as_mut()
            && primary.dispatch_host_event(event)
        {
            any_handled = true;
            let _ = primary.render_and_rasterize();
        }
        any_handled
    }

    pub(crate) fn flush_window_lifecycle_events(&mut self) -> bool {
        let events = self.window_manager.drain_events();
        if events.is_empty() {
            return false;
        }
        self.broadcast_host_event(&SkiaHostEvent::WindowLifecycle(events))
    }

    pub(crate) fn finalize_closed_surfaces(
        &mut self,
        event_loop: &ActiveEventLoop,
        closed: &[SurfaceId],
    ) {
        if closed.is_empty() {
            return;
        }
        let primary_closed = self.primary_surface.is_some_and(|p| closed.contains(&p));
        if primary_closed {
            self.save_frame0_if_configured();
        }
        let wids: Vec<(WindowId, SurfaceId)> = self
            .windows
            .iter()
            .filter(|(_, w)| closed.contains(&w.surface_id))
            .map(|(&wid, w)| (wid, w.surface_id))
            .collect();
        for (wid, sid) in wids {
            self.windows.remove(&wid);
            self.surface_to_window.remove(&sid);
            self.host_services.remove_surface_scale(sid);
        }
        if primary_closed {
            self.primary_window_id = None;
            self.primary_surface = None;
        }
        if self.windows.is_empty() || (primary_closed && self.exit_on_primary_close) {
            self.save_frame0_if_configured();
            self.hot_reload.take();
            self.macos_observers.take();
            for &sid in self.surface_to_window.keys() {
                self.host_services.remove_surface_scale(sid);
            }
            self.windows.clear();
            self.surface_to_window.clear();
            event_loop.exit();
        }
    }
}

impl<A: DesktopApp> Drop for DesktopWindowHost<A> {
    fn drop(&mut self) {
        self.host_services.camera_frame_hub().bind_waker(None);
        nve_backend_skia::ImageCache::shared().set_wake_sink(None);
        self.macos_observers.take();
        self.save_frame0_if_configured();
    }
}

impl<A: DesktopApp> ApplicationHandler<HostWakeEvent> for DesktopWindowHost<A> {
    fn suspended(&mut self, _event_loop: &ActiveEventLoop) {
        self.handle_suspended();
    }

    fn resumed(&mut self, event_loop: &ActiveEventLoop) {
        if !self.windows.is_empty() {
            self.handle_resumed_vacant();
            return;
        }
        let Some(session) = self.primary_session.take() else { return; };
        let mut flags = WindowFlags::standard();
        if self.exit_on_primary_close { flags.set(WindowFlags::EXIT_ON_CLOSE, true); }
        let desc = WindowDescriptor::new(self.options.title.clone(), self.options.width, self.options.height)
            .with_flags(flags);
        if let Err(err) = self.spawn_os_window(event_loop, self.options.surface_id, SurfacePresentation::PrimaryWindow(desc), session) {
            eprintln!("[nve-skia-shell] failed to create primary window: {err}");
            event_loop.exit();
            return;
        }
        self.process_app_wakes();
    }

    fn user_event(&mut self, event_loop: &ActiveEventLoop, event: HostWakeEvent) {
        match event {
            HostWakeEvent::HotReload => self.process_pending_hot_patches(),
            HostWakeEvent::RemoteFrame => self.process_pending_remote_frames(),
            HostWakeEvent::AppWake => self.process_app_wakes(),
            HostWakeEvent::WindowCommand(cmd) => self.apply_window_command(event_loop, cmd),
            HostWakeEvent::SetInspector { owner_tag, flags } => self.apply_inspector_event(owner_tag, flags),
            HostWakeEvent::AccessKit(ak_ev) => self.handle_accesskit_event(ak_ev),
            HostWakeEvent::SystemWake => self.handle_system_wake(),
            HostWakeEvent::MemoryPressure(level) => self.handle_memory_pressure(level),
            HostWakeEvent::ImageDecoded => self.handle_image_decoded(),
            HostWakeEvent::ExternalFrame => self.handle_external_frame(),
            HostWakeEvent::VsyncTick(window_id) => self.handle_vsync_tick(window_id),
        }
    }

    fn window_event(&mut self, event_loop: &ActiveEventLoop, window_id: WindowId, event: WindowEvent) {
        self.dispatch_window_event(event_loop, window_id, event);
    }

    fn about_to_wait(&mut self, event_loop: &ActiveEventLoop) {
        self.flush_all_pending_input();
        self.flush_pending_os_file_events();
        let recovery_deadline = self.drive_recovery_retries();
        self.drive_frame_pacing(event_loop, recovery_deadline);
    }
}
