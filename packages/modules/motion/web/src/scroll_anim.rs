//! Zero-JS CSS Scroll-Driven Animations Level 1 compilation for `nativeview-motion-web`:
//! `@supports (animation-timeline:...)` gating, typed `@property` per-channel transform
//! composition, independent `@keyframes` preserving per-stop easings and discontinuous step
//! jumps, `animation-timeline:scroll()|view()`, `animation-range`, and
//! `@media (prefers-reduced-motion:reduce)` overrides.

use nativeview_abi::num::write_f32;
use nativeview_backend_web::css::{format_plugin_class, CssClassNaming};
use nativeview_backend_web::media_css::{CompiledConditionalRule, ConditionalTier};
use nativeview_motion::{
    EasingCurve, ScrollAnimationSpecView, ScrollAnimationsView, ScrollDrivenProperty,
    ScrollTimelineSource, ViewTimelineRange,
};
use nativeview_tables::transform::Transform2D;

use crate::{write_easing_css, REDUCED_MOTION_COND};

const REDUCED_MOTION_SCROLL_ALL_NONE: &str = "animation:none!important;";
const SUPPORTS_SCROLL: &str = "(animation-timeline:scroll())";
const SUPPORTS_VIEW: &str = "(animation-timeline:view())";
const SUPPORTS_BOTH: &str = "(animation-timeline:scroll()) and (animation-timeline:view())";

const PROP_TX: (&str, &str) = (
    "--nv-stx",
    "@property --nv-stx{syntax:\"<length>\";inherits:false;initial-value:0px}",
);
const PROP_TY: (&str, &str) = (
    "--nv-sty",
    "@property --nv-sty{syntax:\"<length>\";inherits:false;initial-value:0px}",
);
const PROP_SX: (&str, &str) = (
    "--nv-ssx",
    "@property --nv-ssx{syntax:\"<number>\";inherits:false;initial-value:1}",
);
const PROP_SY: (&str, &str) = (
    "--nv-ssy",
    "@property --nv-ssy{syntax:\"<number>\";inherits:false;initial-value:1}",
);
const PROP_ROT: (&str, &str) = (
    "--nv-srot",
    "@property --nv-srot{syntax:\"<angle>\";inherits:false;initial-value:0deg}",
);

/// Content-addressed CSS Scroll-Driven Animations Level 1 bundle (`@property` declarations,
/// `@keyframes`, `@supports`-gated class rule, and optional
/// `@media (prefers-reduced-motion:reduce)` override).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CompiledScrollAnimationRule {
    /// Deduplicated typed `@property` `(dedup_key, full_at_rule_css)` entries for animated
    /// transform channels.
    pub properties: Vec<(&'static str, &'static str)>,
    /// Deduplicated `(keyframe_name, keyframe_body)` pairs.
    pub keyframes: Vec<(String, String)>,
    /// `@supports` condition gating `.{class_name}` so browsers without CSS Scroll-Driven
    /// Animations preserve authored static styles instead of freezing at `100%`.
    pub supports_condition: &'static str,
    /// Content-addressed class name (`nv-sa-<8hex>` or compact equivalent).
    pub class_name: String,
    /// CSS declaration list for `.{class_name}{...}` inside `@supports {supports_condition}`.
    pub decls: String,
    /// Optional `@media (prefers-reduced-motion:reduce)` rule disabling instant-snap tracks.
    pub reduced_motion_rule: Option<CompiledConditionalRule>,
}

#[inline]
fn canon_f32(v: f32) -> f32 {
    if !v.is_finite() || v == 0.0 {
        0.0
    } else {
        v
    }
}

#[inline]
fn canon_scale(v: f32) -> f32 {
    if !v.is_finite() {
        1.0
    } else if v == 0.0 {
        0.0
    } else {
        v
    }
}

#[inline]
pub(crate) fn canonical_f32_bits(v: f32) -> u32 {
    canon_f32(v).to_bits()
}

/// Canonicalizes a [`ScrollTimelineSource`] equality comparison (folding `-0.0` to `0.0`).
#[inline]
pub fn timeline_eq(a: ScrollTimelineSource, b: ScrollTimelineSource) -> bool {
    match (a, b) {
        (
            ScrollTimelineSource::NearestScroll {
                horizontal: ha,
                start_inset: sa,
                end_inset: ea,
            },
            ScrollTimelineSource::NearestScroll {
                horizontal: hb,
                start_inset: sb,
                end_inset: eb,
            },
        ) => {
            ha == hb
                && canonical_f32_bits(sa) == canonical_f32_bits(sb)
                && canonical_f32_bits(ea) == canonical_f32_bits(eb)
        }
        (
            ScrollTimelineSource::View {
                horizontal: ha,
                range: ra,
                start_inset: sa,
                end_inset: ea,
            },
            ScrollTimelineSource::View {
                horizontal: hb,
                range: rb,
                start_inset: sb,
                end_inset: eb,
            },
        ) => {
            ha == hb
                && ra == rb
                && canonical_f32_bits(sa) == canonical_f32_bits(sb)
                && canonical_f32_bits(ea) == canonical_f32_bits(eb)
        }
        _ => false,
    }
}

