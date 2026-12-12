//! Pure-WAAPI FLIP layout projection and shared elements for [`crate::MotionWebSystem`].
//!
//! The Web runs the same [`ProjectionEngine`] as native hosts, fed with viewport rectangles
//! measured by `getBoundingClientRect()`:
//!
//! 1. `before_live_commit` (the DOM still shows the previous frame): every projection animation
//!    is cancelled, the engine is advanced by their `currentTime` (closed-form springs, so the
//!    state is exact), resting boxes are re-read for scrolling since the last commit
//!    ([`ProjectionEngine::refresh_rects`]), and the commit's mounts / unmounts are applied.
//! 2. `after_live_commit` (DOM reconciled and styled, before paint): every tracked element is
//!    measured (authored transforms of tracked nodes neutralized, so the engine sees layout
//!    boxes and applies those transforms itself), the engine starts or retargets flights
//!    (keeping velocity), and [`plan_projection`] samples the engine forward in time into one
//!    `element.animate(...)` per posed element (`transform`, elliptical `borderRadius`,
//!    `opacity`, `clipPath`), launched synchronously, so the first painted frame already shows
//!    the inverted pose.
//!
//! Shared-element flights are lifted into the top layer while they run (`popover="manual"` +
//! `showPopover()`, else `position: fixed`, with an in-flow placeholder) and restored by the
//! animation's `finish` event. While any element is lifted, a passive capture-phase `scroll`
//! listener on its document re-pins its fixed box to its placeholder's viewport rectangle so
//! window and nested-container scrolling carry the flight without snapping on settle. No
//! per-frame script runs: the browser plays every frame.

#[cfg(target_arch = "wasm32")]
mod dom;
#[cfg(target_arch = "wasm32")]
mod lift;
#[cfg(test)]
mod tests;

use std::fmt::Write as _;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::Mutex;

use nativeview_abi::num::write_f32;
use nativeview_abi::Key64;
use nativeview_engine::LayoutRect;
use nativeview_motion::projection::{ProjectedPose, ProjectionLayout};
use nativeview_motion::projection::{ProjectionCommand, DEFAULT_PROJECTION_SPRING};
use nativeview_motion::{Motion, ProjectionEngine, SpringSpec, SpringState};
use nativeview_physics::{sample_spring_waapi_stops, WaapiStop};
use nativeview_store::{ChangeSet, NodeId, NodeStore, NvTable};
use nativeview_tables::tables::{
    GridItem, GridLayout, Layout, Responsive, Scroll, ScrollAxes, TextContent, Transform, Typography,
};
use nativeview_tables::transform::Transform2D;

/// `id` of every projection animation (found again through `getAnimations()`).
pub const PROJECTION_ANIMATION_ID: &str = "nv-projection";
/// Keyframe stops per projection animation at most.
const MAX_STOPS: usize = 64;
/// How long a scrub / release command for an element without a flight waits for the commit
/// that starts one (an edge swipe's activating event navigates and scrubs at once).
pub const PENDING_COMMAND_TTL_MS: f64 = 250.0;

/// One projection keyframe (CSS values for `Element.animate`).
#[derive(Debug, Clone, PartialEq)]
pub struct ProjectionKeyframe {
    /// Offset in `[0, 1]` (ignored by a zero-duration hold, whose single keyframe is its end).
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
    /// Total duration in milliseconds (`easing: "linear"` between stops); `0.0` for a pose held
    /// as is (one keyframe).
    pub duration_ms: f64,
    /// Keyframes, offsets `0.0 ..= 1.0`.
    pub frames: Vec<ProjectionKeyframe>,
    /// Lift into the top layer while running.
    pub promote: bool,
    /// Still lifted once the animation ends (a flight held at its source).
    pub hold_promote: bool,
    /// Keep the last frame (`fill: "forwards"`): a held pose (hidden covered owner, cancelled
    /// scrub) that lasts until the next commit.
    pub hold: bool,
    /// A ghost (cross-fading or covered source): `inert` (no hit testing, focus, or
    /// accessibility tree).
    pub ghost: bool,
    /// Viewport layout box the keyframes are relative to (where a lifted element is placed).
    pub layout: Option<LayoutRect>,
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
        // The pose at `0.0` is the first keyframe already.
        if t > 0.0 && t < duration_s {
            out.push(t);
        }
    }
    let last = out.last().copied().unwrap_or(0.0);
    let tail = ((duration_s - last) / (duration_s.max(1e-3) / 24.0)).ceil().max(1.0) as usize;
    for k in 1..tail {
        out.push(last + (duration_s - last) * k as f32 / tail as f32);
    }
    // Exactly the end (the planner settles every flight there).
    out.push(duration_s);
}

