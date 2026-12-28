//! Pure zero-allocation motion craft primitives:
//! - [`BlurSwapState`]: interruptible 2px blur bridge retargeting smoothly from the active pulse
//!   on mid-flight re-triggers (skipped under reduced motion).
//! - [`compute_progressive_blur_bands`]: stacked masked progressive blur bands at sticky edges
//!   with automatic fast-scroll blur attenuation.
//! - [`ButtonToInputState`]: interruptible morphing state machine expanding a trigger button into
//!   an inline input with mid-flight reversal, immediate `focus_input` clearance on collapse, and
//!   complete reduced-motion pose resolution.

use core::f32::consts::PI;

// ---------------------------------------------------------------------------
// 1. BlurSwap (interruptible 2px blur bridge on hard state swaps)
// ---------------------------------------------------------------------------

/// Configuration for [`BlurSwapState`].
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct BlurSwapConfig {
    /// Peak Gaussian blur radius in logical pixels at the midpoint of the swap (default `2.0`).
    pub max_blur_px: f32,
    /// Total transition duration in milliseconds (default `140.0`).
    pub duration_ms: f32,
    /// Subtle scale dip at the swap midpoint (`0.98` = 2% scale dip, `1.0` = no scale change).
    pub scale_dip: f32,
}

impl Default for BlurSwapConfig {
    #[inline]
    fn default() -> Self {
        Self {
            max_blur_px: 2.0,
            duration_ms: 140.0,
            scale_dip: 0.98,
        }
    }
}

/// Per-frame output sample of [`BlurSwapState`] (`Copy`, 0-alloc).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct BlurSwapSample {
    /// Filter blur radius in logical pixels (`0.0` at rest and always `0.0` under reduced motion).
    pub blur_px: f32,
    /// Opacity dip across the midpoint (`1.0` at rest and under reduced motion).
    pub opacity: f32,
    /// Scale factor (`1.0` at rest and under reduced motion).
    pub scale: f32,
    /// `true` while the swap bridge is animating.
    pub active: bool,
}

impl BlurSwapSample {
    /// Neutral resting sample (zero blur, full opacity, unit scale).
    pub const REST: Self = Self {
        blur_px: 0.0,
        opacity: 1.0,
        scale: 1.0,
        active: false,
    };
}

/// Pure, `Copy`, zero-allocation state machine driving an interruptible 2px blur bridge across
/// hard state swaps.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct BlurSwapState {
    config: BlurSwapConfig,
    elapsed_ms: f32,
    active: bool,
}

impl Default for BlurSwapState {
    #[inline]
    fn default() -> Self {
        Self::new(BlurSwapConfig::default())
    }
}

impl BlurSwapState {
    /// Creates a resting [`BlurSwapState`].
    #[inline]
    pub const fn new(config: BlurSwapConfig) -> Self {
        Self {
            config,
            elapsed_ms: 0.0,
            active: false,
        }
    }

    /// Triggers a blur-bridge transition. When called mid-flight while already active, retargets
    /// smoothly onto the ascending half of the bell curve at the matching current blur intensity
    /// (`elapsed_ms = duration * asin(pulse) / PI`) so rapid re-swaps never flash back to `0px`.
    #[inline]
    pub fn trigger(&mut self) {
        let duration = if self.config.duration_ms.is_finite() {
            self.config.duration_ms.max(1.0)
        } else {
            140.0
        };
        if self.active {
            let t = (self.elapsed_ms / duration).clamp(0.0, 1.0);
            let current_pulse = (PI * t).sin().clamp(0.0, 1.0);
            // Map onto ascending half `[0.0, 0.5]` preserving exact current blur intensity.
            let ascending_t = current_pulse.asin() / PI;
            self.elapsed_ms = ascending_t * duration;
        } else {
            self.elapsed_ms = 0.0;
            self.active = true;
        }
    }

    /// Advances the bridge clock by `dt_ms` and returns the current [`BlurSwapSample`].
    pub fn tick(&mut self, dt_ms: f32, reduced_motion: bool) -> BlurSwapSample {
        if reduced_motion {
            self.active = false;
            self.elapsed_ms = 0.0;
            return BlurSwapSample::REST;
        }
        if !self.active {
            return BlurSwapSample::REST;
        }
        let dt = if dt_ms.is_finite() && dt_ms > 0.0 {
            dt_ms
        } else {
            0.0
        };
        let duration = if self.config.duration_ms.is_finite() {
            self.config.duration_ms.max(1.0)
        } else {
            140.0
        };
        self.elapsed_ms += dt;
        if self.elapsed_ms >= duration {
            self.active = false;
            self.elapsed_ms = duration;
            return BlurSwapSample::REST;
        }
        self.sample(false)
    }

