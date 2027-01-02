//! Scrubbable multi-detent floating panel morph engine ([`DetentMorphEngine`]) and canonical
//! screen-coordinate anchor ([`ScreenAnchorRect`]) for menu-bar / tray flyouts across Apple,
//! Windows, Linux, and Web.
//!
//! Zero heap allocations in steady-state ticks (inline fixed-capacity detent table).

use nativeview_abi::num::{finite_non_neg_f32, finite_or_f32, positive_or_f32};
use nativeview_physics::{SpringSpec, SpringState};
use nativeview_interop::{
    compute_flyout_placement, snap_rect_to_scale, BarEdge, WindowRect,
    DEFAULT_FLYOUT_ANCHOR_GAP_PX, DEFAULT_FLYOUT_SCREEN_MARGIN_PX,
};

use crate::convert::edge_to_interop;
use crate::spec::{FlyoutEdge, ScreenRect};

use super::anchor::ScreenAnchorRect;

/// Maximum number of detents stored inline per [`DetentMorphEngine`] (zero heap allocation).
pub const MAX_MORPH_DETENTS: usize = 8;

/// Default velocity-projection horizon in seconds (matching Apple sheet deceleration feel).
pub const DEFAULT_PROJECTION_TIME_S: f32 = 0.16;

/// Semantic kind of one floating panel detent.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DetentKind {
    Pill,
    Compact,
    Expanded,
    Custom(u16),
}

/// Visual polarity adjusting backdrop vibrancy translucency for Light vs Dark mode.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum ColorPolarity {
    #[default]
    Light,
    Dark,
}

/// Geometry and visual styling of a single floating panel detent.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct DetentSpec {
    pub kind: DetentKind,
    pub width: f32,
    pub height: f32,
    pub corner_radius: f32,
    /// Apple continuous squircle factor (`0.0` = circular arc, `1.0` = full continuous squircle).
    pub squircle_continuity: f32,
    /// Base backdrop vibrancy alpha in `0.0..=1.0`.
    pub vibrancy_alpha: f32,
}

impl DetentSpec {
    #[must_use]
    #[inline]
    pub const fn new(kind: DetentKind, width: f32, height: f32, corner_radius: f32, squircle_continuity: f32, vibrancy_alpha: f32) -> Self {
        Self { kind, width, height, corner_radius, squircle_continuity, vibrancy_alpha }
    }
    #[must_use] #[inline] pub const fn pill(width: f32, height: f32) -> Self { Self::new(DetentKind::Pill, width, height, height * 0.5, 1.0, 0.88) }
    #[must_use] #[inline] pub const fn compact(width: f32, height: f32) -> Self { Self::new(DetentKind::Compact, width, height, 16.0, 1.0, 0.92) }
    #[must_use] #[inline] pub const fn expanded(width: f32, height: f32) -> Self { Self::new(DetentKind::Expanded, width, height, 14.0, 1.0, 0.96) }
    #[must_use]
    #[inline]
    fn sanitized(self) -> Self {
        Self {
            kind: self.kind, width: positive_or_f32(self.width, 200.0), height: positive_or_f32(self.height, 44.0),
            corner_radius: finite_non_neg_f32(self.corner_radius),
            squircle_continuity: finite_or_f32(self.squircle_continuity, 1.0).clamp(0.0, 1.0),
            vibrancy_alpha: finite_or_f32(self.vibrancy_alpha, 0.92).clamp(0.0, 1.0),
        }
    }
}

/// Configuration for [`DetentMorphEngine`].
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct DetentMorphConfig {
    pub spring: SpringSpec,
    pub anchor_gap_px: f32,
    pub screen_margin_px: f32,
    pub rubber_band_limit: f32,
    pub projection_time_s: f32,
    pub preferred_edge: FlyoutEdge,
    pub polarity: ColorPolarity,
}

