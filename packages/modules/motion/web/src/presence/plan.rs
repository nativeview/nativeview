//! Pure presence animation planning for [`super::WebPresence`]: enter, exit, return, and
//! channel-layered carry-over tracks (zero DOM dependency; host-testable).

use nativeview_abi::num::write_f32;
use nativeview_abi::ColorRgba;
use nativeview_backend_web::css::filter::write_filter_value;
use nativeview_backend_web::css::{write_px, WriteCss};
use nativeview_motion::engine::{Channel, ChannelMask, ChannelValues};
use nativeview_motion::{
    lerp_color_rgba, lerp_f32, lerp_transform_2d, EasingCurve, ExitToken, MotionPose,
    PresenceMotion, SpringState, TransitionSpec,
};
use nativeview_physics::{sample_spring_waapi_stops, WaapiStop};
use nativeview_tables::filter::Filter;

use crate::write_easing_css;

/// Slack added to an exit's duration + delay before its safety timer settles it.
pub const SAFETY_MARGIN_MS: f64 = 50.0;
/// Keyframe stops of a spring segment (the sampler adapts below this cap).
const MAX_STOPS: usize = 128;

/// One WAAPI keyframe: its offset and `(camelCase property, CSS value)` pairs.
#[derive(Debug, Clone, PartialEq)]
pub struct PresenceKeyframe {
    /// Offset in `[0, 1]`.
    pub offset: f32,
    /// Animated properties (`opacity`, `backgroundColor`, `borderColor`, `color`,
    /// `borderRadius`, `transform`, `filter`).
    pub props: Vec<(&'static str, String)>,
}

/// One presence animation: the `mask` channels from `from` to `to` under `spec`, starting with
/// normalized `velocity` (progress per second, springs only).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct PresenceSegment {
    /// Animated channels.
    pub mask: ChannelMask,
    /// Start values.
    pub from: ChannelValues,
    /// End values.
    pub to: ChannelValues,
    /// Timing (a spring easing makes the duration its settle time).
    pub spec: TransitionSpec,
    /// Initial progress velocity (1/s).
    pub velocity: f32,
}

impl PresenceSegment {
    fn spring_state(&self) -> SpringState {
        SpringState::with_velocity(0.0, self.velocity, 1.0)
    }

    /// Active duration in milliseconds.
    pub fn duration_ms(&self) -> f64 {
        match self.spec.easing {
            EasingCurve::Spring(s) => f64::from(self.spring_state().settle_duration_s(&s)) * 1000.0,
            _ => f64::from(self.spec.duration_ms.0),
        }
    }

    /// Start delay in milliseconds.
    #[inline]
    pub fn delay_ms(&self) -> f64 {
        f64::from(self.spec.delay_ms.0)
    }

    /// Normalized progress and its rate (1/s) `elapsed_ms` after the animation started (delay
    /// included).
    pub fn progress_at(&self, elapsed_ms: f64) -> (f32, f32) {
        let t_ms = elapsed_ms - self.delay_ms();
        let d_ms = self.duration_ms();
        if let EasingCurve::Spring(s) = self.spec.easing {
            return self.spring_state().eval_at(&s, (t_ms.max(0.0) / 1000.0) as f32);
        }
        let curve = self.spec.easing;
        if t_ms < 0.0 && matches!(curve, EasingCurve::Step { .. }) {
            return (0.0, 0.0);
        }
        if t_ms <= 0.0 {
            return (curve.evaluate(0.0), 0.0);
        }
        if d_ms <= 0.0 || t_ms >= d_ms {
            return (curve.evaluate(1.0), 0.0);
        }
        let x = (t_ms / d_ms) as f32;
        let h = 1e-3_f32;
        let rate = (curve.sample((x + h).min(1.0)) - curve.sample((x - h).max(0.0))) / (2.0 * h);
        (curve.sample(x), rate * 1000.0 / d_ms as f32)
    }

    /// Presented values `elapsed_ms` after the start.
    pub fn values_at(&self, elapsed_ms: f64) -> ChannelValues {
        lerp_values(&self.from, &self.to, self.mask, self.progress_at(elapsed_ms).0)
    }