    /// Samples the current frame without advancing the clock.
    #[inline]
    pub fn sample(&self, reduced_motion: bool) -> BlurSwapSample {
        if reduced_motion || !self.active {
            return BlurSwapSample::REST;
        }
        let duration = if self.config.duration_ms.is_finite() {
            self.config.duration_ms.max(1.0)
        } else {
            140.0
        };
        let t = (self.elapsed_ms / duration).clamp(0.0, 1.0);
        let pulse = (PI * t).sin().clamp(0.0, 1.0);
        let max_blur = if self.config.max_blur_px.is_finite() {
            self.config.max_blur_px.max(0.0)
        } else {
            2.0
        };
        let scale_dip = if self.config.scale_dip.is_finite() {
            self.config.scale_dip.clamp(0.85, 1.0)
        } else {
            0.98
        };
        BlurSwapSample {
            blur_px: max_blur * pulse,
            opacity: 1.0 - 0.16 * pulse,
            scale: 1.0 - (1.0 - scale_dip) * pulse,
            active: true,
        }
    }
}

// ---------------------------------------------------------------------------
// 2. ProgressiveBlurEdge (stacked masked blur bands + fast-scroll reduction)
// ---------------------------------------------------------------------------

/// Sticky viewport edge where progressive blur dissolves scrolling content, unified onto
/// [`nativeview_tables::tables::Side`].
pub type BlurEdgeSide = nativeview_tables::tables::Side;

/// Mask gradient angle in degrees (clockwise from 12 o'clock) pointing from the opaque blur
/// edge toward clear content.
#[inline]
pub const fn blur_edge_mask_angle_deg(side: BlurEdgeSide) -> f32 {
    const ANGLES: [f32; 4] = [180.0, 0.0, 90.0, 270.0];
    ANGLES[side as usize]
}

/// Maximum number of stacked progressive blur bands (fixed stack capacity for 0-alloc layout).
pub const MAX_PROGRESSIVE_BLUR_BANDS: usize = 6;

/// Configuration for [`compute_progressive_blur_bands`].
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ProgressiveBlurConfig {
    /// Which sticky edge hosts the progressive blur.
    pub side: BlurEdgeSide,
    /// Total depth of the progressive blur gradient in logical pixels (default `64.0`).
    pub depth_px: f32,
    /// Maximum backdrop blur radius at the outermost edge in logical pixels (default `12.0`).
    pub max_blur_px: f32,
    /// Number of stacked masked blur bands (`1..=6`, default `4`).
    pub band_count: u8,
    /// Scroll speed (`px/s`) above which fast-scroll blur attenuation begins (default `600.0`).
    pub fast_scroll_start_px_s: f32,
    /// Scroll speed (`px/s`) at which attenuation reaches `min_fast_scroll_factor` (default `2400.0`).
    pub fast_scroll_full_px_s: f32,
    /// Minimum blur multiplier during maximum fling velocity (default `0.25`).
    pub min_fast_scroll_factor: f32,
}

impl Default for ProgressiveBlurConfig {
    #[inline]
    fn default() -> Self {
        Self {
            side: BlurEdgeSide::Top,
            depth_px: 64.0,
            max_blur_px: 12.0,
            band_count: 4,
            fast_scroll_start_px_s: 600.0,
            fast_scroll_full_px_s: 2400.0,
            min_fast_scroll_factor: 0.25,
        }
    }
}

/// One stacked masked blur band computed by [`compute_progressive_blur_bands`].
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct ProgressiveBlurBand {
    /// Backdrop blur radius for this band in logical pixels.
    pub blur_px: f32,
    /// Linear mask opaque start fraction (`0.0..=1.0`).
    pub mask_opaque_end: f32,
    /// Linear mask fade-out end fraction (`0.0..=1.0`).
    pub mask_transparent_end: f32,
    /// Depth of this band as a fraction of `config.depth_px` (`0.0..=1.0`).
    pub depth_fraction: f32,
    /// Linear mask angle in degrees.
    pub angle_deg: f32,
}

/// Fixed-capacity, zero-allocation progressive blur band schedule.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ProgressiveBlurLayout {
    bands: [ProgressiveBlurBand; MAX_PROGRESSIVE_BLUR_BANDS],
    len: u8,
    /// Effective velocity/motion attenuation multiplier (`0.0..=1.0`).
    pub effective_scale: f32,
}

