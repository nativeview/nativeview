//! Guards for the Skia renderer drawing exclusively through the Skia API.
//!
//! - `[INV:skia-only-rasterizer]`: `skia-safe` is a mandatory dependency of the Skia renderer
//!   crates (no `skia` cargo feature), and no hand-written rasterizer, software presenter or
//!   software replay path exists in the backend, its plugin leaves or `skia-shell`.
//! - `[INV:plugins-native-skia]`: `SkiaTableSystem` plugins draw only through the Skia API onto a
//!   `PluginCanvas` recorded into the renderer's picture cache: no plugin pixel buffer, no CPU
//!   plugin rasterizer, no plugin texture upload and no size cap.

use crate::{RepoIndex, Violation};

/// Crates whose manifests must depend on `skia-safe` unconditionally.
const SKIA_MANIFESTS: &[&str] = &[
    "packages/backends/skia/Cargo.toml",
    "packages/backends/skia-desktop/Cargo.toml",
    "packages/modules/canvas/skia/Cargo.toml",
    "packages/modules/svg/skia/Cargo.toml",
];

/// Source roots of the Skia renderer, its plugin leaves and its desktop host.
const SKIA_SOURCE_ROOTS: &[&str] = &[
    "packages/backends/skia",
    "packages/backends/skia-desktop",
    "packages/modules/canvas/skia",
    "packages/modules/svg/skia",
    "packages/modules/motion/skia",
    "hosts/skia-shell",
];

/// Deleted pure-Rust rasterizer paths that must not come back.
const FORBIDDEN_PATHS: &[&str] = &[
    "packages/backends/skia/src/raster/",
    "packages/backends/skia/src/retained/replay_software.rs",
    "packages/backends/skia/src/gpu/software_presenter.rs",
];

/// Symbols of the deleted software pipeline and of the removed `skia` feature gate.
const FORBIDDEN_TOKENS: &[&str] = &[
    "feature = \"skia\"",
    "--features skia`",
    "rasterize_display_list",
    "SoftwareFramePresenter",
    "GpuBackendKind::Softbuffer",
    "rasterize_text",
    "replay_software",
];

/// Whether `rel` is production source of a Skia plugin leaf crate (`packages/modules/*/skia/src`).
fn is_plugin_source(rel: &str) -> bool {
    rel.strip_prefix("packages/modules/")
        .and_then(|rest| rest.split_once('/'))
        .is_some_and(|(_, rest)| rest.starts_with("skia/src/"))
        && !is_test_file(rel)
}

/// Symbols of the deleted pixel-buffer plugin contract and its texture cache.
const FORBIDDEN_PLUGIN_TOKENS: &[&str] = &[
    "SkiaSystemPaintCtx",
    "NativeSkiaSurface",
    "paint_skia_canvas",
    "get_or_render_plugin",
    "CachedPluginImage",
    "plugin_uploads",
    "plugin_rasterizations",
    "SkiaPixelSink",
    "CachedSvgBitmap",
    "rasterize_svg_picture",
];

fn is_test_file(rel: &str) -> bool {
    rel.ends_with("/tests.rs") || rel.ends_with("_tests.rs") || rel.contains("/tests/")
}

pub fn check_plugins_native_skia(idx: &RepoIndex) -> Vec<Violation> {
    let mut violations = Vec::new();
    let plugin_leaves = idx
        .tracked
        .iter()
        .filter(|rel| rel.ends_with(".rs") && is_plugin_source(rel))
        .cloned();
    let renderer_files = SKIA_SOURCE_ROOTS
        .iter()
        .flat_map(|root| idx.rs_files_under(root));
    let mut files: Vec<String> = renderer_files.chain(plugin_leaves).collect();
    files.sort_unstable();
    files.dedup();
    {
        for rel in files {
            let Some(text) = idx.read_text(&rel) else {
                continue;
            };
            let plugin_src = is_plugin_source(&rel);
            for (i, line) in text.lines().enumerate() {
                let token = FORBIDDEN_PLUGIN_TOKENS
                    .iter()
                    .copied()
                    .find(|t| line.contains(t))
                    .or_else(|| {
                        (plugin_src && line.contains("PixelBuffer")).then_some("PixelBuffer")
                    });
                if let Some(token) = token {
                    violations.push(Violation::new(
                        rel.as_str(),
                        i + 1,
                        line,
                        format!(
                            "`{token}`: plugins draw only through the Skia API onto a recorded \
                             `PluginCanvas` ([INV:plugins-native-skia])"
                        ),
                    ));
                }
            }
        }
    }
    violations
}

pub fn check_skia_only_rasterizer(idx: &RepoIndex) -> Vec<Violation> {
    let mut violations = Vec::new();
    for &manifest in SKIA_MANIFESTS {
        let Some(text) = idx.read_text(manifest) else {
            violations.push(Violation::new(
                manifest,
                0,
                "",
                "missing Skia crate manifest",
            ));
            continue;
        };
        for (i, line) in text.lines().enumerate() {
            let trimmed = line.trim_start();
            if trimmed.starts_with("skia = ") {
                violations.push(Violation::new(
                    manifest,
                    i + 1,
                    line,
                    "Skia is mandatory: no `skia` cargo feature ([INV:skia-only-rasterizer])",
                ));
            }
            if trimmed.starts_with("skia-safe") && trimmed.contains("optional = true") {
                violations.push(Violation::new(
                    manifest,
                    i + 1,
                    line,
                    "`skia-safe` must not be optional ([INV:skia-only-rasterizer])",
                ));
            }
        }
    }
    for path in &idx.tracked {
        if FORBIDDEN_PATHS.iter().any(|p| path.starts_with(p)) {
            violations.push(Violation::new(
                path.as_str(),
                0,
                "",
                "hand-written rasterizer path is deleted ([INV:skia-only-rasterizer])",
            ));
        }
    }
    for &root in SKIA_SOURCE_ROOTS {
        for rel in idx.rs_files_under(root) {
            let Some(text) = idx.read_text(&rel) else {
                continue;
            };
            for (i, line) in text.lines().enumerate() {
                if let Some(token) = FORBIDDEN_TOKENS.iter().find(|t| line.contains(**t)) {
                    violations.push(Violation::new(
                        rel.as_str(),
                        i + 1,
                        line,
                        format!(
                            "`{token}` belongs to the deleted software pipeline \
                             ([INV:skia-only-rasterizer])"
                        ),
                    ));
                }
            }
        }
    }
    violations
}
