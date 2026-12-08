//! Desktop Skia window runner and deterministic headless CPU-Skia smoke verifier for
//! `nativeview-assets` (`BundleAssetSource::from_dir` + `ImageSkiaSystem`).

use std::fs;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Duration, Instant};

use nativeview_abi::{ColorRgba, FrameId, SurfaceId};
use nativeview_app::ReactiveRuntimeApp;
use nativeview_assets::BundleAssetSource;
use nativeview_backend_skia::SkiaBackend;
use nativeview_backend_skia_desktop::{
    CoreHostServices, DesktopHostBridge, DesktopPreviewOptions, DesktopWindowHost,
    ShellSkiaBackend, has_non_uniform_pixels, press_test_id, render_node_interior,
    render_reactive_headless_screenshot_with_bridge,
};
use nativeview_image::ImageCache;
use nativeview_image_skia::ImageSkiaSystem;
use nativeview_resources::{AssetSource, AssetSourceChain};
use nativeview_view::ReactiveSurface;

use crate::app::{ASSETS_SURFACE, ShowcaseApp};
use crate::state::{PRESETS, encode_pattern_png};

/// Default desktop window width in logical pixels.
pub const WINDOW_WIDTH: u32 = 756;
/// Default desktop window height in logical pixels.
pub const WINDOW_HEIGHT: u32 = 460;
const BACKDROP: ColorRgba = ColorRgba::rgb(2, 6, 23);
/// Inset large enough to stay strictly inside `asset-preview-image`'s `radius(8.0) + border(1.0)`
/// so an undecoded box renders a uniform interior fill and `has_non_uniform_pixels` genuinely
/// proves decoded PNG pixels.
const IMAGE_CROP_INSET_PX: u32 = 12;

/// Temporary on-disk fixture bundle populated with deterministic PNGs and text files.
pub struct FixtureBundle {
    root: PathBuf,
}

impl FixtureBundle {
    /// Writes `badges/ocean.png`, `badges/amber tile.png`, and `manifest/info.txt` into an
    /// isolated directory under `std::env::temp_dir()`.
    pub fn create(tag: &str) -> Result<Self, String> {
        let dir = std::env::temp_dir().join(format!(
            "nv-assets-showcase-{}-{tag}",
            std::process::id()
        ));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(dir.join("badges")).map_err(|e| format!("mkdir badges: {e}"))?;
        fs::create_dir_all(dir.join("manifest")).map_err(|e| format!("mkdir manifest: {e}"))?;

        let ocean = encode_pattern_png(160, 96, [14, 116, 144], [56, 189, 248]);
        let amber = encode_pattern_png(160, 96, [180, 83, 9], [251, 191, 36]);
        fs::write(dir.join("badges/ocean.png"), ocean).map_err(|e| format!("write ocean: {e}"))?;
        fs::write(dir.join("badges/amber tile.png"), amber)
            .map_err(|e| format!("write amber tile: {e}"))?;
        fs::write(dir.join("manifest/info.txt"), b"nativeview-assets bundle v1\n")
            .map_err(|e| format!("write manifest: {e}"))?;
        Ok(Self { root: dir })
    }

    /// Returns the bundle root path.
    pub fn root(&self) -> &Path {
        &self.root
    }

    /// Registers [`BundleAssetSource::from_dir`] for this fixture in [`AssetSourceChain::global`].
    pub fn register_global(&self) -> Arc<BundleAssetSource> {
        let src = Arc::new(BundleAssetSource::from_dir(&self.root));
        AssetSourceChain::global().register(Arc::clone(&src) as Arc<dyn AssetSource>);
        src
    }
}

impl Drop for FixtureBundle {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.root);
    }
}

/// Minimal [`DesktopHostBridge`] registering [`ImageSkiaSystem`] on Skia desktop surfaces.
pub struct AssetsDesktopBridge {
    core: Arc<CoreHostServices>,
    cache: Arc<ImageCache>,
}

impl AssetsDesktopBridge {
    /// Creates a bridge backed by an isolated [`ImageCache`].
    #[must_use]
    pub fn new() -> Self {
        Self::with_cache(Arc::new(ImageCache::new(32, 8 * 1024 * 1024)))
    }

    /// Creates a bridge sharing an existing [`ImageCache`].
    #[must_use]
    pub fn with_cache(cache: Arc<ImageCache>) -> Self {
        Self {
            core: CoreHostServices::new(),
            cache,
        }
    }
}

impl Default for AssetsDesktopBridge {
    fn default() -> Self {
        Self::new()
    }
}

impl DesktopHostBridge for AssetsDesktopBridge {
    fn core_services(&self) -> &Arc<CoreHostServices> {
        &self.core
    }

    fn configure_backend(&self, backend: &mut ShellSkiaBackend) {
        backend.register_table_system(ImageSkiaSystem::with_cache(Arc::clone(&self.cache)));
    }
}

fn window_options() -> DesktopPreviewOptions {
    DesktopPreviewOptions {
        title: "NativeView Assets Showcase".to_string(),
        width: WINDOW_WIDTH as f32,
        height: WINDOW_HEIGHT as f32,
        ws_url: None,
        show_hud: false,
        ..DesktopPreviewOptions::default()
    }
}

