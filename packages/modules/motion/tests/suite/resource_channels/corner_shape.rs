//! Corner-shape transitions on native hosts: [`DeclarativeMotionTickHook`] inside
//! [`SurfaceRuntime`] publishes the in-flight shape as a runtime-owned `nv.res.box_shape`
//! resource behind the node's published `Visual::border_shape`, readable through
//! `resource_payload` like an authored shape.

use crate::common::{make_runtime, read_table_row, submit_delta};
use nativeview_abi::NvSceneView;
use nativeview_motion::{
    DeclarativeMotionTickHook, EasingCurve, Motion, SpringSpec, TransitionProperty,
    TransitionSpec, Transitions,
};
use nativeview_store::wire::WireEncoder;
use nativeview_store::{ChangeSet, FlatResource, Length, NodeId, NodeStore, NvTable, ResourceId, ValidatedWords};
use nativeview_engine::shape::superellipse_half_corner;
use nativeview_tables::shape::{BoxShape, BoxShapeRes, CornerKind, CornerSpec, RectShape};
use nativeview_tables::tables::{CornerCurve, Layout, Visual, VisualMut};
use nativeview_test_support::count_allocs;
use nv_runtime::{SurfaceRuntime, TickDemand, TickPriority};

struct Harness {
    rt: SurfaceRuntime,
    src: NodeStore,
    changes: ChangeSet,
    enc: WireEncoder,
    buf: Vec<u8>,
    node: NodeId,
}