fn write_timeline_css(tl: ScrollTimelineSource, out: &mut String) {
    match tl {
        ScrollTimelineSource::NearestScroll { horizontal, .. } => {
            out.push_str(if horizontal {
                "scroll(nearest inline)"
            } else {
                "scroll(nearest block)"
            });
        }
        ScrollTimelineSource::View {
            horizontal,
            start_inset,
            end_inset,
            ..
        } => {
            let s = canon_f32(start_inset);
            let e = canon_f32(end_inset);
            out.push_str(if horizontal { "view(inline" } else { "view(block" });
            if s != 0.0 || e != 0.0 {
                out.push(' ');
                write_f32(out, s);
                out.push_str("px");
                if (s - e).abs() > 1e-4 {
                    out.push(' ');
                    write_f32(out, e);
                    out.push_str("px");
                }
            }
            out.push(')');
        }
    }
}

fn timeline_needs_range(tl: ScrollTimelineSource) -> bool {
    match tl {
        ScrollTimelineSource::NearestScroll {
            start_inset,
            end_inset,
            ..
        } => canon_f32(start_inset) != 0.0 || canon_f32(end_inset) != 0.0,
        ScrollTimelineSource::View { .. } => true,
    }
}

fn write_range_css(tl: ScrollTimelineSource, out: &mut String) {
    match tl {
        ScrollTimelineSource::NearestScroll {
            start_inset,
            end_inset,
            ..
        } => {
            let s = canon_f32(start_inset);
            let e = canon_f32(end_inset);
            if s == 0.0 && e == 0.0 {
                out.push_str("normal");
            } else {
                if s == 0.0 {
                    out.push_str("0%");
                } else {
                    write_f32(out, s);
                    out.push_str("px");
                }
                out.push(' ');
                if e == 0.0 {
                    out.push_str("100%");
                } else {
                    out.push_str("calc(100% - ");
                    write_f32(out, e);
                    out.push_str("px)");
                }
            }
        }
        ScrollTimelineSource::View { range, .. } => {
            out.push_str(match range {
                ViewTimelineRange::Cover => "cover",
                ViewTimelineRange::Contain => "contain",
                ViewTimelineRange::Entry => "entry",
                ViewTimelineRange::Exit => "exit",
            });
        }
    }
}

fn write_channel_prop_value(prop: ScrollDrivenProperty, value: f32, out: &mut String) {
    let v = canon_f32(value);
    match prop {
        ScrollDrivenProperty::Opacity => {
            out.push_str("opacity:");
            write_f32(out, v.clamp(0.0, 1.0));
        }
        ScrollDrivenProperty::BorderRadius => {
            out.push_str("border-radius:");
            write_f32(out, v.max(0.0));
            out.push_str("px");
        }
        ScrollDrivenProperty::TranslateX => {
            out.push_str("--nv-stx:");
            write_f32(out, v);
            out.push_str("px");
        }
        ScrollDrivenProperty::TranslateY => {
            out.push_str("--nv-sty:");
            write_f32(out, v);
            out.push_str("px");
        }
        ScrollDrivenProperty::ScaleX => {
            out.push_str("--nv-ssx:");
            write_f32(out, v);
        }
        ScrollDrivenProperty::ScaleY => {
            out.push_str("--nv-ssy:");
            write_f32(out, v);
        }
        ScrollDrivenProperty::RotateDeg => {
            out.push_str("--nv-srot:");
            write_f32(out, v);
            out.push_str("deg");
        }
    }
}

fn build_channel_keyframes_body(spec: ScrollAnimationSpecView<'_>) -> String {
    let mut body = String::new();
    let count = spec.stop_count();
    for (i, stop) in spec.stops().enumerate() {
        write_f32(&mut body, canon_f32(stop.offset) * 100.0);
        body.push_str("%{");
        write_channel_prop_value(spec.property(), stop.value, &mut body);
        if i + 1 < count && stop.easing != EasingCurve::Linear {
            body.push_str(";animation-timing-function:");
            write_easing_css(stop.easing, &mut body);
        }
        body.push('}');
    }
    body
}

