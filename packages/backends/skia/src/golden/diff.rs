//! Zero-allocation pixel-buffer comparison engine: strict RGBA L∞, Kotsarenko & Ramos (2010)
//! perceptual YIQ ΔE (alpha-aware over black + white backgrounds), Vyshniauskas (2009) 3×3
//! anti-aliasing edge detection, and [`MaskRegion`] dynamic-region exclusion.

use core::fmt;
use std::path::PathBuf;

use nve_abi::NodeId;
use nve_engine::LayoutRect;
use nve_layout::StoreLayoutEngine;
use nve_store::NodeStore;

use crate::SkiaBackend;
use crate::raster::PixelBuffer;

use super::perceptual::{MAX_YIQ_DELTA, is_antialiased, yiq_delta_sq_rgba};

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
        Self {
            x,
            y,
            width,
            height,
        }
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
        self.width > 0
            && self.height > 0
            && x >= self.x
            && x < self.x.saturating_add(self.width)
            && y >= self.y
            && y < self.y.saturating_add(self.height)
    }

    /// Converts a logical viewport [`LayoutRect`] into physical pixels at `scale_factor`,
    /// inflating outward by `inflate_px` physical pixels on all four sides.
    pub fn from_logical_rect(rect: LayoutRect, scale_factor: f32, inflate_px: u32) -> Self {
        let scale = if scale_factor.is_finite() && scale_factor > 0.0 {
            scale_factor
        } else {
            1.0
        };
        if !rect.x.is_finite()
            || !rect.y.is_finite()
            || !rect.width.is_finite()
            || !rect.height.is_finite()
            || rect.width <= 0.0
            || rect.height <= 0.0
        {
            return Self::default();
        }
        let x0 = (rect.x * scale).floor().max(0.0) as u32;
        let y0 = (rect.y * scale).floor().max(0.0) as u32;
        let x1 = ((rect.x + rect.width) * scale).ceil().max(0.0) as u32;
        let y1 = ((rect.y + rect.height) * scale).ceil().max(0.0) as u32;
        let sx0 = x0.saturating_sub(inflate_px);
        let sy0 = y0.saturating_sub(inflate_px);
        let sx1 = x1.saturating_add(inflate_px);
        let sy1 = y1.saturating_add(inflate_px);
        Self {
            x: sx0,
            y: sy0,
            width: sx1.saturating_sub(sx0),
            height: sy1.saturating_sub(sy0),
        }
    }

    /// Resolves a live node's visual bounding box (including scroll, sticky, transform, and
    /// top-layer overlay shifts) into a physical-pixel [`MaskRegion`].
    pub fn from_node<L: StoreLayoutEngine>(
        backend: &SkiaBackend<L>,
        store: &NodeStore,
        node_id: NodeId,
        inflate_px: u32,
    ) -> Option<Self> {
        let rect = backend.visual_rect_of(store, node_id)?;
        Some(Self::from_logical_rect(
            rect,
            backend.viewport().scale_factor,
            inflate_px,
        ))
    }
}

/// Tolerance strategy used by [`diff_pixel_buffers`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum GoldenDiffMode {
    /// Pure per-channel L∞ RGBA tolerance (`max_channel_delta` only; zero YIQ/AA relaxation).
    Strict,
    /// Perceptual YIQ ΔE threshold with optional 3×3 anti-aliasing fringe tolerance for cross-OS
    /// and CPU-vs-GPU golden parity.
    YiqAntiAliased,
}

/// Comparison tolerances and dynamic-region masks for [`diff_pixel_buffers`].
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
            max_mismatch_pixels: 0,
            max_mismatch_ratio: 0.0,
            masks: Vec::new(),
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

/// Errors produced by golden comparison, PNG codec, or artifact-directory containment guards.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum GoldenDiffError {
    DimensionMismatch {
        expected: (u32, u32),
        actual: (u32, u32),
    },
    InvalidArtifactPath {
        path: PathBuf,
        reason: &'static str,
    },
    /// No reference PNG exists yet; re-run with `NVE_UPDATE_GOLDENS=1` to bless one.
    MissingReference(PathBuf),
    /// `NVE_UPDATE_GOLDENS=1` was set while `CI` is set; references are only blessed locally.
    BlessRefusedInCi,
    PngEncode(String),
    PngDecode(String),
    Io(String),
}

