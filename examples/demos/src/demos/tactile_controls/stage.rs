//! Shared studio lighting, camera elevation, polarity, accent, interaction springs, and haptics
//! context for the procedural tactile hardware controls.

use std::cell::Cell;
use std::rc::Rc;
use std::sync::Arc;

use nativeview_abi::{ColorRgba, InteractionEvent};
use nativeview_haptics::{HapticsService, ImpactStyle, InteractionHaptic};
use nativeview_motion::value::{MotionAnimation, use_animated_signal, with_spring, with_timing};
use nativeview_motion::{EasingCurve, SpringSpec};
use nativeview_reactive::{
    LocalSignal, ReadSignal, create_effect, provide_context, try_use_context, untrack,
};
use nativeview_shader::{NodeShaderExt, ShaderView};
use nativeview_style::TypedStyle;
use nativeview_tables::StylePatchExt;
use nativeview_tables::tables::{Interaction, Overflow};
use nativeview_ui::parts::{ReducedMotion, use_trait};
use nativeview_ui::use_theme;
use nativeview_view::{AnyView, AriaProps, ModifierList, Node, TypedEventModifier, View, component};

use super::shaders::{TACTILE_ACCENT_DEFAULT, TACTILE_LIGHT_DIR_DEFAULT, TactileStudioParams};

/// Smooth studio camera elevation spring (`zeta ≈ 0.88`, crisp zero-wobble perspective glide).
pub const STUDIO_TILT_SPRING: SpringSpec = SpringSpec::from_raw(220.0, 26.0, 1.0);

/// Smooth polarity and accent transition spring.
pub const STUDIO_TONE_SPRING: SpringSpec = SpringSpec::from_raw(180.0, 24.0, 1.0);

/// Fast physical depression spring for `uPress`.
pub const TACTILE_PRESS_SPRING: SpringSpec = SpringSpec::from_raw(520.0, 34.0, 1.0);

/// Subtle studio catchlight lift spring for `uHover`.
pub const TACTILE_HOVER_SPRING: SpringSpec = SpringSpec::from_raw(300.0, 28.0, 1.0);

/// Curated industrial hardware indicator accent preset.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct TactileAccent {
    /// Stable slug used in `test_id`s.
    pub slug: &'static str,
    /// Human-readable color name for accessibility labels.
    pub label: &'static str,
    /// Indicator accent color passed to `uAccent`.
    pub color: ColorRgba,
}

/// Four curated studio indicator accents (Braun / Teenage Engineering vermilion through emerald).
pub const TACTILE_ACCENTS: [TactileAccent; 4] = [
    TactileAccent {
        slug: "vermilion",
        label: "Vermilion",
        color: TACTILE_ACCENT_DEFAULT,
    },
    TactileAccent {
        slug: "amber",
        label: "Amber",
        color: ColorRgba::rgb(232, 122, 20),
    },
    TactileAccent {
        slug: "cobalt",
        label: "Cobalt",
        color: ColorRgba::rgb(59, 130, 246),
    },
    TactileAccent {
        slug: "emerald",
        label: "Emerald",
        color: ColorRgba::rgb(16, 185, 129),
    },
];

/// Reactive studio lighting, camera tilt, polarity, and accent state shared by all tactile
/// controls inside a [`TactileStageProvider`] subtree.
#[derive(Clone, Copy)]
pub struct TactileStageState {
    tilt_target: LocalSignal<f32>,
    tilt: ReadSignal<f32>,
    dark_target: LocalSignal<bool>,
    dark_mix: ReadSignal<f32>,
    accent_target: LocalSignal<ColorRgba>,
    accent_r: ReadSignal<f32>,
    accent_g: ReadSignal<f32>,
    accent_b: ReadSignal<f32>,
    light_dir: LocalSignal<[f32; 2]>,
    reduced_override: LocalSignal<Option<bool>>,
}

impl TactileStageState {
    /// Returns `true` when the target camera preset is the angled 3D studio view.
    #[inline]
    pub fn is_tilted(self) -> bool {
        self.tilt_target.get() >= 0.5
    }

    /// Switches between flat top-down (`false`, `tilt = 0.0`) and angled 3D (`true`, `tilt = 1.0`).
    #[inline]
    pub fn set_tilted(self, angled: bool) {
        self.tilt_target.set(if angled { 1.0 } else { 0.0 });
    }

