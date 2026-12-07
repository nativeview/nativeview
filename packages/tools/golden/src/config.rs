//! Comparison inputs and outputs: [`MaskRegion`], [`GoldenDiffConfig`], [`GoldenDiffReport`] and
//! [`GoldenDiffError`].

use core::fmt;
use std::path::PathBuf;

/// Physical-pixel axis-aligned rectangle used for [`GoldenDiffConfig::masks`] and diff bounding
/// boxes.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct MaskRegion {
    pub x: u32,
    pub y: u32,
    pub width: u32,
    pub height: u32,
}

impl MaskRegion {
    #[inline]
    pub const fn new(x: u32, y: u32, width: u32, height: u32) -> Self {
        Self { x, y, width, height }
    }

    #[inline]
    pub const fn is_empty(self) -> bool {
        self.width == 0 || self.height == 0
    }

    #[inline]
    pub const fn contains_y(self, y: u32) -> bool {
        self.height > 0 && y >= self.y && y < self.y.saturating_add(self.height)
    }

    #[inline]
    pub const fn contains(self, x: u32, y: u32) -> bool {
        self.width > 0 && self.contains_y(y) && x >= self.x && x < self.x.saturating_add(self.width)
    }

    /// Converts a logical rect (`x`, `y`, `width`, `height` in layout units) into physical pixels
    /// at `scale_factor`, inflated outward by `inflate_px` physical pixels on every side.
    /// Non-finite or empty rects yield an empty region; a non-positive scale is treated as `1`.
    pub fn from_logical(x: f32, y: f32, width: f32, height: f32, scale_factor: f32, inflate_px: u32) -> Self {
        let scale = if scale_factor.is_finite() && scale_factor > 0.0 { scale_factor } else { 1.0 };
        if ![x, y, width, height].iter().all(|v| v.is_finite()) || width <= 0.0 || height <= 0.0 {
            return Self::default();
        }
        let px = |v: f32, round: fn(f32) -> f32| round(v * scale).max(0.0) as u32;
        let x0 = px(x, f32::floor).saturating_sub(inflate_px);
        let y0 = px(y, f32::floor).saturating_sub(inflate_px);
        let x1 = px(x + width, f32::ceil).saturating_add(inflate_px);
        let y1 = px(y + height, f32::ceil).saturating_add(inflate_px);
        Self { x: x0, y: y0, width: x1.saturating_sub(x0), height: y1.saturating_sub(y0) }
    }
}

/// Tolerance strategy used by [`crate::diff_rgba`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum GoldenDiffMode {
    /// Pure per-channel L∞ RGBA tolerance (`max_channel_delta` only; zero YIQ/AA relaxation).
    Strict,
    /// Perceptual YIQ ΔE threshold with optional 3×3 anti-aliasing fringe tolerance for cross-OS
    /// and CPU-vs-GPU golden parity.
    YiqAntiAliased,
}

/// Comparison tolerances and dynamic-region masks for [`crate::diff_rgba`].
#[derive(Debug, Clone, PartialEq)]
pub struct GoldenDiffConfig {
    pub mode: GoldenDiffMode,
    /// Maximum per-channel RGBA L∞ delta treated as matching (`0` in `strict()`).
    pub max_channel_delta: u8,
    /// Normalized YIQ ΔE threshold in `[0.0, 1.0]` (`0.0` in `strict()`, `0.08` in
    /// `cross_os_perceptual()`).
    pub yiq_threshold: f32,
    /// Ignore 1px anti-aliased fringe pixels along shared edges (Vyshniauskas 2009).
    pub ignore_aa_edges: bool,
    /// Absolute mismatched-pixel budget (after masks and optional AA ignore).
    pub max_mismatch_pixels: usize,
    /// Relative budget as a fraction of evaluated pixels (`0.0..=1.0`). A comparison passes when
    /// the mismatch count fits the **larger** of the absolute and relative budgets.
    pub max_mismatch_ratio: f32,
    /// Physical-pixel regions excluded from diff evaluation.
    pub masks: Vec<MaskRegion>,
}

impl Default for GoldenDiffConfig {
    fn default() -> Self {
        Self::strict()
    }
}

impl GoldenDiffConfig {
    /// Bit-exact strict RGBA comparison (`0` channel delta, `0` mismatched pixels).
    pub fn strict() -> Self {
        Self {
            mode: GoldenDiffMode::Strict,
            max_channel_delta: 0,
            yiq_threshold: 0.0,
            ignore_aa_edges: false,
            max_mismatch_pixels: 0,
            max_mismatch_ratio: 0.0,
            masks: Vec::new(),
        }
    }

