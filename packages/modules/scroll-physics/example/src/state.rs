//! Real `nativeview-scroll-physics` solver simulation and showcase presets shared across the Skia
//! desktop and Web/WASM showcases.

use nativeview_layout::{
    ScrollBoundsLookup, ScrollContainerCtx, ScrollDeltaResult, ScrollGestureEnd, ScrollInputKind,
    ScrollOffsets, ScrollPhysicsEngine, ScrollTimestampMs, ScrollTouchPhase,
};
use nativeview_scroll_physics::{
    BoundaryPhysics, ClampBoundary, ComposedScrollBehavior, DetentSnap, ExponentialDecayFling,
    FixedExtentSnap, FlingPhysics, FreeScroll, InstantWheel, PageSnap, PlatformScrollPhysics,
    PooledScrollPhysics, RubberBandBoundary, ScrollBehavior, ScrollBoundaryMode,
    ScrollPhysicsProfile, ScrollSnapMode, SmoothWheel, SnapPhysics, SnapQuery, SpringReturn,
    WheelPhysics, rubber_band_forward,
};
use nativeview_store::{ChangeSet, NodeId, NodeStore};
use nativeview_tables::tables::{OverscrollBehavior, Scroll, ScrollAxes, register_core_tables};

/// Viewport height of the live 12-row `Scroll` container and solver track (logical pt).
pub const VIEWPORT_HEIGHT: f32 = 200.0;
/// Number of rows rendered inside the live `Scroll` card.
pub const ROW_COUNT: usize = 12;
/// Fixed row extent in logical pt (matches `FixedExtentSnap(72pt)`).
pub const ROW_HEIGHT: f32 = 72.0;
/// Total scrollable content height (`12 * 72 = 864 pt`).
pub const CONTENT_HEIGHT: f32 = ROW_COUNT as f32 * ROW_HEIGHT;
/// Maximum vertical scroll offset (`864 - 200 = 664 pt`).
pub const MAX_OFFSET: f32 = CONTENT_HEIGHT - VIEWPORT_HEIGHT;
/// Detent stops exercised by [`DetentSnap`].
pub const DETENT_STOPS: [f32; 3] = [0.0, 180.0, 420.0];
/// Simulated downward/upward fling release speed magnitude (pt/s).
pub const FLING_VELOCITY: f32 = 1200.0;
/// Simulated overscroll pull distance past the top edge (pt).
pub const OVERSCROLL_PULL_PT: f32 = 160.0;
/// Discrete mouse-wheel line count for the wheel step simulation.
pub const WHEEL_LINES: f32 = 3.0;
/// Number of bars plotted in the velocity trajectory visualizer.
pub const TRAJECTORY_BARS: usize = 12;

const STEP_DT_S: f32 = 1.0 / 60.0;
const MAX_SIM_STEPS: usize = 240;

/// Selectable platform scroll physics profiles backed by [`ScrollPhysicsProfile`] and
/// [`PlatformScrollPhysics`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum ProfilePreset {
    Apple,
    Android,
    Windows,
    Linux,
}

impl ProfilePreset {
    pub const ALL: [Self; 4] = [Self::Apple, Self::Android, Self::Windows, Self::Linux];

    #[must_use]
    pub const fn label(self) -> &'static str {
        match self {
            Self::Apple => "Apple",
            Self::Android => "Android",
            Self::Windows => "Windows",
            Self::Linux => "Linux",
        }
    }

    #[must_use]
    pub const fn summary(self) -> &'static str {
        match self {
            Self::Apple => "rubber-band + exp decay",
            Self::Android => "clamp + spline fling",
            Self::Windows => "clamp + smooth wheel",
            Self::Linux => "clamp + instant wheel",
        }
    }

    #[must_use]
    pub const fn test_id(self) -> &'static str {
        match self {
            Self::Apple => "profile-apple",
            Self::Android => "profile-android",
            Self::Windows => "profile-windows",
            Self::Linux => "profile-linux",
        }
    }

    #[must_use]
    pub const fn profile(self) -> ScrollPhysicsProfile {
        match self {
            Self::Apple => ScrollPhysicsProfile::Apple,
            Self::Android => ScrollPhysicsProfile::Android,
            Self::Windows => ScrollPhysicsProfile::Windows,
            Self::Linux => ScrollPhysicsProfile::Linux,
        }
    }

    #[must_use]
    pub fn platform_engine(self) -> PlatformScrollPhysics {
        match self {
            Self::Apple => PlatformScrollPhysics::apple(),
            Self::Android => PlatformScrollPhysics::android(),
            Self::Windows => PlatformScrollPhysics::windows(),
            Self::Linux => PlatformScrollPhysics::linux(),
        }
    }

    #[must_use]
    pub const fn boundary_mode(self) -> ScrollBoundaryMode {
        match self {
            Self::Apple => ScrollBoundaryMode::Bounce,
            Self::Android | Self::Windows | Self::Linux => ScrollBoundaryMode::Clamp,
        }
    }

    #[must_use]
    pub const fn wheel_tau_override(self) -> f32 {
        match self {
            Self::Linux => 0.0,
            Self::Apple | Self::Android | Self::Windows => self.profile().wheel_smooth_tau(),
        }
    }

    #[must_use]
    pub const fn boundary_label(self) -> &'static str {
        match self {
            Self::Apple => "RubberBand",
            Self::Android | Self::Windows | Self::Linux => "Clamp",
        }
    }
}

