//! Composable [`SheetPresenter`] / [`SheetHost`] primitive scrubbing scale, subtle edge
//! translation, corner rounding, dim scrim alpha, and optional blur 1:1 with active sheets'
//! open/drag progress (including stacked/nested sheets).

use nativeview_abi::{ColorRgba, DisplayCornerRadii};
use nativeview_physics::{SpringSpec, SpringState};
use nativeview_tables::tables::Side;
use nativeview_tables::transform::Transform2D;

use super::state::default_sheet_spring;

pub use super::presenter_host::{
    SheetHost, SheetPresenter, SheetPresenterContext, use_sheet_presenter,
};

/// Maximum simultaneously registered sheets tracked inline with zero heap allocations.
pub const MAX_STACKED_SHEETS: usize = 8;

const EPS: f32 = 1e-4;

/// Configurable visual effect applied by [`SheetPresenter`] to the underlying screen as sheets
/// open, close, or are dragged.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct PresenterEffectConfig {
    /// Target scale of the underlying screen at `progress == 1.0` (default `0.94`).
    pub scale: f32,
    /// Subtle translation away from the sheet's edge in logical px at `progress == 1.0` (default `10.0`).
    pub translate_px: f32,
    /// Corner radius in logical px applied to the underlying screen at `progress == 1.0` (default `16.0`).
    pub corner_radius_px: f32,
    /// Maximum dim scrim alpha (`0.0..=1.0`) at `progress == 1.0` (default `0.45`).
    pub dim_alpha: f32,
    /// Optional blur radius in logical px applied to the underlying screen at `progress == 1.0`
    /// (default `0.0`; set e.g. `8.0` for frosted-background sheet presentations).
    pub blur_px: f32,
    /// Backdrop color revealed behind the scaled and rounded screen (default opaque black).
    pub backdrop_color: ColorRgba,
    /// Additional scale decrement per stacked sheet beyond the first (default `0.03`).
    pub stack_scale_step: f32,
    /// Additional translation step per stacked sheet in logical px (default `6.0`).
    pub stack_translate_step_px: f32,
}

impl Default for PresenterEffectConfig {
    #[inline]
    fn default() -> Self {
        Self::CARD
    }
}

impl PresenterEffectConfig {
    /// Classic iOS/modern card sheet presenter (`scale: 0.94`, `corner_radius: 16px`, subtle push).
    pub const CARD: Self = Self {
        scale: 0.94,
        translate_px: 10.0,
        corner_radius_px: 16.0,
        dim_alpha: 0.45,
        blur_px: 0.0,
        backdrop_color: ColorRgba::BLACK,
        stack_scale_step: 0.03,
        stack_translate_step_px: 6.0,
    };

    /// Dim-only presenter (no scale, translation, rounding, or blur on the underlying screen).
    pub const NONE: Self = Self {
        scale: 1.0,
        translate_px: 0.0,
        corner_radius_px: 0.0,
        dim_alpha: 0.45,
        blur_px: 0.0,
        backdrop_color: ColorRgba::TRANSPARENT,
        stack_scale_step: 0.0,
        stack_translate_step_px: 0.0,
    };

    /// Subtle presenter (`scale: 0.96`, `corner_radius: 12px`, `translate_px: 6px`).
    pub const SUBTLE: Self = Self {
        scale: 0.96,
        translate_px: 6.0,
        corner_radius_px: 12.0,
        dim_alpha: 0.38,
        blur_px: 0.0,
        backdrop_color: ColorRgba::BLACK,
        stack_scale_step: 0.02,
        stack_translate_step_px: 4.0,
    };

    /// Centered modal dialog presenter (`scale: 0.97`, zero edge push, `corner_radius: 12px`).
    pub const DIALOG: Self = Self {
        scale: 0.97,
        translate_px: 0.0,
        corner_radius_px: 12.0,
        dim_alpha: 0.42,
        blur_px: 0.0,
        backdrop_color: ColorRgba::BLACK,
        stack_scale_step: 0.02,
        stack_translate_step_px: 0.0,
    };

    /// Card presenter with configurable background blur radius (`blur_px`).
    #[inline]
    pub const fn blurred(blur_px: f32) -> Self {
        Self {
            blur_px,
            ..Self::CARD
        }
    }

    /// Sets the target scale factor (clamped to `0.75..=1.0`).
    #[inline]
    pub const fn with_scale(mut self, scale: f32) -> Self {
        self.scale = scale;
        self
    }

