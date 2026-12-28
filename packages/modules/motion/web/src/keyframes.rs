//! Zero-JS CSS compilation of declarative `@keyframes` animations (`nv.res.animations`) and the
//! `@starting-style` mount entry pose (`nv.res.starting_pose`).
//!
//! The emitted CSS follows the same per-property semantics the native engine evaluates: each
//! channel group interpolates between the steps that set it, missing `0%`/`100%` steps take the
//! node's own value, and every transform keyframe is a full `translate() scale() rotate()` list
//! whose unset axes keep the authored transform (explicit `0%`/`100%` transform keyframes are
//! emitted from the authored transform so browsers never fall back to matrix interpolation).

use nativeview_abi::num::{write_f32, write_u64};
use nativeview_abi::ColorRgba;
use nativeview_backend_web::css::filter::{write_filter_decl, FilterProperty};
use nativeview_backend_web::css::{format_plugin_class, write_px, write_transform_decls, CssClassNaming, WriteCss};
use nativeview_backend_web::media_css::{CompiledConditionalRule, ConditionalTier};
use nativeview_motion::{
    AnimationDirection, AnimationFillMode, AnimationPlayState, AnimationSpecView, AnimationsView,
    EasingCurve, IterationCount, MotionChannel, MotionPose, ReducedMotionBehavior, TranslateUnit,
    TRANSFORM_CHANNEL_BITS,
};
use nativeview_tables::filter::{Filter, FilterList};
use nativeview_tables::transform::{safe_skew_deg, Transform2D};

use crate::{legacy_fallback, write_easing_css, REDUCED_MOTION_COND};

const REDUCED_MOTION_ALL_NONE: &str = "animation:none!important;";

const ALL_BITS: u16 = MotionChannel::ALL_BITS;

/// Content-addressed CSS for one node's [`nativeview_motion::Animations`]: deduplicated
/// `@keyframes`, the `animation` class rule, and the optional
/// `@media (prefers-reduced-motion:reduce)` override.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CompiledAnimationRule {
    /// Deduplicated `(keyframes_name, keyframes_body)` pairs (including reduced-motion
    /// opacity-only variants).
    pub keyframes: Vec<(String, String)>,
    /// Content-addressed class name (`nv-a-<8hex>` or compact equivalent).
    pub class_name: String,
    /// `animation` declarations for `.{class_name}{...}`.
    pub decls: String,
    /// Reduced-motion override (absent when every animation uses [`ReducedMotionBehavior::Keep`]).
    pub reduced_motion_rule: Option<CompiledConditionalRule>,
}

#[inline]
fn write_pct(v: f32, out: &mut String) {
    write_f32(out, if v.is_finite() && v != 0.0 { v } else { 0.0 });
    out.push('%');
}

/// `transform:[perspective(d)] translate(x,y) [translateZ(z)] scale(sx,sy) rotate(r) [rotateX(rx) rotateY(ry)];`
/// — always emitted in canonical function order so every keyframe interpolates per function.
fn write_full_transform(tx: (f32, bool), ty: (f32, bool), tf: &Transform2D, has_3d: bool, out: &mut String) {
    let len = |(v, pct): (f32, bool), out: &mut String| if pct { write_pct(v, out) } else { write_px(v, out) };
    out.push_str("transform:");
    if has_3d && tf.has_perspective() {
        out.push_str("perspective(");
        write_px(tf.perspective, out);
        out.push_str(") ");
    }
    if has_3d {
        out.push_str("translate3d(");
        len(tx, out);
        out.push(',');
        len(ty, out);
        out.push(',');
        write_px(tf.translate_z, out);
        out.push_str(") scale(");
    } else {
        out.push_str("translate(");
        len(tx, out);
        out.push(',');
        len(ty, out);
        out.push_str(") scale(");
    }
    write_f32(out, tf.scale_x);
    out.push(',');
    write_f32(out, tf.scale_y);
    out.push_str(") rotate(");
    write_f32(out, tf.rotate_deg);
    out.push_str("deg)");
    if has_3d {
        out.push_str(" rotateX(");
        write_f32(out, tf.rotate_x);
        out.push_str("deg) rotateY(");
        write_f32(out, tf.rotate_y);
        out.push_str("deg)");
    }
    let kx = safe_skew_deg(tf.skew_x);
    if kx.abs() > 1e-6 {
        out.push_str(" skewX(");
        write_f32(out, kx);
        out.push_str("deg)");
    }
    let ky = safe_skew_deg(tf.skew_y);
    if ky.abs() > 1e-6 {
        out.push_str(" skewY(");
        write_f32(out, ky);
        out.push_str("deg)");
    }
    out.push(';');
}

