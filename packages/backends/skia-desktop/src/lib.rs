#![cfg_attr(doctest, doc = include_str!("../README.md"))]
//! Reusable, module-free Skia desktop windowing, GPU swapchain presentation, input/IME/scroll/drag
//! routing, 2-tier WebSocket hot reload, and Frame-0 persistence runtime (`winit` +
//! `nativeview-backend-skia`).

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
pub mod text_exchange;

pub use app::{adapters as app_adapters, hot_reload_client, hot_slot as hot_app_slot};
pub use host::{bridge as host_bridge, core_services, multi_window, window_host};
pub use pointer::helpers::cursor_kind_to_winit;
pub use surface::{physical_size, recovery};

pub(crate) use drag::os as drag_os;
pub(crate) use key::{code as key_code, routing as key_routing};
pub(crate) use pointer::helpers as pointer_helpers;
pub(crate) use scroll::input as scroll_input;
pub(crate) use session::raster as session_raster;
#[cfg(target_os = "macos")]
pub(crate) use surface::iosurface_presenter;
pub(crate) use surface::{macos_observers, vsync};

use std::fmt;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use nativeview_abi::{
    ColorRgba, FrameId, NvIntrinsicSize, NvSizeConstraints, SurfaceId, ValidatedEvents,
};
use nativeview_backend_skia::gpu::GpuBackendKind;
use nativeview_backend_skia::PixelBuffer;
use nativeview_engine::loader::LoaderError;
use nativeview_engine::{BackendError, Frame0Miss, PersistenceError};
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
pub use debug_overlay::{DebugOverlayHost, NoopDebugOverlay};
pub use host_bridge::{
    resolve_surface_token, scale_to_x100, CoreHostServices, DesktopCloseAction, DesktopHostBridge,
    DesktopHostEvent, DesktopSceneCommand, DesktopSurfaceRole, MinimalDesktopHostBridge,
    SlotHostBinding, SurfaceOpenRequest,
};
pub use hot_app_slot::HotAppSlot;
pub use hot_reload_client::HotReloadClient;
pub use macos_bundle::{detect_macos_bundle, parse_presence_str, BundleDefaults};
pub use multi_window::{HostWakeEvent, SurfaceWindow};
pub use nativeview_wire::PairConnectConfig;
pub use session::{
    new_shell_skia_replica_with_layout, DesktopSession, OffscreenMode, ShellSkiaBackend,
};
pub use surface::vsync::VsyncPacerFactory;
pub use text_exchange::{default_text_exchange, InMemoryTextExchange, TextExchange};
pub use window_host::DesktopWindowHost;

pub const DEFAULT_WS_URL: &str = "ws://127.0.0.1:8089";

#[derive(Debug)]
pub enum DesktopHostError {
    Loader(LoaderError),
    Backend(BackendError),
    Frame0(Frame0Miss),
    Persistence(PersistenceError),
    Io(std::io::Error),
    Pairing(String),
    EventLoop(String),
    Window(String),
    Surface(String),
    Reload(String),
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

impl From<LoaderError> for DesktopHostError {
    fn from(value: LoaderError) -> Self {
        Self::Loader(value)
    }
}

impl From<BackendError> for DesktopHostError {
    fn from(value: BackendError) -> Self {
        Self::Backend(value)
    }
}

impl From<Frame0Miss> for DesktopHostError {
    fn from(value: Frame0Miss) -> Self {
        Self::Frame0(value)
    }
}

impl From<PersistenceError> for DesktopHostError {
    fn from(value: PersistenceError) -> Self {
        Self::Persistence(value)
    }
}

impl From<std::io::Error> for DesktopHostError {
    fn from(value: std::io::Error) -> Self {
        Self::Io(value)
    }
}

/// Pluggable layout engine selected by `--layout <taffy|yoga>`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum LayoutEngineChoice {
    #[default]
    Taffy,
    Yoga,
}

impl LayoutEngineChoice {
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

    pub fn build_layout_engine(self) -> Result<DynLayoutEngine, DesktopHostError> {
        self.build_layout_engine_with(None)
    }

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
    pub title: String,
    pub width: f32,
    pub height: f32,
    pub scale_factor: f32,
    pub clear_color: ColorRgba,
    pub ws_url: Option<String>,
    pub surface_id: SurfaceId,
    pub show_hud: bool,
    pub initial_debug_overlay_flags: u8,
    pub preferred_backend: GpuBackendKind,
    pub layout_engine: LayoutEngineChoice,
    pub vsync: bool,
    pub frame0_path: Option<PathBuf>,
    pub presence: AppPresence,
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
            frame0_path: None,
            presence: AppPresence::Standard,
        }
    }
}