    /// Sets an arbitrary target camera elevation tilt (`0.0..=1.25`).
    #[inline]
    pub fn set_tilt(self, tilt: f32) {
        let clamped = if tilt.is_finite() {
            tilt.clamp(0.0, 1.25)
        } else {
            0.0
        };
        self.tilt_target.set(clamped);
    }

    /// Returns the spring-animated camera elevation tilt (`0.0` flat .. `1.0` ~34° 3D).
    #[inline]
    pub fn tilt_value(self) -> f32 {
        let v = if self.reduced_motion() {
            self.tilt_target.get()
        } else {
            self.tilt.get()
        };
        if v.is_finite() {
            v.clamp(0.0, 1.25)
        } else {
            0.0
        }
    }

    /// Returns `true` when dark studio polarity is selected.
    #[inline]
    pub fn is_dark(self) -> bool {
        self.dark_target.get()
    }

    /// Switches between light (`false`) and dark (`true`) studio cyclorama polarity.
    #[inline]
    pub fn set_dark(self, dark: bool) {
        self.dark_target.set(dark);
    }

    /// Returns the spring-interpolated dark studio blend (`0.0` light .. `1.0` dark).
    #[inline]
    pub fn dark_value(self) -> f32 {
        if self.reduced_motion() {
            return if self.dark_target.get() { 1.0 } else { 0.0 };
        }
        let v = self.dark_mix.get();
        if v.is_finite() {
            v.clamp(0.0, 1.0)
        } else {
            0.0
        }
    }

    /// Returns the currently selected target accent color.
    #[inline]
    pub fn target_accent(self) -> ColorRgba {
        self.accent_target.get()
    }

    /// Sets the target indicator accent color for all controls on the stage.
    #[inline]
    pub fn set_accent(self, color: ColorRgba) {
        self.accent_target.set(color);
    }

    /// Returns the spring-interpolated indicator accent color.
    #[inline]
    pub fn accent_color(self) -> ColorRgba {
        if self.reduced_motion() {
            return self.accent_target.get();
        }
        let clamp_u8 = |v: f32| {
            if v.is_finite() {
                v.round().clamp(0.0, 255.0) as u8
            } else {
                0
            }
        };
        ColorRgba::rgb(
            clamp_u8(self.accent_r.get()),
            clamp_u8(self.accent_g.get()),
            clamp_u8(self.accent_b.get()),
        )
    }

    /// Returns the active key studio softbox direction in world XY.
    #[inline]
    pub fn light_dir(self) -> [f32; 2] {
        self.light_dir.get()
    }

    /// Updates the key studio softbox direction in world XY.
    #[inline]
    pub fn set_light_dir(self, dir: [f32; 2]) {
        if dir[0].is_finite() && dir[1].is_finite() {
            self.light_dir.set(dir);
        }
    }

    /// Returns whether reduced motion is currently active (override or host `ReducedMotion` trait).
    #[inline]
    pub fn reduced_motion(self) -> bool {
        self.reduced_override
            .get()
            .unwrap_or_else(|| use_trait::<ReducedMotion>())
    }

    /// Returns the explicit reduced-motion override for this stage (`None` follows host trait).
    #[inline]
    pub fn reduced_motion_override(self) -> Option<bool> {
        self.reduced_override.get()
    }

    /// Overrides reduced-motion detection inside this stage (`None` follows host preference).
    #[inline]
    pub fn set_reduced_motion_override(self, reduced: Option<bool>) {
        self.reduced_override.set(reduced);
    }

    /// Builds a spring animation honoring this stage's [`Self::reduced_motion`] preference: snaps
    /// immediately when reduced motion is active and animates normally when explicitly overridden
    /// to `Some(false)` even if the host requests reduced motion.
    #[inline]
    pub fn spring_anim(self, target: f32, spec: SpringSpec) -> MotionAnimation {
        if self.reduced_motion() {
            with_timing(target, 0, EasingCurve::Linear)
        } else {
            with_spring(target, spec).reduced_motion_instant(false)
        }
    }