/// Selectable snap-point policies backed by [`FreeScroll`], [`PageSnap`], [`FixedExtentSnap`],
/// and [`DetentSnap`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum SnapPreset {
    Free,
    Page,
    FixedExtent,
    Detent,
}

impl SnapPreset {
    pub const ALL: [Self; 4] = [Self::Free, Self::Page, Self::FixedExtent, Self::Detent];

    #[must_use]
    pub const fn label(self) -> &'static str {
        match self {
            Self::Free => "Free",
            Self::Page => "PageSnap 200pt",
            Self::FixedExtent => "FixedExtent 72pt",
            Self::Detent => "Detent [0,180,420]",
        }
    }

    #[must_use]
    pub const fn short_label(self) -> &'static str {
        match self {
            Self::Free => "Free",
            Self::Page => "PageSnap",
            Self::FixedExtent => "FixedExtent",
            Self::Detent => "DetentSnap",
        }
    }

    #[must_use]
    pub const fn test_id(self) -> &'static str {
        match self {
            Self::Free => "snap-free",
            Self::Page => "snap-page",
            Self::FixedExtent => "snap-fixed",
            Self::Detent => "snap-detent",
        }
    }

    #[must_use]
    pub const fn table_snap_mode(self) -> ScrollSnapMode {
        match self {
            Self::Free => ScrollSnapMode::None,
            Self::Page => ScrollSnapMode::Page,
            Self::FixedExtent => ScrollSnapMode::FixedExtent,
            Self::Detent => ScrollSnapMode::Inherit,
        }
    }

    #[must_use]
    pub const fn table_snap_extent(self) -> f32 {
        match self {
            Self::FixedExtent => ROW_HEIGHT,
            Self::Free | Self::Page | Self::Detent => 0.0,
        }
    }

    #[must_use]
    pub fn resolve_target(self, query: SnapQuery) -> Option<f32> {
        match self {
            Self::Free => FreeScroll.snap_target(query),
            Self::Page => PageSnap.snap_target(query),
            Self::FixedExtent => FixedExtentSnap::new(ROW_HEIGHT, 0.0).snap_target(query),
            Self::Detent => DetentSnap::new(&DETENT_STOPS).snap_target(query),
        }
    }
}

/// Interactive physics action triggered by showcase buttons.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum SimAction {
    FlingDown,
    FlingUp,
    OverscrollPull,
    WheelStep,
    Reset,
}

impl SimAction {
    #[must_use]
    pub const fn label(self) -> &'static str {
        match self {
            Self::FlingDown => "Fling Down +1200",
            Self::FlingUp => "Fling Up -1200",
            Self::OverscrollPull => "Overscroll Pull +160",
            Self::WheelStep => "Wheel +3L",
            Self::Reset => "Reset",
        }
    }
}

/// Complete telemetry snapshot produced by stepping [`ComposedScrollBehavior`] inside
/// [`PooledScrollPhysics`].
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct SimulationSnapshot {
    pub profile: ProfilePreset,
    pub snap: SnapPreset,
    pub last_action: SimAction,
    pub offset: f32,
    pub projected_offset: f32,
    pub overscroll_stretch: f32,
    pub rubber_band_ref: f32,
    pub snap_target: Option<f32>,
    pub launch_velocity: f32,
    pub steps_to_settle: usize,
    pub velocity_bars: [f32; TRAJECTORY_BARS],
    pub is_rubber_band_curve: bool,
}

