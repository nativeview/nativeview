//! Pure-WAAPI FLIP layout projection and shared elements for [`crate::MotionWebSystem`].
//!
//! The Web runs the same [`ProjectionEngine`] as native hosts, fed with viewport rectangles
//! measured by `getBoundingClientRect()`:
//!
//! 1. `before_live_commit` (the DOM still shows the previous frame): the engine is advanced by
//!    the running projection animations' `currentTime` (closed-form springs, so the state is
//!    exact), resting boxes are re-measured, the commit's mounts / unmounts are applied, and
//!    every projection animation is cancelled so the next measurement sees layout boxes.
//! 2. `after_live_commit` (DOM reconciled and styled, before paint): every tracked element is
//!    measured, the engine starts or retargets flights (keeping velocity), and
//!    [`plan_projection`] samples the engine forward in time into one `element.animate(...)`
//!    per posed element (`transform`, elliptical `borderRadius`, `opacity`, `clipPath`),
//!    launched synchronously, so the first painted frame already shows the inverted pose.
//!
//! Shared-element flights are lifted into the top layer while they run (`popover="manual"` +
//! `showPopover()`, else `position: fixed`, with an in-flow placeholder) and restored on
//! `animation.finished`. No per-frame script runs: the browser plays every frame.

#[cfg(target_arch = "wasm32")]
mod dom;
#[cfg(test)]
mod tests;

use std::fmt::Write as _;
use std::sync::Mutex;

use nativeview_abi::num::write_f32;
use nativeview_engine::LayoutRect;
use nativeview_motion::projection::{ProjectedPose, ProjectionLayout};
use nativeview_motion::projection::{ProjectionCommand, DEFAULT_PROJECTION_SPRING};
use nativeview_motion::{Motion, ProjectionEngine, SpringSpec, SpringState};
use nativeview_physics::{sample_spring_waapi_stops, WaapiStop};
use nativeview_store::{ChangeSet, NodeId, NodeStore, NvTable};
use nativeview_tables::transform::Transform2D;

/// `id` of every projection animation (found again through `getAnimations()`).
pub const PROJECTION_ANIMATION_ID: &str = "nv-projection";
/// Keyframe stops per projection animation at most.
const MAX_STOPS: usize = 64;

/// One projection keyframe (CSS values for `Element.animate`).
#[derive(Debug, Clone, PartialEq)]
pub struct ProjectionKeyframe {
    /// Offset in `[0, 1]`.
    pub offset: f32,
    /// `transform` (center origin).
    pub transform: String,
    /// `borderRadius` (`rx / ry`).
    pub border_radius: Option<String>,
    /// `opacity`.
    pub opacity: Option<f32>,
    /// `clipPath` (`inset(... round ...)`).
    pub clip_path: Option<String>,
}

/// One element's projection animation.
#[derive(Debug, Clone, PartialEq)]
pub struct ProjectionAnimation {
    /// Animated node.
    pub node: NodeId,
    /// Total duration in milliseconds (`easing: "linear"` between stops).
    pub duration_ms: f64,
    /// Keyframes, offsets `0.0 ..= 1.0`.
    pub frames: Vec<ProjectionKeyframe>,
    /// Lift into the top layer while running.
    pub promote: bool,
    /// Keep the last frame (`fill: "forwards"`): a held pose (hidden covered owner, cancelled
    /// scrub) that lasts until the next commit.
    pub hold: bool,
    /// A ghost (cross-fading or covered source): `pointer-events: none` + `aria-hidden`.
    pub ghost: bool,
}

/// Viewport rectangles measured in one pass.
pub struct MeasuredLayout<'a> {
    /// The committed store (tree structure).
    pub store: &'a NodeStore,
    /// Measured viewport box of a node, or `None` when it is not rendered.
    pub measure: &'a dyn Fn(NodeId) -> Option<LayoutRect>,
}

impl ProjectionLayout for MeasuredLayout<'_> {
    #[inline]
    fn rect(&self, id: NodeId) -> Option<LayoutRect> {
        (self.measure)(id)
    }

    #[inline]
    fn parent(&self, id: NodeId) -> Option<NodeId> {
        self.store.parent(id)
    }

    /// Measured rectangles already include ancestor transforms and scrolling.
    #[inline]
    fn transform(&self, _id: NodeId) -> Option<Transform2D> {
        None
    }
}

fn css_transform(tf: Transform2D, out: &mut String) {
    out.push_str("translate(");
    write_f32(out, tf.translate_x);
    out.push_str("px,");
    write_f32(out, tf.translate_y);
    // Scales need more than the 3 decimals of `write_f32`: 0.001 of a 2000 px box is 2 px.
    let _ = write!(out, "px) scale({:.5},{:.5}) rotate(", tf.scale_x, tf.scale_y);
    write_f32(out, tf.rotate_deg);
    out.push_str("deg)");
}

