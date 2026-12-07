//! Desktop Skia runner and headless CPU-Skia smoke verifier for `packages/modules/tv/example`.

use std::path::Path;

use nativeview_abi::FrameId;
use nativeview_app::ReactiveRuntimeApp;
use nativeview_backend_skia::SkiaBackend;
use nativeview_backend_skia_desktop::{
    has_non_uniform_pixels, press_test_id, render_node_interior,
    render_reactive_headless_screenshot_with_bridge, run_reactive_app, DesktopHostError,
    DesktopPreviewOptions, MinimalDesktopHostBridge,
};
use nativeview_ui::{AppBrand, Appearance, ThemeConfig};

use crate::app::TvShowcaseApp;
use crate::create_tv_surface;

/// Default desktop window width in logical pixels.
pub const WINDOW_WIDTH: u32 = 760;
/// Default desktop window height in logical pixels.
pub const WINDOW_HEIGHT: u32 = 680;

/// Summary produced by [`run_tv_smoke`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TvSmokeReport {
    pub rendered_non_blank: bool,
    pub dpad_pixels_distinct: bool,
    pub modal_pixels_distinct: bool,
    pub tizen_back_pixels_distinct: bool,
}

/// Default [`DesktopPreviewOptions`] for the interactive TV showcase window.
#[must_use]
pub fn tv_window_options() -> DesktopPreviewOptions {
    DesktopPreviewOptions {
        title: "NativeView TV Spatial Focus Showcase".to_owned(),
        width: WINDOW_WIDTH as f32,
        height: WINDOW_HEIGHT as f32,
        ws_url: None,
        show_hud: false,
        ..DesktopPreviewOptions::default()
    }
}

/// Runs a headless CPU-Skia verification pass driving `TvShowcaseApp` through D-Pad navigation,
/// modal focus trap activation, and Tizen Back dismissal, verifying distinct rendered pixels.
pub fn run_tv_smoke(screenshot_path: Option<&Path>) -> Result<TvSmokeReport, String> {
    let clear = ThemeConfig::new(AppBrand::Default)
        .resolve(Appearance::DARK)
        .surface
        .base;
    let mut app = ReactiveRuntimeApp::new(create_tv_surface());
    let mut skia = SkiaBackend::new();

    let initial_root = render_node_interior(
        app.surface_mut(),
        &mut skia,
        FrameId(1),
        WINDOW_WIDTH,
        WINDOW_HEIGHT,
        clear,
        "tv-showcase-root",
        0,
    )?;
    let initial_card = render_node_interior(
        app.surface_mut(),
        &mut skia,
        FrameId(2),
        WINDOW_WIDTH,
        WINDOW_HEIGHT,
        clear,
        "tv-inspector",
        0,
    )?;

    press_test_id(app.surface_mut(), "dpad-right")?;
    press_test_id(app.surface_mut(), "dpad-down")?;
    let dpad_card = render_node_interior(
        app.surface_mut(),
        &mut skia,
        FrameId(3),
        WINDOW_WIDTH,
        WINDOW_HEIGHT,
        clear,
        "tv-inspector",
        0,
    )?;

    press_test_id(app.surface_mut(), "action-toggle-modal")?;
    let modal_card = render_node_interior(
        app.surface_mut(),
        &mut skia,
        FrameId(4),
        WINDOW_WIDTH,
        WINDOW_HEIGHT,
        clear,
        "tv-inspector",
        0,
    )?;

    press_test_id(app.surface_mut(), "probe-tizen-back")?;
    let dismissed_card = render_node_interior(
        app.surface_mut(),
        &mut skia,
        FrameId(5),
        WINDOW_WIDTH,
        WINDOW_HEIGHT,
        clear,
        "tv-inspector",
        0,
    )?;

    if let Some(path) = screenshot_path {
        render_reactive_headless_screenshot_with_bridge(
            tv_window_options(),
            path.to_path_buf(),
            MinimalDesktopHostBridge::new(),
            TvShowcaseApp::new,
        )
        .map_err(|err| format!("write screenshot {}: {err}", path.display()))?;
    }

    Ok(TvSmokeReport {
        rendered_non_blank: has_non_uniform_pixels(&initial_root.rgba),
        dpad_pixels_distinct: dpad_card.rgba != initial_card.rgba,
        modal_pixels_distinct: modal_card.rgba != dpad_card.rgba,
        tizen_back_pixels_distinct: dismissed_card.rgba != modal_card.rgba,
    })
}

/// Launches the interactive Desktop Skia window hosting `TvShowcaseApp`.
pub fn run_tv_desktop() -> Result<(), DesktopHostError> {
    run_reactive_app(tv_window_options(), TvShowcaseApp::new)
}