impl Default for DetentMorphConfig {
    #[inline]
    fn default() -> Self {
        Self {
            spring: SpringSpec::from_duration_bounce(0.36, 0.14),
            anchor_gap_px: DEFAULT_FLYOUT_ANCHOR_GAP_PX,
            screen_margin_px: DEFAULT_FLYOUT_SCREEN_MARGIN_PX,
            rubber_band_limit: 0.35,
            projection_time_s: DEFAULT_PROJECTION_TIME_S,
            preferred_edge: FlyoutEdge::Auto,
            polarity: ColorPolarity::Light,
        }
    }
}

/// Projects `(pos, vel)` forward along a deceleration horizon and returns the nearest detent index
/// in `detents` (clamped safely to `0..detents.len()`).
#[must_use]
pub fn project_detent(pos: f32, vel: f32, detents: &[f32], projection_time_s: f32) -> usize {
    if detents.is_empty() {
        return 0;
    }
    let p = finite_or_f32(pos, detents[0]);
    let v = finite_or_f32(vel, 0.0);
    let horizon = if projection_time_s.is_finite() && projection_time_s >= 0.0 {
        projection_time_s
    } else {
        DEFAULT_PROJECTION_TIME_S
    };
    let projected = p + v * horizon;
    let mut best_idx = 0usize;
    let mut best_dist = f32::INFINITY;
    for (idx, &d) in detents.iter().enumerate() {
        if !d.is_finite() {
            continue;
        }
        let dist = (projected - d).abs();
        if dist < best_dist {
            best_dist = dist;
            best_idx = idx;
        }
    }
    best_idx
}

/// Zero-allocation per-frame morph output emitted by [`DetentMorphEngine::tick`].
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct MorphFrame {
    /// Clamped, display-scale-snapped logical screen bounds for the floating panel.
    pub bounds: ScreenRect,
    /// Interpolated corner radius in logical pixels.
    pub corner_radius: f32,
    /// Interpolated Apple continuous squircle factor (`0.0..=1.0`).
    pub squircle_continuity: f32,
    /// Polarity-adjusted vibrancy alpha (`0.0..=1.0`).
    pub vibrancy_alpha: f32,
    /// Continuous detent progress coordinate (`0.0..=(detent_count - 1)`, may rubber-band outside).
    pub progress: f32,
    /// Nearest detent index for VoiceOver / a11y announcements.
    pub active_detent: usize,
    /// Spring target detent index.
    pub target_detent: usize,
    /// Total number of configured detents.
    pub detent_count: usize,
    /// Concrete edge selected relative to the anchor after work-area flip checks.
    pub resolved_edge: FlyoutEdge,
    /// `true` while a pointer/touch scrub gesture owns the morph progress 1:1.
    pub is_scrubbing: bool,
    /// `true` when settled (display link can go idle).
    pub settled: bool,
}

#[inline]
fn lerp(a: f32, b: f32, t: f32) -> f32 {
    a + (b - a) * t
}

#[inline]
fn rubber_band(overshoot: f32, limit: f32) -> f32 {
    let lim = if limit.is_finite() && limit > 0.0 { limit } else { 0.35 };
    let mag = overshoot.abs();
    let damped = (mag * lim) / (mag + lim);
    if overshoot < 0.0 { -damped } else { damped }
}

/// Pure, sans-IO, zero-allocation scrubbable multi-detent floating panel morph engine.
#[derive(Debug, Clone, Copy)]
pub struct DetentMorphEngine {
    anchor: ScreenAnchorRect,
    config: DetentMorphConfig,
    detents: [DetentSpec; MAX_MORPH_DETENTS],
    detent_count: usize,
    spring: SpringState,
    target_detent: usize,
    scrubbing: bool,
    raw_scrub_progress: f32,
}

