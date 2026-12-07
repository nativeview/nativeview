//! Desktop Skia window runner and headless CPU-Skia smoke verifier backed by real crash-safe
//! pure-Rust WAL [`NativeStorage`] (`with_root_dir`).

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::Arc;

use nativeview_abi::{ColorRgba, FrameId};
use nativeview_backend_skia::SkiaBackend;
use nativeview_backend_skia_desktop::{
    has_non_uniform_pixels, press_test_id, render_node_interior,
    render_reactive_headless_screenshot_with_bridge, run_reactive_app_with_bridge,
    CoreHostServices, DesktopHostBridge, DesktopHostError, DesktopPreviewOptions,
};
use nativeview_storage::{NativeStorage, StorageBackend};

use crate::app::storage_showcase_with_backend;
use crate::create_storage_surface_with_backend;
use crate::state::{
    decode_counter_bytes, KEY_COUNTER_BYTES, KEY_THEME_PREF, STORAGE_NAMESPACE, THEME_PREF_CYCLE,
};

/// Default desktop window width in logical pixels.
pub const WINDOW_WIDTH: u32 = 760;
/// Default desktop window height in logical pixels.
pub const WINDOW_HEIGHT: u32 = 580;

static SMOKE_DIR_SEQ: AtomicU64 = AtomicU64::new(1);

struct TempStorageDirGuard {
    path: PathBuf,
}

impl TempStorageDirGuard {
    fn new(tag: &str) -> Result<Self, String> {
        let seq = SMOKE_DIR_SEQ.fetch_add(1, Ordering::Relaxed);
        let pid = std::process::id();
        let path = std::env::temp_dir().join(format!("nv-storage-showcase-{tag}-{pid}-{seq}"));
        std::fs::create_dir_all(&path)
            .map_err(|e| format!("create temp storage dir {}: {e}", path.display()))?;
        Ok(Self { path })
    }

    fn path(&self) -> &Path {
        &self.path
    }
}

impl Drop for TempStorageDirGuard {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.path);
    }
}

/// Minimal [`DesktopHostBridge`] hosting the pure-Rust WAL [`NativeStorage`] showcase.
pub struct StorageDesktopBridge {
    core: Arc<CoreHostServices>,
}

impl Default for StorageDesktopBridge {
    fn default() -> Self {
        Self::new()
    }
}

impl StorageDesktopBridge {
    /// Creates a new [`StorageDesktopBridge`].
    #[must_use]
    pub fn new() -> Self {
        Self {
            core: CoreHostServices::new(),
        }
    }
}

impl DesktopHostBridge for StorageDesktopBridge {
    fn core_services(&self) -> &Arc<CoreHostServices> {
        &self.core
    }
}

/// Summary produced by [`run_storage_smoke`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StorageSmokeReport {
    pub rendered_non_blank: bool,
    pub write_pixels_distinct: bool,
    pub persisted_across_reopen: bool,
    pub clear_pixels_distinct: bool,
}

