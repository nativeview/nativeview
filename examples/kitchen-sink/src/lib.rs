//! NV Kitchen Sink Component Gallery authored in `nativeview-view` (`view!`) + `nativeview-ui`.
//!
//! Showcases `nativeview-ui` components and NV engine primitives interactively with live Dark/Light
//! theming, `PlatformLook` and OKLCH `Accent` presets, `Compact`/`Comfortable`/`Spacious`
//! `UiDensity`, live `nativeview-i18n` locale & RTL switching (`en-US`, `de-DE`, `ar-EG`, `ja-JP`,
//! `PseudoLocalizer`), `ReducedMotion`, Canvas draw-list rendering, subtree `UiErrorBoundary`
//! recovery, `NV_DEMO` / `NV_THEME` / `NV_CHROME` bootstrap, and versioned `NV_KITCHEN_SINK`
//! binary state snapshots for 0ms web restore and Tier-2 hot-swapping.
#![cfg_attr(not(test), deny(clippy::unwrap_used, clippy::expect_used))]

mod i18n_copy;
mod icons;
mod sections;
mod shell;
mod sidebar;
mod split_sections;
pub mod state;
mod toolbar;
#[cfg(all(target_arch = "wasm32", feature = "tv-web"))]
pub mod tv_web;
mod workbench;

/// The Kitchen Sink's web table plugins (HTML, accessibility, linking, media, text input, motion,
/// and all 11 native OS controls), shared by every web host and prerenderer. Side-effect free:
/// a live browser mount also calls [`play_motion_values_under`].
#[cfg(feature = "web")]
pub fn register_web_systems(registry: &mut nativeview_backend_web::WebTableRegistry) {
    registry.register(nativeview_motion_web::MotionWebSystem::new());
    nativeview_web_html_web::register_web_html_systems(registry);
    nativeview_accessibility_web::register_accessibility_web_tables(registry);
    nativeview_linking_web::register_linking_web_tables(registry);
    nativeview_button_web::register(registry);
    nativeview_toggle_web::register(registry);
    nativeview_checkbox_web::register(registry);
    nativeview_slider_web::register(registry);
    nativeview_progress_web::register(registry);
    nativeview_select_web::register(registry);
    nativeview_context_menu_web::register(registry);
    nativeview_date_picker_web::register(registry);
    nativeview_time_picker_web::register(registry);
    nativeview_stepper_web::register(registry);
    nativeview_segmented_control_web::register(registry);
    nativeview_color_picker_web::register(registry);
    registry.register(nativeview_image_web::ImageWebSystem::new());
    registry.register(nativeview_glass_web::GlassWebSystem::new());
    registry.register(nativeview_lottie_web::LottieWebSystem::new());
    registry.register(nativeview_particles_web::ParticlesWebSystem::new());
    registry.register(nativeview_camera_web::CameraWebSystem::new());
    registry.register(nativeview_canvas_web::CanvasWebSystem::new());
    registry.register(nativeview_svg_web::SvgWebSystem);
    registry.register(nativeview_text_input_web::TextInputWebSystem::new());
}

/// Plays the app's motion values (`MotionValues::global()`) through Web Animations on the
/// elements under `root`, the live browser mount of the Kitchen Sink.
#[cfg(all(feature = "web", target_arch = "wasm32"))]
pub fn play_motion_values_under(root: &web_sys::Element) {
    nativeview_motion_web::waapi_value::install_motion_value_driver(
        nativeview_motion::MotionValues::global(),
        Some(root.clone()),
    );
}

use std::sync::{Arc, Mutex};

use nativeview_abi::{
    ColorScheme, FrameId, HostServiceId, NvDirectHostEnv, NvGestureDisposition, NvHostCallbacks,
    NvIntrinsicSize, NvPropsRef, NvSizeConstraints, SurfaceId, ValidatedEvents,
};
use nativeview_app::{DirectEventBus, ReactiveRuntimeApp};
use nativeview_desktop_menu::spec::DesktopMenuBackend as DirectDesktopMenuOps;
use nativeview_desktop_menu::{
    DesktopMenuCapabilities, DesktopMenuEvent, DirectDesktopMenuClient,
    NV_MOD_DESKTOP_MENU_SERVICE_ID,
};
use nativeview_engine::{HotPatchMsg, NvApp, RuntimeApp, TickHookRegistrar};
use nativeview_host_services::{FfiHostServices, HostChannelEvent, HostPushEvent};
use nativeview_reactive::{try_use_context, LocalSignal};
use nativeview_system_env::spec::SystemEnvBackend as DirectSystemEnvOps;
use nativeview_system_env::{
    decode_system_env_theme_changed, DirectSystemEnvClient, ThemeSnapshot, EVENT_THEME_CHANGED,
    NV_MOD_SYSTEM_ENV_SERVICE_ID,
};
use nativeview_ui::Appearance;
use nativeview_view::ReactiveSurface;