/// Samples `engine` forward in time into one animation per posed node (the engine itself is
/// not advanced), with stops placed along the spring of the flight that settles last. Nodes
/// whose pose ends before the last stop get identity keyframes from then on, so the animation
/// lands exactly on the laid-out box. With nothing running, every pose is held as is.
pub fn plan_projection(engine: &ProjectionEngine) -> Vec<ProjectionAnimation> {
    let mut posed: Vec<(NodeId, ProjectedPose)> = Vec::new();
    engine.for_each_pose_with_base(|id, pose, _, _| posed.push((id, *pose)));
    if posed.is_empty() {
        return Vec::new();
    }
    let duration_s = engine.remaining_s();
    let mut times = Vec::with_capacity(MAX_STOPS + 24);
    if duration_s > 0.0 {
        let spec = engine.longest_flight_spring().unwrap_or(DEFAULT_PROJECTION_SPRING);
        stop_times(&spec, duration_s, &mut times);
    }
    let mut frames: Vec<Vec<(f32, ProjectedPose)>> = posed.iter().map(|&(_, p)| vec![(0.0, p)]).collect();
    let mut sim = engine.clone();
    let mut t_prev = 0.0;
    for (k, &t) in times.iter().enumerate() {
        sim.tick(t - t_prev);
        t_prev = t;
        // Springs capped at their settle duration may still move: the animation ends settled.
        if k + 1 == times.len() {
            sim.settle_running();
        }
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
                        offset: if duration_s > 0.0 { (t / duration_s).clamp(0.0, 1.0) } else { 1.0 },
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
            let last = samples.last().map_or(first, |&(_, p)| p);
            ProjectionAnimation {
                node: id,
                duration_ms: f64::from(duration_s) * 1000.0,
                frames,
                promote: first.promote,
                hold_promote: last.promote,
                hold: duration_s <= 0.0 || !last.is_none(),
                ghost,
                layout: engine.layout_of(id),
            }
        })
        .collect()
}

/// Projection state of one [`crate::MotionWebSystem`]. On `wasm32` its running animations,
/// lifted elements, and ghosts live in a thread-local registry under [`Self::id`].
#[derive(Debug)]
pub struct WebProjection {
    state: Mutex<State>,
    id: u64,
}

impl Default for WebProjection {
    fn default() -> Self {
        static NEXT: AtomicU64 = AtomicU64::new(1);
        Self { state: Mutex::default(), id: NEXT.fetch_add(1, Ordering::Relaxed) }
    }
}

#[derive(Debug, Default)]
struct State {
    engine: ProjectionEngine,
    /// `performance.now()` of the last advance (TTL clock when no animation runs).
    clock_ms: Option<f64>,
    /// Commands sent before their flight existed, with when they were sent.
    pending: Vec<(ProjectionCommand, f64)>,
    /// Set by `before_commit` when the current commit cannot affect any tracked projection node,
    /// so `after_commit` skips its DOM measurement pass too.
    skipped_commit: bool,
}

fn is_fixed_scroll_boundary(store: &NodeStore, id: NodeId) -> bool {
    let Some(scroll) = store.try_row::<Scroll>(id) else {
        return false;
    };
    if scroll.axes() == ScrollAxes::None {
        return false;
    }
    let Some(layout) = store.try_row::<Layout>(id) else {
        return false;
    };
    !layout.width().is_auto() && !layout.height().is_auto()
}

fn is_layout_dirty_node(changes: &ChangeSet, id: NodeId) -> bool {
    let in_table = |slot| {
        changes
            .table(slot)
            .is_some_and(|t| t.nodes.contains(&id) || t.detached.contains(&id))
    };
    in_table(Layout::slot())
        || in_table(GridLayout::slot())
        || in_table(GridItem::slot())
        || in_table(Typography::slot())
        || in_table(TextContent::slot())
        || in_table(Transform::slot())
        || in_table(Responsive::slot())
}