fn write_timing_fn(curve: EasingCurve, out: &mut String) {
    if let Some(fallback) = legacy_fallback(curve) {
        out.push_str("animation-timing-function:");
        write_easing_css(fallback, out);
        out.push(';');
    }
    out.push_str("animation-timing-function:");
    write_easing_css(curve, out);
    out.push(';');
}

fn write_color_decl(name: &str, c: ColorRgba, out: &mut String) {
    out.push_str(name);
    out.push(':');
    c.write_css(out);
    out.push(';');
}

/// Writes the declarations of step `i` restricted to `bits`.
fn write_step_decls(spec: AnimationSpecView<'_>, i: usize, bits: u16, authored: &Transform2D, has_3d: bool, out: &mut String) {
    let has = |ch: MotionChannel| bits & ch.bit() != 0;
    let f = |ch: MotionChannel| f32::from_bits(spec.step_value(i, ch));
    let c = |ch: MotionChannel| ColorRgba::from_u32(spec.step_value(i, ch));
    if has(MotionChannel::Opacity) {
        out.push_str("opacity:");
        write_f32(out, f(MotionChannel::Opacity));
        out.push(';');
    }
    for (ch, name) in [
        (MotionChannel::Background, "background-color"),
        (MotionChannel::BorderColor, "border-color"),
        (MotionChannel::TextColor, "color"),
    ] {
        if has(ch) {
            write_color_decl(name, c(ch), out);
        }
    }
    if has(MotionChannel::BorderRadius) {
        out.push_str("border-radius:");
        write_px(f(MotionChannel::BorderRadius).max(0.0), out);
        out.push(';');
    }
    if bits & TRANSFORM_CHANNEL_BITS != 0 {
        let pct = spec.translate_unit() == TranslateUnit::Percent;
        let axis = |ch: MotionChannel, base: f32| if has(ch) { (f(ch), pct) } else { (base, false) };
        let tf = Transform2D {
            scale_x: if has(MotionChannel::ScaleX) { f(MotionChannel::ScaleX) } else { authored.scale_x },
            scale_y: if has(MotionChannel::ScaleY) { f(MotionChannel::ScaleY) } else { authored.scale_y },
            rotate_deg: if has(MotionChannel::RotateDeg) { f(MotionChannel::RotateDeg) } else { authored.rotate_deg },
            rotate_x: if has(MotionChannel::RotateX) { f(MotionChannel::RotateX) } else { authored.rotate_x },
            rotate_y: if has(MotionChannel::RotateY) { f(MotionChannel::RotateY) } else { authored.rotate_y },
            translate_z: if has(MotionChannel::TranslateZ) { f(MotionChannel::TranslateZ) } else { authored.translate_z },
            perspective: if has(MotionChannel::Perspective) { f(MotionChannel::Perspective).max(0.0) } else { authored.perspective },
            ..*authored
        };
        let tx = axis(MotionChannel::TranslateX, authored.translate_x);
        let ty = axis(MotionChannel::TranslateY, authored.translate_y);
        write_full_transform(tx, ty, &tf, has_3d, out);
    }
}