pub use sections::desktop_menu_card::{KS_MENU_INCREMENT, KS_MENU_RESET};
pub use sections::{demo_stage_style, DemoStage, SectionHeader};
pub use shell::KitchenSinkApp;
pub use state::{
    decode_kitchen_sink_state, encode_kitchen_sink_state, AccentPreset, ChromeMode, DensityPreset,
    GalleryGroup, GallerySection, KitchenSinkState, LocalePreset, SharedKitchenSinkStore,
    SpringPreset, TextScalePreset, ThemeMode, KITCHEN_SINK_STATE_MAGIC, KITCHEN_SINK_STATE_VERSION,
};

/// Creates a standalone [`ReactiveRuntimeApp`] rendering [`KitchenSinkApp`] with env-bootstrapped
/// default state (`NV_DEMO`, `NV_THEME`, `NV_CHROME`).
pub fn create_surface(surface_id: SurfaceId) -> ReactiveRuntimeApp {
    ReactiveRuntimeApp::from_view(surface_id, KitchenSinkApp::new)
}

/// Creates a standalone [`ReactiveRuntimeApp`] rendering [`KitchenSinkApp`] with an explicit
/// [`nativeview_motion::MotionValues`] arena (isolating bindings and ticks per surface when one
/// process hosts several surfaces concurrently).
pub fn create_surface_with_motion_values(
    surface_id: SurfaceId,
    values: nativeview_motion::MotionValues,
) -> ReactiveRuntimeApp {
    ReactiveRuntimeApp::from_view(surface_id, move || {
        nativeview_motion::value::provide_motion_values(values);
        KitchenSinkApp::new()
    })
}

/// Creates a [`ReactiveRuntimeApp`] bound to an explicit shared [`KitchenSinkState`] store.
pub fn create_surface_with_store(
    surface_id: SurfaceId,
    store: SharedKitchenSinkStore,
) -> ReactiveRuntimeApp {
    ReactiveRuntimeApp::from_view(surface_id, move || {
        state::set_pending_store(Some(store));
        let view = KitchenSinkApp::new();
        // `KitchenSinkApp` runs its body inside `mount_body`, so `pending_store` is consumed
        // when Frame 1 mounts.
        view
    })
}

/// Host-agnostic `NvApp` implementation for `nativeview-example-kitchen-sink`.
pub struct KitchenSinkModule {
    surface_id: SurfaceId,
    store: SharedKitchenSinkStore,
    app: ReactiveRuntimeApp,
    mounted: bool,
    last_state_buf: Vec<u8>,
    host_services: Arc<FfiHostServices>,
}

impl KitchenSinkModule {
    /// Returns a cloned snapshot of the current `KitchenSinkState`.
    pub fn state_snapshot(&self) -> KitchenSinkState {
        self.store
            .lock()
            .map(|g| g.clone())
            .unwrap_or_default()
    }

    /// Direct zero-serialization access to the underlying [`ReactiveRuntimeApp`].
    pub fn runtime_app(&self) -> &ReactiveRuntimeApp {
        &self.app
    }

    pub fn runtime_app_mut(&mut self) -> &mut ReactiveRuntimeApp {
        &mut self.app
    }

    /// Direct zero-serialization access to the underlying [`ReactiveSurface`].
    pub fn surface(&self) -> &ReactiveSurface {
        self.app.surface()
    }

    pub fn surface_mut(&mut self) -> &mut ReactiveSurface {
        self.app.surface_mut()
    }

    /// Direct-FFI event bus bound to this module's [`ReactiveRuntimeApp`].
    #[inline]
    pub fn direct_events(&self) -> &DirectEventBus {
        self.app.direct_events()
    }

    /// Reconciles and commits directly into `backend` via [`nativeview_engine::StoreBackend`]
    /// with zero wire encode/decode overhead.
    pub fn commit_to<B: nativeview_engine::StoreBackend>(
        &mut self,
        frame_id: FrameId,
        backend: &mut B,
    ) -> Result<nativeview_engine::BackendApplyStats, nativeview_engine::BackendError> {
        let (_, stats) = self.commit_to_timed(frame_id, backend)?;
        Ok(stats)
    }

