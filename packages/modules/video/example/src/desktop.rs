//! Desktop Skia window runner and headless CPU-Skia smoke verifier using pure-spec
//! `MemoryVideo` over Direct-FFI (`OwnedHostOps<NvModVideoHostOps>`) so the standalone
//! showcase crate never links OS ObjC/C cores (`os_native_features_stay_opt_in_and_isolated_from_app_dylibs`).

use std::path::Path;
use std::sync::Arc;

use nativeview_abi::{FrameId, NvModStatus, OwnedHostOps, SurfaceId};
use nativeview_app::ReactiveRuntimeApp;
use nativeview_backend_skia::SkiaBackend;
use nativeview_backend_skia_desktop::{
    has_non_uniform_pixels, press_test_id, render_node_interior,
    render_reactive_headless_screenshot_with_bridge, run_reactive_app_with_bridge,
    CoreHostServices, DesktopHostBridge, DesktopHostError, DesktopPreviewOptions,
};
use nativeview_tables::tables::TextContent;
use nativeview_tables::TestIdExt;
use nativeview_ui::{AppBrand, Appearance, ThemeConfig};
use nativeview_video::{
    box_video_host_ops, MemoryVideo, NvModVideoHostOps, VideoPlaybackState,
};
use nv_runtime::direct::DirectHostPump;
use nv_runtime::nv_runtime_direct_event_sink;

use crate::app::VideoShowcaseApp;

/// Default desktop window width in logical pixels.
pub const WINDOW_WIDTH: u32 = 780;
/// Default desktop window height in logical pixels.
pub const WINDOW_HEIGHT: u32 = 800;

/// Pure-spec [`DesktopHostBridge`] registering [`MemoryVideo`] into the process Direct-FFI
/// ops table (`NV_MOD_VIDEO_SERVICE_ID = 0x001C`) and unregistering cleanly on drop.
pub struct VideoDesktopBridge {
    core: Arc<CoreHostServices>,
    backend: Arc<MemoryVideo>,
    _video_ops: OwnedHostOps<NvModVideoHostOps>,
}

impl Drop for VideoDesktopBridge {
    fn drop(&mut self) {
        self.backend.set_event_sink(None);
    }
}

impl VideoDesktopBridge {
    /// Creates a pure-spec bridge backed by a fresh [`MemoryVideo`], returning the exact
    /// [`NvModStatus`] if global Direct-FFI ops registration fails.
    pub fn try_new() -> Result<Self, NvModStatus> {
        Self::try_with_backend(Arc::new(MemoryVideo::new()))
    }

    /// Creates a bridge backed by an explicit [`MemoryVideo`] instance, returning the exact
    /// [`NvModStatus`] if global Direct-FFI ops registration fails.
    pub fn try_with_backend(backend: Arc<MemoryVideo>) -> Result<Self, NvModStatus> {
        let ops = box_video_host_ops(Arc::clone(&backend));
        let status = ops.register_global();
        if !status.is_ok() {
            return Err(status);
        }
        backend.set_event_sink(Some(nv_runtime_direct_event_sink()));
        Ok(Self {
            core: CoreHostServices::new(),
            backend,
            _video_ops: ops,
        })
    }

    /// Returns the underlying [`MemoryVideo`] backend.
    #[must_use]
    pub fn backend(&self) -> &Arc<MemoryVideo> {
        &self.backend
    }
}

impl DesktopHostBridge for VideoDesktopBridge {
    fn core_services(&self) -> &Arc<CoreHostServices> {
        &self.core
    }
}

/// Summary produced by [`run_video_smoke`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct VideoSmokeReport {
    pub rendered_non_blank: bool,
    pub inspector_pixels_distinct: bool,
    pub playback_controls_ok: bool,
    pub invalid_inputs_rejected: bool,
    pub session_closed_cleanly: bool,
    pub push_events_delivered: bool,
}

fn read_video_text(app: &ReactiveRuntimeApp, test_id: &str) -> Result<String, String> {
    let store = app.surface().store();
    let id = store
        .find_by_test_id(test_id)
        .ok_or_else(|| format!("missing {test_id}"))?;
    Ok(store
        .try_row::<TextContent>(id)
        .map(|row| row.text().to_owned())
        .unwrap_or_default())
}

