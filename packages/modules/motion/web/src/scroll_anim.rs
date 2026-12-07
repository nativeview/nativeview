//! Zero-JS CSS Scroll-Driven Animations Level 1 compilation for `nativeview-motion-web`:
//! `@keyframes`, `animation-name`, `animation-duration:auto`, `animation-timing-function:linear`,
//! `animation-fill-mode:both`, `animation-timeline:scroll()|view()`, `animation-range`, and
//! `@media (prefers-reduced-motion:reduce)` overrides.

use nativeview_abi::num::write_f32;
use nativeview_backend_web::css::{format_plugin_class, CssClassNaming};
use nativeview_backend_web::media_css::{CompiledConditionalRule, ConditionalTier};
use nativeview_motion::{
    EasingCurve, ScrollAnimationSpecView, ScrollAnimationsView, ScrollDrivenProperty,
    ScrollTimelineSource, ViewTimelineRange,
};

use crate::{write_easing_css, REDUCED_MOTION_COND};

const REDUCED_MOTION_SCROLL_ALL_NONE: &str = "animation:none!important;";

/// Content-addressed CSS Scroll-Driven Animations Level 1 bundle (`@keyframes`, class rule, and
/// optional `@media (prefers-reduced-motion:reduce)` override).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CompiledScrollAnimationRule {
    /// Deduplicated `(keyframe_name, keyframe_body)` pairs.
    pub keyframes: Vec<(String, String)>,
    /// Content-addressed class name (`nv-sa-<8hex>` or compact equivalent).
    pub class_name: String,
    /// CSS declaration list for `.{class_name}{...}`.
    pub decls: String,
    /// Optional `@media (prefers-reduced-motion:reduce)` rule disabling instant-snap tracks.
    pub reduced_motion_rule: Option<CompiledConditionalRule>,
}