    /// WAAPI keyframes and the `easing` option playing this segment.
    pub fn keyframes(&self) -> (Vec<PresenceKeyframe>, String) {
        let frame = |offset: f32, p: f32| PresenceKeyframe {
            offset,
            props: write_props(self.mask, &lerp_values(&self.from, &self.to, self.mask, p)),
        };
        if let EasingCurve::Spring(s) = self.spec.easing {
            let mut stops = [WaapiStop::default(); MAX_STOPS];
            let (count, _) = sample_spring_waapi_stops(&self.spring_state(), &s, &mut stops);
            if count >= 2 {
                let frames = stops[..count].iter().map(|st| frame(st.offset, st.value)).collect();
                return (frames, "linear".to_owned());
            }
            return (vec![frame(0.0, 0.0), frame(1.0, 1.0)], "linear".to_owned());
        }
        let mut easing = String::new();
        write_easing_css(self.spec.easing, &mut easing);
        (vec![frame(0.0, 0.0), frame(1.0, 1.0)], easing)
    }

    /// `(offset, opacity)` stops and WAAPI `easing` for routing this segment's opacity channel
    /// onto a backdrop-safe descendant frontier.
    #[cfg(any(test, target_arch = "wasm32"))]
    pub(crate) fn opacity_stops(&self) -> (Vec<(f32, f32)>, String) {
        let op = |p: f32| lerp_f32(self.from.opacity, self.to.opacity, p).clamp(0.0, 1.0);
        if let EasingCurve::Spring(s) = self.spec.easing {
            let mut stops = [WaapiStop::default(); MAX_STOPS];
            let (count, _) = sample_spring_waapi_stops(&self.spring_state(), &s, &mut stops);
            if count >= 2 {
                let frames = stops[..count].iter().map(|st| (st.offset, op(st.value))).collect();
                return (frames, "linear".to_owned());
            }
            return (vec![(0.0, op(0.0)), (1.0, op(1.0))], "linear".to_owned());
        }
        let mut easing = String::new();
        write_easing_css(self.spec.easing, &mut easing);
        (vec![(0.0, op(0.0)), (1.0, op(1.0))], easing)
    }
}

/// Which side of the active interval an animation fills.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PresenceFill {
    /// Hold the first keyframe during the delay (entering, returning).
    Backwards,
    /// Hold the last keyframe after the end (exiting, until the element is removed).
    Forwards,
}

/// What a commit asks the DOM for.
#[derive(Debug, Clone, PartialEq)]
#[expect(clippy::large_enum_variant, reason = "transient stack return value per commit; avoids heap allocation")]
pub enum PresenceAction {
    /// Replace the element's presence animation with `segment`; settle `settle` once it finishes.
    /// When `carry` is `Some((seg, seek_ms))`, non-overlapping entry channels continue on their
    /// own layered WAAPI track (`PRESENCE_CARRY_ANIMATION_ID`) sought to `seek_ms`.
    Animate {
        /// The primary animation.
        segment: PresenceSegment,
        /// Fill side.
        fill: PresenceFill,
        /// Exit to report when the animation finishes.
        settle: Option<ExitToken>,
        /// Optional layered carry-over track `(segment, elapsed_ms)` for non-overlapping entry
        /// channels that remain in flight.
        carry: Option<(PresenceSegment, f64)>,
    },
    /// Settle `token` once the element's CSS (keyframe) animations finish, at the latest after
    /// `timeout_ms`.
    AwaitKeyframes {
        /// Exit to report.
        token: ExitToken,
        /// Safety timeout.
        timeout_ms: f64,
    },
}

/// Per-node presence state across commits.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct PresenceRecord {
    /// The last started primary presence animation.
    pub segment: Option<PresenceSegment>,
    /// Optional layered carry-over track preserving non-overlapping entry channels.
    pub carry: Option<PresenceSegment>,
    /// The exit in progress.
    pub exiting: Option<ExitToken>,
    /// Whether this node is currently pinned out-of-flow for `PresenceMode::PopLayout`.
    pub pop_pinned: bool,
}

/// Inputs of [`plan_presence`] read from the store and the DOM.
#[derive(Debug, Clone, Copy)]
pub struct PresenceInputs {
    /// The node's presence motion.
    pub presence: PresenceMotion,
    /// The node's starting pose (entered from on first sight).
    pub starting_pose: Option<MotionPose>,
    /// The node's authored values.
    pub authored: ChannelValues,
    /// `currentTime` of the running primary presence animation (`None` when there is none).
    pub elapsed_ms: Option<f64>,
    /// `currentTime` of the running layered carry-over animation (`None` when there is none).
    pub carry_elapsed_ms: Option<f64>,
    /// Total duration of the node's keyframe animations (a keyframe exit's safety timeout).
    pub keyframes_ms: f64,
    /// `prefers-reduced-motion: reduce`.
    pub reduced: bool,
}

