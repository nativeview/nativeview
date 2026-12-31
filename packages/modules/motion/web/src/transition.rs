//! CSS `transition` compilation: easing functions (springs as sampled `linear()` with
//! `cubic-bezier` stand-ins), `transition` lists, and the `prefers-reduced-motion` override.

use core::fmt::Write as _;

use nativeview_abi::num::{write_f32, write_u64};
use nativeview_backend_web::css::{format_plugin_class, CssClassNaming};
use nativeview_backend_web::media_css::{CompiledConditionalRule, ConditionalTier};
use nativeview_motion::{EasingCurve, SpringSpec, StepPosition, TransitionProperty, TransitionSpec};

/// `linear()` segments per damped spring oscillation (keeps the painted curve within ~1-2 % of
/// the native one, measured in `spring_linear_easing_tracks_the_native_curve_*`).
const SEGMENTS_PER_OSCILLATION: f32 = 20.0;
/// Segment bounds of a spring `linear()` easing (≤ 129 stops at 3 decimals, ~800 bytes).
const MIN_SPRING_SEGMENTS: u16 = 24;
const MAX_SPRING_SEGMENTS: u16 = 128;
/// `cubic-bezier` stand-ins for engines without CSS `linear()` (Safari < 17.2): a back-out
/// curve for springs that overshoot, a quint ease-out otherwise.
const OVERSHOOT_FALLBACK: EasingCurve = EasingCurve::CubicBezier(0.34, 1.56, 0.64, 1.0);
const SETTLE_FALLBACK: EasingCurve = EasingCurve::CubicBezier(0.22, 1.0, 0.36, 1.0);
pub(crate) const REDUCED_MOTION_COND: &str = "(prefers-reduced-motion:reduce)";
const REDUCED_MOTION_ALL_INSTANT_DECLS: &str =
    "transition-duration:0ms!important;transition-delay:0ms!important;";

/// Canonical CSS property identifier of `prop` (the first of [`properties_css`]).
pub const fn property_css(prop: TransitionProperty) -> &'static str {
    properties_css(prop)[0]
}

/// Writes the CSS timing function of `curve`: keywords, `cubic-bezier(...)`, or for springs a
/// `linear(...)` easing sampled from the same closed-form response native backends evaluate.
pub fn write_easing_css(curve: EasingCurve, out: &mut String) {
    match curve.sanitized() {
        EasingCurve::Linear => out.push_str("linear"),
        EasingCurve::Ease => out.push_str("ease"),
        EasingCurve::EaseIn => out.push_str("ease-in"),
        EasingCurve::EaseOut => out.push_str("ease-out"),
        EasingCurve::EaseInOut => out.push_str("ease-in-out"),
        EasingCurve::CubicBezier(x1, y1, x2, y2) => {
            out.push_str("cubic-bezier(");
            for (i, v) in [x1, y1, x2, y2].into_iter().enumerate() {
                if i > 0 {
                    out.push(',');
                }
                write_f32(out, v);
            }
            out.push(')');
        }
        EasingCurve::Step { count, position } => {
            out.push_str("steps(");
            write_u64(out, u64::from(count));
            out.push(',');
            out.push_str(match position {
                StepPosition::JumpStart => "jump-start",
                StepPosition::JumpEnd => "jump-end",
                StepPosition::JumpNone => "jump-none",
                StepPosition::JumpBoth => "jump-both",
            });
            out.push(')');
        }
        spring @ EasingCurve::Spring(spec) => {
            let segments = spring_segments(&spec);
            out.push_str("linear(");
            for i in 0..=segments {
                if i > 0 {
                    out.push(',');
                }
                write_f32(out, spring.sample(f32::from(i) / f32::from(segments)));
            }
            out.push(')');
        }
        EasingCurve::LinearStops(linear) => {
            out.push_str("linear(");
            linear.with_stops(|stops| {
                for (i, stop) in stops.iter().enumerate() {
                    if i > 0 {
                        out.push(',');
                    }
                    write_linear_output(out, stop.output);
                    out.push(' ');
                    write_linear_percent(out, stop.input);
                    out.push('%');
                }
            });
            out.push(')');
        }
    }
}