impl fmt::Display for GoldenDiffError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::DimensionMismatch { expected, actual } => write!(
                f,
                "golden pixel buffer dimension mismatch: expected {}x{}, got {}x{}",
                expected.0, expected.1, actual.0, actual.1
            ),
            Self::InvalidArtifactPath { path, reason } => {
                write!(
                    f,
                    "invalid golden artifact path {}: {reason}",
                    path.display()
                )
            }
            Self::MissingReference(path) => write!(
                f,
                "missing golden reference {} (re-run with NVE_UPDATE_GOLDENS=1 to create it)",
                path.display()
            ),
            Self::BlessRefusedInCi => write!(
                f,
                "NVE_UPDATE_GOLDENS=1 is refused under CI; bless golden references locally"
            ),
            Self::PngEncode(msg) => write!(f, "golden PNG encode error: {msg}"),
            Self::PngDecode(msg) => write!(f, "golden PNG decode error: {msg}"),
            Self::Io(msg) => write!(f, "golden artifact I/O error: {msg}"),
        }
    }
}

impl std::error::Error for GoldenDiffError {}

/// Detailed pixel-diff report returned by [`diff_pixel_buffers`].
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

/// Paints one opaque diagnostic pixel into the optional diff buffer.
#[inline(always)]
fn paint(diff_out: &mut Option<&mut PixelBuffer>, idx: usize, color: u32) {
    if let Some(buf) = diff_out.as_deref_mut() {
        buf.pixels_mut()[idx] = color;
        if let Some(al) = buf.alpha_mut() {
            al[idx] = 255;
        }
    }
}

/// Compares one row of two optional alpha planes (`None` means fully opaque).
#[inline]
fn alpha_rows_equal(a: Option<&[u8]>, b: Option<&[u8]>, span: core::ops::Range<usize>) -> bool {
    match (a, b) {
        (Some(a), Some(b)) => a[span.clone()] == b[span],
        (None, None) => true,
        (Some(a), None) | (None, Some(a)) => a[span].iter().all(|&v| v == 255),
    }
}

#[inline(always)]
fn dim_grayscale(r: u8, g: u8, b: u8) -> u32 {
    let luma = ((u32::from(r) * 77 + u32::from(g) * 150 + u32::from(b) * 29) >> 8) as u8;
    let dimmed = (luma >> 2).saturating_add(16);
    PixelBuffer::pack_rgb(dimmed, dimmed, dimmed)
}

