//! Core gesture arena scroll drags (`LaidOutScene::resolve_pointer`, Rank 5 P5b) driving
//! [`PlatformScrollPhysics`]: a fast touch flick flings with the arena's release velocity, a slow
//! release or a pause stays put, a flick below the host's minimum fling velocity does not fling,
//! and a cancel never flings.

use nativeview_abi::runtime::NvGestureSettings;
use nativeview_abi::{EventBatchBuf, EventFlags, InteractionEvent, SurfaceId, TimestampUs, NV_POINTER_TYPE_TOUCH};
use nativeview_engine::Viewport;
use nativeview_layout::{LaidOutScene, PointerOutcomeFlags, TaffyStoreLayout};
use nativeview_scroll_physics::{PlatformScrollPhysics, ScrollPhysicsProfile};
use nativeview_store::{ChangeSet, Length, NodeId, NodeStore};
use nativeview_tables::tables::{FlexDirection, Layout, Scroll, ScrollAxes, register_core_tables};

use InteractionEvent::{PointerCancel as Cancel, PointerDown as Down, PointerMove as Move, PointerUp as Up};

struct Fx {
    store: NodeStore,
    scene: LaidOutScene<TaffyStoreLayout>,
    list: NodeId,
    raw: EventBatchBuf,
    out: EventBatchBuf,
}

impl Fx {
    fn new(profile: ScrollPhysicsProfile) -> Self {
        register_core_tables();
        let mut store = NodeStore::new();
        let mut changes = ChangeSet::default();
        let mut tx = store.tx();
        let list = tx.create();
        let content = tx.create();
        tx.edit::<Layout>(NodeId::ROOT).width(Length::points(300.0)).height(Length::points(600.0));
        tx.edit::<Layout>(list)
            .width(Length::points(300.0))
            .height(Length::points(600.0))
            .flex_direction(FlexDirection::Column);
        tx.edit::<Scroll>(list).axes(ScrollAxes::Vertical);
        tx.edit::<Layout>(content).width(Length::points(300.0)).height(Length::points(6_000.0)).flex_shrink(0.0);
        tx.set_children(list, &[content]);
        tx.set_children(NodeId::ROOT, &[list]);
        tx.commit_into(&mut changes);
        let mut scene = LaidOutScene::new(TaffyStoreLayout::new());
        scene.set_viewport(Viewport { width: 300.0, height: 600.0, scale_factor: 1.0 });
        // Synthetic trackpad momentum stays at the profile default (off on Apple): a core touch
        // drag flings regardless.
        scene.set_scroll_physics(Box::new(PlatformScrollPhysics::new(profile)));
        scene.commit_frame(&store, &changes);
        Self { store, scene, list, raw: EventBatchBuf::new(), out: EventBatchBuf::new() }
    }

    fn touch(&mut self, kind: InteractionEvent, ms: u64, y: f32) -> PointerOutcomeFlags {
        self.raw.clear();
        self.out.clear();
        self.raw.push_pointer_raw(nativeview_abi::RawPointerInput { surface: SurfaceId::new(1, 0), timestamp: TimestampUs(ms * 1_000), event: kind, x: 150.0, y, pointer_id: 1, buttons: 0, pointer_type: NV_POINTER_TYPE_TOUCH, flags: EventFlags::EMPTY });
        let ev = self.raw.as_validated().get(0).expect("sample");
        self.scene.resolve_pointer(&self.store, &ev, &mut self.out).expect("raw").outcome
    }

    /// Drags up from y = 500 in `steps` 16 ms steps of `dy` px, then releases `pause` ms later.
    fn drag(&mut self, steps: u64, dy: f32, pause: u64, kind: InteractionEvent) -> f32 {
        self.touch(Down, 0, 500.0);
        let mut y = 500.0;
        for i in 1..=steps {
            y -= dy;
            assert!(self.touch(Move, 16 * i, y).contains(PointerOutcomeFlags::CONSUMED) || i == 1 && dy < 8.0);
        }
        self.touch(kind, 16 * steps + pause, y);
        self.scene.scroll_offset(self.list).1
    }

    fn settle(&mut self) -> f32 {
        for _ in 0..600 {
            if !self.scene.step_scroll_physics(&self.store, 1.0 / 60.0).0 {
                break;
            }
        }
        self.scene.scroll_offset(self.list).1
    }
}

#[test]
fn a_fast_flick_flings_with_the_release_velocity() {
    for profile in [ScrollPhysicsProfile::Apple, ScrollPhysicsProfile::Android] {
        let mut f = Fx::new(profile);
        let released = f.drag(6, 40.0, 0, Up);
        assert!(f.scene.has_active_scroll_physics(), "{profile:?}: momentum after a 2500 px/s flick");
        let settled = f.settle();
        assert!(settled > released + 200.0, "{profile:?}: {released} -> {settled}");
    }
}

#[test]
fn a_pause_before_release_or_a_cancel_never_flings() {
    for (pause, kind) in [(300, Up), (0, Cancel)] {
        let mut f = Fx::new(ScrollPhysicsProfile::Apple);
        let released = f.drag(6, 40.0, pause, kind);
        assert_eq!(f.settle(), released, "pause {pause} / {kind:?}");
    }
}

#[test]
fn the_host_minimum_fling_velocity_gates_the_fling() {
    let mut f = Fx::new(ScrollPhysicsProfile::Apple);
    f.scene.set_gesture_settings(NvGestureSettings { min_fling_dp_s: 5_000.0, ..NvGestureSettings::default() });
    let released = f.drag(6, 40.0, 0, Up);
    assert_eq!(f.settle(), released, "2500 px/s is below a 5000 px/s minimum fling");
}