impl SimulationSnapshot {
    #[must_use]
    pub fn idle(profile: ProfilePreset, snap: SnapPreset) -> Self {
        Self {
            profile,
            snap,
            last_action: SimAction::Reset,
            offset: 0.0,
            projected_offset: 0.0,
            overscroll_stretch: 0.0,
            rubber_band_ref: rubber_band_forward(OVERSCROLL_PULL_PT, VIEWPORT_HEIGHT),
            snap_target: None,
            launch_velocity: 0.0,
            steps_to_settle: 0,
            velocity_bars: [0.0; TRAJECTORY_BARS],
            is_rubber_band_curve: false,
        }
    }
}

struct SimBounds {
    node: NodeId,
}

impl ScrollBoundsLookup for SimBounds {
    fn scroll_bounds(&self, _store: &NodeStore, id: NodeId) -> Option<(f32, f32, f32, f32)> {
        (id == self.node).then_some((320.0, VIEWPORT_HEIGHT, 0.0, MAX_OFFSET))
    }

    fn scroll_axes_allow(&self, _store: &NodeStore, id: NodeId) -> (bool, bool) {
        (false, id == self.node)
    }

    fn is_top_layer_boundary(&self, _id: NodeId) -> bool {
        false
    }
}

fn container_ctx<'a>(store: &'a NodeStore, node: NodeId, offset: (f32, f32)) -> ScrollContainerCtx<'a> {
    ScrollContainerCtx {
        store,
        node,
        allow_axes: (false, true),
        overscroll_behavior: (OverscrollBehavior::Contain, OverscrollBehavior::Contain),
        bounce_requested: false,
        offset,
        max_offset: (0.0, MAX_OFFSET),
        viewport: (320.0, VIEWPORT_HEIGHT),
    }
}

fn downsample_bars(samples: &[f32]) -> [f32; TRAJECTORY_BARS] {
    let mut bars = [0.0f32; TRAJECTORY_BARS];
    let peak = samples.iter().copied().fold(0.0f32, |acc, v| acc.max(v.abs()));
    if samples.is_empty() || peak <= 1e-4 {
        return bars;
    }
    let last = samples.len().saturating_sub(1);
    for (i, bar) in bars.iter_mut().enumerate() {
        let idx = (i * last) / (TRAJECTORY_BARS - 1).max(1);
        *bar = (samples[idx].abs() / peak).clamp(0.0, 1.0);
    }
    bars
}