/// Compares `expected` and `actual` pixel buffers under `config`, optionally painting a diagnostic
/// diff image into `diff_out` (dimmed grayscale reference, cyan masked regions, yellow AA-ignored
/// fringes, and bright red mismatched pixels).
///
/// Performs **0 heap allocations** when `diff_out` is `None` (or pre-sized to `(width, height)`).
pub fn diff_pixel_buffers(
    expected: &PixelBuffer,
    actual: &PixelBuffer,
    config: &GoldenDiffConfig,
    mut diff_out: Option<&mut PixelBuffer>,
) -> Result<GoldenDiffReport, GoldenDiffError> {
    let w = expected.width();
    let h = expected.height();
    if w != actual.width() || h != actual.height() {
        return Err(GoldenDiffError::DimensionMismatch {
            expected: (w, h),
            actual: (actual.width(), actual.height()),
        });
    }
    let total_pixels = (w as usize).saturating_mul(h as usize);
    if total_pixels == 0 {
        return Ok(GoldenDiffReport {
            width: w,
            height: h,
            total_pixels: 0,
            masked_pixels: 0,
            evaluated_pixels: 0,
            mismatched_pixels: 0,
            aa_ignored_pixels: 0,
            max_channel_delta_seen: 0,
            max_yiq_delta_seen: 0.0,
            mismatch_ratio: 0.0,
            passed: true,
            diff_bbox: None,
        });
    }

    if let Some(buf) = diff_out.as_deref_mut() {
        buf.resize(w, h);
    }

    let exp_px = expected.pixels();
    let act_px = actual.pixels();
    let exp_a = expected.alpha();
    let act_a = actual.alpha();

    let masks = config.masks.as_slice();
    let use_yiq = config.mode == GoldenDiffMode::YiqAntiAliased;
    let yiq_thresh = config.yiq_threshold.clamp(0.0, 1.0);
    let yiq_thresh_sq = MAX_YIQ_DELTA * yiq_thresh * yiq_thresh;
    let ignore_aa = use_yiq && config.ignore_aa_edges;
    let max_ch_tol = config.max_channel_delta;

    let mut masked_pixels = 0usize;
    let mut mismatched_pixels = 0usize;
    let mut aa_ignored_pixels = 0usize;
    let mut max_channel_delta_seen = 0u8;
    let mut max_yiq_sq_seen = 0.0f32;
    let mut min_dx = u32::MAX;
    let mut min_dy = u32::MAX;
    let mut max_dx = 0u32;
    let mut max_dy = 0u32;

    let cyan = PixelBuffer::pack_rgb(34, 211, 238);
    let yellow = PixelBuffer::pack_rgb(250, 204, 21);
    let red = PixelBuffer::pack_rgb(255, 32, 64);

    let stride = w as usize;
    for y in 0..h {
        let row = (y as usize) * stride;
        let row_has_mask = !masks.is_empty() && masks.iter().any(|m| m.contains_y(y));
        // Row fast path: bit-identical rows (memcmp) cannot mismatch, so without a diff image
        // only their masked-pixel count matters.
        if diff_out.is_none() {
            let span = row..row + stride;
            if exp_px[span.clone()] == act_px[span.clone()] && alpha_rows_equal(exp_a, act_a, span)
            {
                if row_has_mask {
                    masked_pixels += (0..w)
                        .filter(|&x| masks.iter().any(|m| m.contains(x, y)))
                        .count();
                }
                continue;
            }
        }
        for x in 0..w {
            let idx = row + (x as usize);
            if row_has_mask && masks.iter().any(|m| m.contains(x, y)) {
                masked_pixels += 1;
                paint(&mut diff_out, idx, cyan);
                continue;
            }

            let ep = exp_px[idx];
            let ap = act_px[idx];
            let ea = exp_a.map_or(255, |al| al[idx]);
            let aa = act_a.map_or(255, |al| al[idx]);

            let (er, eg, eb) = PixelBuffer::unpack_rgb(ep);
            if ep == ap && ea == aa {
                paint(&mut diff_out, idx, dim_grayscale(er, eg, eb));
                continue;
            }

            let (ar, ag, ab) = PixelBuffer::unpack_rgb(ap);
            let ch_delta = er
                .abs_diff(ar)
                .max(eg.abs_diff(ag))
                .max(eb.abs_diff(ab))
                .max(ea.abs_diff(aa));
            if ch_delta > max_channel_delta_seen {
                max_channel_delta_seen = ch_delta;
            }

            if ch_delta <= max_ch_tol {
                paint(&mut diff_out, idx, dim_grayscale(er, eg, eb));
                continue;
            }

            if use_yiq {
                let d_sq = yiq_delta_sq_rgba((er, eg, eb, ea), (ar, ag, ab, aa));
                if d_sq > max_yiq_sq_seen {
                    max_yiq_sq_seen = d_sq;
                }
                if d_sq <= yiq_thresh_sq {
                    paint(&mut diff_out, idx, dim_grayscale(er, eg, eb));
                    continue;
                }
                if ignore_aa
                    && (is_antialiased(exp_px, exp_a, act_px, act_a, x, y, w, h)
                        || is_antialiased(act_px, act_a, exp_px, exp_a, x, y, w, h))
                {
                    aa_ignored_pixels += 1;
                    paint(&mut diff_out, idx, yellow);
                    continue;
                }
            }

            mismatched_pixels += 1;
            min_dx = min_dx.min(x);
            min_dy = min_dy.min(y);
            max_dx = max_dx.max(x);
            max_dy = max_dy.max(y);
            paint(&mut diff_out, idx, red);
        }
    }

    let evaluated_pixels = total_pixels.saturating_sub(masked_pixels);
    let mismatch_ratio = if evaluated_pixels == 0 {
        0.0
    } else {
        (mismatched_pixels as f32) / (evaluated_pixels as f32)
    };
    let max_yiq_delta_seen = if max_yiq_sq_seen > 0.0 {
        (max_yiq_sq_seen / MAX_YIQ_DELTA).sqrt()
    } else {
        0.0
    };
    let ratio_budget =
        ((evaluated_pixels as f64) * f64::from(config.max_mismatch_ratio.clamp(0.0, 1.0))) as usize;
    let passed = mismatched_pixels <= config.max_mismatch_pixels.max(ratio_budget);
    let diff_bbox = (mismatched_pixels > 0).then(|| MaskRegion {
        x: min_dx,
        y: min_dy,
        width: max_dx - min_dx + 1,
        height: max_dy - min_dy + 1,
    });

    Ok(GoldenDiffReport {
        width: w,
        height: h,
        total_pixels,
        masked_pixels,
        evaluated_pixels,
        mismatched_pixels,
        aa_ignored_pixels,
        max_channel_delta_seen,
        max_yiq_delta_seen,
        mismatch_ratio,
        passed,
        diff_bbox,
    })
}
