//! Pure-WAAPI presence animations for [`crate::MotionWebSystem`] (`nv.res.presence`).
//!
//! Entering, exiting, and returning (an interrupted exit) each run one Web Animations API
//! animation (`element.animate(...)`, id [`PRESENCE_ANIMATION_ID`]) built by [`plan_presence`]:
//!
//! - Timed specs use two keyframes and the CSS easing. Springs are sampled into keyframe stops
//!   with `nativeview_physics::sample_spring_waapi_stops` and played with `easing: "linear"`.
//! - An exit holds its end pose (`fill: forwards`) and reports completion through
//!   [`nativeview_motion::settle_exit`] from `animation.finished`, backed by a `setTimeout` of
//!   duration + delay + [`SAFETY_MARGIN_MS`] so hidden or detached documents never keep an
//!   exiting element (the timer is cleared once the animation settles, the exit is replaced, or
//!   the node is removed). A keyframe exit waits for the element's CSS animations the same way;
//!   an exit with no animation to wait for (no element, a detached element, no running
//!   animation) settles at once.
//! - A return (or an exit interrupting an entry) reads the running animation's `currentTime`,
//!   evaluates the exact progress and velocity, and starts from there: a spring keeps the value
//!   velocity, scaled to the new segment's span.
//!
//! No per-frame script runs: the browser plays every frame.

use std::sync::Mutex;

use nativeview_abi::hash::HashMap;
use nativeview_abi::num::write_f32;
use nativeview_abi::ColorRgba;
use nativeview_backend_web::css::filter::write_filter_value;
use nativeview_backend_web::css::{write_px, WriteCss};
use nativeview_backend_web::WebSystemCommitCtx;
use nativeview_motion::engine::{Channel, ChannelMask, ChannelValues};
use nativeview_motion::{
    lerp_color_rgba, lerp_f32, lerp_transform_2d, read_presence_motion, settle_exit, Animations,
    EasingCurve, ExitToken, Motion, MotionPose, PresenceMotion, SpringState, StartingPose, TransitionSpec,
};
use nativeview_physics::{sample_spring_waapi_stops, WaapiStop};
use nativeview_store::{NodeId, NodeStore};
use nativeview_tables::filter::Filter;

use crate::write_easing_css;

/// `id` of every presence animation, so a later commit finds it with `getAnimations()`.
pub const PRESENCE_ANIMATION_ID: &str = "nv-presence";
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
        if t_ms <= 0.0 {
            return (0.0, 0.0);
        }
        if d_ms <= 0.0 || t_ms >= d_ms {
            return (1.0, 0.0);
        }
        let x = (t_ms / d_ms) as f32;
        let h = 1e-3_f32;
        let curve = self.spec.easing;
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
}

/// `from` with the `mask` channels interpolated toward `to` at progress `p`.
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
            // Presence poses never set corners or backdrop filter lists.
            Channel::Corners | Channel::BackdropFilter => {}
        }
    }
    v
}

fn css_color(c: ColorRgba) -> String {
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
            // Presence poses never set corners or backdrop filter lists.
            Channel::Corners | Channel::BackdropFilter => return None,
        }))
        .collect()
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
    Animate {
        /// The animation.
        segment: PresenceSegment,
        /// Fill side.
        fill: PresenceFill,
        /// Exit to report when the animation finishes.
        settle: Option<ExitToken>,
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
    /// The last started presence animation.
    pub segment: Option<PresenceSegment>,
    /// The exit in progress.
    pub exiting: Option<ExitToken>,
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
    /// `currentTime` of the running presence animation (`None` when there is none).
    pub elapsed_ms: Option<f64>,
    /// Total duration of the node's keyframe animations (a keyframe exit's safety timeout).
    pub keyframes_ms: f64,
    /// `prefers-reduced-motion: reduce`.
    pub reduced: bool,
}

#[cfg(any(test, target_arch = "wasm32"))]
fn active_end(delay: f64, duration: f64, iterations: f64) -> Option<f64> {
    let end = delay + duration * iterations;
    (duration > 0.0 && iterations > 0.0 && end.is_finite() && end > 0.0).then_some(end)
}