fn execute_with_behavior<B: ScrollBehavior>(
    behavior: B,
    profile: ProfilePreset,
    snap: SnapPreset,
    start_offset: f32,
    action: SimAction,
) -> SimulationSnapshot {
    let rb_ref = rubber_band_forward(OVERSCROLL_PULL_PT, VIEWPORT_HEIGHT);
    if action == SimAction::Reset {
        return SimulationSnapshot::idle(profile, snap);
    }

    register_core_tables();
    let mut store = NodeStore::new();
    let scroll_node = NodeId::new(2, 0);
    {
        let mut tx = store.tx();
        let _ = tx.create_at(NodeId::ROOT);
        let _ = tx.create_at(scroll_node);
        tx.edit::<Scroll>(scroll_node)
            .axes(ScrollAxes::Vertical)
            .overscroll_behavior_y(OverscrollBehavior::Contain);
        tx.set_children(NodeId::ROOT, &[scroll_node]);
        tx.commit_into(&mut ChangeSet::default());
    }

    let bounds = SimBounds { node: scroll_node };
    let mut scroll = ScrollOffsets::default();
    let clamped_start = start_offset.clamp(0.0, MAX_OFFSET);
    scroll.set_raw(scroll_node, 0.0, clamped_start);

    let decay = behavior.decay_spec().unwrap_or_else(|| profile.profile().decay_spec());
    let px_per_line = behavior.px_per_line();
    let mut engine = PooledScrollPhysics::new(behavior);
    engine.set_synthetic_momentum(true);

    let (mut out_visual, mut out_clamped, mut raw_samples) = (Vec::new(), Vec::new(), Vec::with_capacity(64));
    let mut delta_res = ScrollDeltaResult::default();
    let smooth_moved = ScrollInputKind::SmoothPixels {
        phase: ScrollTouchPhase::Moved,
        timestamp_ms: 116,
    };

    match action {
        SimAction::FlingDown | SimAction::FlingUp => {
            let v0 = if action == SimAction::FlingDown { FLING_VELOCITY } else { -FLING_VELOCITY };
            let origin = if action == SimAction::FlingUp && clamped_start <= 1.0 { DETENT_STOPS[2] } else { clamped_start };
            scroll.set_raw(scroll_node, 0.0, origin);

            let projected = origin + decay.projected_distance(v0);
            let snap_target = engine.behavior().snap_target(SnapQuery {
                position: origin,
                velocity: v0,
                projected_position: projected,
                viewport: VIEWPORT_HEIGHT,
                max_offset: MAX_OFFSET,
            });

            engine.on_gesture_start(&store, &bounds, scroll_node, ScrollTimestampMs::new(100));
            let ctx = container_ctx(&store, scroll_node, scroll.get(scroll_node));
            engine.on_scroll_delta(&ctx, 0.0, if v0 > 0.0 { 0.5 } else { -0.5 }, smooth_moved, &mut delta_res);
            if delta_res.clamped_changed {
                scroll.set_raw(scroll_node, delta_res.next_offset.0, delta_res.next_offset.1);
            }
            engine.on_gesture_end(
                &store,
                &mut scroll,
                ScrollTimestampMs::new(116),
                ScrollGestureEnd { cancelled: false, release_velocity: Some((0.0, v0)) },
                &mut out_visual,
                &mut out_clamped,
            );

            raw_samples.push(v0.abs());
            let (mut steps, mut peak_ov) = (0usize, 0.0f32);
            for _ in 0..MAX_SIM_STEPS {
                let prev_y = scroll.get(scroll_node).1;
                let active = engine.step(&store, &bounds, &mut scroll, STEP_DT_S, &mut out_visual, &mut out_clamped);
                steps += 1;
                let cur_y = scroll.get(scroll_node).1;
                let vel = engine.entry(scroll_node).map_or_else(|| (cur_y - prev_y) / STEP_DT_S, |e| e.y.vel);
                raw_samples.push(vel.abs());
                peak_ov = peak_ov.max(engine.overscroll(scroll_node).1.abs());
                if !active { break; }
            }

            SimulationSnapshot {
                profile,
                snap,
                last_action: action,
                offset: scroll.get(scroll_node).1,
                projected_offset: projected.clamp(0.0, MAX_OFFSET),
                overscroll_stretch: peak_ov,
                rubber_band_ref: rb_ref,
                snap_target,
                launch_velocity: v0,
                steps_to_settle: steps,
                velocity_bars: downsample_bars(&raw_samples),
                is_rubber_band_curve: false,
            }
        }
        SimAction::OverscrollPull => {
            scroll.set_raw(scroll_node, 0.0, 0.0);
            engine.on_gesture_start(&store, &bounds, scroll_node, ScrollTimestampMs::new(100));
            let ctx = container_ctx(&store, scroll_node, (0.0, 0.0));
            engine.on_scroll_delta(&ctx, 0.0, -OVERSCROLL_PULL_PT, smooth_moved, &mut delta_res);
            let pulled = engine.overscroll(scroll_node).1.abs();
            engine.on_gesture_end(
                &store,
                &mut scroll,
                ScrollTimestampMs::new(116),
                ScrollGestureEnd { cancelled: false, release_velocity: None },
                &mut out_visual,
                &mut out_clamped,
            );

            let mut steps = 0usize;
            if pulled > 1e-4 {
                raw_samples.push(pulled);
                for _ in 0..MAX_SIM_STEPS {
                    let active = engine.step(&store, &bounds, &mut scroll, STEP_DT_S, &mut out_visual, &mut out_clamped);
                    steps += 1;
                    raw_samples.push(engine.overscroll(scroll_node).1.abs());
                    if !active { break; }
                }
            }

            SimulationSnapshot {
                profile,
                snap,
                last_action: action,
                offset: scroll.get(scroll_node).1,
                projected_offset: 0.0,
                overscroll_stretch: pulled,
                rubber_band_ref: rb_ref,
                snap_target: None,
                launch_velocity: 0.0,
                steps_to_settle: steps,
                velocity_bars: downsample_bars(&raw_samples),
                is_rubber_band_curve: true,
            }
        }
        SimAction::WheelStep => {
            let dy = WHEEL_LINES * px_per_line;
            let ctx = container_ctx(&store, scroll_node, scroll.get(scroll_node));
            engine.on_scroll_delta(&ctx, 0.0, dy, ScrollInputKind::DiscreteLines, &mut delta_res);
            if delta_res.clamped_changed {
                scroll.set_raw(scroll_node, delta_res.next_offset.0, delta_res.next_offset.1);
            }
            let mut steps = 0usize;
            if engine.has_active() {
                for _ in 0..MAX_SIM_STEPS {
                    let prev_y = scroll.get(scroll_node).1;
                    let active = engine.step(&store, &bounds, &mut scroll, STEP_DT_S, &mut out_visual, &mut out_clamped);
                    steps += 1;
                    raw_samples.push((scroll.get(scroll_node).1 - prev_y).abs() / STEP_DT_S);
                    if !active { break; }
                }
            } else {
                raw_samples.push(dy / STEP_DT_S);
                raw_samples.resize(TRAJECTORY_BARS, 0.0);
            }

            SimulationSnapshot {
                profile,
                snap,
                last_action: action,
                offset: scroll.get(scroll_node).1,
                projected_offset: (clamped_start + dy).clamp(0.0, MAX_OFFSET),
                overscroll_stretch: 0.0,
                rubber_band_ref: rb_ref,
                snap_target: None,
                launch_velocity: dy / STEP_DT_S,
                steps_to_settle: steps,
                velocity_bars: downsample_bars(&raw_samples),
                is_rubber_band_curve: false,
            }
        }
        SimAction::Reset => SimulationSnapshot::idle(profile, snap),
    }
}

