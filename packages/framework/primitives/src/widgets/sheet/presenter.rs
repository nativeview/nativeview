//! Composable [`SheetPresenter`] / [`SheetHost`] primitive scrubbing scale, subtle edge
//! translation, corner rounding, dim scrim alpha, and optional blur 1:1 with active sheets'
//! open/drag progress (including stacked/nested sheets).

use nativeview_abi::ColorRgba;
use nativeview_interop::traits::{use_trait, HostToolkit, ReducedMotion};
use nativeview_physics::{SpringSpec, SpringState};
use nativeview_reactive::{
    on_cleanup, provide_context, try_use_context, untrack, LocalSignal, StoredValue,
};
#[cfg(feature = "overlays")]
use nativeview_reactive::Task;
use nativeview_style::TypedStyle;
use nativeview_tables::shape::CornerKind;
use nativeview_tables::tables::{Overflow, Side};
use nativeview_tables::transform::Transform2D;
use nativeview_view::{component, AnyView, Node, OptProp, Prop, View};

use super::state::default_sheet_spring;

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
    /// Rounded corner radius in logical px (`>= 0.0`).
    pub corner_radius_px: f32,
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
    /// sheets. Respects `reduced_motion` by suppressing scale, translation, and corner rounding
    /// while preserving dim alpha. Allocation-free.
    pub fn evaluate(&self, reduced_motion: bool) -> PresenterTransform {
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

        if reduced_motion {
            return PresenterTransform {
                active: true,
                progress: max_p,
                active_count,
                scale: 1.0,
                translate_x: 0.0,
                translate_y: 0.0,
                corner_radius_px: 0.0,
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
        let (translate_x, translate_y) = match top_side {
            // Subtly recede away from the anchored edge.
            Side::Bottom => (0.0, -trans_mag),
            Side::Top => (0.0, trans_mag),
            Side::Left => (trans_mag, 0.0),
            Side::Right => (-trans_mag, 0.0),
        };

        let corner_radius_px = (cfg.corner_radius_px.max(0.0) * max_p).max(0.0);
        let blur_px = (cfg.blur_px.max(0.0) * max_p).max(0.0);

        PresenterTransform {
            active: true,
            progress: max_p,
            active_count,
            scale,
            translate_x,
            translate_y,
            corner_radius_px,
            blur_px,
            dim_alpha,
            backdrop_color: cfg.backdrop_color,
        }
    }
}

/// Reactive context provided by [`SheetPresenter`] so descendant sheets automatically drive its
/// scale, corner rounding, dim, and blur 1:1 with their open/drag progress.
#[derive(Clone, Copy)]
pub struct SheetPresenterContext {
    state: LocalSignal<SheetPresenterState>,
    #[cfg(feature = "overlays")]
    decay_task: StoredValue<Option<Task>>,
}

impl SheetPresenterContext {
    /// Registers a new sheet with the enclosing presenter.
    pub fn register(
        self,
        side: Side,
        initial_progress: f32,
        effect_override: Option<PresenterEffectConfig>,
    ) -> SheetToken {
        let mut token = SheetToken(0);
        self.state.with_mut(|st| {
            token = st.register(side, initial_progress, effect_override);
        });
        token
    }

    /// Updates a registered sheet's live progress (`0.0..=1.0`). Only notifies subscribers when
    /// the presenter state actually changed.
    pub fn update(
        self,
        token: SheetToken,
        side: Side,
        progress: f32,
        effect_override: Option<PresenterEffectConfig>,
    ) {
        let mut changed = false;
        self.state.with_mut(|st| {
            changed = st.update(token, side, progress, effect_override);
        });
        let _ = changed;
    }

    /// Unregisters a sheet; optionally spawns a smooth decay spring back to `progress = 0.0` on
    /// live hosts when the sheet closed abruptly (e.g. Web native Escape).
    pub fn unregister(self, token: SheetToken, animate_decay: bool) {
        let live = untrack(|| use_trait::<HostToolkit>() != HostToolkit::Headless);
        let reduced = untrack(|| use_trait::<ReducedMotion>());
        let should_decay = animate_decay && live && !reduced;
        let mut start_loop = false;
        let _ = self.state.try_write(|st| {
            st.unregister(token, should_decay);
            start_loop = st.has_decaying();
        });
        #[cfg(feature = "overlays")]
        if start_loop {
            self.ensure_decay_loop();
        }
    }

    /// Evaluates the current combined [`PresenterTransform`] reactively.
    pub fn transform(self) -> PresenterTransform {
        let reduced = use_trait::<ReducedMotion>();
        self.state.with(|st| st.evaluate(reduced))
    }

    /// Returns the enclosing presenter's default [`PresenterEffectConfig`].
    pub fn default_effect(self) -> PresenterEffectConfig {
        self.state.with(|st| st.default_effect())
    }

    #[cfg(feature = "overlays")]
    fn ensure_decay_loop(self) {
        let already_running = self
            .decay_task
            .try_with(|t| t.is_some())
            .unwrap_or(false);
        if already_running {
            return;
        }
        let state = self.state;
        let task_slot = self.decay_task;
        let task = nativeview_reactive::spawn(async move {
            let mut last_ms = nativeview_timer::now_ms();
            loop {
                nativeview_timer::sleep_ms(16).await;
                let now_ms = nativeview_timer::now_ms();
                let dt_s = ((now_ms - last_ms) / 1000.0).clamp(0.001, 0.1) as f32;
                last_ms = now_ms;
                let mut keep_going = false;
                if state
                    .try_write(|st| {
                        keep_going = st.step_decay(dt_s);
                    })
                    .is_err()
                {
                    break;
                }
                if !keep_going {
                    break;
                }
            }
            let _ = task_slot.try_write(|slot| slot.take());
        });
        let _ = self.decay_task.try_write(|slot| *slot = task);
    }
}

/// Returns the nearest enclosing [`SheetPresenterContext`], if wrapped inside [`SheetPresenter`].
#[inline]
pub fn use_sheet_presenter() -> Option<SheetPresenterContext> {
    try_use_context::<SheetPresenterContext>()
}

/// Composable presenter wrapper (also aliased as [`SheetHost`]) that smoothly animates the
/// underlying screen with scale, subtle edge translation, continuous corner rounding, and optional
/// blur scrubbed 1:1 with descendant edge-anchored sheets.
///
/// When idle (`progress == 0.0`), the inner surface applies no `transform`, `filter`, or
/// `border_radius` so zero compositor layers or CSS containing blocks are created.
#[component]
pub fn SheetPresenter(
    /// Default presenter effect applied whenever a descendant sheet opens (individual sheets may
    /// override via `presenter_effect`).
    #[prop(default)]
    effect: Prop<PresenterEffectConfig>,
    /// Optional test ID attached to the presenter surface wrapper.
    #[prop(default)]
    test_id: OptProp<String>,
    /// Optional extra style merged onto the outer presenter container.
    #[prop(default)]
    nv_style: OptProp<TypedStyle>,
    children: AnyView,
) -> impl View {
    let effect_copy = effect.into_copy();
    let tid_copy = test_id.into_copy();
    let nv_style_copy = nv_style.into_copy();

    let state = LocalSignal::new(SheetPresenterState::new(untrack(|| effect_copy.get())));
    #[cfg(feature = "overlays")]
    let decay_task = StoredValue::new(Option::<Task>::None);
    #[cfg(feature = "overlays")]
    on_cleanup(move || {
        if let Some(task) = decay_task.try_write(Option::take).ok().flatten() {
            task.cancel();
        }
    });

    nativeview_reactive::create_effect(move || {
        let next = effect_copy.get();
        state.with_mut(|st| st.set_default_effect(next));
    });

    let ctx = SheetPresenterContext {
        state,
        #[cfg(feature = "overlays")]
        decay_task,
    };
    provide_context(ctx);

    let outer_style = move || {
        let tf = ctx.transform();
        let mut s = TypedStyle::new()
            .width_pct(100.0)
            .height_pct(100.0)
            .flex_col()
            .overflow(Overflow::Hidden);
        if tf.active && tf.backdrop_color.a > 0 {
            s = s.bg(tf.backdrop_color);
        }
        s.merge_opt(nv_style_copy.get().as_ref())
    };

    let surface_style = move || {
        let tf = ctx.transform();
        let mut s = TypedStyle::new()
            .width_pct(100.0)
            .height_pct(100.0)
            .flex_col();
        if let Some(t2d) = tf.to_transform_2d() {
            s = s.transform(t2d);
        }
        if tf.active && tf.corner_radius_px > 0.1 {
            s = s
                .radius(tf.corner_radius_px)
                .corner_shape(CornerKind::Squircle)
                .overflow(Overflow::Hidden);
        }
        if tf.active && tf.blur_px > 0.05 {
            s = s.blur(tf.blur_px);
        }
        s
    };

    let mut outer = Node::new()
        .data_slot("sheet-presenter")
        .style(outer_style);
    if tid_copy.is_reactive() || untrack(|| tid_copy.get().is_some()) {
        outer = outer.test_id(move || {
            tid_copy
                .get()
                .map(|t| std::borrow::Cow::Owned(format!("{t}-backdrop")))
        });
    }

    let mut surface = Node::new()
        .data_slot("sheet-presenter-surface")
        .style(surface_style);
    if tid_copy.is_reactive() || untrack(|| tid_copy.get().is_some()) {
        surface = surface.test_id(move || tid_copy.get().map(std::borrow::Cow::Owned));
    }

    outer.child(surface.child(children))
}

/// Concise alias for [`SheetPresenter`].
pub use SheetPresenter as SheetHost;

#[inline]
fn sanitize_unit(v: f32) -> f32 {
    if v.is_finite() { v.clamp(0.0, 1.0) } else { 0.0 }
}
