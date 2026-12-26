//! Filter transitions on native hosts: [`DeclarativeMotionTickHook`] inside [`SurfaceRuntime`]
//! publishes the in-flight `filter` / `backdrop-filter` lists as runtime-owned
//! `nv.res.filter_list` resources behind the node's published `Visual` words (typed functions and
//! lowered stages), and settles back to the authored resources.

use crate::common::{attach_declarative_motion, make_runtime, read_table_row, submit_delta, CAbiRuntime};
use nativeview_abi::NvSceneView;
use nativeview_motion::{
    EasingCurve, Motion, SpringSpec, TransitionProperty, TransitionSpec, Transitions,
};
use nativeview_store::wire::WireEncoder;
use nativeview_store::{ChangeSet, FlatResource, Length, NodeId, NodeStore, ResourceId};
use nativeview_tables::filter::{Filter, FilterList, FilterListRes, FilterListView, FilterStage};
use nativeview_tables::tables::{Layout, Visual, VisualMut};
use nativeview_test_support::count_allocs;
use nv_runtime::{SurfaceRuntime, TickDemand};

struct Harness {
    rt: SurfaceRuntime,
    src: NodeStore,
    changes: ChangeSet,
    enc: WireEncoder,
    buf: Vec<u8>,
    node: NodeId,
}

fn res(l: &[Filter]) -> Option<FilterListRes> {
    (!l.is_empty()).then(|| FilterListRes(FilterList::from_slice(l)))
}