#[derive(Default)]
struct AnimatedTransformFlags {
    tx: bool,
    ty: bool,
    sx: bool,
    sy: bool,
    rot: bool,
}

impl AnimatedTransformFlags {
    #[inline]
    fn any(&self) -> bool {
        self.tx || self.ty || self.sx || self.sy || self.rot
    }

    fn record(&mut self, prop: ScrollDrivenProperty) {
        match prop {
            ScrollDrivenProperty::TranslateX => self.tx = true,
            ScrollDrivenProperty::TranslateY => self.ty = true,
            ScrollDrivenProperty::ScaleX => self.sx = true,
            ScrollDrivenProperty::ScaleY => self.sy = true,
            ScrollDrivenProperty::RotateDeg => self.rot = true,
            _ => {}
        }
    }

    fn collect_properties(&self, out: &mut Vec<(&'static str, &'static str)>) {
        if self.tx {
            out.push(PROP_TX);
        }
        if self.ty {
            out.push(PROP_TY);
        }
        if self.sx {
            out.push(PROP_SX);
        }
        if self.sy {
            out.push(PROP_SY);
        }
        if self.rot {
            out.push(PROP_ROT);
        }
    }

    fn write_composed_transform(&self, authored: Option<Transform2D>, out: &mut String) {
        if !self.any() {
            return;
        }
        const EPS: f32 = 1e-6;
        let base = authored.unwrap_or(Transform2D::IDENTITY);
        let atx = canon_f32(base.translate_x);
        let aty = canon_f32(base.translate_y);
        let asx = canon_scale(base.scale_x);
        let asy = canon_scale(base.scale_y);
        let arot = canon_f32(base.rotate_deg);

        // Seed authored baselines onto animated channels so `prefers-reduced-motion:reduce`
        // (`animation-name:none`) reverts cleanly to the authored channel instead of `0px`/`1`/`0deg`.
        if self.tx && atx.abs() > EPS {
            out.push_str("--nv-stx:");
            write_f32(out, atx);
            out.push_str("px;");
        }
        if self.ty && aty.abs() > EPS {
            out.push_str("--nv-sty:");
            write_f32(out, aty);
            out.push_str("px;");
        }
        if self.sx && (asx - 1.0).abs() > EPS {
            out.push_str("--nv-ssx:");
            write_f32(out, asx);
            out.push(';');
        }
        if self.sy && (asy - 1.0).abs() > EPS {
            out.push_str("--nv-ssy:");
            write_f32(out, asy);
            out.push(';');
        }
        if self.rot && arot.abs() > EPS {
            out.push_str("--nv-srot:");
            write_f32(out, arot);
            out.push_str("deg;");
        }

        let emit_t = self.tx || self.ty || atx.abs() > EPS || aty.abs() > EPS;
        let emit_s = self.sx || self.sy || (asx - 1.0).abs() > EPS || (asy - 1.0).abs() > EPS;
        let emit_r = self.rot || arot.abs() > EPS;

        out.push_str("transform:");
        let mut sep = "";
        if emit_t {
            out.push_str("translate(");
            if self.tx {
                out.push_str("var(--nv-stx)");
            } else {
                write_f32(out, atx);
                out.push_str("px");
            }
            out.push(',');
            if self.ty {
                out.push_str("var(--nv-sty)");
            } else {
                write_f32(out, aty);
                out.push_str("px");
            }
            out.push(')');
            sep = " ";
        }
        if emit_s {
            out.push_str(sep);
            out.push_str("scale(");
            if self.sx {
                out.push_str("var(--nv-ssx)");
            } else {
                write_f32(out, asx);
            }
            out.push(',');
            if self.sy {
                out.push_str("var(--nv-ssy)");
            } else {
                write_f32(out, asy);
            }
            out.push(')');
            sep = " ";
        }
        if emit_r {
            out.push_str(sep);
            out.push_str("rotate(");
            if self.rot {
                out.push_str("var(--nv-srot)");
            } else {
                write_f32(out, arot);
                out.push_str("deg");
            }
            out.push(')');
        }
        out.push(';');
    }
}

/// Returns `true` when any track in `specs` animates a 2D transform channel.
#[inline]
pub(crate) fn has_transform_track(specs: ScrollAnimationsView<'_>) -> bool {
    specs.iter().any(|s| {
        matches!(
            s.property(),
            ScrollDrivenProperty::TranslateX
                | ScrollDrivenProperty::TranslateY
                | ScrollDrivenProperty::ScaleX
                | ScrollDrivenProperty::ScaleY
                | ScrollDrivenProperty::RotateDeg
        )
    })
}

