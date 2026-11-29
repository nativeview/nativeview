//! Guards for the Skia renderer drawing exclusively through the Skia API.
//!
//! - `[INV:skia-only-rasterizer]`: `skia-safe` is a mandatory dependency of the Skia renderer
//!   crates (no `skia` cargo feature), and no hand-written rasterizer, software presenter or
//!   software replay path exists in the backend, its plugin leaves or `skia-shell`.

use crate::{RepoIndex, Violation};

/// Crates whose manifests must depend on `skia-safe` unconditionally.
const SKIA_MANIFESTS: &[&str] = &[
    "packages/backends/skia/Cargo.toml",
    "packages/modules/canvas/skia/Cargo.toml",
    "hosts/skia-shell/Cargo.toml",
];

/// Source roots of the Skia renderer, its plugin leaves and its desktop host.
const SKIA_SOURCE_ROOTS: &[&str] = &[
    "packages/backends/skia",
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

pub fn check_skia_only_rasterizer(idx: &RepoIndex) -> Vec<Violation> {
    let mut violations = Vec::new();
    for &manifest in SKIA_MANIFESTS {
        let Some(text) = idx.read_text(manifest) else {
            violations.push(Violation::new(manifest, 0, "", "missing Skia crate manifest"));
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
            let Some(text) = idx.read_text(&rel) else { continue };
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
