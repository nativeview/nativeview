//! Scroll animations that follow a container by its name ([`ScrollTimelineSource::Named`]).
//!
//! The container can stand anywhere on the surface, and CSS only finds one below a common ancestor that lists the name. So each
//! node gets one Web Animation that runs on the timeline of the element itself, in the same frame as the scroll, without a
//! program. A page from the server has none of them: nothing is scrolled there yet.

#[cfg(target_arch = "wasm32")]
pub(crate) mod dom;

use nativeview_abi::Key64;
use nativeview_abi::num::write_f32;
use nativeview_motion::{
    EasingCurve, MotionChannel, MotionPreference, ScrollAnimationSpecView, ScrollAnimationsView, ScrollContainerGeometry,
    ScrollDrivenValues, ScrollSubjectGeometry, ScrollTimelineSource, evaluate_scroll_animation_channels,
};
use nativeview_tables::transform::Transform2D;

use crate::transform::write_concrete_transform;

/// Steps between two stops with a curve: a keyframe knows only one easing for all of its channels.
const CURVE_STEPS: u32 = 16;

/// What one node does while the container `name` scrolls from `range.0` to `range.1` logical px.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct NamedPlan {
    pub(crate) name: Key64,
    pub(crate) horizontal: bool,
    pub(crate) range: (f32, f32),
    /// Keyframes in order: their offset in the range, and their properties.
    pub(crate) frames: Vec<(f32, Vec<(&'static str, String)>)>,
}

fn named_tracks(specs: ScrollAnimationsView<'_>) -> impl Iterator<Item = (ScrollAnimationSpecView<'_>, Key64, bool, f32, f32)> {
    specs.iter().filter_map(|spec| match spec.timeline() {
        ScrollTimelineSource::Named { name, horizontal, start, end } => Some((spec, name, horizontal, start, end)),
        _ => None,
    })
}

/// The properties of a node when its container is scrolled by `offset`.
pub(crate) fn frame_at(
    specs: ScrollAnimationsView<'_>, authored: Transform2D, offset: f32, pref: MotionPreference,
) -> Vec<(&'static str, String)> {
    let container = ScrollContainerGeometry { scroll_x: offset, scroll_y: offset, ..Default::default() };
    let values = evaluate_scroll_animation_channels(specs, &container, ScrollSubjectGeometry::default(), pref);
    let mut frame = Vec::new();
    let number = |value: f32, unit: &str| {
        let mut out = String::new();
        write_f32(&mut out, value);
        out.push_str(unit);
        out
    };
    if values.has_transform() {
        let mut css = String::new();
        write_concrete_transform(&mut css, authored, |channel| transform_channel(&values, channel));
        frame.push(("transform", css));
    }
    frame.extend(values.opacity.map(|opacity| ("opacity", number(opacity, ""))));
    frame.extend(values.border_radius.map(|radius| ("borderRadius", number(radius, "px"))));
    frame
}

fn transform_channel(values: &ScrollDrivenValues, channel: MotionChannel) -> Option<f32> {
    match channel {
        MotionChannel::TranslateX => values.translate_x,
        MotionChannel::TranslateY => values.translate_y,
        MotionChannel::ScaleX => values.scale_x,
        MotionChannel::ScaleY => values.scale_y,
        MotionChannel::RotateDeg => values.rotate_deg,
        _ => None,
    }
}

/// The plan for the named tracks of `specs`, `None` without any.
pub(crate) fn plan(specs: ScrollAnimationsView<'_>, authored: Transform2D, pref: MotionPreference) -> Option<NamedPlan> {
    let tracks = || named_tracks(specs).filter(|(spec, ..)| !(pref.is_reduced() && spec.reduced_motion_instant()));
    let (_, name, horizontal, ..) = tracks().next()?;
    // Every offset at which the change of a channel changes.
    let mut offsets = Vec::new();
    for (spec, _, _, start, end) in tracks() {
        offsets.extend([start, end]);
        let mut before = None;
        for stop in spec.stops() {
            let at = start + (end - start) * stop.offset;
            if let Some((from, easing)) = before.replace((at, stop.easing))
                && easing != EasingCurve::Linear
            {
                offsets.extend((1..CURVE_STEPS).map(|step| from + (at - from) * step as f32 / CURVE_STEPS as f32));
            }
            offsets.push(at);
        }
    }
    offsets.sort_unstable_by(f32::total_cmp);
    offsets.dedup();
    let range = (*offsets.first()?, *offsets.last()?);
    let length = range.1 - range.0;
    if !length.is_finite() || length <= 0.0 {
        return None;
    }
    let frames = offsets.iter().map(|&at| ((at - range.0) / length, frame_at(specs, authored, at, pref))).collect();
    Some(NamedPlan { name, horizontal, range, frames })
}

#[cfg(test)]
mod tests {
    use super::*;
    use nativeview_motion::{KeyframeStop, ScrollAnimationSpec, ScrollAnimations, ScrollDrivenProperty};
    use nativeview_store::FlatResource;

    const TEXT: Key64 = Key64::of("text");

    fn with_plan<R>(specs: &[ScrollAnimationSpec], authored: Transform2D, pref: MotionPreference, f: impl FnOnce(Option<NamedPlan>) -> R) -> R {
        let mut words = Vec::new();
        assert!(ScrollAnimations::new(specs).write_words(&mut words));
        f(plan(ScrollAnimationsView::from_words(&words).expect("valid"), authored, pref))
    }

    fn follow(rate: f32) -> ScrollAnimationSpec {
        ScrollAnimationSpec::from_to(ScrollDrivenProperty::TranslateY, ScrollTimelineSource::named(TEXT, -500.0..1_500.0), 500.0 * rate, -1_500.0 * rate)
    }

    fn frames(plan: Option<NamedPlan>) -> Vec<(f32, String)> {
        let text = |frame: Vec<(&str, String)>| frame.iter().map(|(name, value)| format!("{name}:{value};")).collect();
        plan.expect("a plan").frames.into_iter().map(|(at, frame)| (at, text(frame))).collect()
    }

    #[test]
    fn a_node_that_follows_has_one_keyframe_at_each_end_that_the_compositor_can_play() {
        with_plan(&[follow(1.0)], Transform2D::IDENTITY, MotionPreference::Full, |plan| {
            let plan = plan.expect("a plan");
            assert_eq!((plan.name, plan.horizontal, plan.range), (TEXT, false, (-500.0, 1_500.0)));
            let want = [(0.0, "transform:translate(0px,500px);"), (1.0, "transform:translate(0px,-1500px);")];
            assert_eq!(frames(Some(plan)), want.map(|(at, css)| (at, css.to_owned())));
        });
    }

    #[test]
    fn tracks_with_ranges_of_their_own_meet_in_one_animation_and_keep_what_the_node_has() {
        let fade = ScrollAnimationSpec::from_to(ScrollDrivenProperty::Opacity, ScrollTimelineSource::named(TEXT, 0.0..500.0), 1.0, 0.0);
        let authored = Transform2D { rotate_deg: 9.0, ..Transform2D::IDENTITY };
        let got = with_plan(&[follow(1.0), fade], authored, MotionPreference::Full, frames);
        let want = [
            (0.0, "transform:translate(0px,500px) rotate(9deg);opacity:1;"),
            (0.25, "transform:translate(0px,0px) rotate(9deg);opacity:1;"),
            (0.5, "transform:translate(0px,-500px) rotate(9deg);opacity:0;"),
            (1.0, "transform:translate(0px,-1500px) rotate(9deg);opacity:0;"),
        ];
        assert_eq!(got, want.map(|(at, css)| (at, css.to_owned())));
    }

    #[test]
    fn a_curve_is_divided_and_strange_ranges_play_nothing() {
        let stops = [KeyframeStop::eased(0.0, 0.0, EasingCurve::EaseIn), KeyframeStop::linear(1.0, 1.0)];
        let named = |range| ScrollAnimationSpec::new(ScrollDrivenProperty::ScaleX, ScrollTimelineSource::named(TEXT, range), stops);
        with_plan(&[named(0.0..160.0)], Transform2D::IDENTITY, MotionPreference::Full, |plan| {
            assert_eq!(plan.expect("a plan").frames.len(), 17);
        });
        with_plan(&[named(40.0..40.0)], Transform2D::IDENTITY, MotionPreference::Full, |plan| assert_eq!(plan, None));
        let near = ScrollAnimationSpec::from_to(ScrollDrivenProperty::ScaleX, ScrollTimelineSource::nearest_scroll(false), 0.0, 1.0);
        with_plan(&[near], Transform2D::IDENTITY, MotionPreference::Full, |plan| assert_eq!(plan, None, "CSS plays it"));
    }

    #[test]
    fn with_reduced_motion_only_what_has_to_follow_follows() {
        with_plan(&[follow(1.0)], Transform2D::IDENTITY, MotionPreference::Reduce, |plan| assert_eq!(plan, None));
        let needed = follow(1.0).reduced_motion_instant(false);
        with_plan(&[needed], Transform2D::IDENTITY, MotionPreference::Reduce, |plan| assert!(plan.is_some()));
    }
}
