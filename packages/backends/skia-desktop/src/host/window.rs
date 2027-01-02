//! Live `winit` multi-window desktop host with per-window GPU/softbuffer presenters,
//! independent [`DesktopSession`]s, strict `WindowId` event routing, close veto & cascading child
//! cleanup, IME positioning, hot reload, and Frame-0 snapshot persistence.

use std::collections::{BTreeMap, HashMap};
use std::path::PathBuf;
use std::sync::{Arc, Mutex};

use nativeview_abi::{NvHostEventBatchBuilder, NvPointerSample, SurfaceId};
use nativeview_engine::{Frame0Cache, NvAppModule, TickDemand, Viewport};
use nativeview_interop::{AppPresence, SurfacePresentation, WindowDescriptor, WindowFlags};
use nv_runtime::PairReplicaClient;
use nativeview_wire::PairConnectConfig;
use winit::application::ApplicationHandler;
use winit::event::WindowEvent;
use winit::event_loop::{ActiveEventLoop, EventLoop, EventLoopProxy};
use winit::keyboard::ModifiersState;
use winit::window::WindowId;

use crate::host_bridge::{DesktopHostBridge, MinimalDesktopHostBridge, SurfaceOpenRequest};
use crate::hot_reload_client::HotReloadClient;
use crate::macos_fast_launch::MacosFastLaunch;
use crate::macos_observers::MacOsSystemObservers;
use crate::multi_window::{
    apply_window_state, build_window_attributes, create_presenter, CloseVetoHandler,
    HostWakeEvent, SecondaryAppFactory, SurfaceWindow, WindowPresenter,
};
use crate::recovery::PresenterRecoveryState;
use crate::scroll_input::CoalescedWheel;
use crate::session::{prewarm_frame0_into_replica, DesktopSession, OffscreenMode};
use crate::vsync::{VsyncPacerFactory, WindowVsyncPacer};
use crate::{DesktopApp, DesktopHostError, DesktopPreviewOptions, HotAppSlot};

/// Live multi-window `winit` desktop host supporting direct hardware GPU swapchains (`skia-metal`,
/// `skia-vulkan`, `skia-d3d`) with `softbuffer` fallback, optional Frame-0 `frame0.nv02` pre-warm,
/// `WindowManager` lifecycle/modal/veto rules, `NV_IFACE_HOST = 5` host services, and thin-client
/// `NvWireFrame` pairing.
pub struct DesktopWindowHost<A: DesktopApp = HotAppSlot> {
    pub(crate) options: DesktopPreviewOptions,
    pub(crate) primary_session: Option<DesktopSession<A>>,
    pub(crate) primary_window_id: Option<WindowId>,
    pub(crate) primary_surface: Option<SurfaceId>,
    pub(crate) windows: HashMap<WindowId, SurfaceWindow<A>>,
    pub(crate) headless_surfaces: BTreeMap<SurfaceId, DesktopSession<A>>,
    pub(crate) flyout_specs: HashMap<SurfaceId, SurfaceOpenRequest>,
    pub(crate) shared_module: Option<Arc<Mutex<NvAppModule>>>,
    pub(crate) surface_to_window: BTreeMap<SurfaceId, WindowId>,
    pub(crate) host_services: Arc<dyn DesktopHostBridge>,
    pub(crate) host_batch_builder: NvHostEventBatchBuilder,
    exit_on_primary_close: bool,
    pub(crate) close_veto_handler: Option<CloseVetoHandler>,
    pub(crate) secondary_app_factory: Option<SecondaryAppFactory<A>>,
    pub(crate) hot_reload: Option<HotReloadClient>,
    pub(crate) pending_reload_acks: nativeview_wire::PendingReloadAckTracker<WindowId>,
    pub(crate) macos_fast_launch: Option<MacosFastLaunch>,
    pub(crate) macos_observers: Option<MacOsSystemObservers>,
    pub(crate) wheel_scratch: Vec<CoalescedWheel>,
    pub(crate) cursor_coalesced_scratch: Vec<NvPointerSample>,
    pub(crate) proxy: Option<EventLoopProxy<HostWakeEvent>>,
    pub(crate) plugin_wake_sink: Option<Arc<dyn Fn() + Send + Sync>>,
    pub(crate) vsync_pacer_factory: Option<VsyncPacerFactory>,
}