impl Harness {
    fn new(spec: TransitionSpec, init: impl FnOnce(VisualMut<'_>)) -> Self {
        let mut rt = make_runtime();
        let hook = DeclarativeMotionTickHook::new();
        let handle = hook.handle();
        let (_id, waker) = rt.add_tick_hook_with_priority(TickPriority::MOTION, Box::new(hook)).expect("hook");
        handle.bind_waker(waker);
        let mut src = NodeStore::new();
        let mut changes = ChangeSet::default();
        let node = {
            let mut tx = src.tx();
            let n = tx.create();
            tx.set_children(NodeId::ROOT, &[n]);
            tx.edit::<Layout>(n).width(Length::points(160.0)).height(Length::points(80.0));
            init(tx.edit::<Visual>(n));
            tx.edit::<Motion>(n).transitions(Some(&Transitions::new([spec])));
            tx.commit_into(&mut changes);
            n
        };
        let mut h = Self { rt, src, changes, enc: WireEncoder::default(), buf: Vec::new(), node };
        h.submit();
        let _ = h.rt.tick_ex(1.0 / 60.0, 0).expect("seed");
        h
    }

    fn submit(&mut self) {
        submit_delta(&self.src, &self.changes, &mut self.enc, &mut self.buf, &mut self.rt);
    }

    fn edit(&mut self, f: impl FnOnce(VisualMut<'_>)) {
        let mut tx = self.src.tx();
        f(tx.edit::<Visual>(self.node));
        tx.commit_into(&mut self.changes);
        self.submit();
    }

    /// The published `border_shape` id and the shape behind it.
    fn published(&self) -> (ResourceId, Option<BoxShape>, Vec<u32>) {
        let guard = self.rt.acquire_scene().expect("acquire");
        let v: &NvSceneView = guard.view();
        let row = read_table_row::<Visual>(v, self.node).expect("visual row");
        let id = ResourceId(row[Visual::BORDER_SHAPE.word() as usize]);
        let shape = guard.resource_payload(id).and_then(|(kind, bytes)| {
            assert_eq!(kind, BoxShapeRes::KIND);
            ValidatedWords::<BoxShapeRes>::with_le_bytes(bytes, 64, |vw| BoxShapeRes::view(vw).to_owned())
        });
        let dirty = if v.dirty_resource_count == 0 || v.dirty_resources.is_null() {
            Vec::new()
        } else {
            // SAFETY: `v` belongs to the live guard; `dirty_resources` holds `dirty_resource_count` ids.
            unsafe { core::slice::from_raw_parts(v.dirty_resources, v.dirty_resource_count as usize) }.to_vec()
        };
        (id, shape, dirty)
    }
}

fn rect(kind: CornerKind, r: f32) -> BoxShape {
    BoxShape::Rect { corners: [CornerSpec::new(r, kind); 4] }
}

#[test]
fn border_shape_transition_publishes_interpolated_corners_and_settles_to_the_authored_shape() {
    let spec = TransitionSpec::new(TransitionProperty::CornerShape, 200).easing(EasingCurve::Linear);
    let mut h = Harness::new(spec, |v| {
        v.border_shape(Some(&BoxShapeRes(rect(CornerKind::Round, 8.0))));
    });
    let (authored_a, shape_a, _) = h.published();
    assert_eq!(shape_a, Some(rect(CornerKind::Round, 8.0)));
    assert_ne!(authored_a.generation(), ResourceId::PUBLISHED_GENERATION);

    h.edit(|v| {
        v.border_shape(Some(&BoxShapeRes(rect(CornerKind::Bevel, 24.0))));
    });
    // The commit frame still shows the start shape (published override at t = 0).
    let (id0, shape0, _) = h.published();
    assert_eq!(id0.generation(), ResourceId::PUBLISHED_GENERATION, "an override resource, not the store's");
    assert_eq!(shape0, Some(rect(CornerKind::Round, 8.0)));

    // Halfway: radius 16, the CSS half-corner midpoint between round and bevel.
    let o = h.rt.tick_ex(0.1, 100).expect("mid");
    assert!(o.changed && o.demand == TickDemand::NextFrame);
    let (id1, shape1, dirty1) = h.published();
    assert_ne!(id1, id0, "alternating ids mark the row dirty every frame");
    assert!(dirty1.contains(&id1.0), "the rewritten resource is published as dirty");
    let BoxShape::Rect { corners } = shape1.expect("mid shape") else { panic!("rect") };
    assert_eq!(corners[0].radius.px, 16.0);
    let CornerKind::Superellipse(k) = corners[0].kind else { panic!("superellipse midpoint, got {:?}", corners[0].kind) };
    let mid = 0.5 * (superellipse_half_corner(1.0) + superellipse_half_corner(0.0));
    assert!((superellipse_half_corner(k) - mid).abs() < 1e-4);

    // Settled: the authored shape again, no override resource left.
    for step in 0..40 {
        if h.rt.tick_ex(1.0 / 60.0, 116 + step * 16).expect("settle").demand == TickDemand::Idle {
            break;
        }
    }
    let (id_end, shape_end, _) = h.published();
    assert_ne!(id_end.generation(), ResourceId::PUBLISHED_GENERATION);
    assert_eq!(shape_end, Some(rect(CornerKind::Bevel, 24.0)));
    let guard = h.rt.acquire_scene().expect("acquire");
    assert!(guard.resource_payload(id1).is_none(), "freed override slots read as stale");
}

#[test]
fn corner_curve_change_animates_the_g2_smoothing_and_returns_to_scalar_corners() {
    let spec = TransitionSpec::new(TransitionProperty::CornerShape, 200).easing(EasingCurve::Linear);
    let mut h = Harness::new(spec, |v| {
        v.border_radius(20.0).corner_curve(CornerCurve::Circular);
    });
    assert_eq!(h.published().0, ResourceId::NONE, "scalar corners publish no shape");
    h.edit(|v| {
        v.corner_curve(CornerCurve::Continuous);
    });
    let _ = h.rt.tick_ex(0.05, 50).expect("quarter");
    let (id, shape, _) = h.published();
    assert_eq!(id.generation(), ResourceId::PUBLISHED_GENERATION);
    let BoxShape::Rect { corners } = shape.expect("shape") else { panic!("rect") };
    assert_eq!(corners[0], CornerSpec { radius: 20.0.into(), kind: CornerKind::Smooth(0.25) });
    for step in 0..40 {
        if h.rt.tick_ex(1.0 / 60.0, 66 + step * 16).expect("settle").demand == TickDemand::Idle {
            break;
        }
    }
    assert_eq!(h.published().0, ResourceId::NONE, "settled back on the scalar continuous radius");
}

#[test]
fn radius_change_on_a_shaped_node_animates_through_the_shape_with_a_radius_spec() {
    // Only a `border-radius` spec: shaped corners still animate their radius (the shape owns it).
    let spec = TransitionSpec::new(TransitionProperty::BorderRadius, 200).easing(EasingCurve::Linear);
    let mut h = Harness::new(spec, |v| {
        v.border_radius(8.0).border_shape(Some(&BoxShapeRes(rect(CornerKind::Scoop, 8.0))));
    });
    h.edit(|v| {
        v.border_radius(28.0).border_shape(Some(&BoxShapeRes(rect(CornerKind::Scoop, 28.0))));
    });
    let _ = h.rt.tick_ex(0.1, 100).expect("mid");
    let (_, shape, _) = h.published();
    assert_eq!(shape, Some(rect(CornerKind::Scoop, 18.0)));
}

#[test]
fn spring_overshoot_and_non_rect_shapes() {
    // An underdamped spring overshoots radii (never below zero) and holds the target kind.
    let spec = TransitionSpec::spring(TransitionProperty::CornerShape, SpringSpec::new(400.0, 8.0, 1.0));
    let mut h = Harness::new(spec, |v| {
        v.border_shape(Some(&BoxShapeRes(rect(CornerKind::Round, 4.0))));
    });
    h.edit(|v| {
        v.border_shape(Some(&BoxShapeRes(rect(CornerKind::Notch, 30.0))));
    });
    let mut max_r = 0.0f32;
    for step in 0..600 {
        let o = h.rt.tick_ex(1.0 / 60.0, 16 + step * 16).expect("spring");
        if let (_, Some(BoxShape::Rect { corners }), _) = h.published() {
            max_r = max_r.max(corners[0].radius.px);
            assert!(corners[0].radius.px >= 0.0);
        }
        if o.demand == TickDemand::Idle {
            break;
        }
    }
    assert!(max_r > 30.0, "the spring overshoots the target radius ({max_r})");
    assert_eq!(h.published().1, Some(rect(CornerKind::Notch, 30.0)));

    // A polygon is not rect-like: the shape switches without an override.
    h.edit(|v| {
        v.border_shape(Some(&BoxShapeRes(BoxShape::polygon([
            (nativeview_tables::shape::pct(50.0), nativeview_tables::shape::pct(0.0)),
            (nativeview_tables::shape::pct(100.0), nativeview_tables::shape::pct(100.0)),
            (nativeview_tables::shape::pct(0.0), nativeview_tables::shape::pct(100.0)),
        ]))));
    });
    let o = h.rt.tick_ex(1.0 / 60.0, 20_000).expect("switch");
    assert_eq!(o.demand, TickDemand::Idle);
    assert_ne!(h.published().0.generation(), ResourceId::PUBLISHED_GENERATION);
}

#[test]
fn steady_corner_shape_frames_allocate_nothing() {
    let spec = TransitionSpec::new(TransitionProperty::CornerShape, 2000).easing(EasingCurve::Linear);
    let mut h = Harness::new(spec, |v| {
        v.border_shape(Some(&BoxShapeRes(rect(CornerKind::Squircle, 6.0))));
    });
    h.edit(|v| {
        v.border_shape(Some(&BoxShapeRes(rect(CornerKind::Scoop, 30.0))));
    });
    let _ = h.rt.tick_ex(1.0 / 120.0, 8).expect("warm 1");
    let _ = h.rt.tick_ex(1.0 / 120.0, 16).expect("warm 2");
    let node = h.node;
    let (published, allocs) = count_allocs(|| {
        let mut n = 0;
        for step in 0u64..30 {
            if h.rt.tick_ex(1.0 / 120.0, 24 + step * 8).expect("tick").changed {
                n += 1;
            }
            let guard = h.rt.acquire_scene().expect("acquire");
            let row = read_table_row::<Visual>(guard.view(), node).expect("row");
            let id = ResourceId(row[Visual::BORDER_SHAPE.word() as usize]);
            std::hint::black_box(guard.resource_payload(id));
        }
        n
    });
    assert_eq!(published, 30);
    assert_eq!(allocs, 0, "steady corner-shape frames (step, encode, publish, payload) must not allocate");
}

#[test]
fn shape_words_round_trip_as_a_resource_override() {
    use nativeview_store::FlatResource;
    let shape = RectShape {
        insets: Some([4.0.into(), 0.0.into(), 4.0.into(), 0.0.into()]),
        corners: [CornerSpec::smooth(10.0, 0.3), CornerSpec::scoop(4.0), CornerSpec::notch(6.0), CornerSpec::round(0.0)],
    };
    let mut out = nativeview_engine::ScenePublishOverrides::default();
    out.push_resource::<nativeview_tables::shape::BoxShapeRes>(NodeId::ROOT, nativeview_engine::OVERRIDE_RES_BORDER_SHAPE, |w| {
        w.extend_from_slice(shape.to_words().as_slice());
    });
    let rec = out.resources[0];
    assert_eq!(rec.kind, nativeview_tables::shape::BoxShapeRes::KIND.0);
    let words = out.resource_payload(&rec);
    assert!(nativeview_tables::shape::BoxShapeRes::validate(words));
    assert_eq!(RectShape::from_words(words), Some(shape));
    // A C hook cannot claim the runtime-owned resources bit.
    let mut ov = nativeview_engine::NodePublishOverride::new(NodeId::ROOT);
    ov.mask = nativeview_engine::OVERRIDE_RESOURCES;
    assert!(nativeview_engine::NodePublishOverride::from_abi(&ov.to_abi()).is_none());
    let _ = Visual::slot();
}

/// The native-app path: the hook runs over the C ABI (`AppTickHook`), reads the authored shapes
/// through `resource_payload` during `on_commit`, and emits the shape as override words that the
/// runtime publishes as its own resource.
#[test]
fn c_abi_hook_publishes_corner_shapes_through_resource_payload() {
    use crate::c_abi_declarative_runtime::CAbiRuntime;
    let rt = CAbiRuntime::new();
    rt.install_motion();
    let mut src = NodeStore::new();
    let mut changes = ChangeSet::default();
    let (mut enc, mut buf) = (WireEncoder::default(), Vec::new());
    let node = {
        let mut tx = src.tx();
        let n = tx.create();
        tx.set_children(NodeId::ROOT, &[n]);
        tx.edit::<Layout>(n).width(Length::points(100.0)).height(Length::points(100.0));
        tx.edit::<Visual>(n).border_shape(Some(&BoxShapeRes(rect(CornerKind::Scoop, 10.0))));
        tx.edit::<Motion>(n).transitions(Some(&Transitions::new([
            TransitionSpec::new(TransitionProperty::CornerShape, 100).easing(EasingCurve::Linear),
        ])));
        tx.commit_into(&mut changes);
        n
    };
    rt.submit_delta(&src, &changes, &mut enc, &mut buf);
    let _ = rt.tick_ex(1.0 / 60.0, 0);
    {
        let mut tx = src.tx();
        tx.edit::<Visual>(node).border_shape(Some(&BoxShapeRes(rect(CornerKind::Round, 30.0))));
        tx.commit_into(&mut changes);
    }
    rt.submit_delta(&src, &changes, &mut enc, &mut buf);
    let _ = rt.tick_ex(0.05, 50);
    let id = rt.with_scene(|v| {
        let row = read_table_row::<Visual>(v, node).expect("row");
        ResourceId(row[Visual::BORDER_SHAPE.word() as usize])
    });
    assert_eq!(id.generation(), ResourceId::PUBLISHED_GENERATION);
    let shape = rt.with_scene(|_| rt.resource_shape(id)).expect("override payload");
    let BoxShape::Rect { corners } = shape else { panic!("rect") };
    assert_eq!(corners[0].radius.px, 20.0);
    assert_eq!(corners[0].kind, CornerKind::Bevel, "scoop and round meet at bevel in half-corner space");
}