/// `@keyframes` body of `spec` restricted to the channels in `filter`, or `None` when the spec
/// animates none of them.
fn keyframes_body(spec: AnimationSpecView<'_>, authored: &Transform2D, filter: u16) -> Option<String> {
    let present = spec.channel_mask() & filter;
    if present == 0 {
        return None;
    }
    let tf_present = present & TRANSFORM_CHANNEL_BITS != 0;
    const TF_3D_BITS: u16 = MotionChannel::RotateX.bit()
        | MotionChannel::RotateY.bit()
        | MotionChannel::TranslateZ.bit()
        | MotionChannel::Perspective.bit();
    let has_3d = authored.has_3d() || (present & TF_3D_BITS != 0);
    let sets_tf_at = |offset: f32| {
        (0..spec.step_count()).any(|i| spec.step_offset(i) == offset && spec.step_mask(i) & present & TRANSFORM_CHANNEL_BITS != 0)
    };
    let authored_frame = |offset: &str, out: &mut String| {
        out.push_str(offset);
        out.push('{');
        write_full_transform((authored.translate_x, false), (authored.translate_y, false), authored, has_3d, out);
        out.push('}');
    };
    let mut body = String::with_capacity(64 * (spec.step_count() + 2));
    if tf_present && !sets_tf_at(0.0) {
        authored_frame("0%", &mut body);
    }
    for i in 0..spec.step_count() {
        let bits = spec.step_mask(i) & present;
        if bits == 0 {
            continue;
        }
        write_pct(spec.step_offset(i) * 100.0, &mut body);
        body.push('{');
        write_step_decls(spec, i, bits, authored, has_3d, &mut body);
        if spec.step(i).is_some_and(|s| s.easing.is_some()) {
            write_timing_fn(spec.step_easing(i), &mut body);
        }
        body.push('}');
    }
    if tf_present && !sets_tf_at(1.0) {
        authored_frame("100%", &mut body);
    }
    Some(body)
}

/// Writes one `animation` list entry (`name duration timing delay count direction fill state`).
fn write_animation_entry(spec: AnimationSpecView<'_>, name: &str, legacy: bool, out: &mut String) {
    out.push_str(name);
    out.push(' ');
    write_u64(out, u64::from(spec.duration_ms().0));
    out.push_str("ms ");
    let easing = spec.default_easing();
    write_easing_css(if legacy { legacy_fallback(easing).unwrap_or(easing) } else { easing }, out);
    out.push(' ');
    write_u64(out, u64::from(spec.delay_ms().0));
    out.push_str("ms ");
    match spec.iteration_count() {
        IterationCount::Infinite => out.push_str("infinite"),
        IterationCount::Finite(n) => write_f32(out, n),
    }
    out.push_str(match spec.direction() {
        AnimationDirection::Normal => " normal ",
        AnimationDirection::Reverse => " reverse ",
        AnimationDirection::Alternate => " alternate ",
        AnimationDirection::AlternateReverse => " alternate-reverse ",
    });
    out.push_str(match spec.fill_mode() {
        AnimationFillMode::None => "none ",
        AnimationFillMode::Forwards => "forwards ",
        AnimationFillMode::Backwards => "backwards ",
        AnimationFillMode::Both => "both ",
    });
    out.push_str(match spec.play_state() {
        AnimationPlayState::Running => "running",
        AnimationPlayState::Paused => "paused",
    });
}

fn write_list<T>(name: &str, items: &[T], each: impl Fn(&T, &mut String), out: &mut String) {
    out.push_str(name);
    out.push(':');
    for (i, item) in items.iter().enumerate() {
        if i > 0 {
            out.push(',');
        }
        each(item, out);
    }
    out.push_str("!important;");
}

/// One animation's longhands under reduced motion.
struct ReducedEntry<'a> {
    name: Option<&'a str>,
    duration_ms: Option<u32>,
    delay_ms: u32,
    paused: bool,
}

