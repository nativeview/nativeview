//! Reusable, module-free Skia desktop windowing and runtime host (`winit` +
//! `nativeview-backend-skia`) for Native View Engine.
//!
//! `nativeview-backend-skia-desktop` provides the cross-platform desktop runner powering both
//! standalone embedded Rust apps (`ReactiveSkiaApp` / [`run_reactive_app`]) and hot-swappable
//! `cdylib` / paired remote shells ([`DesktopWindowHost`]):
//!
//! - **Multi-window GPU & CPU presentation**: Direct hardware swapchains (`skia-metal`,
//!   `skia-vulkan`, `skia-d3d`) with bounded GPU context-loss recovery and automatic `IOSurface` /
//!   `softbuffer` CPU fallback.
//! - **Unified input, IME, scroll physics & drag-and-drop**: Full pointer capture, keyboard/Tab
//!   focus traversal, smooth-wheel/momentum scroll chaining, and internal/OS drag-and-drop.
//! - **2-tier WebSocket hot reload & Frame-0 persistence**: Edits of the source shown without a build,
//!   state-preserving `cdylib` hot swap ([`HotAppSlot`]), and `frame0.nv02` instant boot snapshots.
//! - **Strictly module-free seams**: Optional OS capabilities (accessibility, clipboard, visual
//!   inspector, Yoga layout, native plugins) plug in via [`DesktopHostBridge`].
//!
//! Most applications depend on the [`nativeview`](https://crates.io/crates/nativeview) umbrella
//! crate or run via `cargo nv dev`.
//!
//! ![Backends Pipeline](https://nativeview.org/assets/docs/backends-pipeline.svg)
//!
//! ## Quick Start
//!
//! Drive an in-process [`ReactiveSkiaApp`] headlessly through [`DesktopSession`] (no OS window
//! required — ideal for tests, screenshots, and CI):
//!
//! ```rust
//! use nativeview_abi::{ColorRgba, SurfaceId};
//! use nativeview_backend_skia_desktop::{DesktopSession, ReactiveSkiaApp};
//! use nativeview_engine::Viewport;
//! use nativeview_view::{Node, Text};
//!
//! let app = ReactiveSkiaApp::from_reactive_view(SurfaceId::ROOT, || {
//!     Node::new().child(Text("Hello from Skia Desktop"))
//! });
//!
//! let mut session = DesktopSession::new(
//!     app,
//!     SurfaceId::ROOT,
//!     Viewport { width: 320.0, height: 180.0, scale_factor: 1.0 },
//!     ColorRgba::rgb(15, 23, 42),
//!     false,
//! );
//! let pixels = session.render_and_rasterize().expect("render frame");
//! assert_eq!((pixels.width(), pixels.height()), (320, 180));
//! ```
//!
//! Or open a live desktop window with a single call:
//!
//! ```rust,no_run
//! use nativeview_backend_skia_desktop::{run_reactive_app, DesktopPreviewOptions};
//! use nativeview_view::{Node, Text};
//!
//! run_reactive_app(DesktopPreviewOptions::default(), || {
//!     Node::new().child(Text("Hello Native View Engine"))
//! })
//! .expect("run desktop window");
//! ```
//!
//! ## Feature Flags
//!
//! | Feature | Enables | Platforms |
//! | :--- | :--- | :--- |
//! | `skia-metal` | Apple Metal hardware GPU swapchains via `nativeview-backend-skia/skia-metal` | macOS, iOS |
//! | `skia-vulkan` | Vulkan hardware GPU swapchains via `nativeview-backend-skia/skia-vulkan` | Linux, Android, Windows |
//! | `skia-d3d` | Direct3D 12 + DXGI hardware GPU swapchains via `nativeview-backend-skia/skia-d3d` | Windows |
//!
//! ## Key Modules
//!
//! - [`session`]: Window-independent [`DesktopSession`] controller, Frame-0 pre-warming, and
//!   offscreen/swapchain presentation.
//! - [`host`]: Live multi-window [`DesktopWindowHost`], [`SurfaceWindow`], [`DesktopHostBridge`],
//!   and [`CoreHostServices`].
//! - [`app`]: [`HotAppSlot`] (`cdylib` hot-swap), [`HotReloadClient`] (WebSocket), and
//!   [`RuntimeAppDesktopBridge`] / [`ReactiveSkiaApp`].
//! - [`surface`]: HiDPI [`physical_size`] reconciliation, [`recovery`] circuit breaker, and
//!   per-window vsync pacing ([`VsyncPacerFactory`]).
//! - [`mod@pointer`], [`key`], [`input`], [`scroll`], [`drag`]: Input, IME, focus, scroll physics,
//!   and drag-and-drop dispatch.
//! - [`a11y`], [`debug_overlay`], [`text_exchange`], [`macos_bundle`]: Module-free host seams.