    /// Builds shared [`TactileStudioParams`] combining this stage's camera, light, polarity, and
    /// accent with a control's local `press` and `hover` values.
    #[inline]
    pub fn studio_params(self, press: f32, hover: f32) -> TactileStudioParams {
        TactileStudioParams {
            tilt: self.tilt_value(),
            light_dir: self.light_dir(),
            dark: self.dark_value(),
            accent: self.accent_color(),
            press: if press.is_finite() {
                press.clamp(0.0, 1.0)
            } else {
                0.0
            },
            hover: if hover.is_finite() {
                hover.clamp(0.0, 1.0)
            } else {
                0.0
            },
        }
    }
}

#[inline]
fn stage_spring_anim(
    reduced_override: LocalSignal<Option<bool>>,
    target: f32,
    spec: SpringSpec,
) -> MotionAnimation {
    let reduced = reduced_override
        .get()
        .unwrap_or_else(|| use_trait::<ReducedMotion>());
    if reduced {
        with_timing(target, 0, EasingCurve::Linear)
    } else {
        with_spring(target, spec).reduced_motion_instant(false)
    }
}

fn build_stage_state(
    initial_tilt: f32,
    initial_dark: Option<bool>,
    initial_accent: ColorRgba,
) -> TactileStageState {
    let init_tilt = if initial_tilt.is_finite() {
        initial_tilt.clamp(0.0, 1.25)
    } else {
        0.0
    };
    let init_dark = initial_dark.unwrap_or_else(|| untrack(|| use_theme().is_dark()));
    let init_dark_f = if init_dark { 1.0 } else { 0.0 };
    let reduced_override = LocalSignal::new(None);

    let tilt_target = LocalSignal::new(init_tilt);
    let tilt = use_animated_signal(init_tilt, move || {
        stage_spring_anim(reduced_override, tilt_target.get(), STUDIO_TILT_SPRING)
    });

    let dark_target = LocalSignal::new(init_dark);
    if initial_dark.is_none() {
        let last_ambient = Cell::new(init_dark);
        create_effect(move || {
            let ambient_dark = use_theme().is_dark();
            if ambient_dark != last_ambient.replace(ambient_dark) {
                dark_target.set(ambient_dark);
            }
        });
    }
    let dark_mix = use_animated_signal(init_dark_f, move || {
        stage_spring_anim(
            reduced_override,
            if dark_target.get() { 1.0 } else { 0.0 },
            STUDIO_TONE_SPRING,
        )
    });

    let accent_target = LocalSignal::new(initial_accent);
    let accent_r = use_animated_signal(f32::from(initial_accent.r), move || {
        stage_spring_anim(
            reduced_override,
            f32::from(accent_target.get().r),
            STUDIO_TONE_SPRING,
        )
    });
    let accent_g = use_animated_signal(f32::from(initial_accent.g), move || {
        stage_spring_anim(
            reduced_override,
            f32::from(accent_target.get().g),
            STUDIO_TONE_SPRING,
        )
    });
    let accent_b = use_animated_signal(f32::from(initial_accent.b), move || {
        stage_spring_anim(
            reduced_override,
            f32::from(accent_target.get().b),
            STUDIO_TONE_SPRING,
        )
    });

    TactileStageState {
        tilt_target,
        tilt,
        dark_target,
        dark_mix,
        accent_target,
        accent_r,
        accent_g,
        accent_b,
        light_dir: LocalSignal::new(TACTILE_LIGHT_DIR_DEFAULT),
        reduced_override,
    }
}

/// Creates and provides a [`TactileStageState`] into the current reactive scope.
pub fn provide_tactile_stage(
    initial_tilt: f32,
    initial_dark: Option<bool>,
    initial_accent: ColorRgba,
) -> TactileStageState {
    let state = build_stage_state(initial_tilt, initial_dark, initial_accent);
    provide_context(state);
    state
}

/// Declarative provider component scoping a shared [`TactileStageState`] around tactile controls.
#[component]
pub fn TactileStageProvider(
    #[prop(default = 0.0)] initial_tilt: f32,
    #[prop(optional, strip_option)] initial_dark: Option<bool>,
    #[prop(optional, strip_option)] initial_accent: Option<ColorRgba>,
    children: AnyView,
) -> impl View {
    let _ = provide_tactile_stage(
        initial_tilt,
        initial_dark,
        initial_accent.unwrap_or(TACTILE_ACCENT_DEFAULT),
    );
    children
}