fn commit_can_skip(store: &NodeStore, changes: &ChangeSet, st: &State) -> bool {
    if changes.table(Motion::slot()).is_some()
        || changes.created.iter().any(|&id| store.has::<Motion>(id))
    {
        return false;
    }
    if st.engine.tracked_len() == 0 {
        return st.pending.is_empty() && !st.engine.needs_tick();
    }
    if st.engine.needs_tick()
        || st.engine.needs_layout()
        || !st.pending.is_empty()
        || changes.tokens_changed
    {
        return false;
    }
    let mut tracked: Vec<NodeId> = Vec::with_capacity(st.engine.tracked_len());
    st.engine.for_each_tracked(|id| tracked.push(id));
    if changes.removed.iter().any(|id| tracked.contains(id)) {
        return false;
    }
    let mut isolated_cache: Vec<(NodeId, bool)> = Vec::new();
    let mut is_isolated = |start: NodeId| -> bool {
        let mut cur = store.parent(start);
        while let Some(anc) = cur {
            if let Some(&(_, ok)) = isolated_cache.iter().find(|&&(k, _)| k == anc) {
                return ok;
            }
            if is_fixed_scroll_boundary(store, anc) && !is_layout_dirty_node(changes, anc) {
                let contains_tracked = tracked.iter().any(|&t| {
                    let mut p = Some(t);
                    while let Some(n) = p {
                        if n == anc {
                            return true;
                        }
                        p = store.parent(n);
                    }
                    false
                });
                let ok = !contains_tracked;
                isolated_cache.push((anc, ok));
                if ok {
                    return true;
                }
            }
            cur = store.parent(anc);
        }
        false
    };
    let mut saw_isolated = false;
    for &id in &changes.created {
        if !is_isolated(id) {
            return false;
        }
        saw_isolated = true;
    }
    for &id in &changes.children {
        if !(is_fixed_scroll_boundary(store, id) && !is_layout_dirty_node(changes, id)
            && !tracked.iter().any(|&t| {
                let mut p = Some(t);
                while let Some(n) = p {
                    if n == id {
                        return true;
                    }
                    p = store.parent(n);
                }
                false
            }))
            && !is_isolated(id)
        {
            return false;
        }
        saw_isolated = true;
    }
    for slot in [
        Layout::slot(),
        GridLayout::slot(),
        GridItem::slot(),
        Typography::slot(),
        TextContent::slot(),
        Transform::slot(),
        Responsive::slot(),
    ] {
        if let Some(tc) = changes.table(slot) {
            for &id in tc.nodes.iter().chain(tc.detached.iter()) {
                if !is_isolated(id) {
                    return false;
                }
                saw_isolated = true;
            }
        }
    }
    saw_isolated
}

impl State {
    /// Advances flights by the projection animations' `currentTime` (`animation_s`), or by wall
    /// time when none ran, and the TTL clock.
    fn advance(&mut self, now_ms: f64, animation_s: Option<f32>) {
        let wall_s = self.clock_ms.map_or(0.0, |c| ((now_ms - c) / 1000.0) as f32);
        self.clock_ms = Some(now_ms);
        self.engine.tick(animation_s.unwrap_or(wall_s).max(0.0));
    }

    /// Queues `cmd` (sent at `now_ms`, before its element has a flight) for the next commit.
    ///
    /// The queue holds at most one gesture per element and nothing older than
    /// [`PENDING_COMMAND_TTL_MS`]: a new `Scrub` replaces an older one, a committing release
    /// follows a pending `Scrub`, and a `Drop` or cancelling release discards the element's
    /// pending gesture (its flight never started). A release or `Drop` without a pending `Scrub`
    /// has nothing to finish and is ignored.
    fn defer_command(&mut self, cmd: ProjectionCommand, now_ms: f64) {
        self.pending.retain(|&(_, at_ms)| (0.0..=PENDING_COMMAND_TTL_MS).contains(&(now_ms - at_ms)));
        let key = cmd.layout_id();
        let scrubbing = self.pending.iter().any(|(c, _)| matches!(c, ProjectionCommand::Scrub { layout_id, .. } if *layout_id == key));
        match cmd {
            ProjectionCommand::Scrub { .. } => {
                // A new gesture: whatever the element queued before (an older scrub, a release
                // of an earlier grab) is superseded.
                self.pending.retain(|(c, _)| c.layout_id() != key);
                self.pending.push((cmd, now_ms));
            }
            ProjectionCommand::Release { commit: true, .. } | ProjectionCommand::ReleaseProgress { commit: true, .. } => {
                if scrubbing {
                    // At most one release follows the pending scrub.
                    self.pending.retain(|(c, _)| c.layout_id() != key || matches!(c, ProjectionCommand::Scrub { .. }));
                    self.pending.push((cmd, now_ms));
                }
            }
            ProjectionCommand::Release { .. } | ProjectionCommand::ReleaseProgress { .. } | ProjectionCommand::Drop { .. } => {
                self.pending.retain(|(c, _)| c.layout_id() != key);
            }
        }
    }
}

impl WebProjection {
    fn state(&self) -> std::sync::MutexGuard<'_, State> {
        self.state.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// Key of this instance's DOM state.
    #[inline]
    pub fn id(&self) -> u64 {
        self.id
    }

    /// Returns `true` and marks this commit skipped when `changes` cannot affect any tracked
    /// projection node, avoiding `getBoundingClientRect()` / `element.animate()` layout thrashing.
    pub fn try_skip_commit(&self, store: &NodeStore, changes: &ChangeSet) -> bool {
        let mut st = self.state();
        if commit_can_skip(store, changes, &st) {
            st.skipped_commit = true;
            true
        } else {
            st.skipped_commit = false;
            false
        }
    }