impl DetentMorphEngine {
    /// Creates a new morph engine from `anchor` and `detents` (clamped to `1..=MAX_MORPH_DETENTS`,
    /// sorted ascending by primary expansion extent and deduplicated so scrubbing is always monotone).
    #[must_use]
    pub fn new(
        anchor: ScreenAnchorRect,
        detents: &[DetentSpec],
        initial_detent: usize,
        config: DetentMorphConfig,
    ) -> Self {
        let anchor = anchor.sanitized();
        let horizontal = matches!(anchor.bar_edge, BarEdge::Left | BarEdge::Right);
        let primary_ext = |d: DetentSpec| if horizontal { d.width } else { d.height };

        let mut table = [DetentSpec::pill(180.0, 36.0); MAX_MORPH_DETENTS];
        let mut order = [0usize; MAX_MORPH_DETENTS];
        let raw_count = if detents.is_empty() {
            table[0] = DetentSpec::pill(180.0, 36.0);
            table[1] = DetentSpec::compact(320.0, 220.0);
            table[2] = DetentSpec::expanded(380.0, 520.0);
            order[0] = 0;
            order[1] = 1;
            order[2] = 2;
            3
        } else {
            let n = detents.len().min(MAX_MORPH_DETENTS);
            for i in 0..n {
                table[i] = detents[i].sanitized();
                order[i] = i;
            }
            // Insertion sort inline (zero alloc) by ascending primary extent.
            for i in 1..n {
                let d_key = table[i];
                let o_key = order[i];
                let k_ext = primary_ext(d_key);
                let mut j = i;
                while j > 0 && primary_ext(table[j - 1]) > k_ext {
                    table[j] = table[j - 1];
                    order[j] = order[j - 1];
                    j -= 1;
                }
                table[j] = d_key;
                order[j] = o_key;
            }
            n
        };
        let requested_orig = initial_detent.min(raw_count.saturating_sub(1));
        // Deduplicate consecutive identical primary extents while mapping `requested_orig`.
        let mut count = 0usize;
        let mut mapped_init = 0usize;
        for i in 0..raw_count {
            let is_dup = count > 0 && (primary_ext(table[i]) - primary_ext(table[count - 1])).abs() < 0.5;
            if is_dup {
                if order[i] == requested_orig {
                    mapped_init = count - 1;
                }
            } else {
                table[count] = table[i];
                if order[i] == requested_orig {
                    mapped_init = count;
                }
                count += 1;
            }
        }
        let init = mapped_init.min(count.saturating_sub(1));
        Self {
            anchor,
            config,
            detents: table,
            detent_count: count,
            spring: SpringState::settled(init as f32),
            target_detent: init,
            scrubbing: false,
            raw_scrub_progress: init as f32,
        }
    }

    /// Creates a canonical 3-detent menu-bar morph (`Pill` -> `Compact` -> `Expanded`).
    #[must_use]
    pub fn menu_bar_defaults(anchor: ScreenAnchorRect, config: DetentMorphConfig) -> Self {
        let detents = [
            DetentSpec::pill(180.0, 36.0),
            DetentSpec::compact(320.0, 220.0),
            DetentSpec::expanded(380.0, 520.0),
        ];
        Self::new(anchor, &detents, 0, config)
    }

    #[must_use] #[inline] pub const fn detent_count(&self) -> usize { self.detent_count }
    #[must_use] #[inline] pub const fn target_detent(&self) -> usize { self.target_detent }
    #[must_use] #[inline] pub const fn progress(&self) -> f32 { self.spring.value }
    #[must_use] #[inline] pub const fn velocity(&self) -> f32 { self.spring.velocity }
    #[must_use] #[inline] pub const fn is_scrubbing(&self) -> bool { self.scrubbing }
    pub fn set_anchor(&mut self, anchor: ScreenAnchorRect) { self.anchor = anchor.sanitized(); }
    pub fn set_polarity(&mut self, polarity: ColorPolarity) { self.config.polarity = polarity; }

    /// Programmatically retargets to `index`, preserving live spring velocity for mid-flight
    /// interruption and reversal without velocity reset.
    pub fn select_detent(&mut self, index: usize) {
        let clamped = index.min(self.detent_count.saturating_sub(1));
        self.scrubbing = false;
        self.target_detent = clamped;
        self.spring.retarget(clamped as f32);
    }

    /// Enters 1:1 scrub mode, seamlessly catching any in-flight spring at its live position.
    pub fn begin_scrub(&mut self) {
        self.scrubbing = true;
        self.raw_scrub_progress = self.spring.value;
    }