/// Reads the enclosing [`TactileStageState`], falling back to a standalone studio stage when a
/// tactile control is mounted outside a [`TactileStageProvider`].
#[inline]
pub fn use_tactile_stage() -> TactileStageState {
    try_use_context::<TactileStageState>()
        .unwrap_or_else(|| build_stage_state(0.0, None, TACTILE_ACCENT_DEFAULT))
}

/// Shared spring-animated hover and press depression feedback for any tactile control.
#[derive(Clone, Copy)]
pub struct TactileInteraction {
    /// Whether a pointer currently hovers the control.
    pub hovered: LocalSignal<bool>,
    /// Whether a primary pointer currently depresses the control.
    pub pressed: LocalSignal<bool>,
    /// Spring-smoothed hover highlight factor (`0.0..=1.0`).
    pub hover: ReadSignal<f32>,
    /// Spring-smoothed press depression factor (`0.0..=1.0`).
    pub press: ReadSignal<f32>,
}

impl TactileInteraction {
    /// Creates spring-backed hover and press signals bound to `stage`'s reduced-motion policy.
    pub fn for_stage(stage: TactileStageState) -> Self {
        let hovered = LocalSignal::new(false);
        let pressed = LocalSignal::new(false);
        let hover = use_animated_signal(0.0, move || {
            stage.spring_anim(
                if hovered.get() { 1.0 } else { 0.0 },
                TACTILE_HOVER_SPRING,
            )
        });
        let press = use_animated_signal(0.0, move || {
            stage.spring_anim(
                if pressed.get() { 1.0 } else { 0.0 },
                TACTILE_PRESS_SPRING,
            )
        });
        Self {
            hovered,
            pressed,
            hover,
            press,
        }
    }

    /// Creates spring-backed hover and press signals owned by the current reactive scope,
    /// inheriting the enclosing [`TactileStageState`]'s reduced-motion override when present.
    pub fn new() -> Self {
        if let Some(stage) = try_use_context::<TactileStageState>() {
            return Self::for_stage(stage);
        }
        let hovered = LocalSignal::new(false);
        let pressed = LocalSignal::new(false);
        let hover = use_animated_signal(0.0, move || {
            with_spring(
                if hovered.get() { 1.0 } else { 0.0 },
                TACTILE_HOVER_SPRING,
            )
        });
        let press = use_animated_signal(0.0, move || {
            with_spring(
                if pressed.get() { 1.0 } else { 0.0 },
                TACTILE_PRESS_SPRING,
            )
        });
        Self {
            hovered,
            pressed,
            hover,
            press,
        }
    }

    /// Returns the sanitized spring-animated hover factor (`0.0..=1.0`).
    #[inline]
    pub fn hover_value(self) -> f32 {
        let v = self.hover.get();
        if v.is_finite() { v.clamp(0.0, 1.0) } else { 0.0 }
    }

    /// Returns the sanitized spring-animated press depression factor (`0.0..=1.0`).
    #[inline]
    pub fn press_value(self) -> f32 {
        let v = self.press.get();
        if v.is_finite() { v.clamp(0.0, 1.0) } else { 0.0 }
    }

    /// Returns pointer modifiers tracking hover and press without stealing capture or blocking
    /// sibling listeners on the same node.
    pub fn pointer_modifiers(self) -> ModifierList {
        let hovered = self.hovered;
        let pressed = self.pressed;
        ModifierList::new()
            .with(TypedEventModifier::<Interaction> {
                event: InteractionEvent::PointerEnter,
                listener: Rc::new(move |_| hovered.set(true)),
            })
            .with(TypedEventModifier::<Interaction> {
                event: InteractionEvent::PointerLeave,
                listener: Rc::new(move |_| hovered.set(false)),
            })
            .with(TypedEventModifier::<Interaction> {
                event: InteractionEvent::PointerDown,
                listener: Rc::new(move |cx| {
                    if cx.event().pointer_button() == 0 {
                        pressed.set(true);
                    }
                }),
            })
            .with(TypedEventModifier::<Interaction> {
                event: InteractionEvent::PointerUp,
                listener: Rc::new(move |cx| {
                    if cx.event().pointer_button() == 0 {
                        pressed.set(false);
                    }
                }),
            })
            .with(TypedEventModifier::<Interaction> {
                event: InteractionEvent::PointerCancel,
                listener: Rc::new(move |_| pressed.set(false)),
            })
            .with(TypedEventModifier::<Interaction> {
                event: InteractionEvent::LostPointerCapture,
                listener: Rc::new(move |_| pressed.set(false)),
            })
    }
}