/// Executes a headless CPU-Skia verification pass against a temporary on-disk [`NativeStorage`]
/// WAL directory, confirming non-blank paint, pixel-distinct writes, genuine WAL persistence
/// across fresh `NativeStorage` reopen, and pixel-distinct clear.
pub fn run_storage_smoke(screenshot_path: Option<&Path>) -> Result<StorageSmokeReport, String> {
    let temp = TempStorageDirGuard::new("smoke")?;
    let clear = ColorRgba::rgb(11, 16, 27);

    let (initial_rgba, written_rgba) = {
        let storage: Arc<dyn StorageBackend> = Arc::new(NativeStorage::with_root_dir(temp.path()));
        let mut surface = create_storage_surface_with_backend(Arc::clone(&storage));
        let mut backend = SkiaBackend::new();

        let initial = render_node_interior(
            &mut surface,
            &mut backend,
            FrameId(1),
            WINDOW_WIDTH,
            WINDOW_HEIGHT,
            clear,
            "storage-showcase-root",
            0,
        )?;
        if !has_non_uniform_pixels(&initial.rgba) {
            return Err("storage showcase root rendered uniform/blank pixels".to_owned());
        }

        press_test_id(&mut surface, "action-save-theme")?;
        press_test_id(&mut surface, "action-inc-counter")?;
        let written = render_node_interior(
            &mut surface,
            &mut backend,
            FrameId(2),
            WINDOW_WIDTH,
            WINDOW_HEIGHT,
            clear,
            "storage-showcase-root",
            0,
        )?;
        if written.rgba == initial.rgba {
            return Err("saving storage keys produced identical Skia pixels".to_owned());
        }
        (initial.rgba, written.rgba)
    };

    // Reopen a brand-new NativeStorage WAL instance against the exact same temp directory.
    let reopened = Arc::new(NativeStorage::with_root_dir(temp.path()));
    let persisted_theme = reopened
        .get(STORAGE_NAMESPACE, KEY_THEME_PREF.as_bytes())
        .map_err(|e| format!("reopen get theme_pref: {e}"))?;
    let persisted_counter = reopened
        .get(STORAGE_NAMESPACE, KEY_COUNTER_BYTES.as_bytes())
        .map_err(|e| format!("reopen get counter_bytes: {e}"))?
        .as_deref()
        .and_then(decode_counter_bytes);
    let persisted_across_reopen = persisted_theme.as_deref() == Some(THEME_PREF_CYCLE[0].as_bytes())
        && persisted_counter == Some(1);
    if !persisted_across_reopen {
        return Err(format!(
            "NativeStorage WAL did not persist across reopen: theme={persisted_theme:?} counter={persisted_counter:?}"
        ));
    }

    let mut reopened_surface =
        create_storage_surface_with_backend(Arc::clone(&reopened) as Arc<dyn StorageBackend>);
    let mut reopened_backend = SkiaBackend::new();
    let reopened_frame = render_node_interior(
        &mut reopened_surface,
        &mut reopened_backend,
        FrameId(1),
        WINDOW_WIDTH,
        WINDOW_HEIGHT,
        clear,
        "storage-showcase-root",
        0,
    )?;
    if reopened_frame.rgba == initial_rgba {
        return Err("reopened persisted showcase matched empty initial pixels".to_owned());
    }

    press_test_id(&mut reopened_surface, "action-clear-all")?;
    let cleared_frame = render_node_interior(
        &mut reopened_surface,
        &mut reopened_backend,
        FrameId(2),
        WINDOW_WIDTH,
        WINDOW_HEIGHT,
        clear,
        "storage-showcase-root",
        0,
    )?;
    if cleared_frame.rgba == written_rgba {
        return Err("clearing storage namespace produced identical pixels to populated state".to_owned());
    }

    if let Some(path) = screenshot_path {
        let shot_dir = TempStorageDirGuard::new("screenshot")?;
        let shot_backend: Arc<dyn StorageBackend> =
            Arc::new(NativeStorage::with_root_dir(shot_dir.path()));
        render_reactive_headless_screenshot_with_bridge(
            storage_window_options(),
            path.to_path_buf(),
            Arc::new(StorageDesktopBridge::new()),
            move || storage_showcase_with_backend(shot_backend),
        )
        .map_err(|err| format!("write screenshot {}: {err}", path.display()))?;
    }

    Ok(StorageSmokeReport {
        rendered_non_blank: true,
        write_pixels_distinct: true,
        persisted_across_reopen,
        clear_pixels_distinct: true,
    })
}

/// Default [`DesktopPreviewOptions`] for the interactive Storage desktop showcase window.
#[must_use]
pub fn storage_window_options() -> DesktopPreviewOptions {
    DesktopPreviewOptions {
        title: "NativeView Storage Showcase".to_owned(),
        width: WINDOW_WIDTH as f32,
        height: WINDOW_HEIGHT as f32,
        ws_url: None,
        show_hud: false,
        ..DesktopPreviewOptions::default()
    }
}

/// Default writable directory for interactive desktop `NativeStorage` WAL persistence.
#[must_use]
pub fn default_storage_dir() -> PathBuf {
    std::env::temp_dir().join("nativeview-storage-showcase")
}

/// Launches the live interactive Skia desktop window backed by file-backed [`NativeStorage`] WAL.
pub fn run_storage_desktop(data_dir: Option<PathBuf>) -> Result<(), DesktopHostError> {
    let dir = data_dir.unwrap_or_else(default_storage_dir);
    let backend: Arc<dyn StorageBackend> = Arc::new(NativeStorage::with_root_dir(dir));
    run_reactive_app_with_bridge(
        storage_window_options(),
        Arc::new(StorageDesktopBridge::new()),
        move || storage_showcase_with_backend(backend),
    )
}
