//! Scroll animations that follow a container by its name ([`ScrollTimelineSource::Named`]).
//!
//! The container can stand anywhere on the surface, and CSS only finds one below a common ancestor that lists the name. So each
//! node gets Web Animations on the timelines of the element itself, in the same frame as the scroll, without a program. Below
//! them, CSS has the values for a container that is not scrolled ([`at_rest`]): they show in a page from the server, and
//! while the container cannot scroll or is hidden, because its timelines are inactive then.

#[cfg(target_arch = "wasm32")]
pub(crate) mod dom;
#[cfg(any(target_arch = "wasm32", test))]
pub(crate) mod register;

use nativeview_abi::Key64;
use nativeview_motion::{
    EasingCurve, MotionChannel, MotionPreference, ScrollAnimationSpecView, ScrollAnimationsView, ScrollContainerGeometry,
    ScrollDrivenProperty, ScrollDrivenValues, ScrollSubjectGeometry, ScrollTimelineSource,
};
use nativeview_tables::transform::Transform2D;

use crate::scroll_anim::{channel_css, css_tracks};
use crate::transform::write_concrete_transform;
use nativeview_backend_web::css::{CssClassNaming, format_plugin_class};
use nativeview_backend_web::ResolvedNodeStyle;

/// Steps between two stops with a curve: a keyframe knows only one easing for all of its channels.
const CURVE_STEPS: u32 = 16;

/// CSS properties with their values.
pub(crate) type Frame = Vec<(&'static str, String)>;

/// Whether `node` has a name as a container, or follows one.
#[cfg(target_arch = "wasm32")]
fn is_named(store: &nativeview_store::NodeStore, node: nativeview_store::NodeId) -> bool {
    store.try_row::<nativeview_motion::Motion>(node).is_some_and(|row| {
        let specs = store.resource::<nativeview_motion::ScrollAnimations>(row.scroll_animations());
        row.scroll_name() != 0 || specs.is_some_and(|specs| name(specs).is_some())
    })
}

/// The name of the container that the tracks of `specs` follow.
pub(crate) fn name(specs: ScrollAnimationsView<'_>) -> Option<Key64> {
    specs.iter().find_map(|spec| match spec.timeline() {
        ScrollTimelineSource::Named { name, .. } => Some(name),
        _ => None,
    })
}

/// What one node does while the container `name` scrolls.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct NamedPlan {
    pub(crate) name: Key64,
    /// One for each axis that is followed.
    pub(crate) parts: Vec<NamedPart>,
}

/// What a node does while its container scrolls along one axis, from `range.0` to `range.1` logical px.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct NamedPart {
    pub(crate) horizontal: bool,
    pub(crate) range: (f32, f32),
    /// Keyframes in order: their offset in the range, and their properties. Two with the same offset are a jump.
    pub(crate) frames: Vec<(f32, Frame)>,
}

/// A track that names a container.
#[derive(Clone, Copy)]
struct Track<'a> {
    spec: ScrollAnimationSpecView<'a>,
    name: Key64,
    horizontal: bool,
    start: f32,
    end: f32,
}

impl Track<'_> {
    /// The offset of `stop` in logical px.
    fn at(&self, stop: f32) -> f32 {
        self.start + (self.end - self.start) * stop
    }

    fn value(&self, offset: f32) -> f32 {
        let container = ScrollContainerGeometry { scroll_x: offset, scroll_y: offset, ..Default::default() };
        self.spec.evaluate_at(self.spec.timeline().progress(&container, ScrollSubjectGeometry::default()))
    }

    /// Every offset at which the change of the value changes, and whether the value jumps there.
    fn offsets(&self) -> Vec<(f32, bool)> {
        if self.start == self.end {
            return vec![(self.start, true)];
        }
        let mut offsets = vec![(self.start, false), (self.end, false)];
        let mut before: Option<(f32, EasingCurve)> = None;
        for stop in self.spec.stops() {
            let at = self.at(stop.offset);
            if let Some((from, easing)) = before.replace((at, stop.easing)) {
                if from == at {
                    offsets.push((at, true));
                } else if easing != EasingCurve::Linear {
                    offsets.extend((1..CURVE_STEPS).map(|step| (from + (at - from) * step as f32 / CURVE_STEPS as f32, false)));
                }
            }
            offsets.push((at, false));
        }
        offsets
    }
}

