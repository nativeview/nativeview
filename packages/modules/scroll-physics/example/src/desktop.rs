//! Desktop Skia window runner and deterministic headless CPU-Skia smoke verifier for the
//! `nativeview-scroll-physics` showcase.

use std::path::Path;
use std::sync::Arc;

use nativeview_abi::{ColorRgba, FrameId, SurfaceId};
use nativeview_app::ReactiveRuntimeApp;
use nativeview_backend_skia::SkiaBackend;
use nativeview_backend_skia_desktop::{
    CoreHostServices, DesktopHostBridge, DesktopHostError, DesktopPreviewOptions,
    DesktopWindowHost, ShellSkiaBackend, has_non_uniform_pixels, press_test_id,
    render_reactive_headless_screenshot_with_bridge, render_surface_rgba,
};
use nativeview_layout::ScrollInputKind;
use nativeview_scroll_physics::{
    ScrollPhysics, install_platform_scroll_physics, rubber_band_forward,
};
use nativeview_tables::TestIdExt;
use nativeview_tables::tables::TextContent;
use nativeview_view::ReactiveSurface;

use crate::app::ShowcaseApp;
use crate::state::{OVERSCROLL_PULL_PT, ProfilePreset, ProfileShowcase, SnapPreset, VIEWPORT_HEIGHT};

/// Default desktop window width in logical pixels.
pub const WINDOW_WIDTH: u32 = 920;
/// Default desktop window height in logical pixels.
pub const WINDOW_HEIGHT: u32 = 620;

const CLEAR_COLOR: ColorRgba = ColorRgba::rgb(11, 17, 32);

/// [`DesktopHostBridge`] installing [`install_platform_scroll_physics`] on every Skia desktop surface.
pub struct ScrollPhysicsDesktopBridge {
    core: Arc<CoreHostServices>,
}

impl Default for ScrollPhysicsDesktopBridge {
    fn default() -> Self {
        Self::new()
    }
}

impl ScrollPhysicsDesktopBridge {
    /// Creates a bridge wired with `CoreHostServices`.
    #[must_use]
    pub fn new() -> Self {
        Self {
            core: CoreHostServices::new(),
        }
    }
}

impl DesktopHostBridge for ScrollPhysicsDesktopBridge {
    fn core_services(&self) -> &Arc<CoreHostServices> {
        &self.core
    }

    fn configure_backend(&self, backend: &mut ShellSkiaBackend) {
        install_platform_scroll_physics(backend.layout_tree_mut().scene_mut());
    }
}

/// Summary produced by [`run_headless_smoke`].
#[derive(Debug, Clone, PartialEq)]
pub struct SmokeReport {
    pub profiles_verified: usize,
    pub snaps_verified: usize,
    pub profile_switch_diff_pixels: usize,
    pub fling_snap_diff_pixels: usize,
    pub overscroll_diff_pixels: usize,
    pub live_scroll_offset_y: f32,
}

fn count_diff_pixels(a: &[u8], b: &[u8]) -> usize {
    if a.len() != b.len() {
        return 0;
    }
    a.as_chunks::<4>()
        .0
        .iter()
        .zip(b.as_chunks::<4>().0.iter())
        .filter(|(pa, pb)| pa != pb)
        .count()
}

fn text_of(surface: &ReactiveSurface, test_id: &str) -> Result<String, String> {
    let id = surface
        .store()
        .find_by_test_id(test_id)
        .ok_or_else(|| format!("missing test_id '{test_id}'"))?;
    let row = surface
        .store()
        .try_row::<TextContent>(id)
        .ok_or_else(|| format!("missing TextContent for '{test_id}'"))?;
    Ok(row.text().to_owned())
}

/// Default [`DesktopPreviewOptions`] for the interactive desktop showcase window.
#[must_use]
pub fn default_window_options() -> DesktopPreviewOptions {
    DesktopPreviewOptions {
        title: "NativeView Scroll Physics Showcase".to_owned(),
        width: WINDOW_WIDTH as f32,
        height: WINDOW_HEIGHT as f32,
        ws_url: None,
        show_hud: false,
        ..DesktopPreviewOptions::default()
    }
}