#![cfg_attr(docsrs, feature(doc_cfg))]
#![doc(html_logo_url = "https://nativeview.org/assets/docs/logo.svg")]
#![doc(html_favicon_url = "https://nativeview.org/assets/docs/favicon.svg")]
#![warn(missing_docs)]

pub mod a11y;
pub mod app;
pub mod debug_overlay;
pub mod drag;
pub mod host;
pub mod input;
pub mod key;
pub mod macos_bundle;
pub mod pointer;
pub mod scroll;
pub mod session;
pub mod surface;

pub use app::{adapters as app_adapters, headless as app_headless, hot_reload_client, hot_slot as hot_app_slot};
pub use host::{bridge as host_bridge, core_services, multi_window, window};
pub use pointer::helpers::cursor_kind_to_winit;
pub use surface::{physical_size, recovery};

pub(crate) use drag::os as drag_os;
pub(crate) use key::{code as key_code, routing as key_routing};
pub(crate) use pointer::helpers as pointer_helpers;
pub(crate) use scroll::input as scroll_input;
pub(crate) use session::raster as session_raster;
#[cfg(target_os = "macos")]
pub(crate) use surface::iosurface_presenter;
pub(crate) use surface::{macos_fast_launch, macos_observers, vsync};

use std::fmt;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use nativeview_abi::{
    ColorRgba, ColorScheme, FrameId, NvIntrinsicSize, NvSizeConstraints, SurfaceId, ValidatedEvents,
};
use nativeview_backend_skia::gpu::GpuBackendKind;
use nativeview_backend_skia::PixelBuffer;
use nativeview_engine::loader::LoaderError;
use nativeview_engine::{BackendError, Frame0Cache, Frame0Miss, PersistenceError, Viewport};
use nativeview_interop::AppPresence;
use nativeview_layout::{DynLayoutEngine, TaffyStoreLayout};

pub use a11y::{
    char_index_to_byte_offset, is_a11y_target_reachable, A11yAction, A11yEventOutcome,
    A11yWindowAdapter, NoopA11yAdapter, ResolvedA11yAction,
};
pub use app_adapters::{
    render_reactive_headless_screenshot_with_bridge, run_reactive_app,
    run_reactive_app_with_bridge, ReactiveSkiaApp, RuntimeAppDesktopBridge,
};
pub use app_headless::{
    crop_rect_rgba, dispatch_layout_events, has_non_uniform_pixels, press_test_id, render_node_interior,
    render_surface_rgba, run_showcase_cli, HeadlessRgbaFrame,
};
pub use debug_overlay::{
    DebugOverlayHost, NoopDebugOverlay, OverlayInputOutcome, TransientOverlayHost,
};
pub use host_bridge::{
    chrome_hit_to_resize_direction, chrome_hit_to_scene_command, resolve_surface_token,
    scale_to_x100, CoreHostServices,
    DesktopCloseAction, DesktopHostBridge, DesktopHostEvent, DesktopSceneCommand,
    DesktopSurfaceRole, MinimalDesktopHostBridge, SlotHostBinding, SurfaceOpenRequest,
};
pub use hot_app_slot::HotAppSlot;
pub use hot_reload_client::HotReloadClient;
pub use macos_bundle::{detect_macos_bundle, parse_presence_str, BundleDefaults};
pub use multi_window::{HostWakeEvent, SurfaceWindow};
pub use nativeview_wire::PairConnectConfig;
pub use session::{
    new_shell_skia_replica_with_layout, DesktopSession, OffscreenMode, ShellSkiaBackend,
};
pub use surface::macos_fast_launch::{
    launch_display_scale, now_ns as fast_launch_now_ns, prestart_fast_launch, FastLaunchGuard,
};
pub use surface::vsync::VsyncPacerFactory;
pub use nativeview_engine::{default_text_exchange, InMemoryTextExchange, TextExchange};
pub use window::DesktopWindowHost;