    /// Expansion axis sign (`+1.0` when pulling down/right expands, `-1.0` when pulling up/left expands).
    #[inline]
    fn scrub_axis_sign(&self) -> f32 {
        match self.anchor.bar_edge {
            BarEdge::Bottom | BarEdge::Right => -1.0,
            BarEdge::Top | BarEdge::Left | BarEdge::Unknown => 1.0,
        }
    }

    /// Pixel span between adjacent detents around `progress` along the bar's expansion axis.
    #[inline]
    fn segment_span_px(&self, progress: f32) -> f32 {
        let horizontal = matches!(self.anchor.bar_edge, BarEdge::Left | BarEdge::Right);
        if self.detent_count <= 1 {
            let ext = if horizontal { self.detents[0].width } else { self.detents[0].height };
            return ext.max(48.0);
        }
        let max_i = self.detent_count - 1;
        let lo = (progress.floor().clamp(0.0, (max_i - 1) as f32)) as usize;
        let hi = (lo + 1).min(max_i);
        let span = if horizontal {
            (self.detents[hi].width - self.detents[lo].width).abs()
        } else {
            (self.detents[hi].height - self.detents[lo].height).abs()
        };
        span.max(32.0)
    }

    /// Updates 1:1 gesture scrub by `delta_px` (positive = downward / rightward screen delta) and
    /// instantaneous pointer velocity `velocity_px_s`, consuming `delta_px` segment-by-segment
    /// across heterogeneous detent spans so pixel tracking stays exact.
    pub fn update_scrub(&mut self, delta_px: f32, velocity_px_s: f32) {
        if !self.scrubbing {
            self.begin_scrub();
        }
        let sign = self.scrub_axis_sign();
        let d_px = if delta_px.is_finite() { delta_px * sign } else { 0.0 };
        let v_px = if velocity_px_s.is_finite() { velocity_px_s * sign } else { 0.0 };
        let max_p = (self.detent_count.saturating_sub(1)) as f32;

        if self.detent_count <= 1 {
            let span = self.segment_span_px(0.0);
            self.raw_scrub_progress += d_px / span;
        } else {
            let mut rem = d_px;
            for _ in 0..(MAX_MORPH_DETENTS + 2) {
                if rem.abs() <= 1e-5 {
                    break;
                }
                if rem > 0.0 {
                    if self.raw_scrub_progress < 0.0 {
                        let span = self.segment_span_px(0.0);
                        let px_to_zero = -self.raw_scrub_progress * span;
                        if rem <= px_to_zero {
                            self.raw_scrub_progress += rem / span;
                            break;
                        }
                        rem -= px_to_zero;
                        self.raw_scrub_progress = 0.0;
                    } else if self.raw_scrub_progress >= max_p {
                        let span = self.segment_span_px(max_p);
                        self.raw_scrub_progress += rem / span;
                        break;
                    } else {
                        let seg = (self.raw_scrub_progress.floor() as usize).min(self.detent_count - 2);
                        let span = self.segment_span_px(seg as f32);
                        let next_edge = (seg + 1) as f32;
                        let px_to_edge = (next_edge - self.raw_scrub_progress) * span;
                        if rem <= px_to_edge {
                            self.raw_scrub_progress += rem / span;
                            break;
                        }
                        rem -= px_to_edge;
                        self.raw_scrub_progress = next_edge;
                    }
                } else if self.raw_scrub_progress > max_p {
                    let span = self.segment_span_px(max_p);
                    let px_to_max = (self.raw_scrub_progress - max_p) * span;
                    if -rem <= px_to_max {
                        self.raw_scrub_progress += rem / span;
                        break;
                    }
                    rem += px_to_max;
                    self.raw_scrub_progress = max_p;
                } else if self.raw_scrub_progress <= 0.0 {
                    let span = self.segment_span_px(0.0);
                    self.raw_scrub_progress += rem / span;
                    break;
                } else {
                    let seg = ((self.raw_scrub_progress.ceil() as usize).saturating_sub(1))
                        .min(self.detent_count - 2);
                    let span = self.segment_span_px(seg as f32);
                    let prev_edge = seg as f32;
                    let px_to_edge = (self.raw_scrub_progress - prev_edge) * span;
                    if -rem <= px_to_edge {
                        self.raw_scrub_progress += rem / span;
                        break;
                    }
                    rem += px_to_edge;
                    self.raw_scrub_progress = prev_edge;
                }
            }
        }

        let eff = if self.raw_scrub_progress < 0.0 {
            rubber_band(self.raw_scrub_progress, self.config.rubber_band_limit)
        } else if self.raw_scrub_progress > max_p {
            max_p + rubber_band(self.raw_scrub_progress - max_p, self.config.rubber_band_limit)
        } else {
            self.raw_scrub_progress
        };
        let end_span = self.segment_span_px(eff);
        self.spring.value = eff;
        self.spring.target = eff;
        self.spring.velocity = v_px / end_span;
    }