fn dispatch_snap<B: BoundaryPhysics, F: FlingPhysics, W: WheelPhysics>(
    base: ComposedScrollBehavior<B, F, FreeScroll, W>,
    profile: ProfilePreset,
    snap: SnapPreset,
    start_offset: f32,
    action: SimAction,
) -> SimulationSnapshot {
    match snap {
        SnapPreset::Free => execute_with_behavior(base, profile, snap, start_offset, action),
        SnapPreset::Page => execute_with_behavior(base.with_snap(PageSnap), profile, snap, start_offset, action),
        SnapPreset::FixedExtent => execute_with_behavior(base.with_snap(FixedExtentSnap::new(ROW_HEIGHT, 0.0)), profile, snap, start_offset, action),
        SnapPreset::Detent => execute_with_behavior(base.with_snap(DetentSnap::new(&DETENT_STOPS)), profile, snap, start_offset, action),
    }
}

/// Runs a real [`ComposedScrollBehavior`] + [`PooledScrollPhysics`] simulation for the chosen
/// `profile`, `snap` policy, `start_offset`, and `action`.
#[must_use]
pub fn simulate_physics(
    profile: ProfilePreset,
    snap: SnapPreset,
    start_offset: f32,
    action: SimAction,
) -> SimulationSnapshot {
    let p = profile.profile();
    match profile {
        ProfilePreset::Apple => dispatch_snap(
            ComposedScrollBehavior::new()
                .with_boundary(RubberBandBoundary::default())
                .with_fling(ExponentialDecayFling(p.decay_spec()))
                .with_wheel(SmoothWheel(p.smooth_wheel_spec()))
                .with_spring(SpringReturn::apple())
                .with_px_per_line(p.px_per_line()),
            profile, snap, start_offset, action,
        ),
        ProfilePreset::Android => dispatch_snap(
            ComposedScrollBehavior::new()
                .with_boundary(ClampBoundary)
                .with_fling(ExponentialDecayFling(p.decay_spec()))
                .with_wheel(SmoothWheel(p.smooth_wheel_spec()))
                .with_spring(SpringReturn::standard())
                .with_px_per_line(p.px_per_line()),
            profile, snap, start_offset, action,
        ),
        ProfilePreset::Windows => dispatch_snap(
            ComposedScrollBehavior::new()
                .with_boundary(ClampBoundary)
                .with_fling(ExponentialDecayFling(p.decay_spec()))
                .with_wheel(SmoothWheel(p.smooth_wheel_spec()))
                .with_spring(SpringReturn::standard())
                .with_px_per_line(p.px_per_line()),
            profile, snap, start_offset, action,
        ),
        ProfilePreset::Linux => dispatch_snap(
            ComposedScrollBehavior::new()
                .with_boundary(ClampBoundary)
                .with_fling(ExponentialDecayFling(p.decay_spec()))
                .with_wheel(InstantWheel)
                .with_spring(SpringReturn::standard())
                .with_px_per_line(p.px_per_line()),
            profile, snap, start_offset, action,
        ),
    }
}

