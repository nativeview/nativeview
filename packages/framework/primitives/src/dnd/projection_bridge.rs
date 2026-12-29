//! Shared FLIP settlement driver composing over `nativeview-motion`'s [`ProjectionEngine`]
//! (when feature `motion` is enabled, the default) with a slim `FlipFlight4D` fallback under
//! `--no-default-features` so `wasm32` slim-bundle invariants stay intact.
//!
//! Pre-warmed once at engine creation (including flight completion / `settled` notification slab)
//! so steady-state drops, retargets, ticks, completion, and mid-flight re-grabs allocate 0 bytes.

use nativeview_physics::{HeroRect, SpringSpec};

use super::geometry::DndRect;

#[inline]
fn pack_flight_sample(
    cur: HeroRect,
    progress: f32,
    velocity: [f32; 4],
) -> (DndRect, f32, [f32; 2]) {
    let [vx, vy, ..] = velocity;
    (
        DndRect::new(cur.x, cur.y, cur.width.max(1.0), cur.height.max(1.0)),
        progress.clamp(0.0, 1.0),
        [vx, vy],
    )
}

#[cfg(feature = "motion")]
mod imp {
    use nativeview_abi::{Key64, NodeId};
    use nativeview_engine::LayoutRect;
    use nativeview_motion::projection::{ProjectionLayout, ProjectionSource};
    use nativeview_motion::{
        LayoutAnimMode, LayoutProjection, MotionPreference, ProjectionEngine,
        ReducedMotionSharedMode, SharedElementConfig,
    };
    use nativeview_physics::{HeroRect, SpringSpec};
    use nativeview_tables::transform::Transform2D;

    use super::DndRect;

    const DST_NODE: NodeId = NodeId::new(1, 1);
    const SETTLEMENT_KEY: Key64 = Key64::of("nv.dnd.settlement");

    struct SingleNodeSource {
        live: NodeId,
        spec: LayoutProjection,
    }

    impl ProjectionSource for SingleNodeSource {
        fn is_live(&self, id: NodeId) -> bool {
            id == self.live
        }

        fn projection(&self, id: NodeId) -> Option<LayoutProjection> {
            (id == self.live).then_some(self.spec)
        }

        fn border_radius(&self, _id: NodeId) -> f32 {
            0.0
        }

        fn opacity(&self, _id: NodeId) -> f32 {
            1.0
        }

        fn transform(&self, _id: NodeId) -> Option<Transform2D> {
            None
        }
    }

    struct SingleRectLayout {
        node: NodeId,
        rect: LayoutRect,
    }

    impl ProjectionLayout for SingleRectLayout {
        fn rect(&self, id: NodeId) -> Option<LayoutRect> {
            (id == self.node).then_some(self.rect)
        }

        fn parent(&self, _id: NodeId) -> Option<NodeId> {
            None
        }

        fn transform(&self, _id: NodeId) -> Option<Transform2D> {
            None
        }
    }

    pub(crate) struct SettlementDriver {
        engine: ProjectionEngine,
    }

    impl SettlementDriver {
        pub(crate) fn new() -> Self {
            let mut driver = Self {
                engine: ProjectionEngine::new(),
            };
            // Pre-warm ProjectionEngine slabs including `settled` notification capacity so the
            // very first real completed settlement flight allocates zero heap bytes.
            driver.start(
                DndRect::new(0.0, 0.0, 100.0, 40.0),
                DndRect::new(200.0, 100.0, 100.0, 40.0),
                SpringSpec::from_raw(520.0, 38.0, 1.0),
                (100.0, 0.0),
                true,
                false,
            );
            let _ = driver.step(0.016);
            let _ = driver.engine.snap_all();
            driver.drain();
            driver.clear();
            driver
        }

        pub(crate) fn set_reduced_motion(&mut self, reduced: bool) {
            self.engine.set_preference(if reduced {
                MotionPreference::Reduce
            } else {
                MotionPreference::Full
            });
            self.drain();
        }

        pub(crate) fn start(
            &mut self,
            from: DndRect,
            to: DndRect,
            spring: SpringSpec,
            vel: (f32, f32),
            apply_vel: bool,
            reduced_motion: bool,
        ) {
            self.engine.reset();
            self.engine.set_preference(if reduced_motion {
                MotionPreference::Reduce
            } else {
                MotionPreference::Full
            });

            let spec = LayoutProjection {
                mode: LayoutAnimMode::Bounds,
                layout_id: SETTLEMENT_KEY,
                shared: SharedElementConfig::new()
                    .reduced_motion(ReducedMotionSharedMode::CrossFade),
                spring: Some(spring),
            };
            let dst_only = SingleNodeSource {
                live: DST_NODE,
                spec,
            };
            self.engine.on_commit(&dst_only, &[DST_NODE], &[], &[], &[]);
            self.engine.on_layout(
                &SingleRectLayout {
                    node: DST_NODE,
                    rect: LayoutRect::from(to),
                },
                false,
            );

            let (vx, vy) = if apply_vel && !reduced_motion {
                vel
            } else {
                (0.0, 0.0)
            };
            let _ = self.engine.launch_shared_with_velocity(
                SETTLEMENT_KEY,
                HeroRect::new(from.x, from.y, from.width, from.height, 0.0),
                HeroRect::new(to.x, to.y, to.width, to.height, 0.0),
                vx,
                vy,
            );
            self.drain();
        }