/// Compiles `specs` (with the node's authored transform, the underlying value of the transform
/// group) into content-addressed `@keyframes`, an `animation` class rule, and the
/// reduced-motion override, under `naming`. `None` when `specs` is empty.
pub fn compile_animations(
    specs: AnimationsView<'_>,
    authored: Transform2D,
    naming: CssClassNaming,
) -> Option<CompiledAnimationRule> {
    compile_with_scroll(specs, authored, naming, &[])
}

pub(super) fn compile_with_scroll(
    specs: AnimationsView<'_>, authored: Transform2D, naming: CssClassNaming, scroll: &[bool],
) -> Option<CompiledAnimationRule> {
    if specs.is_empty() {
        return None;
    }
    let mut keyframes: Vec<(String, String)> = Vec::new();
    // The animation `id` is part of the name: a new `id` with identical keyframes gets a new
    // `@keyframes` name, so the browser restarts it exactly like the native engine does.
    let mut intern = |id: u64, body: String| {
        let name = format_plugin_class(naming, "nv-kf-", &[&id.to_le_bytes(), body.as_bytes()]);
        if !keyframes.iter().any(|(n, _)| *n == name) {
            keyframes.push((name.clone(), body));
        }
        name
    };
    let mut names = Vec::with_capacity(specs.len());
    let mut fades = Vec::with_capacity(specs.len());
    for spec in specs.iter() {
        // A spec without channels still occupies its list slot (like an empty CSS `@keyframes`).
        let id = spec.id().0;
        names.push(intern(id, keyframes_body(spec, &authored, ALL_BITS).unwrap_or_default()));
        let fade = (spec.reduced_motion() == ReducedMotionBehavior::FadeOnly)
            .then(|| keyframes_body(spec, &authored, MotionChannel::Opacity.bit()))
            .flatten()
            .map(|body| intern(id, body));
        fades.push(fade);
    }

    // Scroll names are defined only by the @supports rule. Their fallback is inert
    // without scroll timelines, while ordinary animations continue to run.
    let scroll_names: Vec<_> = (0..scroll.len()).map(|i| format!("var(--nv-scroll-name-{i},none)")).collect();
    let mut decls = String::new();
    let legacy = specs.iter().any(|s| legacy_fallback(s.default_easing()).is_some());
    for pass in [true, false] {
        if pass && !legacy {
            continue;
        }
        decls.push_str("animation:");
        for (i, (spec, name)) in specs.iter().zip(&names).enumerate() {
            if i > 0 {
                decls.push(',');
            }
            write_animation_entry(spec, name, pass, &mut decls);
        }
        // A var() in the shorthand would defer syntax validation until computed
        // value time, losing the legacy fallback when linear() is unsupported.
        for _ in scroll {
            decls.push_str(",0ms linear both none");
        }
        decls.push(';');
    }
    if !scroll.is_empty() {
        decls.push_str("animation-name:");
        decls.push_str(&names.join(","));
        decls.push(',');
        decls.push_str(&scroll_names.join(","));
        decls.push_str(";animation-duration:");
        for spec in specs.iter() {
            write_u64(&mut decls, u64::from(spec.duration_ms().0));
            decls.push_str("ms,");
        }
        decls.push_str(&vec!["var(--nv-scroll-duration,0ms)"; scroll.len()].join(","));
        decls.push(';');
    }

    let mut reduced: Vec<ReducedEntry<'_>> = specs
        .iter()
        .zip(names.iter().zip(&fades))
        .map(|(spec, (name, fade))| {
            let mut e = ReducedEntry {
                name: Some(name.as_str()),
                duration_ms: Some(spec.duration_ms().0),
                delay_ms: spec.delay_ms().0,
                paused: spec.play_state() == AnimationPlayState::Paused,
            };
            match spec.reduced_motion() {
                ReducedMotionBehavior::InstantEnd => {
                    let finite = matches!(spec.iteration_count(), IterationCount::Finite(_));
                    if finite && spec.fill_mode().fills_forwards() {
                        (e.duration_ms, e.delay_ms) = (Some(0), 0);
                    } else {
                        e.name = None;
                    }
                }
                ReducedMotionBehavior::Pause => e.paused = true,
                ReducedMotionBehavior::FadeOnly => e.name = fade.as_deref(),
                ReducedMotionBehavior::Keep => {}
            }
            e
        })
        .collect();
    reduced.extend(scroll_names.iter().zip(scroll).map(|(name, &instant)| ReducedEntry {
        name: (!instant).then_some(name.as_str()), duration_ms: None, delay_ms: 0, paused: false,
    }));
    let reduce = specs.iter().any(|s| s.reduced_motion() != ReducedMotionBehavior::Keep) || scroll.contains(&true);
    let reduced_motion_rule = reduce.then(|| {
        let rm = if reduced.iter().all(|e| e.name.is_none()) {
            REDUCED_MOTION_ALL_NONE.to_owned()
        } else {
            let mut rm = String::new();
            write_list("animation-name", &reduced, |e, o| o.push_str(e.name.unwrap_or("none")), &mut rm);
            let ms = |v: u32, o: &mut String| {
                write_u64(o, u64::from(v));
                o.push_str("ms");
            };
            write_list("animation-duration", &reduced, |e, o| match e.duration_ms {
                Some(d) => ms(d, o),
                None => o.push_str("var(--nv-scroll-duration,0ms)"),
            }, &mut rm);
            write_list("animation-delay", &reduced, |e, o| ms(e.delay_ms, o), &mut rm);
            write_list(
                "animation-play-state",
                &reduced,
                |e, o| o.push_str(if e.paused { "paused" } else { "running" }),
                &mut rm,
            );
            rm
        };
        CompiledConditionalRule::new_with(naming, ConditionalTier::Media, REDUCED_MOTION_COND.to_owned(), rm)
    });

    Some(CompiledAnimationRule {
        keyframes,
        class_name: format_plugin_class(naming, "nv-a-", &[decls.as_bytes()]),
        decls,
        reduced_motion_rule,
    })
}