impl Harness {
    fn new(specs: &[TransitionSpec], init: impl FnOnce(VisualMut<'_>)) -> Self {
        let mut rt = make_runtime();
        let _ = attach_declarative_motion(&mut rt);
        let mut src = NodeStore::new();
        let mut changes = ChangeSet::default();
        let node = {
            let mut tx = src.tx();
            let n = tx.create();
            tx.set_children(NodeId::ROOT, &[n]);
            tx.edit::<Layout>(n).width(Length::points(100.0)).height(Length::points(100.0));
            init(tx.edit::<Visual>(n));
            tx.edit::<Motion>(n).transitions(Some(&Transitions::new(specs.to_vec())));
            tx.commit_into(&mut changes);
            n
        };
        let mut h = Self { rt, src, changes, enc: WireEncoder::default(), buf: Vec::new(), node };
        submit_delta(&h.src, &h.changes, &mut h.enc, &mut h.buf, &mut h.rt);
        let _ = h.rt.tick_ex(1.0 / 60.0, 0).expect("seed");
        h
    }

    fn edit(&mut self, f: impl FnOnce(VisualMut<'_>)) {
        let mut tx = self.src.tx();
        f(tx.edit::<Visual>(self.node));
        tx.commit_into(&mut self.changes);
        submit_delta(&self.src, &self.changes, &mut self.enc, &mut self.buf, &mut self.rt);
    }

    /// The published list resource id of `word` and the list behind it (functions and stages).
    fn published(&self, word: u8) -> (ResourceId, Option<(FilterList, Vec<FilterStage>)>) {
        let guard = self.rt.acquire_scene().expect("acquire");
        let v: &NvSceneView = guard.view();
        let row = read_table_row::<Visual>(v, self.node).expect("visual row");
        let id = ResourceId(row[usize::from(word)]);
        let list = guard.resource_payload(id).map(|(kind, bytes)| {
            assert_eq!(kind, FilterListRes::KIND);
            let words: Vec<u32> = bytes.as_chunks::<4>().0.iter().map(|&c| u32::from_le_bytes(c)).collect();
            let view = FilterListView::new(&words).expect("valid published payload");
            (view.functions(), view.stages().as_slice().to_vec())
        });
        (id, list)
    }

    fn settle(&mut self, from_ms: u64) {
        let settled = (0..120).any(|step| {
            self.rt.tick_ex(1.0 / 60.0, from_ms + step * 16).expect("settle").demand == TickDemand::Idle
        });
        assert!(settled, "did not settle");
    }
}

const FILTER: u8 = Visual::FILTER.word();
const BACKDROP: u8 = Visual::BACKDROP_FILTER.word();

#[test]
fn filter_transition_publishes_interpolated_lists_and_settles_to_the_authored_resource() {
    let spec = TransitionSpec::new(TransitionProperty::Filter, 200).easing(EasingCurve::Linear);
    let mut h = Harness::new(&[spec], |v| {
        v.filter(res(&[Filter::Blur(0.0), Filter::Saturate(1.0)]).as_ref());
    });
    let (authored, _) = h.published(FILTER);
    assert_ne!(authored.generation(), ResourceId::PUBLISHED_GENERATION);

    h.edit(|v| {
        v.filter(res(&[Filter::Blur(10.0), Filter::Saturate(3.0)]).as_ref());
    });
    let (id0, l0) = h.published(FILTER);
    assert_eq!(id0.generation(), ResourceId::PUBLISHED_GENERATION, "an override resource, not the store's");
    assert_eq!(l0.unwrap().0.as_slice(), &[Filter::Blur(0.0), Filter::Saturate(1.0)], "the commit frame shows the start list");

    let o = h.rt.tick_ex(0.1, 100).expect("mid");
    assert!(o.changed && o.demand == TickDemand::NextFrame);
    let (id1, l1) = h.published(FILTER);
    assert_ne!(id1, id0, "alternating ids mark the row dirty every frame");
    let (list, stages) = l1.expect("mid list");
    assert_eq!(list.as_slice(), &[Filter::Blur(5.0), Filter::Saturate(2.0)]);
    assert_eq!(stages.len(), 2, "hosts read the lowered stages");
    assert!(matches!(stages[0], FilterStage::Blur { sigma } if sigma == 5.0));

    h.settle(116);
    let (end, l_end) = h.published(FILTER);
    assert_ne!(end.generation(), ResourceId::PUBLISHED_GENERATION);
    assert_eq!(l_end.unwrap().0.as_slice(), &[Filter::Blur(10.0), Filter::Saturate(3.0)]);
    let guard = h.rt.acquire_scene().expect("acquire");
    assert!(guard.resource_payload(id1).is_none(), "freed override slots read as stale");
}

#[test]
fn none_pads_with_initial_values_and_backdrop_animates_independently() {
    let specs = [
        TransitionSpec::new(TransitionProperty::Filter, 200).easing(EasingCurve::Linear),
        TransitionSpec::new(TransitionProperty::BackdropFilter, 400).easing(EasingCurve::Linear),
    ];
    let mut h = Harness::new(&specs, |_| {});
    h.edit(|v| {
        v.filter(res(&[Filter::Grayscale(1.0)]).as_ref()).backdrop_filter(res(&[Filter::Blur(20.0)]).as_ref());
    });
    let _ = h.rt.tick_ex(0.1, 100).expect("mid");
    let (_, f) = h.published(FILTER);
    assert_eq!(f.unwrap().0.as_slice(), &[Filter::Grayscale(0.5)], "none animates from grayscale(0)");
    let (_, b) = h.published(BACKDROP);
    assert_eq!(b.unwrap().0.as_slice(), &[Filter::Blur(5.0)], "a quarter of the 400ms backdrop transition");
}

#[test]
fn mismatched_lists_switch_at_once() {
    let spec = TransitionSpec::new(TransitionProperty::Filter, 200).easing(EasingCurve::Linear);
    let mut h = Harness::new(&[spec], |v| {
        v.filter(res(&[Filter::Sepia(1.0)]).as_ref());
    });
    h.edit(|v| {
        v.filter(res(&[Filter::Invert(1.0)]).as_ref());
    });
    let (id, l) = h.published(FILTER);
    assert_ne!(id.generation(), ResourceId::PUBLISHED_GENERATION, "no transition: the authored list");
    assert_eq!(l.unwrap().0.as_slice(), &[Filter::Invert(1.0)]);
}

#[test]
fn springs_overshoot_and_retarget_from_the_presented_list() {
    let spec = TransitionSpec::spring(TransitionProperty::Filter, SpringSpec::new(300.0, 6.0, 1.0));
    let mut h = Harness::new(&[spec], |v| {
        v.filter(res(&[Filter::Blur(0.0)]).as_ref());
    });
    h.edit(|v| {
        v.filter(res(&[Filter::Blur(10.0)]).as_ref());
    });
    let blur = |h: &Harness| match h.published(FILTER).1.expect("list").0.as_slice()[0] {
        Filter::Blur(b) => b,
        other => panic!("{other:?}"),
    };
    let mut peak = 0.0f32;
    let mut t = 16;
    for _ in 0..14 {
        let _ = h.rt.tick_ex(1.0 / 60.0, t).expect("frame");
        t += 16;
        peak = peak.max(blur(&h));
    }
    assert!(peak > 10.5, "an underdamped spring overshoots the target deviation: {peak}");
    // Retarget mid-flight back to 0: the next published value continues from the presented one.
    let before = blur(&h);
    h.edit(|v| {
        v.filter(res(&[Filter::Blur(0.0)]).as_ref());
    });
    let after = blur(&h);
    assert!((after - before).abs() < 0.05, "retarget continues from {before}, got {after}");
}

#[test]
fn steady_filter_frames_do_not_allocate() {
    let spec = TransitionSpec::new(TransitionProperty::Filter, 5000).easing(EasingCurve::Linear);
    let mut h = Harness::new(&[spec], |v| {
        v.filter(res(&[Filter::Blur(0.0), Filter::HueRotate(0.0)]).as_ref());
    });
    h.edit(|v| {
        v.filter(res(&[Filter::Blur(12.0), Filter::HueRotate(270.0)]).as_ref());
    });
    for i in 0..5 {
        let _ = h.rt.tick_ex(1.0 / 120.0, 8 * (i + 1)).expect("warm");
    }
    let mut published = 0;
    let (_, allocs) = count_allocs(|| {
        for i in 0..30 {
            let o = h.rt.tick_ex(1.0 / 120.0, 48 + 8 * i).expect("frame");
            published += usize::from(o.changed);
            let guard = h.rt.acquire_scene().expect("acquire");
            let row = read_table_row::<Visual>(guard.view(), h.node).expect("row");
            let id = ResourceId(row[usize::from(FILTER)]);
            assert!(guard.resource_payload(id).is_some());
        }
    });
    assert_eq!(published, 30);
    assert_eq!(allocs, 0, "steady filter frames (step, encode, publish, payload) must not allocate");
}

/// The native-app path: the hook runs over the C ABI (`AppTickHook`), reads the authored lists
/// through `resource_payload` during `on_commit`, and emits the in-flight list as a resource
/// override the runtime publishes.
#[test]
fn c_abi_hook_publishes_filter_lists_through_resource_payload() {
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
        tx.edit::<Visual>(n).filter(res(&[Filter::Invert(0.0)]).as_ref());
        tx.edit::<Motion>(n).transitions(Some(&Transitions::new([
            TransitionSpec::new(TransitionProperty::Filter, 100).easing(EasingCurve::Linear),
        ])));
        tx.commit_into(&mut changes);
        n
    };
    rt.submit_delta(&src, &changes, &mut enc, &mut buf);
    let _ = rt.tick_ex(1.0 / 60.0, 0);
    {
        let mut tx = src.tx();
        tx.edit::<Visual>(node).filter(res(&[Filter::Invert(1.0)]).as_ref());
        tx.commit_into(&mut changes);
    }
    rt.submit_delta(&src, &changes, &mut enc, &mut buf);
    let _ = rt.tick_ex(0.05, 50);
    let id = rt.with_scene(|v| ResourceId(read_table_row::<Visual>(v, node).expect("row")[usize::from(FILTER)]));
    assert_eq!(id.generation(), ResourceId::PUBLISHED_GENERATION);
    let list = rt.with_scene(|_| rt.resource_filter(id)).expect("override payload");
    assert_eq!(list.as_slice(), &[Filter::Invert(0.5)]);
}

#[test]
fn steady_presence_blur_enter_exit_ticks_do_not_allocate() {
    use nativeview_motion::{
        update_presence_motion, write_starting_pose, ExitToken, FadeIn, FadeOut,
    };

    let mut rt = make_runtime();
    let _ = attach_declarative_motion(&mut rt);
    let mut src = NodeStore::new();
    let mut changes = ChangeSet::default();
    let (mut enc, mut buf) = (WireEncoder::default(), Vec::new());

    let enter = FadeIn::new().blur(4.0).duration_ms(2000).easing(EasingCurve::Linear);
    let exit = FadeOut::new().blur(4.0).duration_ms(2000).easing(EasingCurve::Linear);
    let node = {
        let mut tx = src.tx();
        let n = tx.create();
        tx.set_children(NodeId::ROOT, &[n]);
        tx.edit::<Layout>(n).width(Length::points(100.0)).height(Length::points(100.0));
        tx.edit::<Visual>(n).opacity(1.0);
        write_starting_pose(&mut tx, n, enter.as_pose());
        update_presence_motion(&mut tx, n, |p| {
            p.enter = Some(enter.spec);
            p.exit = Some((exit.as_pose().expect("pose"), exit.spec));
        });
        tx.commit_into(&mut changes);
        n
    };
    submit_delta(&src, &changes, &mut enc, &mut buf, &mut rt);
    for i in 0..5 {
        let _ = rt.tick_ex(1.0 / 120.0, 8 * (i + 1)).expect("warm enter");
    }

    let (enter_frames, enter_allocs) = count_allocs(|| {
        let mut frames = 0usize;
        for i in 0..24 {
            let o = rt.tick_ex(1.0 / 120.0, 48 + 8 * i).expect("enter frame");
            frames += usize::from(o.changed);
            let guard = rt.acquire_scene().expect("acquire");
            let row = read_table_row::<Visual>(guard.view(), node).expect("row");
            let id = ResourceId(row[usize::from(FILTER)]);
            assert!(guard.resource_payload(id).is_some());
        }
        frames
    });
    assert_eq!(enter_frames, 24);
    assert_eq!(enter_allocs, 0, "steady-state presence blur enter ticks must not allocate");

    // Switch into exit and verify steady-state exit ticks also allocate 0 bytes.
    {
        let mut tx = src.tx();
        update_presence_motion(&mut tx, node, |p| p.exiting = Some(ExitToken::next()));
        tx.commit_into(&mut changes);
    }
    submit_delta(&src, &changes, &mut enc, &mut buf, &mut rt);
    for i in 0..5 {
        let _ = rt.tick_ex(1.0 / 120.0, 400 + 8 * i).expect("warm exit");
    }
    let (exit_frames, exit_allocs) = count_allocs(|| {
        let mut frames = 0usize;
        for i in 0..24 {
            let o = rt.tick_ex(1.0 / 120.0, 448 + 8 * i).expect("exit frame");
            frames += usize::from(o.changed);
            let guard = rt.acquire_scene().expect("acquire");
            let row = read_table_row::<Visual>(guard.view(), node).expect("row");
            let id = ResourceId(row[usize::from(FILTER)]);
            assert!(guard.resource_payload(id).is_some());
        }
        frames
    });
    assert_eq!(exit_frames, 24);
    assert_eq!(exit_allocs, 0, "steady-state presence blur exit ticks must not allocate");
}

#[test]
fn c_abi_pending_exit_hold_preserves_blur_when_filter_settles_before_transform() {
    use crate::common::read_prop;
    use nativeview_abi::{NV_TICK_DEMAND_IDLE, NV_TICK_DEMAND_NEXT_FRAME};
    use nativeview_motion::{write_presence_motion, ExitToken, MotionPose, PresenceMotion};
    use nativeview_tables::tables::Transform;
    use nativeview_tables::transform::Transform2D;

    let rt = CAbiRuntime::new();
    let _hook = rt.install_motion();
    let mut src = NodeStore::new();
    let mut changes = ChangeSet::default();
    let (mut enc, mut buf) = (WireEncoder::default(), Vec::new());

    let node = {
        let mut tx = src.tx();
        let n = tx.create();
        tx.set_children(NodeId::ROOT, &[n]);
        tx.edit::<Layout>(n).width(Length::points(100.0)).height(Length::points(100.0));
        tx.edit::<Visual>(n).opacity(1.0);
        tx.edit::<Transform>(n).translate_y(0.0);
        tx.commit_into(&mut changes);
        n
    };
    rt.submit_delta(&src, &changes, &mut enc, &mut buf);
    assert_eq!(rt.tick_ex(1.0 / 60.0, 0).demand, NV_TICK_DEMAND_IDLE);

    // Filter animates normalized 0..1 while Transform animates 0..600 px, so Filter settles
    // several frames before Transform under a bouncy spring: pending_exit_hold must keep
    // OVERRIDE_RES_FILTER published without dropping blur for any frame.
    let token = ExitToken::next();
    {
        let mut tx = src.tx();
        let pose = MotionPose::new()
            .opacity(0.0)
            .transform(Transform2D::translate(0.0, 600.0))
            .blur(4.0);
        let spec = TransitionSpec::spring(TransitionProperty::All, SpringSpec::bouncy());
        write_presence_motion(
            &mut tx,
            node,
            PresenceMotion { exit: Some((pose, spec)), exiting: Some(token), ..PresenceMotion::default() },
        );
        tx.commit_into(&mut changes);
    }
    rt.submit_delta(&src, &changes, &mut enc, &mut buf);

    let mut held_while_moving_frames = 0usize;
    let mut settled = false;
    for frame in 1u64..=300 {
        let out = rt.tick_ex(1.0 / 60.0, frame * 16);
        let (id, ty) = rt.with_scene(|v| {
            let row = read_table_row::<Visual>(v, node).expect("visual row");
            let ty = read_prop(v, node, Transform::TRANSLATE_Y).expect("translate_y");
            (ResourceId(row[usize::from(FILTER)]), ty)
        });
        assert_eq!(
            id.generation(),
            ResourceId::PUBLISHED_GENERATION,
            "frame {frame}: filter override must stay published while pending_exit_hold is active"
        );
        let list = rt.with_scene(|_| rt.resource_filter(id)).expect("override filter payload");
        let blur_px = match list.as_slice() {
            [Filter::Blur(px)] => *px,
            other => panic!("frame {frame}: unexpected filter list {other:?}"),
        };
        assert!(blur_px > 0.0, "frame {frame}: blur must never drop to 0 during exit");
        if out.demand == NV_TICK_DEMAND_NEXT_FRAME && (blur_px - 4.0).abs() < 1e-4 && (ty - 600.0).abs() > 0.05 {
            held_while_moving_frames += 1;
        }
        if out.demand == NV_TICK_DEMAND_IDLE {
            assert!((blur_px - 4.0).abs() < 1e-4, "settled exit hold keeps 4px blur");
            settled = true;
            break;
        }
    }
    assert!(settled, "spring exit must settle");
    assert!(
        held_while_moving_frames >= 1,
        "expected Filter to settle before Transform to exercise pending_exit_hold (got {held_while_moving_frames} frames)"
    );
}