        pub(crate) fn retarget(&mut self, to: DndRect) {
            self.engine.on_layout(
                &SingleRectLayout {
                    node: DST_NODE,
                    rect: LayoutRect::from(to),
                },
                false,
            );
            self.drain();
        }

        pub(crate) fn is_flying(&self) -> bool {
            self.engine.is_flying(DST_NODE)
        }

        pub(crate) fn step(&mut self, dt_s: f32) -> (Option<DndRect>, bool) {
            let _ = self.engine.tick(dt_s);
            self.drain();
            if let Some(flight) = self.engine.flight_of(DST_NODE) {
                let cur = flight.sample().current_rect;
                (
                    Some(DndRect::new(
                        cur.x,
                        cur.y,
                        cur.width.max(1.0),
                        cur.height.max(1.0),
                    )),
                    false,
                )
            } else {
                let landed = self
                    .engine
                    .layout_of(DST_NODE)
                    .map(|r| DndRect::new(r.x, r.y, r.width.max(1.0), r.height.max(1.0)));
                (landed, true)
            }
        }

        pub(crate) fn sample(&self) -> Option<(DndRect, f32, [f32; 2])> {
            let flight = self.engine.flight_of(DST_NODE)?;
            let tf = flight.sample();
            Some(super::pack_flight_sample(
                tf.current_rect,
                tf.progress,
                flight.velocity(),
            ))
        }

        pub(crate) fn clear(&mut self) {
            self.engine.reset();
        }

        fn drain(&mut self) {
            self.engine.drain_settled(|_| {});
            let _ = self.engine.drain_changed(|_| {});
        }
    }
}

#[cfg(not(feature = "motion"))]
mod imp {
    use nativeview_physics::{FlipFlight4D, HeroRect, SpringSpec};

    use super::DndRect;

    pub(crate) struct SettlementDriver {
        flight: Option<FlipFlight4D>,
    }

    impl SettlementDriver {
        pub(crate) fn new() -> Self {
            Self { flight: None }
        }

        pub(crate) fn set_reduced_motion(&mut self, reduced: bool) {
            if reduced {
                self.flight = None;
            }
        }

        pub(crate) fn start(
            &mut self,
            from: DndRect,
            to: DndRect,
            spring: SpringSpec,
            vel: (f32, f32),
            apply_vel: bool,
            reduced_motion: bool,
        ) {
            let mut flight = FlipFlight4D::new(
                HeroRect::new(from.x, from.y, from.width, from.height, 0.0),
                HeroRect::new(to.x, to.y, to.width, to.height, 0.0),
                spring,
            )
            .with_reduced_motion(reduced_motion);
            if !reduced_motion && apply_vel {
                let _ = flight.scrub(0.0, (0.0, 0.0));
                flight.release(vel.0, vel.1, true);
            }
            self.flight = Some(flight);
        }

        pub(crate) fn retarget(&mut self, to: DndRect) {
            if let Some(flight) = self.flight.as_mut() {
                flight.retarget_to(HeroRect::new(to.x, to.y, to.width, to.height, 0.0));
            }
        }

        pub(crate) fn is_flying(&self) -> bool {
            self.flight.is_some()
        }

        pub(crate) fn step(&mut self, dt_s: f32) -> (Option<DndRect>, bool) {
            let Some(flight) = self.flight.as_mut() else {
                return (None, true);
            };
            let cur = flight.step(dt_s).current_rect;
            let rect = DndRect::new(cur.x, cur.y, cur.width.max(1.0), cur.height.max(1.0));
            let settled = flight.is_settled();
            if settled {
                self.flight = None;
            }
            (Some(rect), settled)
        }

        pub(crate) fn sample(&self) -> Option<(DndRect, f32, [f32; 2])> {
            let flight = self.flight.as_ref()?;
            let tf = flight.sample();
            Some(super::pack_flight_sample(
                tf.current_rect,
                tf.progress,
                flight.velocity(),
            ))
        }

        pub(crate) fn clear(&mut self) {
            self.flight = None;
        }
    }
}

pub(super) struct SettlementDriver(imp::SettlementDriver);

impl SettlementDriver {
    pub(super) fn new() -> Self {
        Self(imp::SettlementDriver::new())
    }

    pub(super) fn set_reduced_motion(&mut self, reduced: bool) {
        self.0.set_reduced_motion(reduced);
    }

    pub(super) fn start(
        &mut self,
        from: DndRect,
        to: DndRect,
        spring: SpringSpec,
        vel: (f32, f32),
        apply_vel: bool,
        reduced_motion: bool,
    ) {
        self.0
            .start(from, to, spring, vel, apply_vel, reduced_motion);
    }

    pub(super) fn retarget(&mut self, to: DndRect) {
        self.0.retarget(to);
    }

    pub(super) fn is_flying(&self) -> bool {
        self.0.is_flying()
    }

    pub(super) fn step(&mut self, dt_s: f32) -> (Option<DndRect>, bool) {
        self.0.step(dt_s)
    }

    pub(super) fn sample(&self) -> Option<(DndRect, f32, [f32; 2])> {
        self.0.sample()
    }

    pub(super) fn clear(&mut self) {
        self.0.clear();
    }
}