#[cfg(any(test, target_arch = "wasm32"))]
pub(super) fn active_end(delay: f64, duration: f64, iterations: f64) -> Option<f64> {
    let end = delay + duration * iterations;
    (duration > 0.0 && iterations > 0.0 && end.is_finite() && end > 0.0).then_some(end)
}

#[cfg(any(test, target_arch = "wasm32"))]
pub(super) fn return_time(time: f64, delay: f64, duration: f64, iterations: f64) -> Option<f64> {
    let end = active_end(delay, duration, iterations)?;
    (time.is_finite() && time > 0.0).then_some(time.min(end))
}

fn reduced_spec(spec: TransitionSpec, reduced: bool) -> TransitionSpec {
    if reduced && spec.reduced_motion_instant {
        TransitionSpec::new(spec.property, 0).easing(EasingCurve::Linear)
    } else {
        spec
    }
}

fn lerp_values(from: &ChannelValues, to: &ChannelValues, mask: ChannelMask, p: f32) -> ChannelValues {
    let mut v = *to;
    for ch in Channel::ALL {
        if !mask.contains(ch) {
            continue;
        }
        match ch {
            Channel::Background => v.background = lerp_color_rgba(from.background, to.background, p),
            Channel::BorderColor => v.border_color = lerp_color_rgba(from.border_color, to.border_color, p),
            Channel::BorderRadius => v.border_radius = lerp_f32(from.border_radius, to.border_radius, p).max(0.0),
            Channel::Opacity => v.opacity = lerp_f32(from.opacity, to.opacity, p).clamp(0.0, 1.0),
            Channel::TextColor => v.text_color = lerp_color_rgba(from.text_color, to.text_color, p),
            Channel::Transform => v.transform = lerp_transform_2d(&from.transform, &to.transform, p),
            Channel::Filter => {
                v.filter = from
                    .filter
                    .interpolate(&to.filter, p)
                    .unwrap_or(if p < 0.5 { from.filter } else { to.filter })
                    .sanitized();
            }
            Channel::Corners | Channel::BackdropFilter => {}
        }
    }
    v
}

/// Formats `c` as CSS color text into a new `String`.
pub(crate) fn css_color(c: ColorRgba) -> String {
    let mut s = String::new();
    c.write_css(&mut s);
    s
}

/// The `mask` channels of `v` as WAAPI keyframe properties. Transforms are always the full
/// `translate() scale() rotate()` list so every keyframe interpolates per function.
fn write_props(mask: ChannelMask, v: &ChannelValues) -> Vec<(&'static str, String)> {
    let num = |f: fn(&mut String, f32), x: f32| {
        let mut s = String::new();
        f(&mut s, x);
        s
    };
    Channel::ALL
        .into_iter()
        .filter(|&ch| mask.contains(ch))
        .filter_map(|ch| Some(match ch {
            Channel::Background => ("backgroundColor", css_color(v.background)),
            Channel::BorderColor => ("borderColor", css_color(v.border_color)),
            Channel::TextColor => ("color", css_color(v.text_color)),
            Channel::Opacity => ("opacity", num(write_f32, v.opacity)),
            Channel::BorderRadius => ("borderRadius", num(|s, x| write_px(x, s), v.border_radius)),
            Channel::Transform => {
                let tf = v.transform;
                let mut s = String::from("translate(");
                write_px(tf.translate_x, &mut s);
                s.push(',');
                write_px(tf.translate_y, &mut s);
                s.push_str(") scale(");
                write_f32(&mut s, tf.scale_x);
                s.push(',');
                write_f32(&mut s, tf.scale_y);
                s.push_str(") rotate(");
                write_f32(&mut s, tf.rotate_deg);
                s.push_str("deg)");
                ("transform", s)
            }
            Channel::Filter => {
                let mut s = String::new();
                write_filter_value(&v.filter, &mut s);
                ("filter", s)
            }
            Channel::Corners | Channel::BackdropFilter => return None,
        }))
        .collect()
}

fn overlay_channels(base: &mut ChannelValues, src: &ChannelValues, mask: ChannelMask) {
    for ch in Channel::ALL {
        if !mask.contains(ch) {
            continue;
        }
        match ch {
            Channel::Background => base.background = src.background,
            Channel::BorderColor => base.border_color = src.border_color,
            Channel::BorderRadius => base.border_radius = src.border_radius,
            Channel::Opacity => base.opacity = src.opacity,
            Channel::TextColor => base.text_color = src.text_color,
            Channel::Transform => base.transform = src.transform,
            Channel::Filter => base.filter = src.filter,
            Channel::Corners | Channel::BackdropFilter => {}
        }
    }
}