    /// Timed variant of [`Self::commit_to`] returning `(reconcile_us, stats)`.
    pub fn commit_to_timed<B: nativeview_engine::StoreBackend>(
        &mut self,
        frame_id: FrameId,
        backend: &mut B,
    ) -> Result<(u64, nativeview_engine::BackendApplyStats), nativeview_engine::BackendError> {
        if !self.mounted {
            state::set_pending_store(Some(Arc::clone(&self.store)));
            state::set_pending_host_services(Some(Arc::clone(&self.host_services)));
            self.mounted = true;
            let res = self.app.commit_to_timed(frame_id, backend);
            state::set_pending_store(None);
            state::set_pending_host_services(None);
            res
        } else {
            self.app.commit_to_timed(frame_id, backend)
        }
    }

    /// Returns the `NV_IFACE_HOST = 5` FFI host services facade bound to this module.
    #[inline]
    pub fn host_services(&self) -> &FfiHostServices {
        self.host_services.as_ref()
    }

    /// Returns the interactive counter value inside the Overview gallery.
    #[inline]
    pub fn count(&self) -> i32 {
        self.store.lock().map(|g| g.counter).unwrap_or(0)
    }

    fn rebuild_app_preserving_host_state(&mut self) {
        let mut next = create_surface(self.surface_id);
        next.inherit_host_state_from(&mut self.app);
        self.app = next;
        self.mounted = false;
    }

    /// Attempts to restore Kitchen Sink state from binary bytes; returns `false` on corrupt data.
    pub fn try_restore_state(&mut self, bytes: &[u8]) -> bool {
        let Some(restored) = decode_kitchen_sink_state(bytes) else {
            return false;
        };
        if let Ok(mut guard) = self.store.lock() {
            // Host environment (OS appearance, chrome mode, presentation policy, interactive text
            // scale override, and desktop menu caps) is live runtime state, not snapshot state.
            *guard = KitchenSinkState {
                os: guard.os,
                chrome_mode: guard.chrome_mode,
                presentation: guard.presentation,
                text_scale_override: guard.text_scale_override,
                desktop_menu_caps: guard.desktop_menu_caps,
                desktop_menu_installed: guard.desktop_menu_installed,
                desktop_tray_active: guard.desktop_tray_active,
                desktop_menu_last_event: guard.desktop_menu_last_event.clone(),
                ..restored
            };
        }
        self.rebuild_app_preserving_host_state();
        true
    }

    /// Mutates [`KitchenSinkState`] in place on both the shared persistence store and the live
    /// mounted reactive root signal without rebuilding the surface. Returns `true` when state changed.
    pub fn update_state(&mut self, f: impl FnOnce(&mut KitchenSinkState) -> bool) -> bool {
        let Ok(mut guard) = self.store.lock() else {
            return false;
        };
        if !f(&mut guard) {
            return false;
        }
        let next = guard.clone();
        drop(guard);
        if self.mounted {
            self.app.surface().in_root_scope(|| {
                if let Some(live) = try_use_context::<LocalSignal<KitchenSinkState>>() {
                    live.set(next);
                }
            });
        }
        true
    }

    /// Applies the host OS appearance (followed by the `Auto` theme mode) in place: the mounted
    /// tree's state signal is written through the root scope, so the surface is never rebuilt.
    pub fn set_os_appearance(&mut self, os: Appearance) -> bool {
        self.update_state(|st| {
            if st.os == os {
                return false;
            }
            st.os = os;
            true
        })
    }

    /// Applies an incoming host [`ThemeSnapshot`] (OS appearance polarity, Dynamic Type
    /// `TextScale`, and `ReducedMotion`) in place without rebuilding the surface. Returns `true`
    /// when any trait changed.
    pub fn apply_os_theme(&mut self, theme: ThemeSnapshot) -> bool {
        let appearance_changed = self.set_os_appearance(Appearance {
            scheme: theme.color_scheme.unwrap_or(ColorScheme::Dark),
            contrast: theme.contrast,
        });
        let scale_changed = self.app.set_text_scale(theme.font_scale());
        let motion_changed = self.app.set_reduced_motion(theme.reduced_motion);
        appearance_changed || scale_changed || motion_changed
    }