/// Lossless CSS decimal formatter for `linear()` stop outputs: emits the shortest exact decimal
/// `f32` representation without scientific notation, preserving tiny outputs (`0.0004`) and large
/// magnitudes (`1e13`) without truncation.
fn write_linear_output(out: &mut String, v: f32) {
    if !v.is_finite() || v == 0.0 {
        out.push('0');
        return;
    }
    let _ = write!(out, "{v}");
}

/// Precision-safe CSS decimal formatter for `linear()` percentage inputs (`input * 100.0`).
///
/// Rounds values in `[1e-4, 1e12)` to 5 trimmed decimal places — eliminating `f32` quantization
/// noise (`<= 2.98e-6` across `[-100%, 100%]`) while keeping close ramps (`50.0001%` vs
/// `50.0004%`) distinct — and formats tiny (`< 1e-4`) and huge (`>= 1e12`) magnitudes directly
/// without scientific notation or `9.007e12` truncation.
fn write_linear_percent(out: &mut String, input: f32) {
    let pct = f64::from(input) * 100.0;
    if !pct.is_finite() || pct == 0.0 {
        out.push('0');
        return;
    }
    if pct.abs() >= 1e12 {
        let _ = write!(out, "{pct:.0}");
        return;
    }
    if pct.abs() < 1e-4 {
        let tiny = input * 100.0_f32;
        if tiny.is_finite() && tiny != 0.0 {
            let _ = write!(out, "{tiny}");
        } else {
            let _ = write!(out, "{pct}");
        }
        return;
    }
    let scaled = (pct.abs() * 100_000.0).round() as u64;
    if scaled == 0 {
        out.push('0');
        return;
    }
    if pct.is_sign_negative() {
        out.push('-');
    }
    write_u64(out, scaled / 100_000);
    let frac = scaled % 100_000;
    if frac != 0 {
        out.push('.');
        let mut digits = [b'0'; 5];
        let mut rem = frac;
        for d in digits.iter_mut().rev() {
            *d = b'0' + (rem % 10) as u8;
            rem /= 10;
        }
        let mut end = 5;
        while end > 0 && digits[end - 1] == b'0' {
            end -= 1;
        }
        for &b in &digits[..end] {
            out.push(b as char);
        }
    }
}

/// `linear()` segments for `spec`: [`SEGMENTS_PER_OSCILLATION`] per damped oscillation over the
/// settle duration, clamped to `[MIN_SPRING_SEGMENTS, MAX_SPRING_SEGMENTS]`.
fn spring_segments(spec: &SpringSpec) -> u16 {
    let zeta = spec.damping_ratio();
    let damped = spec.angular_frequency() * (1.0 - zeta * zeta).max(0.0).sqrt();
    let oscillations = damped * spec.settle_duration_s() / std::f32::consts::TAU;
    let segments = (oscillations * SEGMENTS_PER_OSCILLATION).ceil();
    segments.clamp(f32::from(MIN_SPRING_SEGMENTS), f32::from(MAX_SPRING_SEGMENTS)) as u16
}

/// `cubic-bezier` stand-in for `curve` where CSS `linear()` is unsupported (`None` for
/// curves that do not emit `linear()`).
pub(crate) fn legacy_fallback(curve: EasingCurve) -> Option<EasingCurve> {
    match curve.sanitized() {
        EasingCurve::Spring(spec) => Some(if spec.damping_ratio() < 1.0 {
            OVERSHOOT_FALLBACK
        } else {
            SETTLE_FALLBACK
        }),
        EasingCurve::LinearStops(linear) => {
            let overshoots = linear.with_stops(|stops| {
                stops.iter().any(|s| s.output < 0.0 || s.output > 1.0)
            });
            Some(if overshoots {
                OVERSHOOT_FALLBACK
            } else {
                SETTLE_FALLBACK
            })
        }
        _ => None,
    }
}