    /// Ends scrubbing, projects the target detent using `velocity_px_s`, and hands off live
    /// momentum directly into the spring with zero velocity reset. Returns the selected detent.
    pub fn end_scrub(&mut self, velocity_px_s: f32) -> usize {
        self.scrubbing = false;
        let sign = self.scrub_axis_sign();
        let span = self.segment_span_px(self.spring.value);
        let v_detent = if velocity_px_s.is_finite() {
            (velocity_px_s * sign) / span
        } else {
            self.spring.velocity
        };
        self.spring.velocity = v_detent;
        let mut positions = [0.0f32; MAX_MORPH_DETENTS];
        for (i, slot) in positions.iter_mut().take(self.detent_count).enumerate() {
            *slot = i as f32;
        }
        let target = project_detent(
            self.spring.value,
            v_detent,
            &positions[..self.detent_count],
            self.config.projection_time_s,
        );
        self.target_detent = target;
        self.spring.retarget(target as f32);
        target
    }

    /// Advances the morph by `dt_s` seconds (snapping immediately under `reduced_motion`) with
    /// zero heap allocations.
    #[must_use]
    pub fn tick(&mut self, dt_s: f32, reduced_motion: bool) -> MorphFrame {
        let settled = if self.scrubbing {
            false
        } else {
            self.spring.step_or_snap(&self.config.spring, dt_s, reduced_motion)
        };
        self.frame(settled)
    }