/// Default local `nv dev` hot-reload WebSocket endpoint.
pub const DEFAULT_WS_URL: &str = "ws://127.0.0.1:8089";

/// Errors returned while loading apps, initializing windows/surfaces, hot-reloading, or pairing.
#[derive(Debug)]
pub enum DesktopHostError {
    /// Dynamic `cdylib` app loader failure.
    Loader(LoaderError),
    /// Underlying Skia/layout backend error.
    Backend(BackendError),
    /// Frame-0 `frame0.nv02` pre-warm cache miss or validation error.
    Frame0(Frame0Miss),
    /// Snapshot persistence error.
    Persistence(PersistenceError),
    /// Filesystem or OS I/O error.
    Io(std::io::Error),
    /// Remote `nv pair` connection or handshake failure.
    Pairing(String),
    /// `winit` event loop initialization or execution error.
    EventLoop(String),
    /// Native OS window creation or management error.
    Window(String),
    /// GPU swapchain or CPU presentation surface error.
    Surface(String),
    /// Tier-1 or Tier-2 hot-reload error.
    Reload(String),
    /// Layout engine construction or feature-availability error.
    Layout(String),
}

impl fmt::Display for DesktopHostError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Loader(err) => write!(f, "failed to load NV app cdylib: {err}"),
            Self::Backend(err) => write!(f, "render backend error: {err}"),
            Self::Frame0(err) => write!(f, "frame0.nv02 error: {err}"),
            Self::Persistence(err) => write!(f, "persistence error: {err}"),
            Self::Io(err) => write!(f, "I/O error: {err}"),
            Self::Pairing(msg) => write!(f, "live pairing error: {msg}"),
            Self::EventLoop(msg) => write!(f, "event loop error: {msg}"),
            Self::Window(msg) => write!(f, "window error: {msg}"),
            Self::Surface(msg) => write!(f, "surface error: {msg}"),
            Self::Reload(msg) => write!(f, "hot reload error: {msg}"),
            Self::Layout(msg) => write!(f, "layout engine error: {msg}"),
        }
    }
}

impl std::error::Error for DesktopHostError {}

macro_rules! impl_host_error_from {
    ($($src:ty => $var:ident),+ $(,)?) => {
        $(impl From<$src> for DesktopHostError { fn from(value: $src) -> Self { Self::$var(value) } })+
    };
}

impl_host_error_from!(
    LoaderError => Loader,
    BackendError => Backend,
    Frame0Miss => Frame0,
    PersistenceError => Persistence,
    std::io::Error => Io,
);

/// Pluggable layout engine selected by `--layout <taffy|yoga>`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum LayoutEngineChoice {
    /// Built-in pure-Rust Taffy CSS Flexbox/Grid engine (always available).
    #[default]
    Taffy,
    /// Optional Yoga layout engine supplied by a shell compiled with `--features yoga`.
    Yoga,
}

impl LayoutEngineChoice {
    /// Parses a CLI `--layout` string (`"taffy"` or `"yoga"`, case-insensitive).
    pub fn parse(raw: &str) -> Result<Self, String> {
        let s = raw.trim();
        if s.eq_ignore_ascii_case("taffy") {
            Ok(Self::Taffy)
        } else if s.eq_ignore_ascii_case("yoga") {
            Ok(Self::Yoga)
        } else {
            Err(format!("invalid --layout '{s}' (expected 'taffy' or 'yoga')"))
        }
    }

    /// Builds a [`DynLayoutEngine`] without a shell bridge (supports [`Self::Taffy`]).
    pub fn build_layout_engine(self) -> Result<DynLayoutEngine, DesktopHostError> {
        self.build_layout_engine_with(None)
    }