/// Runtime interface for an NV app hosted inside [`DesktopSession`].
pub trait DesktopApp {
    fn generation(&self) -> u64;
    fn render(&mut self, frame_id: FrameId) -> &[u8];
    fn dispatch_events(&mut self, events: ValidatedEvents<'_>) -> bool;
    /// Takes the close request of the last [`Self::dispatch_events`] (an unconsumed `Escape` /
    /// `GoBack` key down); [`DesktopSession`] routes it (`[INV:close-request-single-path]`).
    fn take_close_request(&mut self) -> bool {
        false
    }
    /// Takes whether the last `KeyDown` of [`Self::dispatch_events`] went unconsumed.
    fn take_unconsumed_key(&mut self) -> bool {
        false
    }
    /// Drains the W3C pointer capture requests of the last [`Self::dispatch_events`]
    /// (`RuntimeApp::drain_pointer_capture_requests`).
    fn drain_pointer_capture_requests(
        &mut self,
        _sink: &mut dyn FnMut(nativeview_engine::tracker::PointerCaptureRequest),
    ) {
    }
    /// Forwards one binary `NV_HOT_PATCH` frame to the app's `NvDevApi::apply_hot_patch`.
    fn apply_hot_patch(&mut self, patch: &[u8]) -> bool;
    fn reload(
        &mut self,
        new_dylib_path: &Path,
        surface_id: SurfaceId,
    ) -> Result<u64, DesktopHostError>;

    fn measure_surface(&mut self, _constraints: NvSizeConstraints) -> Option<NvIntrinsicSize> {
        None
    }

    fn reload_from_module(
        &mut self,
        _new_module: &nativeview_engine::NvAppModule,
    ) -> Result<u64, DesktopHostError> {
        Ok(self.generation())
    }

    fn ack_presented_frame(&mut self) {}

    fn has_host_interface(&self) -> bool {
        false
    }

    fn has_direct_host_interface(&self) -> bool {
        false
    }

    fn bind_host_services(&mut self, _services: Option<Arc<CoreHostServices>>) -> bool {
        false
    }

    fn dispatch_host_event(&mut self, _event: &DesktopHostEvent) -> bool {
        false
    }

    fn dispatch_host_batch(&mut self, _batch: &[u8]) -> bool {
        false
    }

    fn drain_direct_host_events(&mut self) -> bool {
        false
    }

    fn host_owner_tag(&self) -> u64 {
        0
    }

    fn direct_surface_token(&self) -> nativeview_abi::SurfaceToken {
        nativeview_abi::SurfaceToken::NULL
    }

    fn install_wake_callback(&mut self, _wake: Arc<dyn Fn() + Send + Sync>) {}

    fn poll_async_work(&mut self) -> bool {
        false
    }

    fn has_pending_remote_frame(&self) -> bool {
        false
    }

    fn uses_queued_wire_frames(&self) -> bool {
        false
    }

    fn take_queued_wire_frame(&mut self) -> Option<(bool, Vec<u8>)> {
        None
    }

    fn on_queued_wire_frame_applied(&mut self, _is_keyframe: bool) {}

    fn on_queued_wire_frame_error(&mut self) {}

    fn remote_status_banner(&self) -> Option<String> {
        None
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
    let is_png = path
        .extension()
        .and_then(|e| e.to_str())
        .is_some_and(|ext| ext.eq_ignore_ascii_case("png"));
    if is_png {
        write_pixel_buffer_png(buf, path)
    } else {
        write_pixel_buffer_ppm(buf, path)
    }
}

/// Opens a live cross-platform desktop preview window using `host_bridge`.
pub fn run_desktop_preview_with_bridge(
    dylib_path: PathBuf,
    options: DesktopPreviewOptions,
    host_bridge: Arc<dyn DesktopHostBridge>,
) -> Result<(), DesktopHostError> {
    let host = DesktopWindowHost::new_with_bridge(dylib_path, options, host_bridge)?;
    host.run()
}

/// Headlessly renders one frame of `dylib_path` using `host_bridge` and writes PNG or `P6` PPM.
pub fn render_headless_screenshot_with_bridge(
    dylib_path: PathBuf,
    options: DesktopPreviewOptions,
    screenshot_path: PathBuf,
    host_bridge: Arc<dyn DesktopHostBridge>,
) -> Result<(), DesktopHostError> {
    let mut host = DesktopWindowHost::new_with_bridge(dylib_path, options, host_bridge)?;
    host.session_mut().write_screenshot(&screenshot_path)?;
    host.save_frame0_if_configured();
    Ok(())
}

/// Opens a live paired desktop preview window using `host_bridge`.
pub fn run_paired_desktop_preview_with_bridge(
    pair_config: PairConnectConfig,
    options: DesktopPreviewOptions,
    host_bridge: Arc<dyn DesktopHostBridge>,
) -> Result<(), DesktopHostError> {
    let host = DesktopWindowHost::new_paired_with_bridge(pair_config, options, host_bridge)?;
    host.run()
}

/// Headlessly connects to a remote `nv pair` server using [`MinimalDesktopHostBridge`],
/// rasterizes Frame 1 to PNG or `P6` PPM, and disconnects cleanly.
pub fn render_paired_headless_screenshot(
    pair_config: PairConnectConfig,
    options: DesktopPreviewOptions,
    screenshot_path: PathBuf,
) -> Result<(), DesktopHostError> {
    render_paired_headless_screenshot_with_bridge(
        pair_config,
        options,
        screenshot_path,
        MinimalDesktopHostBridge::new(),
    )
}

/// Headlessly connects to a remote `nv pair` server using `host_bridge`, rasterizes Frame 1 to
/// PNG or `P6` PPM, and disconnects cleanly.
pub fn render_paired_headless_screenshot_with_bridge(
    pair_config: PairConnectConfig,
    options: DesktopPreviewOptions,
    screenshot_path: PathBuf,
    host_bridge: Arc<dyn DesktopHostBridge>,
) -> Result<(), DesktopHostError> {
    let mut host = DesktopWindowHost::new_paired_with_bridge(pair_config, options, host_bridge)?;
    host.session_mut().write_screenshot(&screenshot_path)?;
    host.session_mut().app_mut().disconnect();
    Ok(())
}