    /// Cross-OS / CPU-vs-GPU perceptual comparison: tolerates 1px anti-aliasing fringes and tiny
    /// rounding (channel delta <= 2, YIQ ΔE <= 0.08) but has a **zero** mismatch budget, so any
    /// other differing pixel (color shift, moved or missing element) fails, like Playwright's
    /// `toHaveScreenshot` default. Opt into budgets explicitly via `with_max_mismatch_*`.
    pub fn cross_os_perceptual() -> Self {
        Self {
            mode: GoldenDiffMode::YiqAntiAliased,
            max_channel_delta: 2,
            yiq_threshold: 0.08,
            ignore_aa_edges: true,
            ..Self::strict()
        }
    }

    pub fn with_max_channel_delta(mut self, delta: u8) -> Self {
        self.max_channel_delta = delta;
        self
    }

    pub fn with_yiq_threshold(mut self, threshold: f32) -> Self {
        self.yiq_threshold = threshold.clamp(0.0, 1.0);
        self
    }

    pub fn with_ignore_aa_edges(mut self, ignore: bool) -> Self {
        self.ignore_aa_edges = ignore;
        self
    }

    pub fn with_max_mismatch_pixels(mut self, max_pixels: usize) -> Self {
        self.max_mismatch_pixels = max_pixels;
        self
    }

    pub fn with_max_mismatch_ratio(mut self, max_ratio: f32) -> Self {
        self.max_mismatch_ratio = max_ratio.clamp(0.0, 1.0);
        self
    }

    pub fn with_mask(mut self, region: MaskRegion) -> Self {
        self.masks.push(region);
        self
    }

    pub fn with_masks(mut self, regions: impl IntoIterator<Item = MaskRegion>) -> Self {
        self.masks.extend(regions);
        self
    }
}

/// Detailed pixel-diff report returned by [`crate::diff_rgba`].
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct GoldenDiffReport {
    pub width: u32,
    pub height: u32,
    pub total_pixels: usize,
    pub masked_pixels: usize,
    pub evaluated_pixels: usize,
    pub mismatched_pixels: usize,
    pub aa_ignored_pixels: usize,
    pub max_channel_delta_seen: u8,
    pub max_yiq_delta_seen: f32,
    pub mismatch_ratio: f32,
    pub passed: bool,
    pub diff_bbox: Option<MaskRegion>,
}

/// Errors produced by golden comparison, the PNG codec, or artifact-directory containment guards.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum GoldenDiffError {
    DimensionMismatch { expected: (u32, u32), actual: (u32, u32) },
    /// `stride < width * 4` or the bytes end before the last row.
    InvalidView { width: u32, height: u32, stride: usize, len: usize },
    InvalidArtifactPath { path: PathBuf, reason: &'static str },
    /// No reference PNG exists yet; re-run with `NV_UPDATE_GOLDENS=1` to bless one.
    MissingReference(PathBuf),
    /// `NV_UPDATE_GOLDENS=1` was set while `CI` is set; references are only blessed locally.
    BlessRefusedInCi,
    PngEncode(String),
    PngDecode(String),
    Base64Decode(String),
    Io(String),
}

impl fmt::Display for GoldenDiffError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::DimensionMismatch { expected, actual } => write!(
                f,
                "golden image dimension mismatch: expected {}x{}, got {}x{}",
                expected.0, expected.1, actual.0, actual.1
            ),
            Self::InvalidView { width, height, stride, len } => write!(
                f,
                "invalid RGBA view {width}x{height} with stride {stride} over {len} bytes"
            ),
            Self::InvalidArtifactPath { path, reason } => {
                write!(f, "invalid golden artifact path {}: {reason}", path.display())
            }
            Self::MissingReference(path) => write!(
                f,
                "missing golden reference {} (re-run with NV_UPDATE_GOLDENS=1 to create it)",
                path.display()
            ),
            Self::BlessRefusedInCi => {
                write!(f, "NV_UPDATE_GOLDENS=1 is refused under CI; bless golden references locally")
            }
            Self::PngEncode(msg) => write!(f, "golden PNG encode error: {msg}"),
            Self::PngDecode(msg) => write!(f, "golden PNG decode error: {msg}"),
            Self::Base64Decode(msg) => write!(f, "golden base64 decode error: {msg}"),
            Self::Io(msg) => write!(f, "golden artifact I/O error: {msg}"),
        }
    }
}

impl std::error::Error for GoldenDiffError {}