impl ProgressiveBlurLayout {
    /// Returns the active slice of stacked bands from widest/lightest to tightest/heaviest blur.
    #[inline]
    pub fn as_slice(&self) -> &[ProgressiveBlurBand] {
        &self.bands[..self.len as usize]
    }
}

/// Computes the fast-scroll opacity attenuation multiplier in `[min_fast_scroll_factor, 1.0]`
/// (returns `1.0` under `reduced_motion` so the single static half-blur band is never
/// double-attenuated). Strictly zero-allocation (`Copy`).
#[inline]
pub fn progressive_blur_velocity_scale(
    config: ProgressiveBlurConfig,
    scroll_velocity_px_s: f32,
    reduced_motion: bool,
) -> f32 {
    if reduced_motion {
        return 1.0;
    }
    let speed = if scroll_velocity_px_s.is_finite() {
        scroll_velocity_px_s.abs()
    } else {
        0.0
    };
    let v_start = if config.fast_scroll_start_px_s.is_finite() {
        config.fast_scroll_start_px_s.max(0.0)
    } else {
        600.0
    };
    let v_full = if config.fast_scroll_full_px_s.is_finite() {
        config.fast_scroll_full_px_s.max(v_start + 1.0)
    } else {
        (v_start + 1800.0).max(2400.0)
    };
    let min_factor = if config.min_fast_scroll_factor.is_finite() {
        config.min_fast_scroll_factor.clamp(0.0, 1.0)
    } else {
        0.25
    };
    let vel_t = ((speed - v_start) / (v_full - v_start)).clamp(0.0, 1.0);
    let smooth_t = vel_t * vel_t * (3.0 - 2.0 * vel_t);
    1.0 - (1.0 - min_factor) * smooth_t
}

/// Computes stacked masked progressive blur bands with automatic fast-scroll GPU blur reduction.
/// Strictly zero-allocation (`Copy`).
pub fn compute_progressive_blur_bands(
    config: ProgressiveBlurConfig,
    scroll_velocity_px_s: f32,
    reduced_motion: bool,
) -> ProgressiveBlurLayout {
    let mut bands = [ProgressiveBlurBand::default(); MAX_PROGRESSIVE_BLUR_BANDS];
    let angle_deg = blur_edge_mask_angle_deg(config.side);
    let max_blur = if config.max_blur_px.is_finite() && config.max_blur_px > 0.0 {
        config.max_blur_px
    } else {
        0.0
    };

    if reduced_motion {
        bands[0] = ProgressiveBlurBand {
            blur_px: max_blur * 0.5,
            mask_opaque_end: 0.35,
            mask_transparent_end: 1.0,
            depth_fraction: 1.0,
            angle_deg,
        };
        return ProgressiveBlurLayout {
            bands,
            len: 1,
            effective_scale: 0.5,
        };
    }

    let effective_scale = progressive_blur_velocity_scale(config, scroll_velocity_px_s, false);

    let count = (config.band_count as usize).clamp(1, MAX_PROGRESSIVE_BLUR_BANDS);
    let n = count as f32;
    for (idx, slot) in bands.iter_mut().enumerate().take(count) {
        let rank = (idx + 1) as f32 / n;
        let blur_px = max_blur * rank.powf(1.8) * effective_scale;
        let depth_fraction = 1.0 - (idx as f32 / n) * 0.72;
        let mask_opaque_end = (0.15 + 0.35 * rank).clamp(0.0, 0.85);
        *slot = ProgressiveBlurBand {
            blur_px,
            mask_opaque_end,
            mask_transparent_end: 1.0,
            depth_fraction,
            angle_deg,
        };
    }

    ProgressiveBlurLayout {
        bands,
        len: count as u8,
        effective_scale,
    }
}

// ---------------------------------------------------------------------------
// 3. ButtonToInputMorph (interruptible morphing button -> inline input)
// ---------------------------------------------------------------------------

/// Lifecycle phase of [`ButtonToInputState`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum MorphPhase {
    /// Resting compact trigger button.
    #[default]
    Collapsed,
    /// Expanding smoothly from button width to input width.
    Expanding,
    /// Fully expanded inline input field.
    Expanded,
    /// Collapsing smoothly from input width back to button width.
    Collapsing,
}

