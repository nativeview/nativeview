//! Deterministic golden pixel diffing for any renderer: inputs are borrowed straight-alpha
//! [`RgbaView`]s (`width`, `height`, `stride`, bytes), so Skia CPU/GPU readbacks, host
//! screenshots and decoded PNGs all compare the same way.
//!
//! - [`diff_rgba`]: strict L∞ or perceptual YIQ ΔE + 3×3 anti-aliasing detector with
//!   [`MaskRegion`] exclusion and **0 heap allocations** on the comparison path.
//! - [`assert_golden!`] / [`check_golden_file`]: compare a render with a checked-in reference PNG
//!   (`<crate>/tests/goldens/*.png`), blessed via `NV_UPDATE_GOLDENS=1` (refused under `CI`).
//! - [`GoldenArtifactDir`]: out-of-tree failure artifact writer
//!   (`[INV:golden-artifacts-out-of-tree]`) that refuses tracked source paths and writes
//!   `.expected.png` / `.actual.png` / `.diff.png` only on failure.
//!
//! Test-only tooling: depend on it from `[dev-dependencies]`.
#![cfg_attr(doctest, doc = include_str!("../README.md"))]

mod artifacts;
mod capture;
mod config;
mod diff;
mod image;
mod perceptual;
mod png_codec;
mod reference;

pub use artifacts::{GoldenArtifactDir, GoldenFailureArtifacts, compare_golden};
pub use capture::{
    assert_cdp_golden_file, compare_png_bytes, from_bgra8_strided, from_cdp_base64_png,
    from_premultiplied_bgra8_strided, from_premultiplied_rgba8_strided, from_rgba8_strided,
};
pub use config::{GoldenDiffConfig, GoldenDiffError, GoldenDiffMode, GoldenDiffReport, MaskRegion};
pub use diff::diff_rgba;
pub use image::{Rgba8, RgbaImage, RgbaView};
pub use perceptual::MAX_YIQ_DELTA;
pub use png_codec::{decode_png, encode_png};
pub use reference::{
    GoldenFileMode, GoldenFileOutcome, UPDATE_GOLDENS_ENV, assert_golden_file, check_golden_file,
};

/// Asserts a render ([`RgbaView`]) against `<calling crate>/tests/goldens/<name>.png` (see
/// [`assert_golden_file`]): `assert_golden!("card", image.view(), GoldenDiffConfig::strict())`.
#[macro_export]
macro_rules! assert_golden {
    ($name:literal, $actual:expr, $config:expr $(,)?) => {
        $crate::assert_golden_file(
            &::std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
                .join("tests/goldens")
                .join(concat!($name, ".png")),
            $actual,
            &$config,
            // Compile-time only: Cargo sets it for integration tests, never at run time.
            option_env!("CARGO_TARGET_TMPDIR"),
        )
    };
}

/// Asserts a Web CDP base64 PNG screenshot (`Page.captureScreenshot`) against
/// `<calling crate>/tests/goldens/<name>.png` (see [`assert_cdp_golden_file`]).
#[macro_export]
macro_rules! assert_cdp_golden {
    ($name:literal, $base64_png:expr, $config:expr $(,)?) => {
        $crate::assert_cdp_golden_file(
            &::std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
                .join("tests/goldens")
                .join(concat!($name, ".png")),
            $base64_png,
            &$config,
            option_env!("CARGO_TARGET_TMPDIR"),
        )
    };
}