fn is_active(spec: ScrollAnimationSpecView<'_>, pref: MotionPreference) -> bool {
    !(pref.is_reduced() && spec.reduced_motion_instant())
}

/// The tracks that name a container. Of several tracks for one property, the last one counts, also one that names none.
fn named_tracks(specs: ScrollAnimationsView<'_>, pref: MotionPreference) -> Vec<Track<'_>> {
    let active = |spec: &ScrollAnimationSpecView<'_>| is_active(*spec, pref);
    let tracks = specs.iter().filter(active).enumerate().filter_map(|(index, spec)| {
        let ScrollTimelineSource::Named { name, horizontal, start, end } = spec.timeline() else { return None };
        let mut later = specs.iter().filter(active).skip(index + 1);
        (!later.any(|later| later.property() == spec.property())).then_some(Track { spec, name, horizontal, start, end })
    });
    tracks.collect()
}

/// The transform channels of named tracks, if `transform` also follows something else: the other axis of the container, or a
/// timeline of CSS. Then each channel is a custom property of its own. Alone, the whole `transform` is animated, which the
/// compositor can do.
pub(crate) fn shared_transform_channels(specs: ScrollAnimationsView<'_>) -> Vec<ScrollDrivenProperty> {
    let mut tracks: Vec<_> = named_tracks(specs, MotionPreference::Full)
        .into_iter()
        .filter(|track| track.spec.property().is_transform())
        .collect();
    for track in named_tracks(specs, MotionPreference::Reduce) {
        if track.spec.property().is_transform()
            && !tracks.iter().any(|existing| existing.spec.property() == track.spec.property())
        {
            tracks.push(track);
        }
    }
    let others = css_tracks(specs).any(|spec| spec.property().is_transform());
    let follows = |horizontal| tracks.iter().any(|track| track.horizontal == horizontal);
    if others || (follows(true) && follows(false)) {
        tracks.iter().map(|track| track.spec.property()).collect()
    } else {
        Vec::new()
    }
}

/// The properties for the values that `value` gives. `is_shared` as in [`shared_transform_channels`].
fn frame<'a>(tracks: impl Iterator<Item = Track<'a>>, authored: Transform2D, is_shared: bool, value: impl Fn(&Track<'_>) -> f32) -> Frame {
    let mut frame = Frame::new();
    let mut transform = ScrollDrivenValues::default();
    for track in tracks {
        let (property, value) = (track.spec.property(), value(&track));
        if property.is_transform() && !is_shared {
            transform.set(property, value);
        } else {
            frame.push(channel_css(property, value));
        }
    }
    if transform.has_transform() {
        let mut css = String::new();
        write_concrete_transform(&mut css, authored, |channel| transform_channel(&transform, channel));
        frame.push(("transform", css));
    }
    frame
}

/// The properties of a node when its container is scrolled to `offset`, for a browser without timelines.
#[cfg_attr(not(target_arch = "wasm32"), allow(dead_code))]
pub(crate) fn frame_at(specs: ScrollAnimationsView<'_>, authored: Transform2D, offset: [f32; 2], pref: MotionPreference) -> Frame {
    let tracks = named_tracks(specs, pref);
    let is_shared = !shared_transform_channels(specs).is_empty();
    frame(tracks.into_iter(), authored, is_shared, |track| track.value(offset[usize::from(!track.horizontal)]))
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

fn authored_channel(authored: Transform2D, property: ScrollDrivenProperty) -> f32 {
    match property {
        ScrollDrivenProperty::TranslateX => authored.translate_x,
        ScrollDrivenProperty::TranslateY => authored.translate_y,
        ScrollDrivenProperty::ScaleX => authored.scale_x,
        ScrollDrivenProperty::ScaleY => authored.scale_y,
        ScrollDrivenProperty::RotateDeg => authored.rotate_deg,
        ScrollDrivenProperty::Opacity | ScrollDrivenProperty::BorderRadius => 0.0,
    }
}

/// What applies while the container is not scrolled, as `@media` conditions with their declarations.
pub(crate) fn at_rest(specs: ScrollAnimationsView<'_>, authored: Transform2D) -> Vec<(&'static str, String)> {
    let shared = shared_transform_channels(specs);
    let css = |pref| {
        let tracks = named_tracks(specs, pref);
        // A custom property has no value of its own for a track that does not play.
        let still = shared.iter().filter(|property| !tracks.iter().any(|track| track.spec.property() == **property));
        let still: Vec<_> = still.map(|property| channel_css(*property, authored_channel(authored, *property))).collect();
        let frame = frame(tracks.into_iter(), authored, !shared.is_empty(), |track| track.value(0.0));
        frame.into_iter().chain(still).map(|(name, value)| format!("{name}:{value};")).collect::<String>()
    };
    let (full, reduced) = (css(MotionPreference::Full), css(MotionPreference::Reduce));
    let rules = if full == reduced {
        vec![("all", full)]
    } else {
        vec![("(prefers-reduced-motion:no-preference)", full), (crate::REDUCED_MOTION_COND, reduced)]
    };
    rules.into_iter().filter(|(_, css)| !css.is_empty()).collect()
}

/// Emits offset-0 `@media` rules for any named tracks on `specs` into `out`.
pub(crate) fn resolve_at_rest(
    specs: ScrollAnimationsView<'_>,
    authored: Transform2D,
    naming: CssClassNaming,
    out: &mut ResolvedNodeStyle,
) {
    if name(specs).is_none() {
        return;
    }
    for (condition, decls) in at_rest(specs, authored) {
        let class = format_plugin_class(naming, "nv-sn-", &[condition.as_bytes(), &[0], decls.as_bytes()]);
        out.push_at_rule_class_rule(class, &format!("@media {condition}"), decls);
    }
}

/// The plan for the named tracks of `specs`, `None` without any.
#[cfg_attr(not(target_arch = "wasm32"), allow(dead_code))]
pub(crate) fn plan(specs: ScrollAnimationsView<'_>, authored: Transform2D, pref: MotionPreference) -> Option<NamedPlan> {
    let tracks = named_tracks(specs, pref);
    let name = tracks.first()?.name;
    let is_shared = !shared_transform_channels(specs).is_empty();
    let parts: Vec<_> = [false, true].into_iter().filter_map(|horizontal| {
        let tracks: Vec<_> = tracks.iter().copied().filter(|track| track.horizontal == horizontal).collect();
        part(&tracks, horizontal, authored, is_shared)
    }).collect();
    (!parts.is_empty()).then_some(NamedPlan { name, parts })
}

fn part(tracks: &[Track<'_>], horizontal: bool, authored: Transform2D, is_shared: bool) -> Option<NamedPart> {
    let mut offsets: Vec<(f32, bool)> = tracks.iter().flat_map(Track::offsets).collect();
    offsets.sort_unstable_by(|a, b| a.0.total_cmp(&b.0));
    offsets.dedup_by(|next, kept| {
        let is_same = next.0 == kept.0;
        kept.1 |= is_same && next.1;
        is_same
    });
    let mut range = (offsets.first()?.0, offsets.last()?.0);
    if range.0 == range.1 {
        // A jump alone needs something before and after it.
        range = (range.0 - 1.0, range.1 + 1.0);
        offsets.insert(0, (range.0, false));
        offsets.push((range.1, false));
    }
    let length = range.1 - range.0;
    if !length.is_finite() || length <= 0.0 {
        return None;
    }
    let min_gap = offsets
        .windows(2)
        .map(|w| w[1].0 - w[0].0)
        .filter(|&d| d > 0.0 && d.is_finite())
        .fold(f32::INFINITY, f32::min);
    let base_near = length.max(range.0.abs()).max(range.1.abs()) * 1e-5;
    let near = if min_gap.is_finite() { base_near.min(min_gap * 0.25) } else { base_near };
    let mut frames = Vec::with_capacity(offsets.len());
    for (at, jumps) in offsets {
        let sides: &[f32] = if jumps { &[-near, near] } else { &[0.0] };
        for side in sides {
            let frame = frame(tracks.iter().copied(), authored, is_shared, |track| {
                let jumps = jumps && track.offsets().contains(&(at, true));
                track.value(if jumps { at + side } else { at })
            });
            frames.push(((at - range.0) / length, frame));
        }
    }
    Some(NamedPart { horizontal, range, frames })
}

#[cfg(test)]
mod tests {
    use super::*;
    use nativeview_motion::{KeyframeStop, ScrollAnimationSpec, ScrollAnimations};
    use nativeview_store::FlatResource;

    const TEXT: Key64 = Key64::of("text");
    const FULL: MotionPreference = MotionPreference::Full;

    fn with_specs<R>(specs: &[ScrollAnimationSpec], f: impl FnOnce(ScrollAnimationsView<'_>) -> R) -> R {
        let mut words = Vec::new();
        assert!(ScrollAnimations::new(specs).write_words(&mut words));
        f(ScrollAnimationsView::from_words(&words).expect("valid"))
    }

    fn plan_of(specs: &[ScrollAnimationSpec], authored: Transform2D, pref: MotionPreference) -> Option<NamedPlan> {
        with_specs(specs, |specs| plan(specs, authored, pref))
    }

    fn named(range: core::ops::Range<f32>) -> ScrollTimelineSource {
        ScrollTimelineSource::named(TEXT, range)
    }

    fn from_to(property: ScrollDrivenProperty, source: ScrollTimelineSource, from: f32, to: f32) -> ScrollAnimationSpec {
        ScrollAnimationSpec::from_to(property, source, from, to)
    }

    fn follow(rate: f32) -> ScrollAnimationSpec {
        from_to(ScrollDrivenProperty::TranslateY, named(-500.0..1_500.0), 500.0 * rate, -1_500.0 * rate)
    }

    fn css(part: &NamedPart) -> Vec<(f32, String)> {
        let text = |frame: &Frame| frame.iter().map(|(name, value)| format!("{name}:{value};")).collect();
        part.frames.iter().map(|(at, frame)| (*at, text(frame))).collect()
    }

    fn only(plan: Option<NamedPlan>) -> NamedPart {
        let mut parts = plan.expect("a plan").parts;
        assert_eq!(parts.len(), 1);
        parts.remove(0)
    }

    fn rows<const N: usize>(rows: [(f32, &str); N]) -> Vec<(f32, String)> {
        rows.map(|(at, css)| (at, css.to_owned())).to_vec()
    }

    #[test]
    fn a_node_that_follows_has_one_keyframe_at_each_end_that_the_compositor_can_play() {
        let plan = plan_of(&[follow(1.0)], Transform2D::IDENTITY, FULL);
        assert_eq!(plan.as_ref().map(|plan| plan.name), Some(TEXT));
        let part = only(plan);
        assert_eq!((part.horizontal, part.range), (false, (-500.0, 1_500.0)));
        assert_eq!(css(&part), rows([(0.0, "transform:translate(0px,500px);"), (1.0, "transform:translate(0px,-1500px);")]));
    }

    #[test]
    fn tracks_with_ranges_of_their_own_meet_in_one_animation_and_keep_what_the_node_has() {
        let fade = from_to(ScrollDrivenProperty::Opacity, named(0.0..500.0), 1.0, 0.0);
        let authored = Transform2D { rotate_deg: 9.0, ..Transform2D::IDENTITY };
        let want = rows([
            (0.0, "opacity:1;transform:translate(0px,500px) rotate(9deg);"),
            (0.25, "opacity:1;transform:translate(0px,0px) rotate(9deg);"),
            (0.5, "opacity:0;transform:translate(0px,-500px) rotate(9deg);"),
            (1.0, "opacity:0;transform:translate(0px,-1500px) rotate(9deg);"),
        ]);
        assert_eq!(css(&only(plan_of(&[follow(1.0), fade], authored, FULL))), want);
    }

    #[test]
    fn each_axis_has_an_animation_of_its_own() {
        let across = from_to(ScrollDrivenProperty::TranslateX, named(0.0..500.0).horizontal(), 0.0, 500.0);
        let down = from_to(ScrollDrivenProperty::TranslateY, named(0.0..100.0), 0.0, 100.0);
        let round = from_to(ScrollDrivenProperty::BorderRadius, named(0.0..10.0).horizontal(), 0.0, 5.0);
        let parts = plan_of(&[across.clone(), down.clone()], Transform2D::IDENTITY, FULL).expect("a plan").parts;
        let parts: Vec<_> = parts.iter().map(|part| (part.horizontal, part.range, css(part))).collect();
        assert_eq!(parts, [
            (false, (0.0, 100.0), rows([(0.0, "--nv-sty:0px;"), (1.0, "--nv-sty:100px;")])),
            (true, (0.0, 500.0), rows([(0.0, "--nv-stx:0px;"), (1.0, "--nv-stx:500px;")])),
        ]);
        let parts = plan_of(&[down, round], Transform2D::IDENTITY, FULL).expect("a plan").parts;
        assert!(css(&parts[0])[1].1.starts_with("transform:"), "nothing else moves the node");
        assert_eq!(css(&parts[1]), rows([(0.0, "border-radius:0px;"), (1.0, "border-radius:5px;")]));
    }

    #[test]
    fn listener_fallback_shares_transform_channels_when_composed() {
        let across = from_to(ScrollDrivenProperty::TranslateX, named(0.0..500.0).horizontal(), 0.0, 500.0);
        let down = from_to(ScrollDrivenProperty::TranslateY, named(0.0..500.0), 0.0, 500.0);
        let frame = with_specs(&[across, down], |specs| frame_at(specs, Transform2D::IDENTITY, [40.0, 200.0], FULL));
        assert_eq!(frame, vec![("--nv-stx", "40px".to_owned()), ("--nv-sty", "200px".to_owned())]);
    }

    #[test]
    fn what_css_plays_is_left_to_css() {
        let near = |property| from_to(property, ScrollTimelineSource::nearest_scroll(false), 0.0, 1.0);
        let (fade, grow) = (near(ScrollDrivenProperty::Opacity), near(ScrollDrivenProperty::ScaleX));
        assert_eq!(plan_of(std::slice::from_ref(&fade), Transform2D::IDENTITY, FULL), None);
        let part = only(plan_of(&[follow(1.0), fade], Transform2D::IDENTITY, FULL));
        assert_eq!(css(&part)[0].1, "transform:translate(0px,500px);");
        let part = only(plan_of(&[follow(1.0), grow], Transform2D::IDENTITY, FULL));
        assert_eq!(css(&part)[0].1, "--nv-sty:500px;", "CSS has a part of `transform`");
        let other = near(ScrollDrivenProperty::TranslateY);
        assert_eq!(plan_of(&[follow(1.0), other.clone()], Transform2D::IDENTITY, FULL), None, "the last one counts");
        assert!(plan_of(&[other, follow(1.0)], Transform2D::IDENTITY, FULL).is_some());
    }

    #[test]
    fn a_curve_is_divided() {
        let stops = [KeyframeStop::eased(0.0, 0.0, EasingCurve::EaseIn), KeyframeStop::linear(1.0, 1.0)];
        let spec = ScrollAnimationSpec::new(ScrollDrivenProperty::ScaleX, named(0.0..160.0), stops);
        assert_eq!(only(plan_of(&[spec], Transform2D::IDENTITY, FULL)).frames.len(), 17);
    }

    #[test]
    fn an_empty_range_and_two_stops_at_one_offset_are_a_jump() {
        let empty = from_to(ScrollDrivenProperty::Opacity, named(40.0..40.0), 0.25, 1.0);
        let part = only(plan_of(&[empty], Transform2D::IDENTITY, FULL));
        assert_eq!(part.range, (39.0, 41.0));
        assert_eq!(css(&part), rows([(0.0, "opacity:0.25;"), (0.5, "opacity:0.25;"), (0.5, "opacity:1;"), (1.0, "opacity:1;")]));
        let stops = [KeyframeStop::linear(0.0, 0.0), KeyframeStop::linear(0.5, 0.0), KeyframeStop::linear(0.5, 1.0), KeyframeStop::linear(1.0, 1.0)];
        let step = ScrollAnimationSpec::new(ScrollDrivenProperty::Opacity, named(0.0..200.0), stops);
        let moves = from_to(ScrollDrivenProperty::TranslateY, named(0.0..200.0), 0.0, 200.0);
        let part = only(plan_of(&[step, moves], Transform2D::IDENTITY, FULL));
        assert_eq!(css(&part), rows([
            (0.0, "opacity:0;transform:translate(0px,0px);"),
            (0.5, "opacity:0;transform:translate(0px,100px);"),
            (0.5, "opacity:1;transform:translate(0px,100px);"),
            (1.0, "opacity:1;transform:translate(0px,200px);"),
        ]));
    }

    #[test]
    fn with_reduced_motion_only_what_has_to_follow_follows() {
        assert_eq!(plan_of(&[follow(1.0)], Transform2D::IDENTITY, MotionPreference::Reduce), None);
        let needed = follow(1.0).reduced_motion_instant(false);
        assert!(plan_of(&[needed], Transform2D::IDENTITY, MotionPreference::Reduce).is_some());
    }

    #[test]
    fn css_has_the_values_for_a_container_that_is_not_scrolled() {
        let fade = from_to(ScrollDrivenProperty::Opacity, named(-100.0..100.0), 0.0, 1.0);
        let rest = |specs: &[ScrollAnimationSpec], authored| with_specs(specs, |specs| at_rest(specs, authored));
        let full = "(prefers-reduced-motion:no-preference)";
        assert_eq!(rest(std::slice::from_ref(&fade), Transform2D::IDENTITY), [(full, "opacity:0.5;".to_owned())]);
        let needed = fade.clone().reduced_motion_instant(false);
        assert_eq!(rest(std::slice::from_ref(&needed), Transform2D::IDENTITY), [("all", "opacity:0.5;".to_owned())]);
        let moves = from_to(ScrollDrivenProperty::TranslateY, named(-10.0..10.0), 0.0, 8.0);
        assert_eq!(rest(&[needed, moves.clone()], Transform2D::IDENTITY), [
            (full, "opacity:0.5;transform:translate(0px,4px);".to_owned()),
            (crate::REDUCED_MOTION_COND, "opacity:0.5;".to_owned()),
        ]);
        let across = from_to(ScrollDrivenProperty::TranslateX, named(0.0..10.0).horizontal(), 3.0, 8.0);
        let authored = Transform2D { translate_y: 7.0, ..Transform2D::IDENTITY };
        assert_eq!(rest(&[across, moves], authored), [
            (full, "--nv-stx:3px;--nv-sty:4px;".to_owned()),
            (crate::REDUCED_MOTION_COND, "--nv-stx:0px;--nv-sty:7px;".to_owned()),
        ]);
    }
}