/// Executes a headless CPU-Skia verification pass against [`VideoDesktopBridge`], verifying
/// non-blank paint, cropped inspector-card pixel diffs, playback controls, live push events,
/// invalid URI & rate rejections (`InvalidArg`), and clean session closure.
pub fn run_video_smoke(screenshot_path: Option<&Path>) -> Result<VideoSmokeReport, String> {
    let clear = ThemeConfig::new(AppBrand::Default)
        .resolve(Appearance::DARK)
        .surface
        .base;

    let (
        inspector_pixels_distinct,
        playback_controls_ok,
        invalid_inputs_rejected,
        session_closed_cleanly,
        push_events_delivered,
    ) = {
        let bridge = VideoDesktopBridge::try_new()
            .map_err(|st| format!("VideoDesktopBridge register_global failed: {st:?}"))?;
        let mut pump = DirectHostPump::new();
        let mut app = ReactiveRuntimeApp::from_view(SurfaceId::ROOT, VideoShowcaseApp::new);
        let _ = app.bind_direct_host_sync(Some(pump.env()));

        let mut skia = SkiaBackend::new();
        let root_shot = render_node_interior(
            app.surface_mut(),
            &mut skia,
            FrameId(1),
            WINDOW_WIDTH,
            WINDOW_HEIGHT,
            clear,
            "video-showcase-root",
            0,
        )?;
        if !has_non_uniform_pixels(&root_shot.rgba) {
            return Err("video showcase root rendered uniform/blank pixels".to_owned());
        }

        let initial_card = render_node_interior(
            app.surface_mut(),
            &mut skia,
            FrameId(2),
            WINDOW_WIDTH,
            WINDOW_HEIGHT,
            clear,
            "video-inspector-card",
            2,
        )?;
        if !has_non_uniform_pixels(&initial_card.rgba) {
            return Err("video inspector card rendered uniform/blank pixels".to_owned());
        }

        press_test_id(app.surface_mut(), "btn-create-session")?;
        press_test_id(app.surface_mut(), "btn-play")?;
        press_test_id(app.surface_mut(), "btn-seek-15s")?;
        press_test_id(app.surface_mut(), "btn-volume-half")?;
        press_test_id(app.surface_mut(), "btn-toggle-muted")?;
        press_test_id(app.surface_mut(), "btn-toggle-looping")?;
        press_test_id(app.surface_mut(), "btn-rate-150")?;
        press_test_id(app.surface_mut(), "fit-cover")?;
        let _ = pump.drain(&mut app);

        let mid_card = render_node_interior(
            app.surface_mut(),
            &mut skia,
            FrameId(3),
            WINDOW_WIDTH,
            WINDOW_HEIGHT,
            clear,
            "video-inspector-card",
            2,
        )?;
        let inspector_pixels_distinct = mid_card.rgba != initial_card.rgba;
        let events_text = read_video_text(&app, "video-events-readout")?;
        let push_events_delivered =
            events_text.contains("Push Events:") && !events_text.contains("Push Events: 0");

        let playback_controls_ok = bridge.backend().session_info(1).is_some_and(|info| {
            info.snapshot.state == VideoPlaybackState::Playing
                && info.snapshot.position_ms == 15_000
                && (info.snapshot.volume - 0.5).abs() < 1e-6
                && !info.snapshot.muted
                && info.snapshot.looping
                && (info.snapshot.playback_rate - 1.5).abs() < 1e-6
        });

        press_test_id(app.surface_mut(), "preset-js")?;
        press_test_id(app.surface_mut(), "btn-set-source")?;
        let _ = render_node_interior(
            app.surface_mut(),
            &mut skia,
            FrameId(4),
            WINDOW_WIDTH,
            WINDOW_HEIGHT,
            clear,
            "video-inspector-card",
            2,
        )?;
        let js_err = read_video_text(&app, "video-error-readout")?;

        press_test_id(app.surface_mut(), "btn-rate-zero")?;
        let _ = render_node_interior(
            app.surface_mut(),
            &mut skia,
            FrameId(5),
            WINDOW_WIDTH,
            WINDOW_HEIGHT,
            clear,
            "video-inspector-card",
            2,
        )?;
        let rate_err = read_video_text(&app, "video-error-readout")?;
        let invalid_inputs_rejected =
            js_err.contains("InvalidArg") && rate_err.contains("InvalidArg");

        press_test_id(app.surface_mut(), "btn-pause")?;
        press_test_id(app.surface_mut(), "btn-close-session")?;
        let _ = pump.drain(&mut app);
        let _ = render_node_interior(
            app.surface_mut(),
            &mut skia,
            FrameId(6),
            WINDOW_WIDTH,
            WINDOW_HEIGHT,
            clear,
            "video-inspector-card",
            2,
        )?;
        let session_closed_cleanly = bridge.backend().session_count() == 0;

        let _ = app.bind_direct_host_sync(None);
        (
            inspector_pixels_distinct,
            playback_controls_ok,
            invalid_inputs_rejected,
            session_closed_cleanly,
            push_events_delivered,
        )
    };

    if !inspector_pixels_distinct
        || !playback_controls_ok
        || !invalid_inputs_rejected
        || !session_closed_cleanly
        || !push_events_delivered
    {
        return Err(format!(
            "video smoke invariant failed: inspector_diff={inspector_pixels_distinct} playback={playback_controls_ok} invalid={invalid_inputs_rejected} closed={session_closed_cleanly} push_events={push_events_delivered}"
        ));
    }

    if let Some(path) = screenshot_path {
        let shot_bridge = VideoDesktopBridge::try_new()
            .map_err(|st| format!("register screenshot video Direct-FFI ops: {st:?}"))?;
        render_reactive_headless_screenshot_with_bridge(
            video_window_options(),
            path.to_path_buf(),
            Arc::new(shot_bridge),
            VideoShowcaseApp::new,
        )
        .map_err(|err| format!("write screenshot {}: {err}", path.display()))?;
    }

    Ok(VideoSmokeReport {
        rendered_non_blank: true,
        inspector_pixels_distinct,
        playback_controls_ok,
        invalid_inputs_rejected,
        session_closed_cleanly,
        push_events_delivered,
    })
}

/// Default [`DesktopPreviewOptions`] for the interactive Video desktop showcase window.
#[must_use]
pub fn video_window_options() -> DesktopPreviewOptions {
    DesktopPreviewOptions {
        title: "NativeView Video Showcase".to_owned(),
        width: WINDOW_WIDTH as f32,
        height: WINDOW_HEIGHT as f32,
        ws_url: None,
        show_hud: false,
        ..DesktopPreviewOptions::default()
    }
}

/// Launches the live interactive Skia desktop window backed by [`VideoDesktopBridge`].
pub fn run_video_desktop() -> Result<(), DesktopHostError> {
    let bridge = VideoDesktopBridge::try_new().map_err(|st| {
        DesktopHostError::Surface(format!("register video Direct-FFI ops: {st:?}"))
    })?;
    run_reactive_app_with_bridge(
        video_window_options(),
        Arc::new(bridge),
        VideoShowcaseApp::new,
    )
}