/// Configuration for [`ButtonToInputState`].
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ButtonToInputConfig {
    /// Resting trigger button width in logical pixels (default `112.0`).
    pub collapsed_width_px: f32,
    /// Expanded inline input width in logical pixels (default `280.0`).
    pub expanded_width_px: f32,
    /// Shared control height in logical pixels (default `36.0`; `0.0` uses intrinsic height).
    pub height_px: f32,
    /// Expansion/collapse duration in milliseconds (default `220.0`).
    pub duration_ms: f32,
    /// Subtle midpoint blur bridge in logical pixels during label/input crossfade (default `2.0`).
    pub blur_bridge_px: f32,
}

impl Default for ButtonToInputConfig {
    #[inline]
    fn default() -> Self {
        Self {
            collapsed_width_px: 112.0,
            expanded_width_px: 280.0,
            height_px: 36.0,
            duration_ms: 220.0,
            blur_bridge_px: 2.0,
        }
    }
}

/// Interpolated visual frame emitted by [`ButtonToInputState`] (`Copy`, 0-alloc).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct MorphFrame {
    /// Interpolated container width in logical pixels.
    pub width_px: f32,
    /// Resting collapsed width in logical pixels (preserved for config-less reduced-motion snaps).
    pub collapsed_width_px: f32,
    /// Full expanded width in logical pixels (preserved for config-less reduced-motion snaps).
    pub expanded_width_px: f32,
    /// Container height in logical pixels (`0.0` = auto/intrinsic height).
    pub height_px: f32,
    /// Eased morph progress (`0.0` = button, `1.0` = input).
    pub progress: f32,
    /// Opacity of the trigger button content (`1.0` → `0.0`).
    pub button_opacity: f32,
    /// Opacity of the inline input content (`0.0` → `1.0`).
    pub input_opacity: f32,
    /// Mid-transition crossfade blur (`0.0` at endpoints and under reduced motion).
    pub blur_px: f32,
    /// `true` once the editable input should hold keyboard focus (cleared immediately on collapse).
    pub focus_input: bool,
    /// Current lifecycle phase.
    pub phase: MorphPhase,
}

/// Pure, `Copy`, zero-allocation state machine for a morphing button → inline input with
/// mid-flight reversal, immediate focus release on collapse, and complete reduced-motion poses.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ButtonToInputState {
    config: ButtonToInputConfig,
    phase: MorphPhase,
    linear_t: f32,
}

impl Default for ButtonToInputState {
    #[inline]
    fn default() -> Self {
        Self::new(ButtonToInputConfig::default())
    }
}

#[inline]
fn sanitize_morph_endpoints(collapsed_w: f32, expanded_w: f32) -> (f32, f32) {
    let w0 = if collapsed_w.is_finite() && collapsed_w >= 0.0 {
        collapsed_w
    } else {
        112.0
    };
    let w1 = if expanded_w.is_finite() && expanded_w >= 0.0 {
        expanded_w.max(w0)
    } else {
        280.0_f32.max(w0)
    };
    (w0, w1)
}

impl ButtonToInputState {
    /// Creates a collapsed [`ButtonToInputState`].
    #[inline]
    pub const fn new(config: ButtonToInputConfig) -> Self {
        Self {
            config,
            phase: MorphPhase::Collapsed,
            linear_t: 0.0,
        }
    }

    /// Returns the active [`MorphPhase`].
    #[inline]
    pub const fn phase(&self) -> MorphPhase {
        self.phase
    }

    /// Returns `true` when open or currently expanding.
    #[inline]
    pub const fn is_open_or_opening(&self) -> bool {
        matches!(self.phase, MorphPhase::Expanding | MorphPhase::Expanded)
    }

    /// Starts expanding (smoothly reversing mid-flight if currently collapsing).
    #[inline]
    pub fn open(&mut self) {
        if self.phase != MorphPhase::Expanded {
            self.phase = MorphPhase::Expanding;
        }
    }

    /// Starts collapsing back to the trigger button (smoothly reversing mid-flight if expanding).
    #[inline]
    pub fn close(&mut self) {
        if self.phase != MorphPhase::Collapsed {
            self.phase = MorphPhase::Collapsing;
        }
    }

    /// Toggles direction seamlessly, even mid-flight.
    #[inline]
    pub fn toggle(&mut self) {
        if self.is_open_or_opening() {
            self.close();
        } else {
            self.open();
        }
    }