    /// Builds a [`DynLayoutEngine`], delegating [`Self::Yoga`] to `bridge` when provided.
    pub fn build_layout_engine_with(
        self,
        bridge: Option<&dyn DesktopHostBridge>,
    ) -> Result<DynLayoutEngine, DesktopHostError> {
        match self {
            Self::Taffy => Ok(Box::new(TaffyStoreLayout::new())),
            Self::Yoga => match bridge {
                Some(b) => b.build_alt_layout_engine(),
                None => Err(DesktopHostError::Layout(
                    "layout engine 'yoga' requires a host built with `--features yoga`".to_string(),
                )),
            },
        }
    }
}

/// Configuration for the live desktop preview window and optional Frame-0 `frame0.nv02` cache.
#[derive(Debug, Clone, PartialEq)]
pub struct DesktopPreviewOptions {
    /// Initial native window title.
    pub title: String,
    /// Initial logical window width in points.
    pub width: f32,
    /// Initial logical window height in points.
    pub height: f32,
    /// Initial logical-to-physical HiDPI scale factor.
    pub scale_factor: f32,
    /// Background clear color painted behind the root scene.
    pub clear_color: ColorRgba,
    /// Optional `nv dev` WebSocket URL for 2-tier live hot reload.
    pub ws_url: Option<String>,
    /// Root surface identifier assigned to the primary window.
    pub surface_id: SurfaceId,
    /// Whether to display the translucent developer status HUD banner.
    pub show_hud: bool,
    /// Initial visual debug overlay flag bits (`0` = disabled).
    pub initial_debug_overlay_flags: u8,
    /// Preferred GPU/CPU presentation backend.
    pub preferred_backend: GpuBackendKind,
    /// Selected CSS layout engine ([`LayoutEngineChoice::Taffy`] or [`LayoutEngineChoice::Yoga`]).
    pub layout_engine: LayoutEngineChoice,
    /// Whether hardware swapchains synchronize presentation to display VSync.
    pub vsync: bool,
    /// Optional Frame-0 `frame0.nv02` warm-boot snapshot to load and save, with the environment
    /// this process starts in (`None`: no cache).
    pub frame0_cache: Option<Frame0Cache>,
    /// OS dock/taskbar presence policy (standard, accessory, adaptive).
    pub presence: AppPresence,
    /// Optional explicit initial OS [`ColorScheme`] (`None` = detect live OS Light/Dark appearance
    /// at startup and switch automatically on `WindowEvent::ThemeChanged`; `Some(...)` pins the
    /// scheme for deterministic headless screenshots and tests).
    pub initial_color_scheme: Option<ColorScheme>,
    /// Optional launch key-value props (`--prop`, `--demo`, `--theme`, `--chrome`) forwarded via
    /// `NV_IFACE_COMPONENT::set_props` on initial mount and Tier-2 hot reload.
    pub initial_props: Vec<(String, String)>,
    /// Disables the macOS SkyLight/AppKit Hyper-Fast Launch pipeline (`--no-fast-launch`).
    pub disable_fast_launch: bool,
    /// Optional monotonic `CLOCK_UPTIME_RAW` timestamp recorded at process `main()` for
    /// `NV_TRACE_STARTUP=1` telemetry (`0` = start timing at `fast_launch_begin`).
    pub fast_launch_start_ns: u64,
}

impl Default for DesktopPreviewOptions {
    fn default() -> Self {
        Self {
            title: "Native View Engine — Skia Desktop Shell".to_string(),
            width: 420.0,
            height: 780.0,
            scale_factor: 1.0,
            clear_color: ColorRgba::rgb(15, 23, 42),
            ws_url: Some(DEFAULT_WS_URL.to_string()),
            surface_id: SurfaceId::ROOT,
            show_hud: true,
            initial_debug_overlay_flags: 0,
            preferred_backend: GpuBackendKind::platform_preferred(),
            layout_engine: LayoutEngineChoice::Taffy,
            vsync: true,
            frame0_cache: None,
            presence: AppPresence::Standard,
            initial_color_scheme: None,
            initial_props: Vec::new(),
            disable_fast_launch: false,
            fast_launch_start_ns: 0,
        }
    }
}