#[inline]
fn timeline_eq(a: ScrollTimelineSource, b: ScrollTimelineSource) -> bool {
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
        ) => ha == hb && sa.to_bits() == sb.to_bits() && ea.to_bits() == eb.to_bits(),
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
        ) => ha == hb && ra == rb && sa.to_bits() == sb.to_bits() && ea.to_bits() == eb.to_bits(),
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
            out.push_str(if horizontal { "view(inline" } else { "view(block" });
            if start_inset != 0.0 || end_inset != 0.0 {
                out.push(' ');
                write_f32(out, start_inset);
                out.push_str("px");
                if (start_inset - end_inset).abs() > 1e-4 {
                    out.push(' ');
                    write_f32(out, end_inset);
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
        } => start_inset != 0.0 || end_inset != 0.0,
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
            if start_inset == 0.0 && end_inset == 0.0 {
                out.push_str("normal");
            } else {
                if start_inset == 0.0 {
                    out.push_str("0%");
                } else {
                    write_f32(out, start_inset);
                    out.push_str("px");
                }
                out.push(' ');
                if end_inset == 0.0 {
                    out.push_str("100%");
                } else {
                    out.push_str("calc(100% - ");
                    write_f32(out, end_inset);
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

fn write_single_prop_value(prop: ScrollDrivenProperty, value: f32, out: &mut String) {
    match prop {
        ScrollDrivenProperty::Opacity => {
            out.push_str("opacity:");
            write_f32(out, value.clamp(0.0, 1.0));
        }
        ScrollDrivenProperty::BorderRadius => {
            out.push_str("border-radius:");
            write_f32(out, value.max(0.0));
            out.push_str("px");
        }
        ScrollDrivenProperty::TranslateX => {
            out.push_str("translate:");
            write_f32(out, value);
            out.push_str("px 0");
        }
        ScrollDrivenProperty::TranslateY => {
            out.push_str("translate:0 ");
            write_f32(out, value);
            out.push_str("px");
        }
        ScrollDrivenProperty::ScaleX => {
            out.push_str("scale:");
            write_f32(out, value);
            out.push_str(" 1");
        }
        ScrollDrivenProperty::ScaleY => {
            out.push_str("scale:1 ");
            write_f32(out, value);
        }
        ScrollDrivenProperty::RotateDeg => {
            out.push_str("rotate:");
            write_f32(out, value);
            out.push_str("deg");
        }
    }
}

fn build_single_keyframes_body(spec: ScrollAnimationSpecView<'_>) -> String {
    let mut body = String::new();
    let count = spec.stop_count();
    for (i, stop) in spec.stops().enumerate() {
        write_f32(&mut body, stop.offset * 100.0);
        body.push_str("%{");
        write_single_prop_value(spec.property(), stop.value, &mut body);
        if i + 1 < count && stop.easing != EasingCurve::Linear {
            body.push_str(";animation-timing-function:");
            write_easing_css(stop.easing, &mut body);
        }
        body.push('}');
    }
    body
}

fn build_pair_keyframes_body(
    first: ScrollAnimationSpecView<'_>,
    second: ScrollAnimationSpecView<'_>,
    is_translate: bool,
) -> String {
    let mut offsets: Vec<f32> = first
        .stops()
        .map(|s| s.offset)
        .chain(second.stops().map(|s| s.offset))
        .collect();
    offsets.sort_by(|a, b| a.total_cmp(b));
    offsets.dedup_by(|a, b| (*a - *b).abs() <= 1e-5);
    let mut body = String::new();
    for &p in &offsets {
        let vx = first.evaluate_at(p);
        let vy = second.evaluate_at(p);
        write_f32(&mut body, p * 100.0);
        body.push_str("%{");
        if is_translate {
            body.push_str("translate:");
            write_f32(&mut body, vx);
            body.push_str("px ");
            write_f32(&mut body, vy);
            body.push_str("px");
        } else {
            body.push_str("scale:");
            write_f32(&mut body, vx);
            body.push(' ');
            write_f32(&mut body, vy);
        }
        body.push('}');
    }
    body
}

struct CompiledTrack {
    kf_body: String,
    timeline: ScrollTimelineSource,
    reduced_motion_instant: bool,
}

fn build_tracks(specs: ScrollAnimationsView<'_>) -> Vec<CompiledTrack> {
    let list: Vec<_> = specs.iter().collect();
    let mut used = vec![false; list.len()];
    let mut tracks = Vec::with_capacity(list.len());
    for i in 0..list.len() {
        if used[i] {
            continue;
        }
        used[i] = true;
        let s = list[i];
        let partner_prop = match s.property() {
            ScrollDrivenProperty::TranslateX => Some((ScrollDrivenProperty::TranslateY, true, true)),
            ScrollDrivenProperty::TranslateY => Some((ScrollDrivenProperty::TranslateX, true, false)),
            ScrollDrivenProperty::ScaleX => Some((ScrollDrivenProperty::ScaleY, false, true)),
            ScrollDrivenProperty::ScaleY => Some((ScrollDrivenProperty::ScaleX, false, false)),
            _ => None,
        };
        let kf_body = if let Some((want, is_translate, s_is_x)) = partner_prop
            && let Some(j) = (i + 1..list.len()).find(|&j| {
                !used[j]
                    && list[j].property() == want
                    && list[j].reduced_motion_instant() == s.reduced_motion_instant()
                    && timeline_eq(list[j].timeline(), s.timeline())
            })
        {
            used[j] = true;
            if s_is_x {
                build_pair_keyframes_body(s, list[j], is_translate)
            } else {
                build_pair_keyframes_body(list[j], s, is_translate)
            }
        } else {
            build_single_keyframes_body(s)
        };
        tracks.push(CompiledTrack {
            kf_body,
            timeline: s.timeline(),
            reduced_motion_instant: s.reduced_motion_instant(),
        });
    }
    tracks
}

/// Compiles `specs` into CSS Scroll-Driven Animations Level 1 `@keyframes`, class rule, and
/// optional `@media (prefers-reduced-motion:reduce)` override under `naming`.
pub fn compile_scroll_animations_with_naming(
    specs: ScrollAnimationsView<'_>,
    naming: CssClassNaming,
) -> Option<CompiledScrollAnimationRule> {
    if specs.is_empty() {
        return None;
    }
    let tracks = build_tracks(specs);
    if tracks.is_empty() {
        return None;
    }

    let mut keyframes = Vec::with_capacity(tracks.len());
    let mut kf_names = Vec::with_capacity(tracks.len());
    for t in &tracks {
        let name = format_plugin_class(naming, "nv-kf-", &[t.kf_body.as_bytes()]);
        if !keyframes.iter().any(|(existing, _)| existing == &name) {
            keyframes.push((name.clone(), t.kf_body.clone()));
        }
        kf_names.push(name);
    }

    let mut decls = String::new();
    decls.push_str("animation-name:");
    for (i, name) in kf_names.iter().enumerate() {
        if i > 0 {
            decls.push(',');
        }
        decls.push_str(name);
    }
    decls.push_str(";animation-duration:auto;animation-timing-function:linear;animation-fill-mode:both;animation-timeline:");
    for (i, t) in tracks.iter().enumerate() {
        if i > 0 {
            decls.push(',');
        }
        write_timeline_css(t.timeline, &mut decls);
    }
    decls.push(';');

    if tracks.iter().any(|t| timeline_needs_range(t.timeline)) {
        decls.push_str("animation-range:");
        for (i, t) in tracks.iter().enumerate() {
            if i > 0 {
                decls.push(',');
            }
            write_range_css(t.timeline, &mut decls);
        }
        decls.push(';');
    }

    let class_name = format_plugin_class(naming, "nv-sa-", &[decls.as_bytes()]);
    let any_rm = tracks.iter().any(|t| t.reduced_motion_instant);
    let reduced_motion_rule = any_rm.then(|| {
        let rm_decls = if tracks.iter().all(|t| t.reduced_motion_instant) {
            REDUCED_MOTION_SCROLL_ALL_NONE.to_owned()
        } else {
            let mut buf = String::from("animation-name:");
            for (i, (t, name)) in tracks.iter().zip(&kf_names).enumerate() {
                if i > 0 {
                    buf.push(',');
                }
                buf.push_str(if t.reduced_motion_instant { "none" } else { name });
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
        keyframes,
        class_name,
        decls,
        reduced_motion_rule,
    })
}

/// Compiles `specs` into CSS Scroll-Driven Animations Level 1 rules using [`CssClassNaming::default`].
pub fn compile_scroll_animations(
    specs: ScrollAnimationsView<'_>,
) -> Option<CompiledScrollAnimationRule> {
    compile_scroll_animations_with_naming(specs, CssClassNaming::default())
}

#[derive(Debug, Clone)]
pub(crate) struct CachedScrollAnim {
    readable: CompiledScrollAnimationRule,
    compact: CompiledScrollAnimationRule,
}

impl CachedScrollAnim {
    pub(crate) fn compile(specs: ScrollAnimationsView<'_>) -> Option<Self> {
        Some(Self {
            readable: compile_scroll_animations_with_naming(specs, CssClassNaming::Readable)?,
            compact: compile_scroll_animations_with_naming(specs, CssClassNaming::Compact)?,
        })
    }

    pub(crate) fn for_naming(&self, naming: CssClassNaming) -> CompiledScrollAnimationRule {
        match naming {
            CssClassNaming::Readable => self.readable.clone(),
            CssClassNaming::Compact => self.compact.clone(),
        }
    }
}