fn in_flight(seg: PresenceSegment, elapsed_ms: Option<f64>) -> Option<f64> {
    let t = elapsed_ms?;
    let end = seg.delay_ms() + seg.duration_ms();
    (t.is_finite() && t >= 0.0 && t < end).then_some(t)
}

/// Plans the presence animation of a node after a commit; `prev` is `None` the first time the
/// node is seen with presence motion.
pub fn plan_presence(prev: Option<PresenceRecord>, inp: &PresenceInputs) -> (Option<PresenceAction>, PresenceRecord) {
    let p = inp.presence;
    let mut record = prev.unwrap_or_default();
    record.pop_pinned = p.pop_pinned;
    let live_primary = |rec: &PresenceRecord| match (rec.segment, inp.elapsed_ms) {
        (Some(seg), Some(t)) => (Some(seg), seg.values_at(t), seg.progress_at(t), Some(t)),
        _ => (None, inp.authored, (1.0, 0.0), None),
    };
    let live_carry = |rec: &PresenceRecord| {
        let c = rec.carry?;
        let t = in_flight(c, inp.carry_elapsed_ms)?;
        Some((c, c.values_at(t), c.progress_at(t), t))
    };
    let mut action = None;
    if prev.is_none()
        && p.exiting.is_none()
        && let (Some(spec), Some(pose)) = (p.enter, inp.starting_pose)
    {
        let (mask, from) = pose.split(inp.authored);
        let segment = PresenceSegment { mask, from, to: inp.authored, spec: reduced_spec(spec, inp.reduced), velocity: 0.0 };
        record.segment = Some(segment);
        record.carry = None;
        action = Some(PresenceAction::Animate {
            segment,
            fill: PresenceFill::Backwards,
            settle: None,
            carry: None,
        });
    }
    match (record.exiting, p.exiting) {
        (prev_token, Some(token)) if prev_token != Some(token) => {
            let was_entering = prev_token.is_none();
            record.exiting = Some(token);
            action = Some(match p.exit {
                Some((pose, spec)) => {
                    let (seg, primary_vals, (_, primary_rate), primary_t) = live_primary(&record);
                    let carry_live = live_carry(&record);
                    let (mask, to) = pose.split(inp.authored);
                    let mut cur = inp.authored;
                    if let Some((c, c_vals, _, _)) = carry_live {
                        overlay_channels(&mut cur, &c_vals, c.mask);
                    }
                    if let Some(s) = seg {
                        overlay_channels(&mut cur, &primary_vals, s.mask);
                    }
                    let spec = reduced_spec(spec, inp.reduced);
                    let primary_overlap = seg.filter(|s| !s.mask.and(mask).is_empty());
                    let velocity = if let Some(s) = primary_overlap {
                        carried_velocity(spec, Some(s), primary_rate, &cur, &to, mask)
                    } else if let Some((c, _, (_, c_rate), _)) = carry_live.filter(|(c, ..)| !c.mask.and(mask).is_empty()) {
                        carried_velocity(spec, Some(c), c_rate, &cur, &to, mask)
                    } else {
                        0.0
                    };
                    let keep_carry = |s: PresenceSegment, t: f64| -> Option<(PresenceSegment, f64)> {
                        if inp.reduced && s.spec.reduced_motion_instant {
                            return None;
                        }
                        let rem = s.mask.without(mask);
                        (!rem.is_empty()).then_some((PresenceSegment { mask: rem, ..s }, t))
                    };
                    let seg_carry = if was_entering {
                        seg.and_then(|s| in_flight(s, primary_t).and_then(|t| keep_carry(s, t)))
                    } else {
                        None
                    };
                    let old_carry = carry_live.and_then(|(c, _, _, t)| keep_carry(c, t));
                    let (final_mask, carry) = match (seg_carry, old_carry) {
                        (Some((s_rem, s_t)), Some((c_rem, _))) => {
                            // Both tracks have surviving non-overlapping channels: keep `seg`'s
                            // remaining channels on `carry`, and fold `carry_live`'s disjoint
                            // channels into `segment` so they animate smoothly to `authored`
                            // instead of snapping when the prior carry track is replaced.
                            let extra = c_rem.mask.without(s_rem.mask);
                            (ChannelMask(mask.0 | extra.0), Some((s_rem, s_t)))
                        }
                        (Some(sc), None) => (mask, Some(sc)),
                        (None, oc) => (mask, oc),
                    };
                    let segment = PresenceSegment { mask: final_mask, from: cur, to, spec, velocity };
                    record.segment = Some(segment);
                    record.carry = carry.map(|(c, _)| c);
                    PresenceAction::Animate {
                        segment,
                        fill: PresenceFill::Forwards,
                        settle: Some(token),
                        carry,
                    }
                }
                None => {
                    record.segment = None;
                    record.carry = None;
                    PresenceAction::AwaitKeyframes {
                        token,
                        timeout_ms: if inp.reduced { 0.0 } else { inp.keyframes_ms } + SAFETY_MARGIN_MS,
                    }
                }
            });
        }
        (Some(_), None) => {
            record.exiting = None;
            let (seg, cur, (_, rate), _) = live_primary(&record);
            let carry = live_carry(&record)
                .filter(|(c, ..)| !(inp.reduced && c.spec.reduced_motion_instant))
                .map(|(c, _, _, t)| (c, t));
            action = seg.filter(|_| p.exit.is_some()).map(|exit| {
                let spec = reduced_spec(p.return_spec().unwrap_or(exit.spec), inp.reduced);
                let velocity = carried_velocity(spec, Some(exit), rate, &cur, &inp.authored, exit.mask);
                let segment = PresenceSegment { mask: exit.mask, from: cur, to: inp.authored, spec, velocity };
                record.segment = Some(segment);
                record.carry = carry.map(|(c, _)| c);
                PresenceAction::Animate {
                    segment,
                    fill: PresenceFill::Backwards,
                    settle: None,
                    carry,
                }
            });
        }
        _ => {}
    }
    (action, record)
}