    /// Sets the subtle translation distance in logical px.
    #[inline]
    pub const fn with_translate_px(mut self, translate_px: f32) -> Self {
        self.translate_px = translate_px;
        self
    }

    /// Sets the rounded corner radius in logical px.
    #[inline]
    pub const fn with_corner_radius(mut self, corner_radius_px: f32) -> Self {
        self.corner_radius_px = corner_radius_px;
        self
    }

    /// Sets the maximum scrim dim alpha (`0.0..=1.0`).
    #[inline]
    pub const fn with_dim_alpha(mut self, dim_alpha: f32) -> Self {
        self.dim_alpha = dim_alpha;
        self
    }

    /// Sets the background blur radius in logical px (`0.0` disables blur).
    #[inline]
    pub const fn with_blur(mut self, blur_px: f32) -> Self {
        self.blur_px = blur_px;
        self
    }

    /// Sets the backdrop color visible behind the scaled screen.
    #[inline]
    pub const fn with_backdrop_color(mut self, color: ColorRgba) -> Self {
        self.backdrop_color = color;
        self
    }
}

/// Evaluated visual transform produced by [`SheetPresenterState::evaluate`].
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct PresenterTransform {
    /// `true` when at least one sheet has `progress > 0.0`.
    pub active: bool,
    /// Primary normalized progress in `0.0..=1.0`.
    pub progress: f32,
    /// Number of currently active sheets (`progress > 0.0`).
    pub active_count: u8,
    /// Uniform scale factor applied to the presented screen (`<= 1.0`).
    pub scale: f32,
    /// Horizontal translation in logical px.
    pub translate_x: f32,
    /// Vertical translation in logical px.
    pub translate_y: f32,
    /// Rounded corner radius in logical px (`>= 0.0`, equal to the maximum of [`Self::corner_radii`]).
    pub corner_radius_px: f32,
    /// Per-corner radii `[top_left, top_right, bottom_right, bottom_left]` in logical px (`>= 0.0`).
    pub corner_radii: [f32; 4],
    /// `true` when corners should render with continuous G2 squircle curvature (`CornerKind::Squircle`),
    /// `false` for circular quarter-arcs (`CornerKind::Round`, e.g. Android displays).
    pub continuous_corners: bool,
    /// Gaussian blur radius in logical px (`>= 0.0`).
    pub blur_px: f32,
    /// Effective dim scrim alpha (`0.0..=1.0`).
    pub dim_alpha: f32,
    /// Backdrop color revealed behind the scaled screen.
    pub backdrop_color: ColorRgba,
}

impl Default for PresenterTransform {
    #[inline]
    fn default() -> Self {
        Self::IDLE
    }
}

impl PresenterTransform {
    /// Identity resting state when no sheets are open.
    pub const IDLE: Self = Self {
        active: false,
        progress: 0.0,
        active_count: 0,
        scale: 1.0,
        translate_x: 0.0,
        translate_y: 0.0,
        corner_radius_px: 0.0,
        corner_radii: [0.0; 4],
        continuous_corners: true,
        blur_px: 0.0,
        dim_alpha: 0.0,
        backdrop_color: ColorRgba::TRANSPARENT,
    };

    /// Converts this transform to a [`Transform2D`] (returns `None` when identity).
    #[inline]
    pub fn to_transform_2d(&self) -> Option<Transform2D> {
        if !self.active
            || ((self.scale - 1.0).abs() <= EPS
                && self.translate_x.abs() <= EPS
                && self.translate_y.abs() <= EPS)
        {
            None
        } else {
            Some(
                Transform2D::IDENTITY
                    .with_scale(self.scale)
                    .with_translate(self.translate_x, self.translate_y)
                    .with_origin(0.5, 0.5),
            )
        }
    }
}

/// Opaque handle identifying a registered sheet inside a [`SheetPresenter`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct SheetToken(pub u64);

#[derive(Debug, Clone, Copy, PartialEq)]
struct PresenterEntry {
    token: SheetToken,
    side: Side,
    progress: f32,
    effect: Option<PresenterEffectConfig>,
    decaying: bool,
    decay_spring: SpringState,
}

/// Zero-allocation, inline-storage presenter state tracking up to [`MAX_STACKED_SHEETS`] stacked
/// sheets and computing their combined screen transform, corner rounding, dim alpha, and blur.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct SheetPresenterState {
    default_effect: PresenterEffectConfig,
    next_token: u64,
    entries: [Option<PresenterEntry>; MAX_STACKED_SHEETS],
    spring: SpringSpec,
}