/// Launches the interactive Skia desktop window backed by a deterministic fixture bundle.
pub fn run_window() -> Result<(), String> {
    let _bundle = FixtureBundle::create("window")?;
    let _src = _bundle.register_global();
    let bridge = Arc::new(AssetsDesktopBridge::new());
    let app = ReactiveRuntimeApp::from_view(SurfaceId::ROOT, || ShowcaseApp::builder().build());
    DesktopWindowHost::new_runtime_app_with_bridge(app, window_options(), bridge)
        .map_err(|e| e.to_string())?
        .run()
        .map_err(|e| e.to_string())
}

fn count_diff_pixels(a: &[u8], b: &[u8]) -> usize {
    if a.len() != b.len() {
        return usize::MAX;
    }
    a.as_chunks::<4>()
        .0
        .iter()
        .zip(b.as_chunks::<4>().0.iter())
        .filter(|(pa, pb)| pa != pb)
        .count()
}

fn wait_for_non_uniform_image(
    surface: &mut ReactiveSurface,
    backend: &mut SkiaBackend,
    start_frame: u64,
) -> Result<(u64, Vec<u8>), String> {
    let deadline = Instant::now() + Duration::from_secs(3);
    let mut frame_no = start_frame;
    loop {
        let frame = render_node_interior(
            surface,
            backend,
            FrameId(frame_no),
            WINDOW_WIDTH,
            WINDOW_HEIGHT,
            BACKDROP,
            "asset-preview-image",
            IMAGE_CROP_INSET_PX,
        )?;
        frame_no += 1;
        if has_non_uniform_pixels(&frame.rgba) {
            return Ok((frame_no, frame.rgba));
        }
        if Instant::now() >= deadline {
            return Err("timed out waiting for asset:// PNG to decode on CPU Skia".to_string());
        }
        std::thread::sleep(Duration::from_millis(10));
    }
}

/// Runs deterministic headless CPU-Skia + `BundleAssetSource` containment & decode verification.
pub fn run_headless_smoke(screenshot: Option<&Path>) -> Result<(), String> {
    let bundle = FixtureBundle::create("smoke")?;
    let source = bundle.register_global();

    // 1. Verify BundleAssetSource resolves valid bundled files and rejects traversal/backslash/NUL.
    let ocean_payload = source
        .load(PRESETS[0].uri)
        .ok_or_else(|| "BundleAssetSource returned None on ocean.png".to_string())?
        .map_err(|e| format!("BundleAssetSource failed on ocean.png: {e}"))?;
    if ocean_payload.bytes.len() < 100 {
        return Err("ocean.png payload unexpectedly small".to_string());
    }
    let amber_payload = source
        .load(PRESETS[1].uri)
        .ok_or_else(|| "BundleAssetSource returned None on amber tile.png".to_string())?
        .map_err(|e| format!("BundleAssetSource failed on amber tile.png: {e}"))?;
    if amber_payload.bytes.len() < 100 {
        return Err("amber tile.png payload unexpectedly small".to_string());
    }
    let manifest_payload = source
        .load(PRESETS[2].uri)
        .ok_or_else(|| "BundleAssetSource returned None on manifest/info.txt".to_string())?
        .map_err(|e| format!("BundleAssetSource failed on manifest/info.txt: {e}"))?;
    if !manifest_payload.bytes.starts_with(b"nativeview-assets") {
        return Err("unexpected manifest/info.txt bytes".to_string());
    }
    for rejected in &PRESETS[3..] {
        if matches!(source.load(rejected.uri), Some(Ok(_))) {
            return Err(format!("BundleAssetSource must reject {}", rejected.uri));
        }
    }

    // 2. Verify live CPU-Skia `Image` decodes `asset://badges/ocean.png` and switches to
    //    `asset://badges/amber tile.png` with a real pixel diff.
    let mut surface = ReactiveSurface::new(SurfaceId::ROOT, || ShowcaseApp::builder().build());
    let cache = Arc::new(ImageCache::new(32, 8 * 1024 * 1024));
    let mut backend = SkiaBackend::new();
    backend.register_table_system(ImageSkiaSystem::with_cache(Arc::clone(&cache)));

    let (next_frame, ocean_rgba) = wait_for_non_uniform_image(&mut surface, &mut backend, 1)?;
    let surface_frame = render_node_interior(
        &mut surface,
        &mut backend,
        FrameId(next_frame),
        WINDOW_WIDTH,
        WINDOW_HEIGHT,
        BACKDROP,
        ASSETS_SURFACE,
        0,
    )?;
    if !has_non_uniform_pixels(&surface_frame.rgba) {
        return Err("assets-surface rendered uniform pixels".to_string());
    }

    press_test_id(&mut surface, "preset-amber-space")?;
    let (_, amber_rgba) = wait_for_non_uniform_image(&mut surface, &mut backend, next_frame + 1)?;
    if count_diff_pixels(&ocean_rgba, &amber_rgba) < 1000 {
        return Err("switching ocean.png -> amber tile.png did not change decoded Skia pixels".to_string());
    }

    if let Some(path) = screenshot {
        // Reuse the already-decoded `ImageCache` so the screenshot renders ocean.png synchronously.
        let bridge = Arc::new(AssetsDesktopBridge::with_cache(Arc::clone(&cache)));
        render_reactive_headless_screenshot_with_bridge(
            window_options(),
            path.to_path_buf(),
            bridge as Arc<dyn DesktopHostBridge>,
            || ShowcaseApp::builder().build(),
        )
        .map_err(|err| format!("screenshot render failed: {err}"))?;
    }

    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn headless_smoke_resolves_bundle_assets_and_renders_decoded_pngs() {
        run_headless_smoke(None).expect("assets headless smoke must pass");
    }
}