/// Scalar components of the `mask` channels of `v` (`0` for the others): background, border and
/// text color RGBA, border radius, opacity, transform translate / scale / rotate, and blur radius.
fn components(v: &ChannelValues, mask: ChannelMask) -> [f32; 20] {
    let mut out = [0.0; 20];
    let rgba = |c: ColorRgba| [c.r, c.g, c.b, c.a].map(f32::from);
    let tf = v.transform;
    let blur = v
        .filter
        .as_slice()
        .iter()
        .find_map(|f| match *f {
            Filter::Blur(px) => Some(px),
            _ => None,
        })
        .unwrap_or(0.0);
    let parts: [(Channel, usize, &[f32]); 7] = [
        (Channel::Background, 0, &rgba(v.background)),
        (Channel::BorderColor, 4, &rgba(v.border_color)),
        (Channel::TextColor, 8, &rgba(v.text_color)),
        (Channel::BorderRadius, 12, &[v.border_radius]),
        (Channel::Opacity, 13, &[v.opacity]),
        (Channel::Transform, 14, &[tf.translate_x, tf.translate_y, tf.scale_x, tf.scale_y, tf.rotate_deg]),
        (Channel::Filter, 19, &[blur]),
    ];
    for (ch, at, values) in parts {
        if mask.contains(ch) {
            out[at..at + values.len()].copy_from_slice(values);
        }
    }
    out
}

/// Initial progress velocity (1/s) of a spring segment `from -> to` over `mask` that continues
/// `prev` moving at progress rate `rate`: the value velocity `rate * (prev.to - prev.from)` over
/// the new span `to - from`, on the shared component with the largest new span (`0` for timed
/// specs, without a shared moving component, or when the new span is near zero).
fn carried_velocity(
    spec: TransitionSpec,
    prev: Option<PresenceSegment>,
    rate: f32,
    from: &ChannelValues,
    to: &ChannelValues,
    mask: ChannelMask,
) -> f32 {
    let (EasingCurve::Spring(_), Some(prev)) = (spec.easing, prev) else {
        return 0.0;
    };
    let shared = prev.mask.and(mask);
    let (a, b) = (components(&prev.from, shared), components(&prev.to, shared));
    let (f, t) = (components(from, shared), components(to, shared));
    let (mut span, mut prev_span) = (0.0f32, 0.0f32);
    for i in 0..f.len() {
        let d = t[i] - f[i];
        if d.abs() > span.abs() {
            (span, prev_span) = (d, b[i] - a[i]);
        }
    }
    if span.abs() < 1e-4 { 0.0 } else { rate * prev_span / span }
}
