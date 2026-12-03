//! Live `winit` multi-window desktop host with per-window GPU/softbuffer presenters,
//! independent [`DesktopSession`]s, strict `WindowId` event routing, `WindowManager` close veto &
//! cascading child cleanup, IME positioning, hot reload, and Frame-0 snapshot persistence.

use std::collections::{BTreeMap, HashMap};
use std::path::PathBuf;
use std::sync::{Arc, Mutex};

use nve_abi::{NveHostEventBatchBuilder, SurfaceId};
use nve_app_scene::{AppPresence, SurfaceOpenSpec};
use nve_engine::{Frame0Meta, NveAppModule, Viewport};
use nve_interop::{SurfacePresentation, WindowDescriptor, WindowFlags};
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
use super::multi_window::{
    CloseVetoHandler, HostWakeEvent, SecondaryAppFactory, SurfaceWindow, WindowPresenter,
    apply_window_state, build_window_attributes, create_presenter,
};
use crate::window::app::hot_reload_client::HotReloadClient;
use crate::window::scroll::input::CoalescedWheel;
use crate::window::session::{DesktopSession, OffscreenMode, prewarm_frame0_into_replica};
use crate::window::surface::macos_observers::MacOsSystemObservers;
use crate::window::surface::recovery::PresenterRecoveryState;
use crate::window::surface::vsync::WindowVsyncPacer;
use crate::window::{DesktopApp, DesktopHostError, DesktopPreviewOptions, HotAppSlot};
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
    pub(crate) headless_surfaces: BTreeMap<SurfaceId, DesktopSession<A>>,
    pub(crate) flyout_specs: HashMap<SurfaceId, SurfaceOpenSpec>,
    pub(crate) shared_module: Option<Arc<Mutex<NveAppModule>>>,
    pub(crate) surface_to_window: BTreeMap<SurfaceId, WindowId>,
    pub(crate) host_services: Arc<SkiaHostServices>,
    pub(crate) host_batch_builder: NveHostEventBatchBuilder,
    exit_on_primary_close: bool,
    pub(crate) close_veto_handler: Option<CloseVetoHandler>,
    pub(crate) secondary_app_factory: Option<SecondaryAppFactory<A>>,
    pub(crate) hot_reload: Option<HotReloadClient>,
    pub(crate) pending_reload_acks: nve_wire::PendingReloadAckTracker<WindowId>,
    pub(crate) macos_observers: Option<MacOsSystemObservers>,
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
        let module = Arc::new(Mutex::new(NveAppModule::load_generation(
            &dylib_path,
            "nve-hotswap",
            1,
        )?));
        let initial_key = if options.presence != AppPresence::Standard {
            "controller"
        } else {
            "main"
        };
        let mut app = {
            let guard = module.lock().unwrap_or_else(|e| e.into_inner());
            HotAppSlot::from_module(&guard, options.surface_id, initial_key, &[])?
        };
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
        session.register_camera_preview_hub(host_services.camera_frame_hub());
        let _ = session.notify_viewport_resize();
        if options.inspector {
            session.set_inspector_flags(nve_inspector_skia::InspectorFlags::ALL);
        }
        session.ingest_frame()?;

        let factory_mod = Arc::clone(&module);
        let factory_host = Arc::clone(&host_services);
        let factory: SecondaryAppFactory<HotAppSlot> = Box::new(move |surface_id, key, props| {
            let mut app = {
                let guard = factory_mod.lock().unwrap_or_else(|e| e.into_inner());
                HotAppSlot::from_module(&guard, surface_id, key, props)?
            };
            let _ = app.bind_host_services(Some(Arc::clone(&factory_host)));
            Ok(app)
        });

        let mut host =
            Self::from_primary_session_with_host_services(options, session, host_services);
        host.shared_module = Some(module);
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
        session.register_camera_preview_hub(host_services.camera_frame_hub());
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
            headless_surfaces: BTreeMap::new(),
            flyout_specs: HashMap::new(),
            shared_module: None,
            surface_to_window: BTreeMap::new(),
            host_services,
            host_batch_builder: NveHostEventBatchBuilder::with_capacity(4096),
            exit_on_primary_close: true,
            close_veto_handler: None,
            secondary_app_factory: None,
            hot_reload: None,
            pending_reload_acks: nve_wire::PendingReloadAckTracker::default(),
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
        let mut builder = EventLoop::<HostWakeEvent>::with_user_event();
        #[cfg(target_os = "macos")]
        if self.options.presence != AppPresence::Standard
            || self.host_services.app_scene().requested_presence() != AppPresence::Standard
        {
            use winit::platform::macos::{ActivationPolicy, EventLoopBuilderExtMacOS};
            builder.with_activation_policy(ActivationPolicy::Accessory);
        }
        let event_loop = builder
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
        let window = match event_loop.create_window(build_window_attributes(&desc)) {
            Ok(w) => Arc::new(w),
            Err(err) => {
                let _ = self.host_services.app_scene().on_os_surface_closed(surface_id);
                return Err(DesktopHostError::Window(err.to_string()));
            }
        };
        let proxy = match self.proxy.clone() {
            Some(p) => p,
            None => {
                let _ = self.host_services.app_scene().on_os_surface_closed(surface_id);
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
                    let _ = self.host_services.app_scene().on_os_surface_closed(surface_id);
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
            hibernated: false,
            scale_reconcile: crate::window::surface::physical_size::ScaleReconcile::Idle,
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
            transient_flyout: false,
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
        Ok(window_id)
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
            self.flyout_specs.remove(&sid);
            self.host_services.remove_surface_scale(sid);
            self.complete_reload_ack_for_window(wid);
        }
        for &sid in closed {
            self.headless_surfaces.remove(&sid);
            self.flyout_specs.remove(&sid);
        }
        if primary_closed {
            self.primary_window_id = None;
            self.primary_surface = None;
        }
        let app_scene = self.host_services.app_scene();
        let should_exit = app_scene.quit_requested()
            || (app_scene.should_exit_on_last_window_closed()
                && (self.windows.is_empty() || (primary_closed && self.exit_on_primary_close)));
        if should_exit {
            self.save_frame0_if_configured();
            self.hot_reload.take();
            self.macos_observers.take();
            for &sid in self.surface_to_window.keys() {
                self.host_services.remove_surface_scale(sid);
            }
            self.windows.clear();
            self.headless_surfaces.clear();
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
        self.flush_all_pending_reload_acks();
        self.handle_suspended();
    }

    fn resumed(&mut self, event_loop: &ActiveEventLoop) {
        if !self.windows.is_empty() {
            self.handle_resumed_vacant();
            return;
        }
        if !self.headless_surfaces.is_empty() {
            return;
        }
        let Some(session) = self.primary_session.take() else { return; };
        if self.options.presence != AppPresence::Standard {
            let _ = self.host_services.app_scene().register_initial_surface(
                self.options.surface_id,
                "controller",
                SurfacePresentation::Headless,
                self.options.presence,
            );
            self.headless_surfaces.insert(self.options.surface_id, session);
            self.process_pending_hot_patches();
            self.process_app_wakes();
            return;
        }
        let mut flags = WindowFlags::standard();
        if self.exit_on_primary_close { flags.set(WindowFlags::EXIT_ON_CLOSE, true); }
        let desc = WindowDescriptor::new(self.options.title.clone(), self.options.width, self.options.height)
            .with_flags(flags);
        let pres = SurfacePresentation::PrimaryWindow(desc);
        let _ = self.host_services.app_scene().register_initial_surface(
            self.options.surface_id,
            "main",
            pres.clone(),
            AppPresence::Standard,
        );
        if let Err(err) = self.spawn_os_window(event_loop, self.options.surface_id, pres, session) {
            eprintln!("[nve-skia-shell] failed to create primary window: {err}");
            event_loop.exit();
            return;
        }
        self.process_pending_hot_patches();
        self.process_app_wakes();
    }

    fn user_event(&mut self, event_loop: &ActiveEventLoop, event: HostWakeEvent) {
        match event {
            HostWakeEvent::HotReload => self.process_pending_hot_patches(),
            HostWakeEvent::RemoteFrame => self.process_pending_remote_frames(),
            HostWakeEvent::AppWake => self.process_app_wakes(),
            HostWakeEvent::AppScene(cmd) => self.apply_app_scene_command(event_loop, *cmd),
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