/// Every CSS property `prop` transitions: [`property_css`], plus `clip-path` for
/// [`TransitionProperty::CornerShape`], whose `shape()` clip stands in for `corner-shape` in
/// browsers without it (the clip of every rect has the same command structure, so it
/// interpolates).
pub const fn properties_css(prop: TransitionProperty) -> &'static [&'static str] {
    match prop {
        TransitionProperty::CornerShape => &["corner-shape", "clip-path"],
        TransitionProperty::All => &["all"],
        TransitionProperty::BackgroundColor => &["background-color"],
        TransitionProperty::Color => &["color"],
        TransitionProperty::BorderColor => &["border-color"],
        TransitionProperty::Opacity => &["opacity"],
        TransitionProperty::BorderRadius => &["border-radius"],
        TransitionProperty::Transform => &["transform"],
        TransitionProperty::Width => &["width"],
        TransitionProperty::Height => &["height"],
        TransitionProperty::Padding => &["padding"],
        TransitionProperty::Gap => &["gap"],
        TransitionProperty::Inset => &["inset"],
        TransitionProperty::Filter => &["filter"],
        TransitionProperty::BackdropFilter => &["backdrop-filter", "-webkit-backdrop-filter"],
    }
}

/// Writes the `transition` list items of `spec`, one per [`properties_css`] entry (e.g.
/// `background-color 150ms ease-out 25ms`).
pub fn write_transition_entry(spec: &TransitionSpec, out: &mut String) {
    for (idx, property) in properties_css(spec.property).iter().enumerate() {
        if idx > 0 {
            out.push(',');
        }
        out.push_str(property);
        out.push(' ');
        write_u64(out, u64::from(spec.duration_ms.0));
        out.push_str("ms ");
        write_easing_css(spec.easing, out);
        if spec.delay_ms.0 > 0 {
            out.push(' ');
            write_u64(out, u64::from(spec.delay_ms.0));
            out.push_str("ms");
        }
    }
}

/// Writes a `transition:<list>;` declaration; with `legacy`, springs use their `cubic-bezier`
/// stand-in.
fn write_transition_list(specs: impl Iterator<Item = TransitionSpec>, legacy: bool, out: &mut String) {
    out.push_str("transition:");
    for (idx, mut spec) in specs.enumerate() {
        if idx > 0 {
            out.push(',');
        }
        if legacy {
            spec.easing = legacy_fallback(spec.easing).unwrap_or(spec.easing);
        }
        write_transition_entry(&spec, out);
    }
    out.push(';');
}

/// Content-addressed `transition` rule (`nv-t-<8hex>`) plus the optional shared
/// `@media (prefers-reduced-motion:reduce)` override.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CompiledTransitionRule {
    pub class_name: String,
    pub decls: String,
    pub reduced_motion_rule: Option<CompiledConditionalRule>,
}

/// Writes `name:<v0>ms,<v1>ms...!important;` with `ms_of` per spec.
fn write_ms_list(
    specs: impl Iterator<Item = TransitionSpec>,
    name: &str,
    ms_of: impl Fn(&TransitionSpec) -> u32,
    out: &mut String,
) {
    out.push_str(name);
    out.push(':');
    // One value per transitioned CSS property, aligned with `write_transition_entry`.
    for (idx, spec) in specs.flat_map(|s| properties_css(s.property).iter().map(move |_| s)).enumerate() {
        if idx > 0 {
            out.push(',');
        }
        write_u64(out, u64::from(ms_of(&spec)));
        out.push_str("ms");
    }
    out.push_str("!important;");
}