    /// Consumes the skip flag set by [`Self::try_skip_commit`] / [`Self::before_commit`].
    pub fn take_skipped_commit(&self) -> bool {
        let mut st = self.state();
        std::mem::take(&mut st.skipped_commit)
    }

    /// Advances the engine by `animation_s` (the cancelled projection animations' `currentTime`,
    /// or wall time when none ran), re-reads resting boxes of the previous frame through
    /// `measure` (scrolling since the last commit), and applies the commit.
    pub fn before_commit(
        &self,
        store: &NodeStore,
        changes: &ChangeSet,
        now_ms: f64,
        animation_s: Option<f32>,
        measure: &dyn Fn(NodeId) -> Option<LayoutRect>,
    ) {
        let mut st = self.state();
        if commit_can_skip(store, changes, &st) {
            st.skipped_commit = true;
            return;
        }
        st.skipped_commit = false;
        st.advance(now_ms, animation_s);
        st.engine.refresh_rects(measure);
        let detached = changes.table(Motion::slot()).map_or(&[][..], |t| t.detached.as_slice());
        st.engine.on_commit(store, &changes.created, &changes.touched, &changes.removed, detached);
    }

    /// Measures the committed DOM and plans the animations to launch now.
    pub fn after_commit(&self, store: &NodeStore, measure: &dyn Fn(NodeId) -> Option<LayoutRect>) -> Vec<ProjectionAnimation> {
        let mut st = self.state();
        if std::mem::take(&mut st.skipped_commit) {
            return Vec::new();
        }
        if st.engine.tracked_len() == 0 {
            st.pending.clear();
            return Vec::new();
        }
        st.engine.on_layout(&MeasuredLayout { store, measure }, false);
        // Commands that waited for this commit's flights (expired ones, or all of them when no
        // clock advanced since they were sent, are dropped).
        let clock_ms = st.clock_ms;
        let State { engine, pending, .. } = &mut *st;
        for (cmd, at_ms) in pending.drain(..) {
            if clock_ms.is_some_and(|now_ms| (0.0..=PENDING_COMMAND_TTL_MS).contains(&(now_ms - at_ms))) {
                let _ = engine.apply(cmd);
            }
        }
        let _ = st.engine.drain_changed(|_| {});
        st.engine.drain_settled(|_| {});
        plan_projection(&st.engine)
    }

    /// Advances like [`Self::before_commit`] and applies a scrub / release command. Without a
    /// flight for its element it returns `false` and [defers](Self::defer) the command.
    pub fn advance_and_apply(&self, now_ms: f64, animation_s: Option<f32>, cmd: ProjectionCommand) -> bool {
        let mut st = self.state();
        st.advance(now_ms, animation_s);
        if !st.engine.has_shared_flight(cmd.layout_id()) {
            st.defer_command(cmd, now_ms);
            return false;
        }
        st.engine.apply(cmd)
    }

    /// Queues `cmd` (sent at `now_ms`, before its element has a flight) for the next commit,
    /// which applies it after measuring when it is at most [`PENDING_COMMAND_TTL_MS`] old (see
    /// `State::defer_command` for which commands wait).
    pub fn defer(&self, cmd: ProjectionCommand, now_ms: f64) {
        self.state().defer_command(cmd, now_ms);
    }

    /// `true` while the shared element `key` has a flight a [`ProjectionCommand`] can address.
    pub fn has_shared_flight(&self, key: Key64) -> bool {
        self.state().engine.has_shared_flight(key)
    }

    /// Calls `f(node, authored transform is not identity)` for every tracked node.
    pub fn for_each_tracked(&self, mut f: impl FnMut(NodeId, bool)) {
        let st = self.state();
        st.engine.for_each_tracked(|id| {
            f(id, st.engine.authored(id).is_some_and(|(tf, _, _)| !tf.is_identity()));
        });
    }

    /// Plans animations from the engine's current state (no measurement).
    pub fn plan(&self) -> Vec<ProjectionAnimation> {
        plan_projection(&self.state().engine)
    }

    /// Applies `prefers-reduced-motion`.
    pub fn set_reduced_motion(&self, reduced: bool) {
        let pref = nativeview_motion::MotionPreference::from_reduced_motion(reduced);
        self.state().engine.set_preference(pref);
    }

    /// Clears all state (and, on `wasm32`, cancels this instance's animations and restores
    /// lifted and ghost elements).
    pub fn reset(&self) {
        #[cfg(target_arch = "wasm32")]
        dom::forget(self.id);
        let mut st = self.state();
        st.engine.reset();
        st.clock_ms = None;
        st.pending.clear();
    }
}

#[cfg(target_arch = "wasm32")]
impl Drop for WebProjection {
    fn drop(&mut self) {
        dom::forget(self.id);
    }
}

#[cfg(target_arch = "wasm32")]
pub(crate) use dom::{after_live_commit, before_live_commit, relaunch};