fn px_pair(a: f32, b: f32, sep: &str) -> String {
    let mut s = String::with_capacity(24);
    write_f32(&mut s, a);
    s.push_str("px");
    s.push_str(sep);
    write_f32(&mut s, b);
    s.push_str("px");
    s
}

fn clip_css(clip: Option<(LayoutRect, f32)>, size: (f32, f32), radius: f32) -> String {
    let (r, round) = clip.unwrap_or((LayoutRect { x: 0.0, y: 0.0, width: size.0, height: size.1 }, radius));
    let mut s = String::with_capacity(48);
    s.push_str("inset(");
    for (i, v) in [r.y, size.0 - r.x - r.width, size.1 - r.y - r.height, r.x].into_iter().enumerate() {
        if i > 0 {
            s.push(' ');
        }
        write_f32(&mut s, v.max(0.0));
        s.push_str("px");
    }
    s.push_str(" round ");
    write_f32(&mut s, round.max(0.0));
    s.push_str("px)");
    s
}

/// Stop times (seconds) for a projection lasting `duration_s`: the error-equidistributed stops
/// of a unit spring with `spec` (dense where spring curves bend), plus an even tail when the
/// flights outlast it.
fn stop_times(spec: &SpringSpec, duration_s: f32, out: &mut Vec<f32>) {
    out.clear();
    let mut stops = [WaapiStop::default(); MAX_STOPS];
    let (n, unit_s) = sample_spring_waapi_stops(&SpringState::new(0.0, 1.0), spec, &mut stops);
    for s in &stops[..n] {
        let t = s.offset * unit_s;
        if t < duration_s {
            out.push(t);
        }
    }
    let last = out.last().copied().unwrap_or(0.0);
    let tail = ((duration_s - last) / (duration_s.max(1e-3) / 24.0)).ceil().max(1.0) as usize;
    for k in 1..=tail {
        out.push(last + (duration_s - last) * k as f32 / tail as f32);
    }
}

/// Samples `engine` forward in time into one animation per posed node (the engine itself is
/// not advanced). Nodes whose pose ends before the last stop get identity keyframes from then
/// on, so the animation lands exactly on the laid-out box.
pub fn plan_projection(engine: &ProjectionEngine, spec: SpringSpec) -> Vec<ProjectionAnimation> {
    let mut posed: Vec<(NodeId, ProjectedPose)> = Vec::new();
    engine.for_each_pose_with_base(|id, pose, _, _| posed.push((id, *pose)));
    if posed.is_empty() {
        return Vec::new();
    }
    let duration_s = engine.remaining_s();
    let mut times = Vec::with_capacity(MAX_STOPS + 24);
    if duration_s > 0.0 {
        stop_times(&spec, duration_s, &mut times);
    }
    let mut frames: Vec<Vec<(f32, ProjectedPose)>> = posed.iter().map(|&(_, p)| vec![(0.0, p)]).collect();
    let mut sim = engine.clone();
    let mut t_prev = 0.0;
    for &t in &times {
        sim.tick(t - t_prev);
        t_prev = t;
        for (i, &(id, first)) in posed.iter().enumerate() {
            let pose = sim.pose(id).copied().unwrap_or_else(|| first.at_rest());
            frames[i].push((t, pose));
        }
    }
    posed
        .iter()
        .zip(frames)
        .map(|(&(id, first), samples)| {
            let (base_tf, radius, opacity) = engine.authored(id).unwrap_or((Transform2D::IDENTITY, 0.0, 1.0));
            let size = first.size();
            let any_radius = samples.iter().any(|(_, p)| p.radius_xy.is_some());
            let any_opacity = samples.iter().any(|(_, p)| p.opacity.is_some());
            let any_clip = samples.iter().any(|(_, p)| p.clip.is_some());
            let frames = samples
                .iter()
                .map(|&(t, p)| {
                    let mut transform = String::with_capacity(64);
                    css_transform(p.center_transform(base_tf), &mut transform);
                    ProjectionKeyframe {
                        offset: if duration_s > 0.0 { (t / duration_s).clamp(0.0, 1.0) } else { 0.0 },
                        transform,
                        border_radius: any_radius.then(|| {
                            let (rx, ry) = p.radius_xy.unwrap_or((radius, radius));
                            px_pair(rx, ry, " / ")
                        }),
                        opacity: any_opacity.then(|| p.opacity_of(opacity)),
                        clip_path: any_clip.then(|| clip_css(p.clip, size, radius)),
                    }
                })
                .collect::<Vec<_>>();
            // A cross-fading source or a covered owner: posed by someone else's flight.
            let ghost = first.opacity.is_some() && !engine.is_flying(id);
            ProjectionAnimation {
                node: id,
                duration_ms: f64::from(duration_s) * 1000.0,
                frames,
                promote: first.promote,
                hold: duration_s <= 0.0 || !samples.last().is_some_and(|(_, p)| p.is_none()),
                ghost,
            }
        })
        .collect()
}