impl DesktopWindowHost<HotAppSlot> {
    /// Loads `dylib_path` and creates a desktop host using [`MinimalDesktopHostBridge`].
    pub fn new(dylib_path: PathBuf, options: DesktopPreviewOptions) -> Result<Self, DesktopHostError> {
        Self::new_with_bridge(dylib_path, options, MinimalDesktopHostBridge::new())
    }

    /// Loads `dylib_path`, optionally pre-warms Frame 0, and binds `host_services`.
    pub fn new_with_bridge(
        dylib_path: PathBuf,
        options: DesktopPreviewOptions,
        host_services: Arc<dyn DesktopHostBridge>,
    ) -> Result<Self, DesktopHostError> {
        let scale = if options.scale_factor.is_finite() && options.scale_factor > 0.0 { options.scale_factor } else { 1.0 };
        let initial_viewport = Viewport { width: options.width, height: options.height, scale_factor: scale };

        let prewarmed = options.frame0_cache.as_ref().and_then(|cache| {
            prewarm_frame0_into_replica(
                &cache.path, cache.environment.meta(), options.surface_id, initial_viewport, options.clear_color,
                options.layout_engine, Some(host_services.as_ref()),
            ).ok()
        });
        let module = Arc::new(Mutex::new(NvAppModule::load_generation(&dylib_path, "nv-hotswap", 1)?));
        let initial_key = if options.presence != AppPresence::Standard { "controller" } else { "main" };
        let mut app = {
            let guard = module.lock().unwrap_or_else(|e| e.into_inner());
            HotAppSlot::from_module_with_props(&guard, options.surface_id, initial_key, &[], &options.initial_props)?
        };
        let _ = app.bind_host_services(Some(Arc::clone(host_services.core_services())));
        let mut session = if let Some((replica, pixel_buffer, _footer)) = prewarmed {
            let mut s = DesktopSession::from_parts(
                app, replica, pixel_buffer, Vec::new(), options.surface_id, initial_viewport,
                options.clear_color, options.show_hud,
            ).with_layout_choice(options.layout_engine);
            s.attach_configured_host_bridge(Arc::clone(&host_services));
            s
        } else {
            DesktopSession::new_with_bridge(
                app, options.surface_id, initial_viewport, options.clear_color, options.show_hud,
                options.layout_engine, Some(Arc::clone(&host_services)),
            )?
        };
        if options.initial_debug_overlay_flags != 0 {
            session.set_debug_overlay_flags_bits(options.initial_debug_overlay_flags);
        }
        session.ingest_frame()?;

        let factory_mod = Arc::clone(&module);
        let factory_core = Arc::clone(host_services.core_services());
        let factory: SecondaryAppFactory<HotAppSlot> = Box::new(move |surface_id, key, props| {
            let mut app = {
                let guard = factory_mod.lock().unwrap_or_else(|e| e.into_inner());
                HotAppSlot::from_module(&guard, surface_id, key, props)?
            };
            let _ = app.bind_host_services(Some(Arc::clone(&factory_core)));
            Ok(app)
        });

        let mut host = Self::from_primary_session_with_bridge(options, session, host_services);
        host.shared_module = Some(module);
        host.secondary_app_factory = Some(factory);
        Ok(host)
    }
}

impl DesktopWindowHost<PairReplicaClient> {
    /// Connects to a remote `nv pair` host using [`MinimalDesktopHostBridge`].
    pub fn new_paired(
        pair_config: PairConnectConfig,
        options: DesktopPreviewOptions,
    ) -> Result<Self, DesktopHostError> {
        Self::new_paired_with_bridge(pair_config, options, MinimalDesktopHostBridge::new())
    }