    /// Advances the morph clock by `dt_ms` and returns the interpolated [`MorphFrame`].
    pub fn tick(&mut self, dt_ms: f32, reduced_motion: bool) -> MorphFrame {
        if reduced_motion {
            match self.phase {
                MorphPhase::Expanding | MorphPhase::Expanded => {
                    self.phase = MorphPhase::Expanded;
                    self.linear_t = 1.0;
                }
                MorphPhase::Collapsing | MorphPhase::Collapsed => {
                    self.phase = MorphPhase::Collapsed;
                    self.linear_t = 0.0;
                }
            }
            return self.frame(true);
        }

        let dt = if dt_ms.is_finite() && dt_ms > 0.0 {
            dt_ms
        } else {
            0.0
        };
        let duration = if self.config.duration_ms.is_finite() {
            self.config.duration_ms.max(1.0)
        } else {
            220.0
        };
        let step = dt / duration;
        match self.phase {
            MorphPhase::Expanding => {
                self.linear_t = (self.linear_t + step).min(1.0);
                if self.linear_t >= 1.0 {
                    self.phase = MorphPhase::Expanded;
                }
            }
            MorphPhase::Collapsing => {
                self.linear_t = (self.linear_t - step).max(0.0);
                if self.linear_t <= 0.0 {
                    self.phase = MorphPhase::Collapsed;
                }
            }
            MorphPhase::Collapsed | MorphPhase::Expanded => {}
        }
        self.frame(false)
    }

    /// Evaluates the current [`MorphFrame`] without mutating state.
    ///
    /// Under `reduced_motion == true`, resolves the complete snapped target pose immediately
    /// (`progress = 1.0` when opening/open, `0.0` when closing/closed, `blur_px = 0.0`).
    #[inline]
    pub fn frame(&self, reduced_motion: bool) -> MorphFrame {
        let (phase, t) = if reduced_motion {
            match self.phase {
                MorphPhase::Expanding | MorphPhase::Expanded => (MorphPhase::Expanded, 1.0),
                MorphPhase::Collapsing | MorphPhase::Collapsed => (MorphPhase::Collapsed, 0.0),
            }
        } else {
            (self.phase, self.linear_t.clamp(0.0, 1.0))
        };
        let eased = t * t * (3.0 - 2.0 * t);
        let (w0, w1) = sanitize_morph_endpoints(
            self.config.collapsed_width_px,
            self.config.expanded_width_px,
        );
        let width_px = w0 + (w1 - w0) * eased;
        let button_opacity = (1.0 - eased * 1.8).clamp(0.0, 1.0);
        let input_opacity = ((eased - 0.25) / 0.75).clamp(0.0, 1.0);
        let blur_px = if reduced_motion {
            0.0
        } else {
            let max_b = if self.config.blur_bridge_px.is_finite() {
                self.config.blur_bridge_px.max(0.0)
            } else {
                2.0
            };
            max_b * (PI * t).sin().clamp(0.0, 1.0)
        };
        // Clear `focus_input` immediately when collapsing so departing inputs never keep focus.
        let focus_input = matches!(phase, MorphPhase::Expanded)
            || (phase == MorphPhase::Expanding && eased >= 0.85);
        MorphFrame {
            width_px,
            collapsed_width_px: w0,
            expanded_width_px: w1,
            height_px: if self.config.height_px.is_finite() {
                self.config.height_px.max(0.0)
            } else {
                0.0
            },
            progress: eased,
            button_opacity,
            input_opacity,
            blur_px,
            focus_input,
            phase,
        }
    }
}

impl MorphFrame {
    /// Snaps any in-flight morph frame to its complete target endpoint under OS `ReducedMotion`,
    /// zeroing blur and resolving `phase`, opacities, `focus_input`, and full endpoint width
    /// (including valid `0.0` endpoint widths) even when `config` is `None`.
    #[inline]
    pub fn snapped_for_reduced_motion(self, config: Option<ButtonToInputConfig>) -> Self {
        let open = matches!(self.phase, MorphPhase::Expanding | MorphPhase::Expanded);
        let (raw_w0, raw_w1) = match config {
            Some(c) => (c.collapsed_width_px, c.expanded_width_px),
            None => (self.collapsed_width_px, self.expanded_width_px),
        };
        let (w0, w1) = sanitize_morph_endpoints(raw_w0, raw_w1);
        let width_px = if open { w1 } else { w0 };
        let height_px = match config {
            Some(c) if c.height_px.is_finite() => c.height_px.max(0.0),
            _ => self.height_px,
        };
        Self {
            width_px,
            collapsed_width_px: w0,
            expanded_width_px: w1,
            height_px,
            progress: if open { 1.0 } else { 0.0 },
            button_opacity: if open { 0.0 } else { 1.0 },
            input_opacity: if open { 1.0 } else { 0.0 },
            blur_px: 0.0,
            focus_input: open,
            phase: if open {
                MorphPhase::Expanded
            } else {
                MorphPhase::Collapsed
            },
        }
    }
}