/// Maps a `winit` window theme to NV's [`ColorScheme`].
#[inline]
pub const fn winit_theme_to_color_scheme(theme: winit::window::Theme) -> ColorScheme {
    match theme {
        winit::window::Theme::Light => ColorScheme::Light,
        winit::window::Theme::Dark => ColorScheme::Dark,
    }
}

/// Detects the current OS Light/Dark [`ColorScheme`] before a window is spawned.
///
/// Honors `NV_COLOR_SCHEME=dark|light` first (for deterministic headless captures & CI).
/// On macOS reads `NSUserDefaults.standardUserDefaults.stringForKey("AppleInterfaceStyle")`.
/// On other platforms defaults to [`ColorScheme::Light`] until `winit::window::Window::theme()`
/// reports the live window theme.
pub fn detect_os_color_scheme() -> ColorScheme {
    if let Ok(raw) = std::env::var("NV_COLOR_SCHEME") {
        if raw.eq_ignore_ascii_case("dark") {
            return ColorScheme::Dark;
        }
        if raw.eq_ignore_ascii_case("light") {
            return ColorScheme::Light;
        }
    }
    #[cfg(target_os = "macos")]
    {
        use objc2_foundation::{ns_string, NSUserDefaults};
        let defaults = NSUserDefaults::standardUserDefaults();
        if let Some(style) = defaults.stringForKey(ns_string!("AppleInterfaceStyle"))
            && style.to_string().eq_ignore_ascii_case("dark")
        {
            return ColorScheme::Dark;
        }
        ColorScheme::Light
    }
    #[cfg(not(target_os = "macos"))]
    {
        ColorScheme::Light
    }
}