    /// Computes the current [`MorphFrame`] at the live `progress` without advancing time.
    #[must_use]
    pub fn frame(&self, settled: bool) -> MorphFrame {
        let max_i = self.detent_count.saturating_sub(1);
        let p = self.spring.value;
        let horizontal = matches!(self.anchor.bar_edge, BarEdge::Left | BarEdge::Right);
        let overscroll = if p < 0.0 {
            p
        } else if p > max_i as f32 {
            p - max_i as f32
        } else {
            0.0
        };
        let major_scale = (1.0 + overscroll * 0.12).clamp(0.88, 1.12);
        let minor_scale = (1.0 + overscroll * 0.04).clamp(0.94, 1.06);
        let (scale_w, scale_h) = if horizontal {
            (major_scale, minor_scale)
        } else {
            (minor_scale, major_scale)
        };
        let (w, h, radius, squircle, base_alpha) = if max_i == 0 {
            let d = self.detents[0];
            (d.width * scale_w, d.height * scale_h, d.corner_radius, d.squircle_continuity, d.vibrancy_alpha)
        } else {
            let clamped = p.clamp(0.0, max_i as f32);
            let lo = (clamped.floor() as usize).min(max_i - 1);
            let hi = lo + 1;
            let t = (clamped - lo as f32).clamp(0.0, 1.0);
            let a = self.detents[lo];
            let b = self.detents[hi];
            (
                lerp(a.width, b.width, t) * scale_w,
                lerp(a.height, b.height, t) * scale_h,
                lerp(a.corner_radius, b.corner_radius, t),
                lerp(a.squircle_continuity, b.squircle_continuity, t),
                lerp(a.vibrancy_alpha, b.vibrancy_alpha, t),
            )
        };

        let polarity_scale = match self.config.polarity {
            ColorPolarity::Light => 1.0,
            ColorPolarity::Dark => 0.94,
        };
        let vibrancy_alpha = (base_alpha * polarity_scale).clamp(0.0, 1.0);
        let active_detent = (p.round().clamp(0.0, max_i as f32)) as usize;

        let work = WindowRect::new(
            self.anchor.work_area.x,
            self.anchor.work_area.y,
            self.anchor.work_area.width,
            self.anchor.work_area.height,
        );

        let (placed_rect, resolved_edge) = if !self.anchor.is_exact {
            // Wayland or unknown anchor: align cleanly along the reported bar edge inside work area.
            let margin = finite_non_neg_f32(self.config.screen_margin_px);
            let avail_w = (work.width - margin * 2.0).max(1.0);
            let avail_h = (work.height - margin * 2.0).max(1.0);
            let cw = w.min(avail_w);
            let ch = h.min(avail_h);
            let (x, y, edge) = match self.anchor.bar_edge {
                BarEdge::Bottom => (
                    if self.anchor.is_rtl { work.x + margin } else { work.x + (work.width - cw) * 0.5 },
                    work.y + work.height - margin - ch,
                    FlyoutEdge::Top,
                ),
                BarEdge::Left => (
                    work.x + margin,
                    work.y + (work.height - ch) * 0.5,
                    FlyoutEdge::Right,
                ),
                BarEdge::Right => (
                    work.x + work.width - margin - cw,
                    work.y + (work.height - ch) * 0.5,
                    FlyoutEdge::Left,
                ),
                BarEdge::Top | BarEdge::Unknown => (
                    if self.anchor.is_rtl { work.x + margin } else { work.x + (work.width - cw) * 0.5 },
                    work.y + margin,
                    FlyoutEdge::Bottom,
                ),
            };
            (WindowRect::new(x, y, cw, ch), edge)
        } else {
            let anchor_w = WindowRect::new(
                self.anchor.rect.x,
                self.anchor.rect.y,
                self.anchor.rect.width,
                self.anchor.rect.height,
            );
            let placed = compute_flyout_placement(
                anchor_w,
                w,
                h,
                work,
                edge_to_interop(self.config.preferred_edge),
                self.anchor.bar_edge,
                self.config.anchor_gap_px,
                self.config.screen_margin_px,
            );
            let mut r = placed.rect;
            // In RTL mode on horizontal bars (Top/Bottom), bias anchor alignment toward trailing
            // edge (right-aligned to anchor's right edge) while still clamping inside work_area.
            if self.anchor.is_rtl
                && matches!(placed.resolved_edge, nativeview_interop::FlyoutEdge::Bottom | nativeview_interop::FlyoutEdge::Top)
            {
                let margin = if work.width > self.config.screen_margin_px * 2.0 {
                    finite_non_neg_f32(self.config.screen_margin_px)
                } else {
                    0.0
                };
                let rtl_x = (self.anchor.rect.x + self.anchor.rect.width - r.width)
                    .clamp(work.x + margin, (work.x + work.width - margin - r.width).max(work.x + margin));
                r.x = rtl_x;
            }
            let edge = match placed.resolved_edge {
                nativeview_interop::FlyoutEdge::Auto => FlyoutEdge::Auto,
                nativeview_interop::FlyoutEdge::Top => FlyoutEdge::Top,
                nativeview_interop::FlyoutEdge::Bottom => FlyoutEdge::Bottom,
                nativeview_interop::FlyoutEdge::Left => FlyoutEdge::Left,
                nativeview_interop::FlyoutEdge::Right => FlyoutEdge::Right,
            };
            (r, edge)
        };

        let snapped = snap_rect_to_scale(placed_rect, work, self.anchor.scale_factor);
        MorphFrame {
            bounds: ScreenRect::new(snapped.x, snapped.y, snapped.width, snapped.height),
            corner_radius: radius.min(snapped.width.min(snapped.height) * 0.5),
            squircle_continuity: squircle,
            vibrancy_alpha,
            progress: p,
            active_detent,
            target_detent: self.target_detent,
            detent_count: self.detent_count,
            resolved_edge,
            is_scrubbing: self.scrubbing,
            settled,
        }
    }
}