    /// Binds or unbinds `NV_IFACE_DIRECT_HOST = 6` and syncs the initial OS theme, Dynamic Type
    /// scale, and desktop-menu capabilities, returning `true` when visible Kitchen Sink state changed.
    pub fn bind_direct_host_sync(&mut self, env: Option<NvDirectHostEnv>) -> bool {
        let _ = self.app.bind_direct_host_sync(env);
        let local_async = Arc::clone(self.app.direct_host().local_async());
        let mut changed = false;
        let next_caps = if let Some(env) = env {
            // SAFETY: `env` was supplied by the live host and remains valid for this sync query.
            let sys_client =
                unsafe { DirectSystemEnvClient::from_env(env, Arc::clone(&local_async)) };
            if let Some(client) = sys_client
                && let Ok(raw) = client.get_theme()
            {
                changed |= self.apply_os_theme(ThemeSnapshot::from(raw));
            }
            // SAFETY: `env` was supplied by the live host and remains valid for this sync query.
            unsafe { DirectDesktopMenuClient::from_env(env, local_async) }
                .and_then(|c| c.capabilities().ok())
                .unwrap_or_default()
        } else {
            DesktopMenuCapabilities::default()
        };
        changed |= self.update_state(|st| {
            if st.desktop_menu_caps == next_caps {
                return false;
            }
            st.desktop_menu_caps = next_caps;
            true
        });
        changed
    }
}

impl NvApp for KitchenSinkModule {
    fn create(surface_id: SurfaceId) -> Self {
        let initial = KitchenSinkState::from_env();
        let last_state_buf = encode_kitchen_sink_state(&initial);
        Self {
            surface_id,
            store: Arc::new(Mutex::new(initial)),
            app: create_surface(surface_id),
            mounted: false,
            last_state_buf,
            host_services: Arc::new(FfiHostServices::new()),
        }
    }

    fn render(&mut self, frame_id: FrameId) -> &[u8] {
        if !self.mounted {
            state::set_pending_store(Some(Arc::clone(&self.store)));
            state::set_pending_host_services(Some(Arc::clone(&self.host_services)));
            self.mounted = true;
            let slice = self.app.surface_mut().render_nv02_slice(frame_id);
            state::set_pending_store(None);
            state::set_pending_host_services(None);
            slice
        } else {
            self.app.surface_mut().render_nv02_slice(frame_id)
        }
    }

    fn dispatch_events(&mut self, events: ValidatedEvents<'_>) -> bool {
        self.app.dispatch_events(events)
    }

    fn take_close_request(&mut self) -> bool {
        self.app.surface_mut().take_close_request()
    }

    fn take_key_outcome(&mut self) -> nativeview_abi::KeyOutcome {
        self.app.surface_mut().take_key_outcome()
    }

    fn drain_pointer_capture_requests(
        &mut self,
        sink: &mut dyn FnMut(nativeview_engine::tracker::PointerCaptureRequest),
    ) {
        self.app.drain_pointer_capture_requests(sink);
    }

    fn poll_work(&mut self, waker: &core::task::Waker) -> bool {
        self.app.poll_work(waker)
    }

    fn tick(&mut self, now_ms: u64) -> bool {
        self.app.tick(now_ms)
    }

    fn tick_demand(&self, now_ms: u64) -> nativeview_engine::TickDemand {
        self.app.tick_demand(now_ms)
    }

    fn install_tick_hooks(&mut self, hooks: &mut TickHookRegistrar<'_>) {
        // Transitions, keyframes, presence, shared elements, and the animation card's motion
        // values (`MotionValues::global()`) run from this image on native hosts.
        let _ =
            nativeview_motion::install_tick_hooks(hooks, nativeview_motion::MotionValues::global());
    }

    fn bind_host(&mut self, callbacks: Option<NvHostCallbacks>) {
        self.host_services.bind(callbacks);
        self.app.bind_host(callbacks);
    }

    fn dispatch_host_events(&mut self, batch: &[u8]) -> bool {
        let insets_changed = self.app.dispatch_host_events(batch);
        let Ok(stats) = self.host_services.ingest_batch(batch) else {
            return insets_changed;
        };
        // Drain lean `NV_IFACE_HOST = 5` push/channel records so repeated broadcasts never
        // accumulate unboundedly.
        let _ = self
            .host_services
            .typed_events()
            .drain_typed::<HostPushEvent>();
        let _ = self
            .host_services
            .typed_events()
            .drain_typed::<HostChannelEvent>();
        insets_changed || stats.non_cancelled_responses() > 0
    }

    fn bind_direct_host(&mut self, env: Option<NvDirectHostEnv>) {
        let _ = self.bind_direct_host_sync(env);
    }

    fn dispatch_direct_completion(
        &mut self,
        local_req_id: u64,
        status: i32,
        payload: &[u8],
    ) -> bool {
        self.app
            .dispatch_direct_completion(local_req_id, status, payload)
    }

