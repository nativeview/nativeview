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
//!   exiting element. A keyframe exit waits for the element's CSS animations the same way.
//! - A return reads the exit animation's `currentTime`, evaluates the exact progress and
//!   velocity, and starts from there (a spring keeps its velocity).
//!
//! No per-frame script runs: the browser plays every frame.

use std::sync::Mutex;

use nativeview_abi::hash::HashMap;
use nativeview_abi::num::write_f32;
use nativeview_abi::ColorRgba;
use nativeview_backend_web::css::{write_px, WriteCss};
use nativeview_backend_web::WebSystemCommitCtx;
use nativeview_motion::engine::{Channel, ChannelMask, ChannelValues};
use nativeview_motion::{
    lerp_color_rgba, lerp_f32, lerp_transform_2d, read_presence_motion, Animations, EasingCurve,
    ExitToken, Motion, MotionPose, PresenceMotion, SpringState, StartingPose, TransitionSpec,
};
use nativeview_physics::{sample_spring_waapi_stops, WaapiStop};
use nativeview_store::{NodeId, NodeStore};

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
    /// `borderRadius`, `transform`).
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
        .map(|ch| match ch {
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
        })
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
                    let (_, cur, _) = live(&record);
                    let (mask, to) = pose.split(inp.authored);
                    let segment = PresenceSegment { mask, from: cur, to, spec: reduced_spec(spec, inp.reduced), velocity: 0.0 };
                    record.segment = Some(segment);
                    PresenceAction::Animate { segment, fill: PresenceFill::Forwards, settle: Some(token) }
                }
                None => PresenceAction::AwaitKeyframes {
                    token,
                    timeout_ms: if inp.reduced { 0.0 } else { inp.keyframes_ms } + SAFETY_MARGIN_MS,
                },
            });
        }
        (Some(_), None) => {
            record.exiting = None;
            let (seg, cur, (progress, rate)) = live(&record);
            action = seg.filter(|_| p.exit.is_some()).map(|exit| {
                let spec = reduced_spec(p.return_spec().unwrap_or(exit.spec), inp.reduced);
                // Back toward the authored values: progress velocity of the reversed segment.
                let velocity = match spec.easing {
                    EasingCurve::Spring(_) if progress > 1e-3 => -rate / progress,
                    _ => 0.0,
                };
                let segment = PresenceSegment { mask: exit.mask, from: cur, to: inp.authored, spec, velocity };
                record.segment = Some(segment);
                PresenceAction::Animate { segment, fill: PresenceFill::Backwards, settle: None }
            });
        }
        _ => {}
    }
    (action, record)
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
                .map(|p| p.pose()),
            authored: ChannelValues::authored(store, node),
            elapsed_ms,
            keyframes_ms: keyframes_ms(store, node),
            reduced,
        };
        let (action, record) = plan_presence(prev, &inputs);
        nodes.insert(node, record);
        drop(nodes);
        match action {
            #[cfg(target_arch = "wasm32")]
            Some(PresenceAction::Animate { segment, fill, settle }) => {
                if let Some(el) = ctx.live_element {
                    dom::animate(el, &segment, fill, settle);
                } else if let Some(token) = settle {
                    nativeview_motion::settle_exit(token);
                }
            }
            Some(PresenceAction::AwaitKeyframes { token, timeout_ms }) => {
                self.pending_keyframes(node, token, timeout_ms);
                ctx.request_connected_sync(node);
            }
            #[cfg(not(target_arch = "wasm32"))]
            Some(PresenceAction::Animate { settle, .. }) => {
                // No DOM (SSR): nothing animates, so the exit is over at once.
                if let Some(token) = settle {
                    nativeview_motion::settle_exit(token);
                }
                let _ = ctx;
            }
            None => {}
        }
    }

    fn pending_keyframes(&self, node: NodeId, token: ExitToken, timeout_ms: f64) {
        #[cfg(target_arch = "wasm32")]
        self.pending_keyframes.lock().unwrap_or_else(|e| e.into_inner()).push((node, token, timeout_ms));
        #[cfg(not(target_arch = "wasm32"))]
        {
            // No DOM (SSR): nothing animates, so the exit is over at once.
            let _ = (node, timeout_ms);
            nativeview_motion::settle_exit(token);
        }
    }

    /// Starts waiting for `node`'s keyframe exit once its element is connected and styled.
    #[cfg(target_arch = "wasm32")]
    pub fn sync_connected(&self, node: NodeId, el: &web_sys::Element) {
        let mut pending = self.pending_keyframes.lock().unwrap_or_else(|e| e.into_inner());
        while let Some(i) = pending.iter().position(|&(n, _, _)| n == node) {
            let (_, token, timeout_ms) = pending.swap_remove(i);
            dom::await_keyframes(el, token, timeout_ms);
        }
    }

    /// Forgets `node` (removed or its `nv.motion` row detached).
    pub fn remove_node(&self, node: NodeId) {
        self.nodes.lock().unwrap_or_else(|e| e.into_inner()).remove(&node);
        self.pending_keyframes.lock().unwrap_or_else(|e| e.into_inner()).retain(|&(n, _, _)| n != node);
    }

    /// The record of `node` (tests and diagnostics).
    pub fn record(&self, node: NodeId) -> Option<PresenceRecord> {
        self.nodes.lock().unwrap_or_else(|e| e.into_inner()).get(&node).copied()
    }

    /// Clears every record (renderer reset).
    pub fn reset(&self) {
        self.nodes.lock().unwrap_or_else(|e| e.into_inner()).clear();
        self.pending_keyframes.lock().unwrap_or_else(|e| e.into_inner()).clear();
    }
}

#[cfg(target_arch = "wasm32")]
mod dom;