impl Default for TactileInteraction {
    fn default() -> Self {
        Self::new()
    }
}

/// Single seam binding procedural tactile shader parameters onto a non-clipped shader canvas.
///
/// Every tactile control routes through [`tactile_shader_layer`] or [`tactile_shader_layer_styled`]
/// so Slice 2 (`NvParamOverride` zero-rerender `MotionValue` -> shader uniform binding) swaps in
/// at one point across all 6 controls.
#[must_use]
pub fn tactile_shader_layer(
    test_id: &'static str,
    build_view: impl Fn() -> ShaderView + 'static,
) -> Node {
    tactile_shader_layer_styled(test_id, build_view, || {
        TypedStyle::new()
            .position_absolute()
            .inset_top_px(0.0)
            .inset_right_px(0.0)
            .inset_bottom_px(0.0)
            .inset_left_px(0.0)
            .overflow(Overflow::Visible)
            .pointer_events_none()
    })
}

/// Variant of [`tactile_shader_layer`] accepting a custom style closure (e.g. fader shadow bleed
/// or RTL horizontal mirror) while preserving the single shader-binding seam.
#[must_use]
pub fn tactile_shader_layer_styled(
    test_id: &'static str,
    build_view: impl Fn() -> ShaderView + 'static,
    build_style: impl Fn() -> TypedStyle + 'static,
) -> Node {
    Node::new()
        .test_id(test_id)
        .aria(AriaProps::new().hidden(true))
        .shader(build_view)
        .style(build_style)
}

/// Attaches a crisp layout-neutral `:focus-visible` outline in the active studio accent color.
#[inline]
#[must_use]
pub fn with_tactile_focus_ring(style: TypedStyle, accent: ColorRgba) -> TypedStyle {
    style.on_focus_visible_with(|p| p.outline(2.0, accent).outline_offset(3.0))
}

/// Formats a numeric slider/dial value for `aria-valuetext`, appending `%` only when the
/// domain is `[0, 100]` and keeping fractional digits when `step` or `value` is non-integer.
#[must_use]
pub(crate) fn format_range_value_text(value: f64, min: f64, max: f64, step: f64) -> String {
    let v = if value.is_finite() && value != 0.0 {
        value
    } else {
        0.0
    };
    let (lo, hi) = if min.is_finite() && max.is_finite() {
        (min.min(max), min.max(max))
    } else {
        (0.0, 100.0)
    };
    let is_pct = lo.abs() <= 1e-6 && (hi - 100.0).abs() <= 1e-6;
    let fractional_step = step.is_finite() && step > 0.0 && (step - step.round()).abs() > 1e-6;
    let fractional_val = (v - v.round()).abs() > 1e-6;
    let num = if fractional_step || fractional_val {
        let s = format!("{v:.2}");
        s.trim_end_matches('0').trim_end_matches('.').to_owned()
    } else {
        format!("{}", v.round() as i64)
    };
    if is_pct {
        format!("{num}%")
    } else {
        num
    }
}

pub use crate::demos::motion_catalog::palette::lerp_color;

/// Triggers a selection-tick haptic when an imperative [`HapticsService`] is present in context.
#[inline]
pub fn fire_selection_haptic() {
    if let Some(svc) = try_use_context::<Arc<HapticsService>>() {
        let _ = svc.selection();
    }
}

/// Triggers a physical impact haptic when an imperative [`HapticsService`] is present in context.
#[inline]
pub fn fire_impact_haptic(style: ImpactStyle) {
    if let Some(svc) = try_use_context::<Arc<HapticsService>>() {
        let _ = svc.impact(style);
    }
}

/// Triggers a semantic toggle haptic when an imperative [`HapticsService`] is present in context.
#[inline]
pub fn fire_toggle_haptic(checked: bool) {
    if let Some(svc) = try_use_context::<Arc<HapticsService>>() {
        let kind = if checked {
            InteractionHaptic::ToggleOn
        } else {
            InteractionHaptic::ToggleOff
        };
        let _ = svc.interaction(kind);
    }
}