    /// Connects to a remote `nv pair` host and binds `host_services`.
    pub fn new_paired_with_bridge(
        pair_config: PairConnectConfig,
        options: DesktopPreviewOptions,
        host_services: Arc<dyn DesktopHostBridge>,
    ) -> Result<Self, DesktopHostError> {
        let scale = if options.scale_factor.is_finite() && options.scale_factor > 0.0 { options.scale_factor } else { 1.0 };
        let initial_viewport = Viewport { width: options.width, height: options.height, scale_factor: scale };
        let initial_timeout = pair_config.initial_frame_timeout;
        let app = PairReplicaClient::connect_for_surface(
            pair_config,
            "nativeview-skia-shell",
            options.surface_id,
        )
        .map_err(|e| DesktopHostError::Pairing(e.to_string()))?;
        let mut session = DesktopSession::new_with_bridge(
            app,
            options.surface_id,
            initial_viewport,
            options.clear_color,
            options.show_hud,
            options.layout_engine,
            Some(Arc::clone(&host_services)),
        )?;
        let _ = session
            .app_mut()
            .bind_host_services(Some(Arc::clone(host_services.core_services())));
        let _ = session.notify_viewport_resize();
        session
            .app_mut()
            .wait_for_frame(initial_timeout)
            .map_err(|e| DesktopHostError::Pairing(e.to_string()))?;
        session.set_status_banner(Some(session.app().remote_status_banner()));
        if options.initial_debug_overlay_flags != 0 {
            session.set_debug_overlay_flags_bits(options.initial_debug_overlay_flags);
        }
        session.ingest_frame()?;
        Ok(Self::from_primary_session_with_bridge(
            options,
            session,
            host_services,
        ))
    }
}

impl<A: DesktopApp> DesktopWindowHost<A> {
    /// Wraps an already-constructed primary [`DesktopSession`] with [`MinimalDesktopHostBridge`].
    pub fn from_primary_session(
        options: DesktopPreviewOptions,
        mut session: DesktopSession<A>,
    ) -> Self {
        let host_services: Arc<dyn DesktopHostBridge> = MinimalDesktopHostBridge::new();
        let _ = session
            .app_mut()
            .bind_host_services(Some(Arc::clone(host_services.core_services())));
        Self::from_primary_session_with_bridge(options, session, host_services)
    }

    /// Registers a non-windowed (headless) surface session managed alongside open OS windows.
    pub fn insert_headless_surface(&mut self, id: SurfaceId, mut session: DesktopSession<A>) {
        if let Some(ref s) = self.plugin_wake_sink {
            session.backend_mut().set_plugin_wake_sink(Some(Arc::clone(s)));
        }
        self.headless_surfaces.insert(id, session);
    }

    /// Returns the number of currently open OS windows managed by this host.
    pub fn window_count(&self) -> usize {
        self.windows.len()
    }