/// Compiles `specs` with optional authored `Transform2D` channels into CSS Scroll-Driven
/// Animations Level 1 `@property` rules, independent `@keyframes`, `@supports`-gated class rule,
/// and optional `@media (prefers-reduced-motion:reduce)` override under `naming`.
pub fn compile_scroll_animations_for_transform(
    specs: ScrollAnimationsView<'_>,
    authored_transform: Option<Transform2D>,
    naming: CssClassNaming,
) -> Option<CompiledScrollAnimationRule> {
    if specs.is_empty() {
        return None;
    }

    let mut tf_flags = AnimatedTransformFlags::default();
    let mut uses_scroll = false;
    let mut uses_view = false;
    let mut keyframes = Vec::with_capacity(specs.len());
    let mut kf_names = Vec::with_capacity(specs.len());
    let mut timelines = Vec::with_capacity(specs.len());
    let mut rm_flags = Vec::with_capacity(specs.len());

    for spec in specs.iter() {
        tf_flags.record(spec.property());
        let tl = spec.timeline();
        match tl {
            ScrollTimelineSource::NearestScroll { .. } => uses_scroll = true,
            ScrollTimelineSource::View { .. } => uses_view = true,
        }
        let body = build_channel_keyframes_body(spec);
        let name = format_plugin_class(naming, "nv-kf-", &[body.as_bytes()]);
        if !keyframes.iter().any(|(existing, _)| existing == &name) {
            keyframes.push((name.clone(), body));
        }
        kf_names.push(name);
        timelines.push(tl);
        rm_flags.push(spec.reduced_motion_instant());
    }

    let supports_condition = match (uses_scroll, uses_view) {
        (true, true) => SUPPORTS_BOTH,
        (false, true) => SUPPORTS_VIEW,
        _ => SUPPORTS_SCROLL,
    };

    let mut properties = Vec::new();
    tf_flags.collect_properties(&mut properties);

    let mut decls = String::new();
    tf_flags.write_composed_transform(authored_transform, &mut decls);
    decls.push_str("animation-name:");
    for (i, name) in kf_names.iter().enumerate() {
        if i > 0 {
            decls.push(',');
        }
        decls.push_str(name);
    }
    decls.push_str(";animation-duration:auto;animation-timing-function:linear;animation-fill-mode:both;animation-timeline:");
    for (i, &tl) in timelines.iter().enumerate() {
        if i > 0 {
            decls.push(',');
        }
        write_timeline_css(tl, &mut decls);
    }
    decls.push(';');

    if timelines.iter().copied().any(timeline_needs_range) {
        decls.push_str("animation-range:");
        for (i, &tl) in timelines.iter().enumerate() {
            if i > 0 {
                decls.push(',');
            }
            write_range_css(tl, &mut decls);
        }
        decls.push(';');
    }

    let class_name = format_plugin_class(
        naming,
        "nv-sa-",
        &[supports_condition.as_bytes(), &[0], decls.as_bytes()],
    );
    let any_rm = rm_flags.iter().any(|&rm| rm);
    let reduced_motion_rule = any_rm.then(|| {
        let rm_decls = if rm_flags.iter().all(|&rm| rm) {
            REDUCED_MOTION_SCROLL_ALL_NONE.to_owned()
        } else {
            let mut buf = String::from("animation-name:");
            for (i, (&rm, name)) in rm_flags.iter().zip(&kf_names).enumerate() {
                if i > 0 {
                    buf.push(',');
                }
                buf.push_str(if rm { "none" } else { name });
            }
            buf.push_str("!important;");
            buf
        };
        CompiledConditionalRule::new_with(
            naming,
            ConditionalTier::Media,
            REDUCED_MOTION_COND.to_owned(),
            rm_decls,
        )
    });

    Some(CompiledScrollAnimationRule {
        properties,
        keyframes,
        supports_condition,
        class_name,
        decls,
        reduced_motion_rule,
    })
}

/// Compiles `specs` into CSS Scroll-Driven Animations Level 1 rules under `naming` (with
/// identity authored transform defaults).
pub fn compile_scroll_animations_with_naming(
    specs: ScrollAnimationsView<'_>,
    naming: CssClassNaming,
) -> Option<CompiledScrollAnimationRule> {
    compile_scroll_animations_for_transform(specs, None, naming)
}

/// Compiles `specs` into CSS Scroll-Driven Animations Level 1 rules using [`CssClassNaming::default`].
pub fn compile_scroll_animations(
    specs: ScrollAnimationsView<'_>,
) -> Option<CompiledScrollAnimationRule> {
    compile_scroll_animations_with_naming(specs, CssClassNaming::default())
}