/// Formats the active [`PlatformScrollPhysics`] preset telemetry line.
#[must_use]
pub fn format_profile_telemetry(profile: ProfilePreset) -> String {
    let engine = profile.platform_engine();
    let p = engine.profile();
    let wheel = if profile == ProfilePreset::Linux {
        "instant (0ms)".to_owned()
    } else {
        format!("smooth ({:.0}ms)", p.wheel_smooth_tau() * 1000.0)
    };
    format!(
        "Profile: {} · decel={:.3}/ms · ω={:.0} rad/s · {:.0} pt/line · wheel={} · boundary={}",
        profile.label(), p.deceleration_per_ms(), p.spring_omega(), p.px_per_line(), wheel, profile.boundary_label(),
    )
}

/// Returns the 0-based row index closest to `offset` inside the 12-row scroll card.
#[must_use]
pub fn active_row_index(offset: f32) -> usize {
    ((offset / ROW_HEIGHT).round().max(0.0) as usize).min(ROW_COUNT.saturating_sub(1))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn fling_distances_and_snap_targets_match_closed_form() {
        let apple = simulate_physics(ProfilePreset::Apple, SnapPreset::Free, 0.0, SimAction::FlingDown);
        let android = simulate_physics(ProfilePreset::Android, SnapPreset::Free, 0.0, SimAction::FlingDown);
        let windows = simulate_physics(ProfilePreset::Windows, SnapPreset::Free, 0.0, SimAction::FlingDown);
        assert!(apple.offset > android.offset + 150.0);
        assert!(android.offset > windows.offset + 80.0);
        assert!(apple.steps_to_settle > 10);

        let page = simulate_physics(ProfilePreset::Apple, SnapPreset::Page, 0.0, SimAction::FlingDown);
        assert_eq!(page.snap_target, Some(600.0));
        assert!((page.offset - 600.0).abs() < 0.5);

        let fixed = simulate_physics(ProfilePreset::Apple, SnapPreset::FixedExtent, 0.0, SimAction::FlingDown);
        assert_eq!(fixed.snap_target, Some(576.0));
        assert!((fixed.offset - 576.0).abs() < 0.5);

        let detent_apple = simulate_physics(ProfilePreset::Apple, SnapPreset::Detent, 0.0, SimAction::FlingDown);
        assert_eq!(detent_apple.snap_target, Some(420.0));
        assert!((detent_apple.offset - 420.0).abs() < 0.5);

        let detent_win = simulate_physics(ProfilePreset::Windows, SnapPreset::Detent, 0.0, SimAction::FlingDown);
        assert_eq!(detent_win.snap_target, Some(180.0));
        assert!((detent_win.offset - 180.0).abs() < 0.5);
    }

    #[test]
    fn overscroll_rubber_band_matches_forward_formula_and_clamp_stays_zero() {
        let expected = rubber_band_forward(OVERSCROLL_PULL_PT, VIEWPORT_HEIGHT);
        let apple = simulate_physics(ProfilePreset::Apple, SnapPreset::Free, 0.0, SimAction::OverscrollPull);
        assert!((apple.overscroll_stretch - expected).abs() < 0.05);
        assert!(apple.steps_to_settle > 5);

        for p in [ProfilePreset::Android, ProfilePreset::Windows, ProfilePreset::Linux] {
            let res = simulate_physics(p, SnapPreset::Free, 0.0, SimAction::OverscrollPull);
            assert_eq!(res.overscroll_stretch, 0.0);
            assert_eq!(res.steps_to_settle, 0);
        }
    }

    #[test]
    fn windows_smooth_wheel_vs_linux_instant_wheel_diverge() {
        let win = simulate_physics(ProfilePreset::Windows, SnapPreset::Free, 0.0, SimAction::WheelStep);
        let linux = simulate_physics(ProfilePreset::Linux, SnapPreset::Free, 0.0, SimAction::WheelStep);
        assert!((win.offset - 144.0).abs() < 0.5);
        assert!(win.steps_to_settle > 0);
        assert!((linux.offset - 120.0).abs() < 0.5);
        assert_eq!(linux.steps_to_settle, 0);
    }
}