/// Runtime interface for an NV app hosted inside [`DesktopSession`].
pub trait DesktopApp {
    /// Returns the monotonic generation counter (incremented on hot patches or `cdylib` reloads).
    fn generation(&self) -> u64;
    /// Renders `frame_id` and returns the encoded `NV02` wire frame bytes (empty if clean).
    fn render(&mut self, frame_id: FrameId) -> &[u8];
    /// Dispatches a validated input event batch to the app, returning `true` if state changed.
    fn dispatch_events(&mut self, events: ValidatedEvents<'_>) -> bool;
    /// Takes the close request of the last [`Self::dispatch_events`] (an unconsumed `Escape` /
    /// `GoBack` key down); [`DesktopSession`] routes it (`[INV:close-request-single-path]`).
    fn take_close_request(&mut self) -> bool { false }
    /// Takes the [`nativeview_abi::KeyOutcome`] of the last `KeyDown` of [`Self::dispatch_events`].
    fn take_key_outcome(&mut self) -> nativeview_abi::KeyOutcome { nativeview_abi::KeyOutcome::Consumed }
    /// Takes whether any listener called `EventCx::prevent_default()` during [`Self::dispatch_events`].
    fn take_default_prevented(&mut self) -> bool { false }
    /// Drains the W3C pointer capture requests of the last [`Self::dispatch_events`]
    /// (`RuntimeApp::drain_pointer_capture_requests`).
    fn drain_pointer_capture_requests(&mut self, _sink: &mut dyn FnMut(nativeview_engine::tracker::PointerCaptureRequest)) {}
    /// Forwards one binary `NV_HOT_PATCH` frame to the app's `NvDevApi::apply_hot_patch`.
    fn apply_hot_patch(&mut self, patch: &[u8]) -> bool;
    /// Reloads the app from a freshly built `cdylib` at `new_dylib_path`, forwarding `generation`,
    /// `base_generation`, and optional encoded `PlaceRemap` bytes.
    fn reload(&mut self, _new_dylib_path: &Path, _surface_id: SurfaceId, _generation: u64, _base_generation: u64, _place_remap: &[u8]) -> Result<u64, DesktopHostError> {
        Err(DesktopHostError::Reload("app does not support dylib reload".into()))
    }
    /// Measures the surface's intrinsic size under `constraints` (for content-sized flyouts).
    fn measure_surface(&mut self, _constraints: NvSizeConstraints) -> Option<NvIntrinsicSize> { None }
    /// Reloads this surface instance from an already-loaded shared [`nativeview_engine::NvAppModule`].
    fn reload_from_module(&mut self, _new_module: &nativeview_engine::NvAppModule, _base_generation: u64, _place_remap: &[u8]) -> Result<u64, DesktopHostError> { Ok(self.generation()) }
    /// Acknowledges that the most recently ingested frame has been presented to screen.
    fn ack_presented_frame(&mut self) {}
    /// Returns `true` when the app exposes the `NV_IFACE_HOST = 5` host service interface.
    fn has_host_interface(&self) -> bool { false }
    /// Returns `true` when the app exposes the Direct-First (`NV_IFACE_DIRECT_HOST = 6`) interface.
    fn has_direct_host_interface(&self) -> bool { false }
    /// Binds or detaches [`CoreHostServices`] on this app instance.
    fn bind_host_services(&mut self, _services: Option<Arc<CoreHostServices>>) -> bool { false }
    /// Dispatches a direct in-process [`DesktopHostEvent`] into the app.
    fn dispatch_host_event(&mut self, _event: &DesktopHostEvent) -> bool { false }
    /// Dispatches a canonical `NvHostEventBatch` (`NVHB` v1) byte buffer into the app.
    fn dispatch_host_batch(&mut self, _batch: &[u8]) -> bool { false }
    /// Drains queued Direct-First completions and push events, returning `true` if UI dirtied.
    fn drain_direct_host_events(&mut self) -> bool { false }
    /// Returns this app instance's host-service owner tag (`0` when unbound).
    fn host_owner_tag(&self) -> u64 { 0 }
    /// Returns this app instance's Direct-First [`nativeview_abi::SurfaceToken`].
    fn direct_surface_token(&self) -> nativeview_abi::SurfaceToken { nativeview_abi::SurfaceToken::NULL }
    /// Installs a thread-safe wake callback invoked when background async work becomes ready.
    fn install_wake_callback(&mut self, _wake: Arc<dyn Fn() + Send + Sync>) {}
    /// Polls pending background async work, returning `true` when state changed and needs re-render.
    fn poll_async_work(&mut self) -> bool { false }
    /// Returns `true` when a paired remote session has buffered frames awaiting ingestion.
    fn has_pending_remote_frame(&self) -> bool { false }
    /// Returns `true` when this app delivers queued remote wire frames instead of synchronous `render`.
    fn uses_queued_wire_frames(&self) -> bool { false }
    /// Pops the next queued remote `(is_keyframe, wire_bytes)` frame, if any.
    fn take_queued_wire_frame(&mut self) -> Option<(bool, Vec<u8>)> { None }
    /// Notifies a paired remote app that a queued wire frame was applied successfully.
    fn on_queued_wire_frame_applied(&mut self, _is_keyframe: bool) {}
    /// Notifies a paired remote app that applying a queued wire frame failed (triggers resync).
    fn on_queued_wire_frame_error(&mut self) {}
    /// Routes queued remote `DispatchOutcome` replies through `scene.dispatch_routing_close_request`.
    fn route_pending_remote_outcomes(&mut self, _scene: &nativeview_layout::LaidOutScene<nativeview_layout::DynLayoutEngine>, _key_scratch: &mut nativeview_abi::EventBatchBuf, _close_batch: &mut nativeview_abi::EventBatchBuf) -> bool { false }
    /// Returns an optional HUD status banner describing remote pairing connectivity.
    fn remote_status_banner(&self) -> Option<String> { None }
    /// Runs the app's own frame-clock work due at `now_ms` (`RuntimeApp::tick` / `NvFrameApi`: a
    /// surface-local gesture engine's long-press and double-tap deadlines); `true` when a render
    /// must follow. [`DesktopSession`] calls it only on the frame [`Self::tick_demand`] asked for.
    fn tick(&mut self, _now_ms: u64) -> bool { false }
    /// The frame the app needs next at `now_ms` ([`nativeview_engine::TickDemand::Idle`]: none).
    fn tick_demand(&self, _now_ms: u64) -> nativeview_engine::TickDemand { nativeview_engine::TickDemand::Idle }
    /// Binds (or unbinds when `None`) the session's [`nativeview_engine::SharedTickHooks`] so
    /// `NV_IFACE_TICK_HOOKS` cdylib hooks are driven by the compositor frame loop.
    fn bind_tick_hooks(&mut self, _hooks: Option<nativeview_engine::SharedTickHooks>) -> bool { false }
    /// Updates the host's ambient OS [`ColorScheme`] (`Light` / `Dark`) on this app.
    /// Returns `true` when the active scheme changed and the session should re-render.
    fn set_color_scheme(&mut self, _scheme: ColorScheme) -> bool { false }
    /// Applies the initial logical [`Viewport`] before Frame 0 (and after Tier-2 reload) for local
    /// apps (in-process and `cdylib`) that consume viewport layout events (`SizeClass`,
    /// `ContainerSize`).
    fn apply_initial_viewport(&mut self, _surface_id: SurfaceId, _viewport: Viewport) {}
    /// Synchronizes an in-process desktop session's active text measurer into the app.
    fn set_host_text_measurer(&mut self, _measurer: Option<nativeview_engine::HostTextMeasurer>) {}
    /// Returns where each of `nodes` comes from, with the places of its fields when `fields` is set.
    #[cfg(feature = "devtools")]
    fn origins_of(&self, nodes: &[nativeview_abi::NodeId], _fields: bool) -> Vec<nativeview_engine::devtools::NodeOrigin> {
        vec![nativeview_engine::devtools::NodeOrigin::default(); nodes.len()]
    }
    /// Returns the live `Signal -> Memo -> Effect -> Node` reactivity graph and flush timeline.
    #[cfg(feature = "devtools")]
    fn reactivity_graph(&self) -> nativeview_engine::devtools::ReactiveGraphWire {
        nativeview_engine::devtools::ReactiveGraphWire::default()
    }
    /// Opens, updates surroundings of, queries, or closes the in-app Component Page overlay.
    #[cfg(feature = "devtools")]
    fn component_page(
        &self,
        _req: &nativeview_engine::devtools::ComponentPageRequest,
    ) -> Result<nativeview_engine::devtools::ComponentPageStatus, String> {
        Err("component page requires a live app built with `origins`".to_owned())
    }
}

/// Writes a [`PixelBuffer`] to disk as a binary `P6` PPM image.
pub fn write_pixel_buffer_ppm(buf: &PixelBuffer, path: &Path) -> std::io::Result<()> {
    let mut out = Vec::with_capacity((buf.width() * buf.height() * 3) as usize + 32);
    out.extend_from_slice(format!("P6\n{} {}\n255\n", buf.width(), buf.height()).as_bytes());
    for y in 0..buf.height() {
        for x in 0..buf.width() {
            let (r, g, b) = buf.get_rgb(x, y).unwrap_or((0, 0, 0));
            out.push(r);
            out.push(g);
            out.push(b);
        }
    }
    std::fs::write(path, out)
}

/// Writes a [`PixelBuffer`] to disk as a standard RGB PNG image.
pub fn write_pixel_buffer_png(buf: &PixelBuffer, path: &Path) -> std::io::Result<()> {
    let (w, h) = (i32::try_from(buf.width()).unwrap_or(0), i32::try_from(buf.height()).unwrap_or(0));
    if w <= 0 || h <= 0 {
        return Err(std::io::Error::new(std::io::ErrorKind::InvalidInput, "empty PixelBuffer"));
    }
    let info = skia_safe::ImageInfo::new((w, h), skia_safe::ColorType::RGBA8888, skia_safe::AlphaType::Opaque, None);
    let img = skia_safe::images::raster_from_data(&info, skia_safe::Data::new_copy(&buf.to_rgba8()), (w as usize) * 4)
        .ok_or_else(|| std::io::Error::other("failed to wrap PixelBuffer for PNG encoding"))?;
    let encoded = img
        .encode(None, skia_safe::EncodedImageFormat::PNG, None)
        .ok_or_else(|| std::io::Error::other("Skia PNG encoder failed"))?;
    std::fs::write(path, encoded.as_bytes())
}

/// Writes a [`PixelBuffer`] as PNG when `path` has a `.png` extension, or binary `P6` PPM otherwise.
pub fn write_pixel_buffer_screenshot(buf: &PixelBuffer, path: &Path) -> std::io::Result<()> {
    if path.extension().and_then(|e| e.to_str()).is_some_and(|e| e.eq_ignore_ascii_case("png")) {
        write_pixel_buffer_png(buf, path)
    } else {
        write_pixel_buffer_ppm(buf, path)
    }
}

/// Opens a live cross-platform desktop preview window using `host_bridge`.
pub fn run_desktop_preview_with_bridge(dylib_path: PathBuf, options: DesktopPreviewOptions, host_bridge: Arc<dyn DesktopHostBridge>) -> Result<(), DesktopHostError> {
    let fast_launch = macos_fast_launch::MacosFastLaunch::take_or_begin(&options, None);
    nativeview_backend_skia::CosmicTextEngine::prewarm_shared();
    let mut host = DesktopWindowHost::new_with_bridge(dylib_path, options, host_bridge)?;
    host.attach_fast_launch(fast_launch);
    host.run()
}

/// Headlessly renders one frame of `dylib_path` using `host_bridge` and writes PNG or `P6` PPM.
pub fn render_headless_screenshot_with_bridge(dylib_path: PathBuf, options: DesktopPreviewOptions, screenshot_path: PathBuf, host_bridge: Arc<dyn DesktopHostBridge>) -> Result<(), DesktopHostError> {
    nativeview_backend_skia::CosmicTextEngine::prewarm_shared();
    let mut host = DesktopWindowHost::new_with_bridge(dylib_path, options, host_bridge)?;
    host.session_mut()?.write_screenshot(&screenshot_path)?;
    host.save_frame0_if_configured();
    Ok(())
}

/// Opens a live paired desktop preview window using `host_bridge`.
pub fn run_paired_desktop_preview_with_bridge(pair_config: PairConnectConfig, options: DesktopPreviewOptions, host_bridge: Arc<dyn DesktopHostBridge>) -> Result<(), DesktopHostError> {
    nativeview_backend_skia::CosmicTextEngine::prewarm_shared();
    DesktopWindowHost::new_paired_with_bridge(pair_config, options, host_bridge)?.run()
}

/// How long a paired headless screenshot waits for one more remote frame before it treats the
/// remote app as settled.
const PAIRED_SCREENSHOT_QUIET: std::time::Duration = std::time::Duration::from_millis(250);

/// Headlessly connects to a remote `nv pair` server using [`MinimalDesktopHostBridge`],
/// rasterizes the settled remote scene to PNG or `P6` PPM, and disconnects cleanly.
pub fn render_paired_headless_screenshot(pair_config: PairConnectConfig, options: DesktopPreviewOptions, screenshot_path: PathBuf) -> Result<(), DesktopHostError> {
    render_paired_headless_screenshot_with_bridge(pair_config, options, screenshot_path, MinimalDesktopHostBridge::new())
}

/// Headlessly connects to a remote `nv pair` server using `host_bridge`, rasterizes the settled
/// remote scene to PNG or `P6` PPM, and disconnects cleanly.
///
/// Frame 1 is what the remote app rendered before this client connected. The connection itself
/// changes the app (this host's viewport and host environment go upstream), so the screenshot
/// waits until the remote frames go quiet for [`PAIRED_SCREENSHOT_QUIET`], within the pair
/// config's initial frame timeout.
pub fn render_paired_headless_screenshot_with_bridge(pair_config: PairConnectConfig, options: DesktopPreviewOptions, screenshot_path: PathBuf, host_bridge: Arc<dyn DesktopHostBridge>) -> Result<(), DesktopHostError> {
    let deadline = std::time::Instant::now() + pair_config.initial_frame_timeout;
    let mut host = DesktopWindowHost::new_paired_with_bridge(pair_config, options, host_bridge)?;
    let session = host.session_mut()?;
    while std::time::Instant::now() < deadline && session.app_mut().wait_for_frame(PAIRED_SCREENSHOT_QUIET).is_ok() {
        session.ingest_frame()?;
    }
    session.write_screenshot(&screenshot_path)?;
    session.app_mut().disconnect();
    Ok(())
}