/// Runs deterministic CPU-Skia pixel, `nv.scroll_physics` table override, solver telemetry, and
/// live `install_platform_scroll_physics` scroll-chain verification.
pub fn run_headless_smoke(screenshot: Option<&Path>) -> Result<SmokeReport, String> {
    let mut surface = ReactiveSurface::new(SurfaceId::ROOT, ShowcaseApp::new);
    let mut backend = SkiaBackend::new();
    install_platform_scroll_physics(backend.layout_tree_mut().scene_mut());

    let mut frame_n = 1u64;
    let mut next_frame = || {
        let f = FrameId(frame_n);
        frame_n += 1;
        f
    };

    // 1. Initial render must be non-uniform and display Apple + DetentSnap fling result (420.0 pt).
    let apple_detent_rgba = render_surface_rgba(
        &mut surface,
        &mut backend,
        next_frame(),
        WINDOW_WIDTH,
        WINDOW_HEIGHT,
        CLEAR_COLOR,
    )?;
    if !has_non_uniform_pixels(&apple_detent_rgba) {
        return Err("initial Skia output is uniform/blank".to_owned());
    }
    let init_offset = text_of(&surface, "telemetry-offset")?;
    if !init_offset.contains("420.0 pt") {
        return Err(format!("expected initial DetentSnap offset 420.0 pt, got '{init_offset}'"));
    }

    // 2. Switch across all 4 platform profiles and verify `nv.scroll_physics` overrides + pixel diff.
    let mut windows_rgba = Vec::new();
    for profile in ProfilePreset::ALL {
        press_test_id(&mut surface, profile.test_id())?;
        let rgba = render_surface_rgba(
            &mut surface,
            &mut backend,
            next_frame(),
            WINDOW_WIDTH,
            WINDOW_HEIGHT,
            CLEAR_COLOR,
        )?;
        if !has_non_uniform_pixels(&rgba) {
            return Err(format!("blank Skia output for profile {profile:?}"));
        }
        let scroll_id = surface
            .store()
            .find_by_test_id("showcase-scroll")
            .ok_or_else(|| "missing showcase-scroll".to_owned())?;
        let sp = surface
            .store()
            .try_row::<ScrollPhysics>(scroll_id)
            .ok_or_else(|| "missing nv.scroll_physics row on showcase-scroll".to_owned())?;
        if sp.boundary() != profile.boundary_mode() {
            return Err(format!(
                "profile {profile:?} boundary mismatch: expected {:?}, got {:?}",
                profile.boundary_mode(),
                sp.boundary()
            ));
        }
        if profile == ProfilePreset::Windows {
            let win_snap = text_of(&surface, "telemetry-snap")?;
            if !win_snap.contains("180.0 pt") {
                return Err(format!(
                    "expected Windows DetentSnap target 180.0 pt, got '{win_snap}'"
                ));
            }
            windows_rgba = rgba;
        }
    }
    let profile_switch_diff_pixels = count_diff_pixels(&apple_detent_rgba, &windows_rgba);
    if profile_switch_diff_pixels < 128 {
        return Err(format!(
            "Apple vs Windows profile switch pixel diff too small ({profile_switch_diff_pixels})"
        ));
    }

    // 3. Reset, then trigger Fling Down +1200 across all 4 snap policies under Apple.
    press_test_id(&mut surface, ProfilePreset::Apple.test_id())?;
    press_test_id(&mut surface, "action-reset")?;
    let reset_rgba = render_surface_rgba(
        &mut surface,
        &mut backend,
        next_frame(),
        WINDOW_WIDTH,
        WINDOW_HEIGHT,
        CLEAR_COLOR,
    )?;
    if text_of(&surface, "telemetry-offset")? != "0.0 pt" {
        return Err("Reset did not zero telemetry-offset".to_owned());
    }

    let mut page_fling_rgba = Vec::new();
    for snap in SnapPreset::ALL {
        press_test_id(&mut surface, "action-reset")?;
        press_test_id(&mut surface, snap.test_id())?;
        press_test_id(&mut surface, "action-fling-down")?;
        let rgba = render_surface_rgba(
            &mut surface,
            &mut backend,
            next_frame(),
            WINDOW_WIDTH,
            WINDOW_HEIGHT,
            CLEAR_COLOR,
        )?;
        let snap_txt = text_of(&surface, "telemetry-snap")?;
        let expected_snap = match snap {
            SnapPreset::Free => "Free",
            SnapPreset::Page => "600.0 pt",
            SnapPreset::FixedExtent => "576.0 pt",
            SnapPreset::Detent => "420.0 pt",
        };
        if snap_txt != expected_snap {
            return Err(format!(
                "snap {snap:?}: expected '{expected_snap}', got '{snap_txt}'"
            ));
        }
        if snap == SnapPreset::Page {
            page_fling_rgba = rgba;
        }
    }
    let fling_snap_diff_pixels = count_diff_pixels(&reset_rgba, &page_fling_rgba);
    if fling_snap_diff_pixels < 256 {
        return Err(format!(
            "Reset vs Fling+PageSnap pixel diff too small ({fling_snap_diff_pixels})"
        ));
    }

    // 4. Overscroll Pull +160: Apple RubberBandBoundary vs Android ClampBoundary.
    press_test_id(&mut surface, ProfilePreset::Apple.test_id())?;
    press_test_id(&mut surface, "action-overscroll")?;
    let apple_ov_rgba = render_surface_rgba(
        &mut surface,
        &mut backend,
        next_frame(),
        WINDOW_WIDTH,
        WINDOW_HEIGHT,
        CLEAR_COLOR,
    )?;
    let expected_rb = format!("{:.1} pt", rubber_band_forward(OVERSCROLL_PULL_PT, VIEWPORT_HEIGHT));
    let apple_ov_txt = text_of(&surface, "telemetry-overscroll")?;
    if apple_ov_txt != expected_rb {
        return Err(format!(
            "expected Apple overscroll '{expected_rb}', got '{apple_ov_txt}'"
        ));
    }
    press_test_id(&mut surface, ProfilePreset::Android.test_id())?;
    let android_ov_rgba = render_surface_rgba(
        &mut surface,
        &mut backend,
        next_frame(),
        WINDOW_WIDTH,
        WINDOW_HEIGHT,
        CLEAR_COLOR,
    )?;
    let android_ov_txt = text_of(&surface, "telemetry-overscroll")?;
    if android_ov_txt != "0.0 pt" {
        return Err(format!(
            "expected Android ClampBoundary overscroll '0.0 pt', got '{android_ov_txt}'"
        ));
    }
    let overscroll_diff_pixels = count_diff_pixels(&apple_ov_rgba, &android_ov_rgba);
    if overscroll_diff_pixels < 128 {
        return Err(format!(
            "Apple vs Android overscroll pixel diff too small ({overscroll_diff_pixels})"
        ));
    }

    // 5. Exercise the live `showcase-scroll` container through `install_platform_scroll_physics`.
    let scroll_id = surface
        .store()
        .find_by_test_id("showcase-scroll")
        .ok_or_else(|| "missing showcase-scroll".to_owned())?;
    let chain = backend.apply_scroll_chain(
        surface.store(),
        scroll_id,
        0.0,
        120.0,
        ScrollInputKind::DiscreteLines,
    );
    if !chain.any_visual_changed {
        return Err("apply_scroll_chain did not move showcase-scroll".to_owned());
    }
    for _ in 0..120 {
        let (active, _) = backend.step_scroll_physics(surface.store(), 1.0 / 60.0);
        if !active {
            break;
        }
    }
    let live_scroll_offset_y = backend.scroll_offset(scroll_id).1;
    if (live_scroll_offset_y - 120.0).abs() > 1.0 {
        return Err(format!(
            "expected live showcase-scroll offset ~120.0 pt, got {live_scroll_offset_y:.2}"
        ));
    }

    // 6. Optional full-window PNG screenshot for visual inspection.
    if let Some(path) = screenshot {
        render_reactive_headless_screenshot_with_bridge(
            default_window_options(),
            path.to_path_buf(),
            Arc::new(ScrollPhysicsDesktopBridge::new()),
            ShowcaseApp::new,
        )
        .map_err(|e| format!("failed to write screenshot {}: {e}", path.display()))?;
    }

    Ok(SmokeReport {
        profiles_verified: ProfilePreset::ALL.len(),
        snaps_verified: SnapPreset::ALL.len(),
        profile_switch_diff_pixels,
        fling_snap_diff_pixels,
        overscroll_diff_pixels,
        live_scroll_offset_y,
    })
}

/// Opens an interactive native desktop window running [`ShowcaseApp`] with
/// [`install_platform_scroll_physics`].
pub fn run_window() -> Result<(), DesktopHostError> {
    nativeview_backend_skia::CosmicTextEngine::prewarm_shared();
    let options = default_window_options();
    let host = DesktopWindowHost::new_runtime_app_with_bridge(
        ReactiveRuntimeApp::from_view(options.surface_id, ShowcaseApp::new),
        options,
        Arc::new(ScrollPhysicsDesktopBridge::new()),
    )?;
    host.run()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn headless_skia_smoke_verifies_profiles_snaps_overscroll_and_live_scroll() {
        let report = run_headless_smoke(None).expect("scroll-physics Skia smoke must succeed");
        assert_eq!(report.profiles_verified, 4);
        assert_eq!(report.snaps_verified, 4);
        assert!(report.profile_switch_diff_pixels >= 128);
        assert!(report.fling_snap_diff_pixels >= 256);
        assert!(report.overscroll_diff_pixels >= 128);
        assert!((report.live_scroll_offset_y - 120.0).abs() <= 1.0);
    }
}