/// Projection state of one [`crate::MotionWebSystem`].
#[derive(Debug, Default)]
pub struct WebProjection {
    state: Mutex<State>,
}

#[derive(Debug, Default)]
struct State {
    engine: ProjectionEngine,
    /// `performance.now()` of the last advance (TTL clock when no animation runs).
    clock_ms: Option<f64>,
}

impl State {
    /// Advances flights by the projection animations' `currentTime` (`animation_s`), or by wall
    /// time when none ran, and the TTL clock.
    fn advance(&mut self, now_ms: f64, animation_s: Option<f32>) {
        let wall_s = self.clock_ms.map_or(0.0, |c| ((now_ms - c) / 1000.0) as f32);
        self.clock_ms = Some(now_ms);
        self.engine.tick(animation_s.unwrap_or(wall_s).max(0.0));
    }
}

impl WebProjection {
    /// Advances the engine by `elapsed_s` (projection animations' `currentTime`, or wall time
    /// when none runs) and applies the commit; `measure` re-reads resting boxes from the
    /// previous frame's DOM first.
    pub fn before_commit(
        &self,
        store: &NodeStore,
        changes: &ChangeSet,
        now_ms: f64,
        animation_s: Option<f32>,
        measure: &dyn Fn(NodeId) -> Option<LayoutRect>,
    ) {
        let mut st = self.state.lock().unwrap_or_else(|e| e.into_inner());
        st.advance(now_ms, animation_s);
        if st.engine.tracked_len() > 0 {
            // Flying nodes keep their last layout box (their element still shows the flight).
            let mut boxes: Vec<(NodeId, Option<LayoutRect>)> = Vec::new();
            st.engine.for_each_tracked(|id| {
                let rect = if st.engine.is_flying(id) { st.engine.layout_of(id) } else { measure(id) };
                boxes.push((id, rect));
            });
            let lookup = |id: NodeId| boxes.iter().find(|(n, _)| *n == id).and_then(|(_, r)| *r);
            st.engine.on_layout(&MeasuredLayout { store, measure: &lookup }, true);
        }
        let detached = changes.table(Motion::slot()).map_or(&[][..], |t| t.detached.as_slice());
        st.engine.on_commit(store, &changes.created, &changes.touched, &changes.removed, detached);
    }

    /// Measures the committed DOM and plans the animations to launch now.
    pub fn after_commit(&self, store: &NodeStore, measure: &dyn Fn(NodeId) -> Option<LayoutRect>) -> Vec<ProjectionAnimation> {
        let mut st = self.state.lock().unwrap_or_else(|e| e.into_inner());
        if st.engine.tracked_len() == 0 {
            return Vec::new();
        }
        st.engine.on_layout(&MeasuredLayout { store, measure }, false);
        let _ = st.engine.drain_changed(|_| {});
        st.engine.drain_settled(|_| {});
        plan_projection(&st.engine, DEFAULT_PROJECTION_SPRING)
    }

    /// Advances like [`Self::before_commit`] and applies a scrub / release command; returns
    /// `false` when its element has no flight.
    pub fn advance_and_apply(&self, now_ms: f64, animation_s: Option<f32>, cmd: ProjectionCommand) -> bool {
        let mut st = self.state.lock().unwrap_or_else(|e| e.into_inner());
        st.advance(now_ms, animation_s);
        st.engine.apply(cmd)
    }

    /// Plans animations from the engine's current state (no measurement).
    pub fn plan(&self) -> Vec<ProjectionAnimation> {
        plan_projection(&self.state.lock().unwrap_or_else(|e| e.into_inner()).engine, DEFAULT_PROJECTION_SPRING)
    }

    /// Applies `prefers-reduced-motion`.
    pub fn set_reduced_motion(&self, reduced: bool) {
        let pref = nativeview_motion::MotionPreference::from_reduced_motion(reduced);
        self.state.lock().unwrap_or_else(|e| e.into_inner()).engine.set_preference(pref);
    }

    /// Clears all state.
    pub fn reset(&self) {
        let mut st = self.state.lock().unwrap_or_else(|e| e.into_inner());
        st.engine.reset();
        st.clock_ms = None;
    }
}

#[cfg(target_arch = "wasm32")]
pub(crate) use dom::{after_live_commit, before_live_commit, relaunch};