impl Default for SheetPresenterState {
    fn default() -> Self {
        Self::new(PresenterEffectConfig::CARD)
    }
}

impl SheetPresenterState {
    /// Creates a new presenter state with `default_effect`.
    #[inline]
    pub fn new(default_effect: PresenterEffectConfig) -> Self {
        Self {
            default_effect,
            next_token: 1,
            entries: [None; MAX_STACKED_SHEETS],
            spring: default_sheet_spring(),
        }
    }

    /// Updates the default [`PresenterEffectConfig`].
    #[inline]
    pub fn set_default_effect(&mut self, effect: PresenterEffectConfig) {
        self.default_effect = effect;
    }

    /// Returns the default [`PresenterEffectConfig`].
    #[inline]
    pub const fn default_effect(&self) -> PresenterEffectConfig {
        self.default_effect
    }

    /// Registers a sheet entry and returns its [`SheetToken`]. Allocation-free.
    pub fn register(
        &mut self,
        side: Side,
        initial_progress: f32,
        effect_override: Option<PresenterEffectConfig>,
    ) -> SheetToken {
        let token = SheetToken(self.next_token);
        self.next_token = self.next_token.wrapping_add(1).max(1);
        let entry = PresenterEntry {
            token,
            side,
            progress: sanitize_unit(initial_progress),
            effect: effect_override,
            decaying: false,
            decay_spring: SpringState::settled(sanitize_unit(initial_progress)),
        };
        if let Some(slot) = self.entries.iter_mut().find(|s| s.is_none()) {
            *slot = Some(entry);
        } else if let Some(slot) = self
            .entries
            .iter_mut()
            .find(|s| s.is_some_and(|e| e.decaying))
        {
            *slot = Some(entry);
        }
        token
    }

    /// Updates an existing entry's live progress (`0.0..=1.0`), physical edge, and optional effect
    /// override. Returns `true` if the state changed. Allocation-free.
    pub fn update(
        &mut self,
        token: SheetToken,
        side: Side,
        progress: f32,
        effect_override: Option<PresenterEffectConfig>,
    ) -> bool {
        let p = sanitize_unit(progress);
        for slot in &mut self.entries {
            if let Some(e) = slot
                && e.token == token
            {
                let changed = e.side != side
                    || (e.progress - p).abs() > EPS
                    || e.effect != effect_override
                    || e.decaying;
                e.side = side;
                e.progress = p;
                e.effect = effect_override;
                e.decaying = false;
                e.decay_spring = SpringState::settled(p);
                return changed;
            }
        }
        false
    }

    /// Unregisters `token`. When `animate_decay` is `true` and the entry still had `progress > 0`,
    /// retains it in a decaying spring state so the presented screen smoothly un-scales back to
    /// `1.0` (e.g. after Web native Escape closes `<dialog>` immediately). Allocation-free.
    pub fn unregister(&mut self, token: SheetToken, animate_decay: bool) -> bool {
        for slot in &mut self.entries {
            if let Some(e) = slot
                && e.token == token
            {
                if animate_decay && e.progress > EPS {
                    e.decaying = true;
                    e.decay_spring = SpringState::new(e.progress, 0.0);
                    return true;
                }
                *slot = None;
                return true;
            }
        }
        false
    }

    /// Returns `true` if any released entry is still decaying back to `0.0`.
    #[inline]
    pub fn has_decaying(&self) -> bool {
        self.entries
            .iter()
            .flatten()
            .any(|e| e.decaying && e.progress > EPS)
    }

    /// Steps decaying entries by `dt_s` seconds; returns `true` if more ticks are needed.
    /// Allocation-free.
    pub fn step_decay(&mut self, dt_s: f32) -> bool {
        if !dt_s.is_finite() || dt_s <= 0.0 {
            return self.has_decaying();
        }
        let dt = dt_s.min(0.1);
        let mut any = false;
        for slot in &mut self.entries {
            let mut remove = false;
            if let Some(e) = slot
                && e.decaying
            {
                let settled = e.decay_spring.step(&self.spring, dt);
                e.progress = e.decay_spring.value.clamp(0.0, 1.0);
                if settled || e.progress <= 0.002 {
                    remove = true;
                } else {
                    any = true;
                }
            }
            if remove {
                *slot = None;
            }
        }
        any
    }