    fn dispatch_direct_event(
        &mut self,
        service_id: HostServiceId,
        event_id: u32,
        flags: u32,
        payload: &[u8],
    ) -> bool {
        let surface_handled =
            self.app
                .dispatch_direct_event(service_id, event_id, flags, payload);
        if service_id == NV_MOD_SYSTEM_ENV_SERVICE_ID
            && event_id == EVENT_THEME_CHANGED
            && let Ok(ev) = decode_system_env_theme_changed(payload)
        {
            let theme_updated = self.apply_os_theme(ThemeSnapshot::from(ev.snapshot));
            return surface_handled || theme_updated;
        }
        if service_id == NV_MOD_DESKTOP_MENU_SERVICE_ID
            && let Some(ev) = DesktopMenuEvent::read_direct(event_id, payload)
        {
            let updated = self.update_state(|st| {
                match ev {
                    DesktopMenuEvent::MenuAction { item_id, .. } => {
                        st.desktop_menu_last_event = format!("MenuAction(#{item_id})");
                        if item_id == sections::desktop_menu_card::KS_MENU_INCREMENT {
                            st.counter = st.counter.saturating_add(1);
                        } else if item_id == sections::desktop_menu_card::KS_MENU_RESET {
                            st.counter = 0;
                        }
                    }
                    DesktopMenuEvent::ContextMenuClosed { request_id } => {
                        st.desktop_menu_last_event = format!("ContextMenuClosed(#{request_id})");
                    }
                    DesktopMenuEvent::TrayActivated { tray_id, trigger, .. } => {
                        st.desktop_menu_last_event =
                            format!("TrayActivated(#{tray_id}, {trigger:?})");
                    }
                    DesktopMenuEvent::TrayAvailabilityChanged { available } => {
                        st.desktop_menu_caps.has_system_tray = available;
                        st.desktop_menu_last_event = format!("TrayAvailability({available})");
                    }
                }
                true
            });
            return surface_handled || updated;
        }
        surface_handled
    }

    fn measure(&mut self, constraints: NvSizeConstraints) -> NvIntrinsicSize {
        let w = constraints.max_w.clamp(constraints.min_w.max(360.0), 1280.0);
        let h = constraints.max_h.clamp(constraints.min_h.max(480.0), 900.0);
        NvIntrinsicSize {
            width: w,
            height: h,
        }
    }

    fn hit_test(&mut self, _x: f32, _y: f32, _pointer_phase: u8) -> NvGestureDisposition {
        NvGestureDisposition::Claim
    }

    /// Props:
    /// - `demo` / `section` (a [`GallerySection::from_id`] slug or alias, deep-links in place)
    /// - `theme` (`auto` | `system` | `light` | `dark`)
    /// - `chrome` (`full` | `minimal`)
    /// - `presentation` (`adaptive` | `native` | `native-popup` | `custom`)
    /// - `initialCount` (reseeds the Overview counter and remounts)
    fn set_props(&mut self, props: NvPropsRef<'_>) -> bool {
        let options: Vec<(&'static str, String)> = ["demo", "section", "theme", "chrome", "presentation"]
            .into_iter()
            .filter_map(|key| props.get(key).and_then(|v| v.as_str()).map(|v| (key, v.to_owned())))
            .collect();

        let bootstrap_changed = self.update_state(|st| {
            options.iter().fold(false, |changed, (option, value)| st.apply_bootstrap_option(option, value) | changed)
        });

        if let Some(c) = props
            .get("initialCount")
            .and_then(|v| v.as_i64().or_else(|| v.as_f64().map(|f| f as i64)))
        {
            if let Ok(mut guard) = self.store.lock() {
                guard.counter = c as i32;
            }
            self.rebuild_app_preserving_host_state();
            return true;
        }
        bootstrap_changed
    }

    fn set_color_scheme(&mut self, scheme: ColorScheme) -> bool {
        self.update_state(|st| {
            if st.os.scheme == scheme {
                return false;
            }
            st.os.scheme = scheme;
            true
        })
    }

    fn apply_hot_patch(&mut self, patch: &HotPatchMsg) -> bool {
        self.app.apply_hot_patch(patch).unwrap_or(false)
    }

    fn inspect(&self, query: &[u8]) -> Vec<u8> {
        self.app.inspect(query)
    }

    fn snapshot_state(&mut self) -> &[u8] {
        let snap = self.state_snapshot();
        self.last_state_buf = encode_kitchen_sink_state(&snap);
        &self.last_state_buf
    }

    fn restore_state(&mut self, bytes: &[u8]) {
        let _ = self.try_restore_state(bytes);
    }
}
