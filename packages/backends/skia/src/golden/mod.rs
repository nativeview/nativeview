//! Deterministic cross-OS golden pixel-diff harness over [`crate::PixelBuffer`] and RFC 2083 RGBA
//! PNGs (zero new workspace dependencies).
//!
//! - [`diff_pixel_buffers`]: strict L∞ or perceptual YIQ ΔE + 3×3 anti-aliasing detector with
//!   dynamic [`MaskRegion`] exclusion and **0 heap allocations** on the comparison hot path.
//! - [`GoldenArtifactDir`]: out-of-tree failure artifact writer (`[INV:golden-artifacts-out-of-tree]`)
//!   that refuses tracked source paths and writes `.expected.png` / `.actual.png` / `.diff.png`
//!   exclusively on failure.

mod artifacts;
mod diff;
mod perceptual;
#[cfg(test)]
mod tests;

pub use artifacts::{
    GoldenArtifactDir, GoldenFailureArtifacts, assert_golden_match, decode_png_to_pixel_buffer,
    encode_pixel_buffer_rgba_png,
};
pub use diff::{
    GoldenDiffConfig, GoldenDiffError, GoldenDiffMode, GoldenDiffReport, MaskRegion,
    diff_pixel_buffers,
};
pub use perceptual::MAX_YIQ_DELTA;