pub(crate) fn compile_transition_decls<I>(specs: I) -> Option<(String, Option<String>)>
where
    I: Iterator<Item = TransitionSpec> + Clone,
{
    specs.clone().next()?;
    let mut decls = String::new();
    // Engines without `linear()` drop the second declaration and keep the `cubic-bezier`
    // stand-ins of the first.
    if specs.clone().any(|s| legacy_fallback(s.easing).is_some()) {
        write_transition_list(specs.clone(), true, &mut decls);
    }
    write_transition_list(specs.clone(), false, &mut decls);

    let rm_decls = specs.clone().any(|s| s.reduced_motion_instant).then(|| {
        if specs.clone().all(|s| s.reduced_motion_instant) {
            REDUCED_MOTION_ALL_INSTANT_DECLS.to_owned()
        } else {
            let snapped = |s: &TransitionSpec, ms: u32| if s.reduced_motion_instant { 0 } else { ms };
            let mut buf = String::new();
            write_ms_list(specs.clone(), "transition-duration", |s| snapped(s, s.duration_ms.0), &mut buf);
            write_ms_list(specs.clone(), "transition-delay", |s| snapped(s, s.delay_ms.0), &mut buf);
            buf
        }
    });
    Some((decls, rm_decls))
}

/// Compiles `specs` into a content-addressed `transition` rule under `naming` and, when any spec
/// snaps under reduced motion, a deduplicated `@media (prefers-reduced-motion:reduce)` override.
pub fn compile_transitions_with_naming<I>(
    specs: I,
    naming: CssClassNaming,
) -> Option<CompiledTransitionRule>
where
    I: Iterator<Item = TransitionSpec> + Clone,
{
    let (decls, rm_decls) = compile_transition_decls(specs)?;
    let reduced_motion_rule = rm_decls.map(|rm| {
        CompiledConditionalRule::new_with(
            naming,
            ConditionalTier::Media,
            REDUCED_MOTION_COND.to_owned(),
            rm,
        )
    });
    Some(CompiledTransitionRule {
        class_name: format_plugin_class(naming, "nv-t-", &[decls.as_bytes()]),
        decls,
        reduced_motion_rule,
    })
}

/// Compiles `specs` into a content-addressed `transition` rule using [`CssClassNaming::default`].
pub fn compile_transitions<I>(specs: I) -> Option<CompiledTransitionRule>
where
    I: Iterator<Item = TransitionSpec> + Clone,
{
    compile_transitions_with_naming(specs, CssClassNaming::default())
}

#[derive(Debug, Clone)]
pub(crate) struct CachedTransition {
    decls: String,
    classes: [String; 2],
    rm: Option<(String, [String; 2])>,
}

impl CachedTransition {
    pub(crate) fn from_decls(decls: String, rm_decls: Option<String>) -> Self {
        let classes = [
            format_plugin_class(CssClassNaming::Readable, "nv-t-", &[decls.as_bytes()]),
            format_plugin_class(CssClassNaming::Compact, "nv-t-", &[decls.as_bytes()]),
        ];
        let rm = rm_decls.map(|rm| {
            let r = CompiledConditionalRule::new_with(
                CssClassNaming::Readable,
                ConditionalTier::Media,
                REDUCED_MOTION_COND.to_owned(),
                rm.clone(),
            );
            let c = CompiledConditionalRule::new_with(
                CssClassNaming::Compact,
                ConditionalTier::Media,
                REDUCED_MOTION_COND.to_owned(),
                rm.clone(),
            );
            (rm, [r.class_name, c.class_name])
        });
        Self { decls, classes, rm }
    }

    pub(crate) fn to_rule(&self, naming: CssClassNaming) -> CompiledTransitionRule {
        let idx = match naming {
            CssClassNaming::Readable => 0,
            CssClassNaming::Compact => 1,
        };
        CompiledTransitionRule {
            class_name: self.classes[idx].clone(),
            decls: self.decls.clone(),
            reduced_motion_rule: self.rm.as_ref().map(|(rm_decls, names)| {
                CompiledConditionalRule::with_class_name(
                    ConditionalTier::Media,
                    names[idx].clone(),
                    REDUCED_MOTION_COND.to_owned(),
                    rm_decls.clone(),
                )
            }),
        }
    }
}