/// Declarations of `pose` for a CSS `@starting-style` block: the values a newly created node
/// renders with before its `transition` animates it to the authored style. `None` for an empty
/// pose.
pub fn starting_style_decls(pose: &MotionPose) -> Option<String> {
    let mut d = String::new();
    if let Some(op) = pose.opacity {
        d.push_str("opacity:");
        write_f32(&mut d, op.clamp(0.0, 1.0));
        d.push(';');
    }
    for (name, color) in [
        ("background-color", pose.background),
        ("border-color", pose.border_color),
        ("color", pose.text_color),
    ] {
        if let Some(c) = color {
            write_color_decl(name, c, &mut d);
        }
    }
    if let Some(r) = pose.border_radius {
        d.push_str("border-radius:");
        write_px(r.max(0.0), &mut d);
        d.push(';');
    }
    if let Some(tf) = pose.transform {
        write_transform_decls(&tf, true, &mut d);
    }
    if let Some(px) = pose.blur {
        let px = if px.is_finite() { px.max(0.0) } else { 0.0 };
        let list = if px > 0.0 { FilterList::from_slice(&[Filter::Blur(px)]) } else { FilterList::NONE };
        write_filter_decl(FilterProperty::Filter, &list, true, &mut d);
    }
    (!d.is_empty()).then_some(d)
}

/// Content-addressed `@starting-style` class (`nv-ss-<8hex>`) and declarations for `pose`.
pub fn compile_starting_style(pose: &MotionPose, naming: CssClassNaming) -> Option<(String, String)> {
    let decls = starting_style_decls(pose)?;
    Some((format_plugin_class(naming, "nv-ss-", &[decls.as_bytes()]), decls))
}