    /// Wraps a primary [`DesktopSession`] with an explicit [`DesktopHostBridge`].
    pub fn from_primary_session_with_bridge(
        options: DesktopPreviewOptions,
        mut session: DesktopSession<A>,
        host_services: Arc<dyn DesktopHostBridge>,
    ) -> Self {
        if session.host_bridge.is_none() {
            session.attach_host_bridge(Arc::clone(&host_services));
        }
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
            host_batch_builder: NvHostEventBatchBuilder::with_capacity(4096),
            exit_on_primary_close: true,
            close_veto_handler: None,
            secondary_app_factory: None,
            hot_reload: None,
            pending_reload_acks: nativeview_wire::PendingReloadAckTracker::default(),
            macos_fast_launch: None,
            macos_observers: None,
            wheel_scratch: Vec::new(),
            cursor_coalesced_scratch: Vec::new(),
            proxy: None,
            plugin_wake_sink: None,
            vsync_pacer_factory: None,
        }
    }

    /// Returns the primary [`DesktopSession`]: the primary window's, else the not-yet-windowed
    /// one, else any window's; errors once every window (and its session) is gone.
    pub fn session(&self) -> Result<&DesktopSession<A>, DesktopHostError> {
        self.primary_window_id
            .and_then(|wid| self.windows.get(&wid))
            .map(|w| &w.session)
            .or(self.primary_session.as_ref())
            .or_else(|| self.windows.values().next().map(|w| &w.session))
            .ok_or_else(no_active_session)
    }

    /// Mutable counterpart of [`Self::session`].
    pub fn session_mut(&mut self) -> Result<&mut DesktopSession<A>, DesktopHostError> {
        match self.primary_window_id.filter(|wid| self.windows.contains_key(wid)) {
            Some(wid) => self.windows.get_mut(&wid).map(|w| &mut w.session),
            None => self.primary_session.as_mut().or_else(|| self.windows.values_mut().next().map(|w| &mut w.session)),
        }
        .ok_or_else(no_active_session)
    }

    /// Returns the injected [`DesktopHostBridge`].
    pub fn host_bridge(&self) -> &Arc<dyn DesktopHostBridge> {
        &self.host_services
    }

    pub(crate) fn attach_fast_launch(&mut self, fl: MacosFastLaunch) { self.macos_fast_launch = Some(fl); }

    /// Persists the primary session's Frame-0 snapshot when `options.frame0_cache` is configured,
    /// keyed by the appearance the window has now. A window that was resized or moved to a display
    /// of another scale keeps the last usable snapshot: the next launch opens the original one.
    pub fn save_frame0_if_configured(&mut self) {
        let Some(Frame0Cache { path: frame0_path, mut environment }) = self.options.frame0_cache.clone() else { return; };
        let scheme = self.options.initial_color_scheme.unwrap_or_else(crate::detect_os_color_scheme);
        environment.color_scheme = Some(scheme);
        let saved = if let Some(wid) = self.primary_window_id && let Some(win) = self.windows.get_mut(&wid) {
            let vp = win.session.viewport();
            if !environment.opens_as(vp) { return; }
            let meta = environment.meta();
            let res = win.session.save_frame0(&frame0_path, meta);
            if res.is_ok() {
                let _ = win.session.with_screenshot_pixels(|buf| {
                    crate::macos_fast_launch::save_frame0_snapshot(&frame0_path, meta, buf, vp, scheme.is_dark(), Some(&win.window));
                    Ok(())
                });
            }
            Some(res)
        } else {
            self.primary_session.as_ref().map(|s| s.save_frame0(&frame0_path, environment.meta()))
        };
        if let Some(Err(err)) = saved {
            eprintln!("[nativeview-backend-skia-desktop] Warning: failed to save frame0.nv02 to '{}': {err}", frame0_path.display());
        }
    }

    /// Builds and runs the live `winit` desktop event loop until exit.
    pub fn run(mut self) -> Result<(), DesktopHostError> {
        if self.macos_fast_launch.is_none() {
            let prewarm = self.primary_session.as_ref().map(|s| s.pixel_buffer());
            self.macos_fast_launch = Some(MacosFastLaunch::take_or_begin(&self.options, prewarm));
        }
        let mut builder = EventLoop::<HostWakeEvent>::with_user_event();
        #[cfg(target_os = "macos")]
        if self.options.presence != AppPresence::Standard
            || self.host_services.requested_presence() != AppPresence::Standard
        {
            use winit::platform::macos::{ActivationPolicy, EventLoopBuilderExtMacOS};
            builder.with_activation_policy(ActivationPolicy::Accessory);
        }
        let event_loop = builder.build().map_err(|e| DesktopHostError::EventLoop(e.to_string()))?;
        if let Some(fl) = self.macos_fast_launch.as_ref() { fl.trace(c"event_loop_built"); }
        let _loop_guard = self.host_services.on_event_loop_created(&event_loop);
        let proxy = event_loop.create_proxy();
        self.proxy = Some(proxy.clone());
        self.host_services.attach_event_loop_proxy(proxy.clone());

        if let Some(ws_url) = self.options.ws_url.clone() {
            let wake_proxy = proxy.clone();
            self.hot_reload = Some(HotReloadClient::spawn(ws_url, "skia", move || {
                let _ = wake_proxy.send_event(HostWakeEvent::HotReload);
            }));
        }

        let obs_proxy = proxy.clone();
        self.macos_observers = Some(MacOsSystemObservers::install(Arc::new(move |ev| {
            let _ = obs_proxy.send_event(ev);
        })));

        let plugin_proxy = proxy.clone();
        let plugin_sink: Arc<dyn Fn() + Send + Sync> = Arc::new(move || { let _ = plugin_proxy.send_event(HostWakeEvent::PluginInvalidated); });
        self.plugin_wake_sink = Some(Arc::clone(&plugin_sink));
        self.set_all_plugin_wake_sinks(Some(plugin_sink));

        if let Some(primary) = self.primary_session.as_mut() {
            let remote_proxy = proxy;
            primary.app_mut().install_wake_callback(Arc::new(move || {
                let _ = remote_proxy.send_event(HostWakeEvent::RemoteFrame);
            }));
        }

        let res = event_loop
            .run_app(&mut self)
            .map_err(|e| DesktopHostError::EventLoop(e.to_string()));
        self.plugin_wake_sink = None;
        self.set_all_plugin_wake_sinks(None);
        self.macos_observers.take();
        self.save_frame0_if_configured();
        res
    }

    pub(crate) fn set_all_plugin_wake_sinks(&mut self, sink: Option<Arc<dyn Fn() + Send + Sync>>) {
        if let Some(p) = self.primary_session.as_mut() { p.backend_mut().set_plugin_wake_sink(sink.clone()); }
        for sw in self.windows.values_mut() { sw.session.backend_mut().set_plugin_wake_sink(sink.clone()); }
        for hs in self.headless_surfaces.values_mut() { hs.backend_mut().set_plugin_wake_sink(sink.clone()); }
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
        if session.host_bridge.is_none() {
            session.attach_host_bridge(Arc::clone(&self.host_services));
        }
        if let Some(ref s) = self.plugin_wake_sink { session.backend_mut().set_plugin_wake_sink(Some(Arc::clone(s))); }
        let desc = presentation
            .descriptor()
            .ok_or_else(|| DesktopHostError::Window("cannot spawn Embedded presentation".into()))?
            .clone();
        let is_primary = presentation.is_primary();
        let mut attrs = build_window_attributes(&desc);
        let fast_handoff =
            is_primary && self.macos_fast_launch.as_ref().is_some_and(|fl| fl.is_awaiting_handoff());
        if fast_handoff && let Some(fl) = self.macos_fast_launch.as_ref() {
            attrs = fl.apply_planned_position(attrs);
        }
        let window = match event_loop.create_window(attrs) {
            Ok(w) => Arc::new(w),
            Err(err) => {
                self.host_services.on_os_surface_closed(surface_id);
                return Err(DesktopHostError::Window(err.to_string()));
            }
        };
        let proxy = match self.proxy.clone() {
            Some(p) => p,
            None => {
                self.host_services.on_os_surface_closed(surface_id);
                return Err(DesktopHostError::EventLoop("event loop proxy unavailable".into()));
            }
        };
        let a11y_adapter = self.host_services.create_a11y_adapter(event_loop, &window, proxy.clone());
        if fast_handoff && let Some(fl) = self.macos_fast_launch.as_ref() { fl.prepare_window(&window, true); }
        if !fast_handoff { window.set_visible(true); }
        let presenter = match create_presenter(&window, self.options.preferred_backend, self.options.vsync) {
            Ok(p) => p,
            Err(err) => {
                self.host_services.on_os_surface_closed(surface_id);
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
        if let Err(err) = crate::physical_size::apply_initial_window_size(
            &mut session,
            (size.width, size.height),
            scale,
        ) {
            eprintln!("[nativeview-backend-skia-desktop] initial resize/render failed for surface {surface_id}: {err}");
        }
        apply_window_state(&window, desc.state);

        let global_changed = window.theme().is_some_and(|t| self.host_services.update_global_theme_from_winit(t));
        if global_changed && !self.windows.is_empty() {
            self.dispatch_per_window_theme();
        }
        if surface_id == self.options.surface_id {
            self.host_services.set_primary_window(Some(&window));
        }
        self.host_services.register_surface_scale(surface_id, scale);
        let window_id = window.id();
        let input_pane_guard = self.host_services.attach_win32_input_pane(&window, window_id, proxy.clone());
        let tick_proxy = proxy.clone();
        session.set_tick_wake_callback(Some(Arc::new(move || { let _ = tick_proxy.send_event(HostWakeEvent::AppWake); })));
        let vsync_pacer = match self.vsync_pacer_factory.as_mut() {
            Some(factory) => WindowVsyncPacer::from_custom(factory(window_id, proxy)),
            None => WindowVsyncPacer::new(&window, window_id, proxy),
        };
        let store_gen = session.store_generation();
        let mut sw = SurfaceWindow {
            presenter,
            a11y_adapter,
            vsync_pacer,
            _input_pane_guard: input_pane_guard,
            window: window.clone(),
            session,
            recovery: PresenterRecoveryState::new(self.options.preferred_backend, self.options.vsync),
            occluded: false,
            hibernated: false,
            scale_reconcile: crate::physical_size::ScaleReconcile::Idle,
            surface_id,
            base_title: desc.title,
            modifiers: ModifiersState::empty(),
            ime_allowed: false,
            last_ime_cursor_rect: None,
            last_cursor: nativeview_backend_skia::CursorKind::Auto,
            last_display_corners: None,
            last_telemetry: None,
            a11y_synced_store_gen: store_gen,
            redraw_pending: false,
            deferred_redraw: false,
            tick_demand: TickDemand::Idle,
            next_tick_deadline: None,
            last_frame_time: None,
            clock_origin: std::time::Instant::now(),
            pending_input: Default::default(),
            transient_flyout: false,
        };
        if self.options.initial_color_scheme.is_none()
            && let Some(t) = window.theme()
            && sw.session.app_mut().set_color_scheme(crate::winit_theme_to_color_scheme(t))
        {
            let _ = sw.session.render_and_rasterize();
        }
        if let Some(initial_theme) = self.host_services.publish_theme_for_surface(surface_id, sw.session.direct_surface_token(), scale)
            && sw.session.dispatch_host_event(&initial_theme)
        {
            let _ = sw.session.render_and_rasterize();
        }
        sw.sync_title();
        sw.sync_ime_state();
        sw.sync_display_corners();
        if is_primary {
            let _ = sw.present_pixels();
            if fast_handoff && let Some(fl) = self.macos_fast_launch.as_ref() { fl.handoff(&sw.window, true); }
        }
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
        let wids: Vec<(WindowId, SurfaceId)> = self
            .windows
            .iter()
            .filter(|(_, w)| closed.contains(&w.surface_id))
            .map(|(&wid, w)| (wid, w.surface_id))
            .collect();
        let remaining_windows = self.windows.len().saturating_sub(wids.len());
        let should_exit = self.host_services.quit_requested()
            || (self.host_services.should_exit_on_last_window_closed()
                && (remaining_windows == 0 || (primary_closed && self.exit_on_primary_close)));
        if should_exit { self.clear_for_exit(); event_loop.exit(); return; }
        if primary_closed {
            self.host_services.set_primary_window(None);
            self.save_frame0_if_configured();
        }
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
    }
}

fn no_active_session() -> DesktopHostError {
    DesktopHostError::Window("DesktopWindowHost has no active session".to_owned())
}

impl<A: DesktopApp> Drop for DesktopWindowHost<A> {
    fn drop(&mut self) {
        self.host_services.on_host_drop();
        self.plugin_wake_sink = None;
        self.set_all_plugin_wake_sinks(None);
        self.macos_observers.take();
        self.save_frame0_if_configured();
        self.macos_fast_launch.take();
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
            self.host_services.register_initial_surface(
                self.options.surface_id,
                "controller",
                SurfacePresentation::Headless,
                self.options.presence,
            );
            self.insert_headless_surface(self.options.surface_id, session);
            if let Some(fl) = self.macos_fast_launch.as_ref() { fl.complete_deferred_init(); }
            self.process_pending_hot_patches();
            self.process_app_wakes();
            return;
        }
        let mut flags = WindowFlags::standard();
        if self.exit_on_primary_close { flags.set(WindowFlags::EXIT_ON_CLOSE, true); }
        let desc = WindowDescriptor::new(self.options.title.clone(), self.options.width, self.options.height)
            .with_flags(flags);
        let pres = SurfacePresentation::PrimaryWindow(desc);
        self.host_services.register_initial_surface(
            self.options.surface_id,
            "main",
            pres.clone(),
            AppPresence::Standard,
        );
        if let Err(err) = self.spawn_os_window(event_loop, self.options.surface_id, pres, session) {
            eprintln!("[nativeview-backend-skia-desktop] failed to create primary window: {err}");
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
            HostWakeEvent::SceneCommand(cmd) => self.apply_scene_command(event_loop, *cmd),
            HostWakeEvent::SetDebugOverlay { owner_tag, flags } => {
                self.apply_debug_overlay_event(owner_tag, flags);
            }
            HostWakeEvent::A11y { window_id, payload } => {
                self.handle_a11y_event(window_id, payload);
            }
            HostWakeEvent::SystemWake => self.handle_system_wake(),
            HostWakeEvent::MemoryPressure(level) => self.handle_memory_pressure(level),
            HostWakeEvent::PluginInvalidated => self.handle_plugin_invalidated(),
            HostWakeEvent::ExternalFrame => self.handle_external_frame(),
            HostWakeEvent::VsyncTick(window_id) => self.handle_vsync_tick(window_id),
            HostWakeEvent::KeyboardInsets { window_id, insets } => {
                if let Some(sw) = self.windows.get_mut(&window_id) && sw.session.set_keyboard_insets(insets) {
                    let _ = sw.session.render_and_rasterize(); sw.request_redraw();
                }
            }
            HostWakeEvent::WindowVisibilityChanged => self.handle_window_visibility_changed(),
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