    /// Evaluates the combined [`PresenterTransform`] across all active (including stacked/nested)
    /// sheets assuming square display corners (`DisplayCornerRadii::ZERO`). Respects
    /// `reduced_motion` by suppressing scale, translation, and corner rounding while preserving
    /// dim alpha. Allocation-free.
    #[inline]
    pub fn evaluate(&self, reduced_motion: bool) -> PresenterTransform {
        self.evaluate_with_display_corners(reduced_motion, DisplayCornerRadii::ZERO)
    }

    /// Evaluates the combined [`PresenterTransform`] across all active sheets, smoothly morphing
    /// each corner from its hardware [`DisplayCornerRadii`] start radius down to the target card
    /// corner radius as `progress` advances from `0.0 -> 1.0`.
    ///
    /// On displays with zero corner radius (square monitors) or when `config.corner_radius_px == 0`,
    /// preserves the exact `0 -> target_r` behavior. Allocation-free.
    pub fn evaluate_with_display_corners(
        &self,
        reduced_motion: bool,
        display_corners: DisplayCornerRadii,
    ) -> PresenterTransform {
        let mut active_count = 0u8;
        let mut sum_p = 0.0f32;
        let mut max_p = 0.0f32;
        let mut top_side = Side::Bottom;
        let mut cfg = self.default_effect;

        for e in self.entries.iter().flatten() {
            if e.progress <= EPS {
                continue;
            }
            active_count = active_count.saturating_add(1);
            sum_p += e.progress;
            if e.progress > max_p {
                max_p = e.progress;
            }
            // Later slots represent higher/nested sheets in the stack.
            top_side = e.side;
            if let Some(ov) = e.effect {
                cfg = ov;
            }
        }

        if active_count == 0 || max_p <= EPS {
            return PresenterTransform::IDLE;
        }

        let dim_alpha = (cfg.dim_alpha.clamp(0.0, 1.0) * max_p).clamp(0.0, 1.0);
        let dc = display_corners.sanitized();
        let continuous_corners = if !dc.is_zero() {
            dc.is_continuous()
        } else {
            true
        };

        if reduced_motion {
            return PresenterTransform {
                active: true,
                progress: max_p,
                active_count,
                scale: 1.0,
                translate_x: 0.0,
                translate_y: 0.0,
                corner_radius_px: 0.0,
                corner_radii: [0.0; 4],
                continuous_corners,
                blur_px: 0.0,
                dim_alpha,
                backdrop_color: ColorRgba::TRANSPARENT,
            };
        }

        let extra_depth = (sum_p - max_p).max(0.0);
        let base_scale = cfg.scale.clamp(0.75, 1.0);
        let stack_step = cfg.stack_scale_step.clamp(0.0, 0.15);
        let scale = (1.0 - max_p * (1.0 - base_scale) - extra_depth * stack_step).clamp(0.75, 1.0);

        let trans_mag =
            cfg.translate_px.max(0.0) * max_p + cfg.stack_translate_step_px.max(0.0) * extra_depth;
        // Subtly recede away from the anchored edge.
        let (translate_x, translate_y) = crate::overlay::side_inward_offset(top_side, trans_mag);

        let target_r = if cfg.corner_radius_px.is_finite() {
            cfg.corner_radius_px.max(0.0)
        } else {
            0.0
        };
        let disp = dc.as_array();
        let mut corner_radii = [0.0f32; 4];
        let mut corner_radius_px = 0.0f32;
        for i in 0..4 {
            let r = if disp[i] > 0.0 && target_r > 0.0 {
                (disp[i] + (target_r - disp[i]) * max_p).max(0.0)
            } else {
                (target_r * max_p).max(0.0)
            };
            corner_radii[i] = r;
            if r > corner_radius_px {
                corner_radius_px = r;
            }
        }
        let blur_px = (cfg.blur_px.max(0.0) * max_p).max(0.0);

        PresenterTransform {
            active: true,
            progress: max_p,
            active_count,
            scale,
            translate_x,
            translate_y,
            corner_radius_px,
            corner_radii,
            continuous_corners,
            blur_px,
            dim_alpha,
            backdrop_color: cfg.backdrop_color,
        }
    }
}

#[inline]
fn sanitize_unit(v: f32) -> f32 {
    if v.is_finite() {
        v.clamp(0.0, 1.0)
    } else {
        0.0
    }
}