#[cfg(any(test, target_arch = "wasm32"))]
fn return_time(time: f64, delay: f64, duration: f64, iterations: f64) -> Option<f64> {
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

/// Plans the presence animation of a node after a commit; `prev` is `None` the first time the
/// node is seen with presence motion.
pub fn plan_presence(prev: Option<PresenceRecord>, inp: &PresenceInputs) -> (Option<PresenceAction>, PresenceRecord) {
    let p = inp.presence;
    let mut record = prev.unwrap_or_default();
    // Presented values of a running presence animation (else the authored values).
    let live = |rec: &PresenceRecord| match (rec.segment, inp.elapsed_ms) {
        (Some(seg), Some(t)) => (Some(seg), seg.values_at(t), seg.progress_at(t)),
        _ => (None, inp.authored, (1.0, 0.0)),
    };
    let mut action = None;
    if prev.is_none()
        && p.exiting.is_none()
        && let (Some(spec), Some(pose)) = (p.enter, inp.starting_pose)
    {
        let (mask, from) = pose.split(inp.authored);
        let segment = PresenceSegment { mask, from, to: inp.authored, spec: reduced_spec(spec, inp.reduced), velocity: 0.0 };
        record.segment = Some(segment);
        action = Some(PresenceAction::Animate { segment, fill: PresenceFill::Backwards, settle: None });
    }
    match (record.exiting, p.exiting) {
        (prev_token, Some(token)) if prev_token != Some(token) => {
            record.exiting = Some(token);
            action = Some(match p.exit {
                Some((pose, spec)) => {
                    let (seg, cur, (_, rate)) = live(&record);
                    let (mask, to) = pose.split(inp.authored);
                    // The replacement animation must carry still-visible entry channels
                    // back to rest even when the exit pose only changes another channel.
                    let mask = seg.map_or(mask, |s| mask.union(s.mask));
                    let spec = reduced_spec(spec, inp.reduced);
                    let velocity = carried_velocity(spec, seg, rate, &cur, &to, mask);
                    let segment = PresenceSegment { mask, from: cur, to, spec, velocity };
                    record.segment = Some(segment);
                    PresenceAction::Animate { segment, fill: PresenceFill::Forwards, settle: Some(token) }
                }
                None => {
                    record.segment = None;
                    PresenceAction::AwaitKeyframes {
                    token,
                    timeout_ms: if inp.reduced { 0.0 } else { inp.keyframes_ms } + SAFETY_MARGIN_MS,
                    }
                },
            });
        }
        (Some(_), None) => {
            record.exiting = None;
            let (seg, cur, (_, rate)) = live(&record);
            action = seg.filter(|_| p.exit.is_some()).map(|exit| {
                let spec = reduced_spec(p.return_spec().unwrap_or(exit.spec), inp.reduced);
                let velocity = carried_velocity(spec, Some(exit), rate, &cur, &inp.authored, exit.mask);
                let segment = PresenceSegment { mask: exit.mask, from: cur, to: inp.authored, spec, velocity };
                record.segment = Some(segment);
                PresenceAction::Animate { segment, fill: PresenceFill::Backwards, settle: None }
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

/// Total active time of `node`'s keyframe animations (finite iterations), in milliseconds.
fn keyframes_ms(store: &NodeStore, node: NodeId) -> f64 {
    let Some(anims) = store.try_row::<Motion>(node).and_then(|m| store.resource::<Animations>(m.animations())) else {
        return 0.0;
    };
    anims
        .iter()
        .map(|a| {
            let spec = a.to_spec();
            let n = f64::from(spec.iteration_count.as_f32());
            let n = if n.is_finite() { n } else { 1.0 };
            f64::from(spec.delay_ms.0) + f64::from(spec.duration_ms.0) * n
        })
        .fold(0.0, f64::max)
}

/// Presence state of every element of one web renderer.
#[derive(Debug, Default)]
pub struct WebPresence {
    nodes: Mutex<HashMap<NodeId, PresenceRecord>>,
    /// Keyframe exits waiting for their element's `sync_connected`: `(node, token, timeout_ms)`.
    pending_keyframes: Mutex<Vec<(NodeId, ExitToken, f64)>>,
}

impl WebPresence {
    #[cfg(target_arch = "wasm32")]
    pub(crate) fn before_live_commit(
        &self, store: &NodeStore, changes: &nativeview_store::ChangeSet,
        live: &HashMap<NodeId, web_sys::Element>,
    ) {
        for &node in &changes.touched {
            if let Some(record) = self.record(node)
                && let Some(token) = record.exiting
                && record.segment.is_none()
                && store.is_live(node)
                && read_presence_motion(store, node).is_none_or(|p| p.exiting.is_none())
                && let Some(el) = live.get(&node)
                && !dom::prefers_reduced_motion()
            {
                dom::reverse_exit(el, token);
            }
        }
    }

    /// Plans and starts `node`'s presence animation after its `nv.motion` row changed.
    pub fn commit_node(&self, ctx: &mut WebSystemCommitCtx<'_>, store: &NodeStore, node: NodeId) {
        let presence = read_presence_motion(store, node);
        let mut nodes = self.nodes.lock().unwrap_or_else(|e| e.into_inner());
        let prev = nodes.get(&node).copied();
        let Some(presence) = presence.or(prev.map(|_| PresenceMotion::default())) else {
            return;
        };
        #[cfg(target_arch = "wasm32")]
        let (elapsed_ms, reduced) = (ctx.live_element.and_then(dom::elapsed_ms), dom::prefers_reduced_motion());
        #[cfg(not(target_arch = "wasm32"))]
        let (elapsed_ms, reduced) = (None, false);
        let inputs = PresenceInputs {
            presence,
            starting_pose: store
                .try_row::<Motion>(node)
                .and_then(|m| store.resource::<StartingPose>(m.starting_pose()))
                .filter(|_| !ctx.is_hydrating(node))
                .map(|p| p.pose()),
            authored: ChannelValues::authored(store, node),
            elapsed_ms,
            keyframes_ms: keyframes_ms(store, node),
            reduced,
        };
        let (action, record) = plan_presence(prev, &inputs);
        nodes.insert(node, record);
        drop(nodes);
        if let Some(old) = prev.and_then(|p| p.exiting).filter(|&t| record.exiting != Some(t)) {
            self.drop_exit(node, old);
        }
        match action {
            #[cfg(target_arch = "wasm32")]
            Some(PresenceAction::Animate { segment, fill, settle }) => match ctx.live_element {
                Some(el) => dom::animate(el, &segment, fill, settle),
                None => settle.into_iter().for_each(settle_exit),
            },
            #[cfg(target_arch = "wasm32")]
            Some(PresenceAction::AwaitKeyframes { token, timeout_ms }) => {
                // The element's CSS animations exist once it is connected and styled; an element
                // that is missing or detached never gets there, so its exit is over at once.
                if ctx.live_element.is_some_and(|el| el.is_connected()) {
                    self.pending_keyframes.lock().unwrap_or_else(|e| e.into_inner()).push((node, token, timeout_ms));
                    ctx.request_connected_sync(node);
                } else {
                    settle_exit(token);
                }
            }
            // No DOM (SSR): nothing animates, so the exit is over at once.
            #[cfg(not(target_arch = "wasm32"))]
            Some(PresenceAction::Animate { settle: Some(token), .. } | PresenceAction::AwaitKeyframes { token, .. }) => {
                settle_exit(token);
                let _ = ctx;
            }
            _ => {}
        }
    }

    /// Stops waiting for `node`'s exit `token` (replaced, cancelled, or the node is gone).
    fn drop_exit(&self, node: NodeId, token: ExitToken) {
        self.pending_keyframes.lock().unwrap_or_else(|e| e.into_inner()).retain(|&(n, t, _)| n != node || t != token);
        #[cfg(target_arch = "wasm32")]
        dom::cancel_wait(token);
    }

    /// Starts waiting for `node`'s keyframe exit once its element is connected and styled.
    #[cfg(target_arch = "wasm32")]
    pub fn sync_connected(&self, node: NodeId, el: &web_sys::Element, accepts: impl Fn(&str) -> bool) {
        loop {
            // Never hold the lock across the DOM calls (a settle may re-enter this system).
            let next = {
                let mut pending = self.pending_keyframes.lock().unwrap_or_else(|e| e.into_inner());
                pending.iter().position(|&(n, _, _)| n == node).map(|i| pending.swap_remove(i))
            };
            let Some((_, token, timeout_ms)) = next else {
                return;
            };
            dom::await_keyframes(el, token, timeout_ms, &accepts);
        }
    }

    /// Forgets `node` (removed or its `nv.motion` row detached).
    pub fn remove_node(&self, node: NodeId) {
        let record = self.nodes.lock().unwrap_or_else(|e| e.into_inner()).remove(&node);
        self.pending_keyframes.lock().unwrap_or_else(|e| e.into_inner()).retain(|&(n, _, _)| n != node);
        #[cfg(target_arch = "wasm32")]
        if let Some(token) = record.and_then(|r| r.exiting) {
            dom::cancel_wait(token);
        }
        #[cfg(not(target_arch = "wasm32"))]
        let _ = record;
    }

    /// The record of `node` (tests and diagnostics).
    pub fn record(&self, node: NodeId) -> Option<PresenceRecord> {
        self.nodes.lock().unwrap_or_else(|e| e.into_inner()).get(&node).copied()
    }

    /// Number of exits of this thread still holding a safety timer (tests and diagnostics).
    #[cfg(target_arch = "wasm32")]
    pub fn pending_safety_timers() -> usize {
        dom::pending_safety_timers()
    }

    /// Clears every record (renderer reset).
    pub fn reset(&self) {
        let nodes = core::mem::take(&mut *self.nodes.lock().unwrap_or_else(|e| e.into_inner()));
        #[cfg(target_arch = "wasm32")]
        nodes.values().filter_map(|r| r.exiting).for_each(dom::cancel_wait);
        drop(nodes);
        self.pending_keyframes.lock().unwrap_or_else(|e| e.into_inner()).clear();
    }
}

#[cfg(target_arch = "wasm32")]
mod dom;
#[cfg(test)]
mod tests;
