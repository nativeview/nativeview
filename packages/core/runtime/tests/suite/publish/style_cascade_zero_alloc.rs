//! `CountingAlloc` zero-allocation proofs for Wave 3.14 `PublishOverrideBuffers`:
//! 1. Inactive fast path (0 `Responsive`, 0 `Interaction`, 0 motion overrides).
//! 2. Warm active `StyleCascade` steady-state publish on an unrelated commit.
//! 3. Warm `StyleCascade` toggle (enter -> exit -> re-enter) across `Visual`/`Transform`/`Typography`.


use nativeview_abi::{
    ColorRgba, EventBatchBuf, FrameId, NodeId, SurfaceId, TimestampUs, ValidatedEvents,
};
use nativeview_engine::Viewport;
use nativeview_store::wire::WireEncoder;
use nativeview_store::{ChangeSet, Length, NodeStore, Rgba, RowPatch, Transaction};
use nativeview_tables::interaction::InteractionState;
use nativeview_tables::media::MediaQuery;
use nativeview_tables::rules::{RulePredicate, StyleRule, StyleRules};
use nativeview_tables::tables::{Interaction, Layout, Responsive, Transform, Visual};
use nativeview_tables::StylePatchExt;
use nativeview_test_support::count_allocs;
use nv_runtime::{AppFrame, RuntimeApp, RuntimeBuilder, SurfaceRuntime};

const RED: Rgba = Rgba::rgb(220, 38, 38);
const GREEN: Rgba = Rgba::rgb(22, 163, 74);
const BLUE: Rgba = Rgba::rgb(37, 99, 235);
const YELLOW: Rgba = Rgba::rgb(234, 179, 8);
const PURPLE: Rgba = Rgba::rgb(147, 51, 234);

fn vp(width: f32) -> Viewport {
    Viewport { width, height: 600.0, scale_factor: 1.0 }
}

struct Session {
    rt: SurfaceRuntime,
    store: NodeStore,
    changes: ChangeSet,
    enc: WireEncoder,
    buf: Vec<u8>,
}

impl Session {
    fn new(width: f32) -> Self {
        Self {
            rt: RuntimeBuilder::new().viewport(vp(width)).build(),
            store: NodeStore::new(),
            changes: ChangeSet::default(),
            enc: WireEncoder::default(),
            buf: Vec::new(),
        }
    }

    fn commit<R>(&mut self, f: impl FnOnce(&mut Transaction<'_>) -> R) -> R {
        let r = {
            let mut tx = self.store.tx();
            let r = f(&mut tx);
            tx.commit_into(&mut self.changes);
            r
        };
        self.buf.clear();
        self.enc.encode(&self.store, &self.changes, &mut self.buf);
        self.rt.submit_nv02(&self.buf).expect("submit");
        r
    }

    fn resize(&mut self, width: f32) -> bool {
        self.rt.set_viewport(vp(width)).expect("resize");
        self.rt.tick(0.0).expect("tick")
    }
}

struct DirectApp {
    store: NodeStore,
    changes: ChangeSet,
    dirty: bool,
}

impl RuntimeApp for DirectApp {
    fn direct_store(&self) -> Option<&NodeStore> { Some(&self.store) }
    fn direct_store_mut(&mut self) -> Option<&mut NodeStore> { Some(&mut self.store) }
    fn render_frame(&mut self, _frame_id: FrameId) -> AppFrame<'_> {
        if self.dirty {
            self.dirty = false;
            AppFrame::Direct { changes: &self.changes }
        } else {
            AppFrame::Clean
        }
    }
    fn dispatch_events(&mut self, _events: ValidatedEvents<'_>) -> bool { false }
}

#[test]
fn inactive_fast_path_and_warm_cascade_steady_and_toggle_allocate_zero() {
    // 1. Inactive fast path: 0 Responsive, 0 Interaction, 0 motion overrides.
    let mut fast = Session::new(800.0);
    let plain = fast.commit(|tx| {
        let id = tx.create();
        tx.edit::<Layout>(id).width(Length::points(100.0)).height(Length::points(40.0));
        tx.edit::<Visual>(id).background(BLUE);
        tx.set_children(NodeId::ROOT, &[id]);
        id
    });
    fast.commit(|tx| { tx.edit::<Visual>(plain).background(GREEN); });
    let ((), fast_allocs) = count_allocs(|| {
        fast.commit(|tx| { tx.edit::<Visual>(plain).background(RED); });
    });
    assert_eq!(fast_allocs, 0, "inactive fast path must allocate 0 bytes");

    // 2. Warm active `@media` cascade steady-state publish on unrelated visual commit = 0 allocs.
    let mut cas = Session::new(800.0);
    let (_styled, other) = cas.commit(|tx| {
        let (styled, other) = (tx.create(), tx.create());
        tx.edit::<Layout>(styled).width(Length::points(100.0)).height(Length::points(40.0));
        tx.edit::<Visual>(styled).background(BLUE);
        let mut p = RowPatch::new().bg(ColorRgba::from(RED)).color(ColorRgba::from(YELLOW));
        p.set(Transform::SCALE_X, 1.2);
        tx.edit::<Responsive>(styled).style_rules(Some(&StyleRules::new(vec![StyleRule::new(
            RulePredicate::media(MediaQuery::max_width(500)),
            p,
        )])));
        tx.edit::<Layout>(other).width(Length::points(50.0)).height(Length::points(40.0));
        tx.edit::<Visual>(other).background(GREEN);
        tx.set_children(NodeId::ROOT, &[styled, other]);
        (styled, other)
    });
    assert!(cas.resize(400.0));
    cas.commit(|tx| { tx.edit::<Visual>(other).background(PURPLE); });
    let ((), steady_allocs) = count_allocs(|| {
        cas.commit(|tx| { tx.edit::<Visual>(other).background(BLUE); });
    });
    assert_eq!(steady_allocs, 0, "warm active cascade steady-state publish must perform 0 allocs");

    // 3. Warm `StateRules` visual-only toggle (focus -> blur -> focus) across Visual + Transform
    //    + Typography (synthetic rows) = 0 allocs!
    let mut store = NodeStore::new();
    let mut changes = ChangeSet::default();
    let btn = {
        let mut tx = store.tx();
        let btn = tx.create();
        tx.edit::<Layout>(btn).width(Length::points(100.0)).height(Length::points(40.0));
        tx.edit::<Visual>(btn).background(BLUE);
        tx.edit::<Interaction>(btn).focusable(true);
        let mut fp = RowPatch::new().bg(ColorRgba::from(RED)).color(ColorRgba::from(YELLOW));
        fp.set(Transform::SCALE_X, 1.1);
        tx.set_resource(
            btn,
            Responsive::STYLE_RULES,
            Some(&StyleRules::new(vec![StyleRule::new(
                RulePredicate::state(InteractionState::FOCUS),
                fp,
            )])),
        );
        tx.set_children(NodeId::ROOT, &[btn]);
        tx.commit_into(&mut changes);
        btn
    };
    let mut rt = RuntimeBuilder::new()
        .viewport(vp(400.0))
        .app(Box::new(DirectApp { store, changes, dirty: true }))
        .build();
    assert!(rt.tick(0.0).expect("init"));

    let mut focus_ev = EventBatchBuf::new();
    focus_ev.push_focus(SurfaceId::ROOT, btn, TimestampUs(1));
    let mut blur_ev = EventBatchBuf::new();
    blur_ev.push_blur(SurfaceId::ROOT, btn, TimestampUs(2));

    // Warm one full enter -> exit -> enter cycle.
    assert!(rt.dispatch_events_with_outcome(focus_ev.as_validated()).expect("warm focus").scene_dirty);
    assert!(rt.tick(0.0).expect("warm focus tick"));
    assert!(rt.dispatch_events_with_outcome(blur_ev.as_validated()).expect("warm blur").scene_dirty);
    assert!(rt.tick(0.0).expect("warm blur tick"));
    assert!(rt.dispatch_events_with_outcome(focus_ev.as_validated()).expect("warm refocus").scene_dirty);
    assert!(rt.tick(0.0).expect("warm refocus tick"));

    let ((), toggle_allocs) = count_allocs(|| {
        assert!(rt.dispatch_events_with_outcome(blur_ev.as_validated()).expect("toggle blur").scene_dirty);
        assert!(rt.tick(0.0).expect("toggle blur tick"));
        assert!(rt.dispatch_events_with_outcome(focus_ev.as_validated()).expect("toggle focus").scene_dirty);
        assert!(rt.tick(0.0).expect("toggle focus tick"));
    });
    assert_eq!(toggle_allocs, 0, "warm cascade toggle (exit + enter) must perform 0 allocs");
}

#[test]
fn warm_semantic_color_patch_cascade_toggle_and_palette_flip_allocate_zero() {
    use nativeview_store::{SemanticColorSlot, SEMANTIC_COLOR_COUNT};
    use nativeview_tables::tables::Typography;

    let mut light = [ColorRgba::TRANSPARENT; SEMANTIC_COLOR_COUNT];
    light[0] = ColorRgba::rgb(248, 250, 252);
    light[1] = ColorRgba::rgb(37, 99, 235);
    light[2] = ColorRgba::rgb(15, 23, 42);

    let mut dark = [ColorRgba::TRANSPARENT; SEMANTIC_COLOR_COUNT];
    dark[0] = ColorRgba::rgb(15, 23, 42);
    dark[1] = ColorRgba::rgb(96, 165, 250);
    dark[2] = ColorRgba::rgb(241, 245, 249);

    let mut store = NodeStore::new();
    let mut changes = ChangeSet::default();
    let btn = {
        let mut tx = store.tx();
        tx.set_root_token_palette(light);
        let btn = tx.create();
        tx.edit::<Layout>(btn).width(Length::points(100.0)).height(Length::points(40.0));
        tx.edit::<Visual>(btn).background(BLUE);
        tx.edit::<Interaction>(btn).focusable(true);
        let mut fp = RowPatch::new();
        fp.set_semantic_color(Visual::BACKGROUND, SemanticColorSlot::role_alpha(1, 0.8))
            .set_semantic_color(Typography::COLOR, SemanticColorSlot::role(2));
        tx.set_resource(
            btn,
            Responsive::STYLE_RULES,
            Some(&StyleRules::new(vec![StyleRule::new(
                RulePredicate::state(InteractionState::FOCUS),
                fp,
            )])),
        );
        tx.set_children(NodeId::ROOT, &[btn]);
        tx.commit_into(&mut changes);
        btn
    };
    let mut rt = RuntimeBuilder::new()
        .viewport(vp(400.0))
        .app(Box::new(DirectApp { store, changes, dirty: true }))
        .build();
    assert!(rt.tick(0.0).expect("init"));

    let mut focus_ev = EventBatchBuf::new();
    focus_ev.push_focus(SurfaceId::ROOT, btn, TimestampUs(1));
    let mut blur_ev = EventBatchBuf::new();
    blur_ev.push_blur(SurfaceId::ROOT, btn, TimestampUs(2));

    // Warm focus -> blur -> focus cycle.
    for _ in 0..2 {
        assert!(rt.dispatch_events_with_outcome(focus_ev.as_validated()).expect("warm focus").scene_dirty);
        assert!(rt.tick(0.0).expect("warm focus tick"));
        assert!(rt.dispatch_events_with_outcome(blur_ev.as_validated()).expect("warm blur").scene_dirty);
        assert!(rt.tick(0.0).expect("warm blur tick"));
    }

    let ((), toggle_allocs) = count_allocs(|| {
        assert!(rt.dispatch_events_with_outcome(focus_ev.as_validated()).expect("focus").scene_dirty);
        assert!(rt.tick(0.0).expect("focus tick"));
        assert!(rt.dispatch_events_with_outcome(blur_ev.as_validated()).expect("blur").scene_dirty);
        assert!(rt.tick(0.0).expect("blur tick"));
    });
    assert_eq!(
        toggle_allocs, 0,
        "warm WordOpKind::SemanticColor cascade toggle must perform 0 allocs"
    );

    // Also test warm palette flip on Session (NV02 wire path -> PublishOverrideBuffers::apply_full).
    let mut sess = Session::new(400.0);
    let _styled = sess.commit(|tx| {
        tx.set_root_token_palette(light);
        let id = tx.create();
        tx.edit::<Layout>(id).width(Length::points(100.0)).height(Length::points(40.0));
        let mut p = RowPatch::new();
        p.set_semantic_color(Visual::BACKGROUND, SemanticColorSlot::role_alpha(1, 0.8))
            .set_semantic_color(Typography::COLOR, SemanticColorSlot::role(2));
        tx.edit::<Responsive>(id).style_rules(Some(&StyleRules::new(vec![StyleRule::new(
            RulePredicate::media(MediaQuery::min_width(300)),
            p,
        )])));
        tx.set_children(NodeId::ROOT, &[id]);
        id
    });
    // Warm two palette flips so shadow buffers reach steady capacity.
    sess.commit(|tx| { tx.set_root_token_palette(dark); });
    sess.commit(|tx| { tx.set_root_token_palette(light); });
    let ((), flip_allocs) = count_allocs(|| {
        sess.commit(|tx| { tx.set_root_token_palette(dark); });
        sess.commit(|tx| { tx.set_root_token_palette(light); });
    });
    assert_eq!(
        flip_allocs, 0,
        "warm root palette flip with active WordOpKind::SemanticColor patches must perform 0 allocs"
    );
}

#[test]
fn warm_font_family_text_res_patch_cascade_toggle_allocates_zero() {
    use nativeview_store::TextRes;
    use nativeview_tables::tables::{TextContent, Typography};

    let mut store = NodeStore::new();
    let mut changes = ChangeSet::default();
    let (label, mono_id) = {
        let mut tx = store.tx();
        let label = tx.create();
        tx.edit::<Layout>(label).width(Length::points(120.0)).height(Length::points(32.0));
        tx.edit::<TextContent>(label).text("Hello");
        tx.edit::<Typography>(label).font_family(Some(&TextRes::from("Inter, sans-serif")));
        tx.edit::<Interaction>(label).focusable(true);
        let mut mono_id = nativeview_store::ResourceId::NONE;
        tx.with_temp_resources(|scope| {
            let id = scope.intern(&TextRes::from("JetBrains Mono, monospace"));
            mono_id = id;
            let mut fp = RowPatch::new();
            fp.set_res_id(Typography::FONT_FAMILY, id);
            scope.tx().edit::<Responsive>(label).style_rules(Some(&StyleRules::new(vec![
                StyleRule::new(RulePredicate::state(InteractionState::FOCUS), fp),
            ])));
        });
        tx.set_children(NodeId::ROOT, &[label]);
        tx.commit_into(&mut changes);
        (label, mono_id)
    };
    let mut rt = RuntimeBuilder::new()
        .viewport(vp(400.0))
        .app(Box::new(DirectApp { store, changes, dirty: true }))
        .build();
    assert!(rt.tick(0.0).expect("init"));

    let mut focus_ev = EventBatchBuf::new();
    focus_ev.push_focus(SurfaceId::ROOT, label, TimestampUs(1));
    let mut blur_ev = EventBatchBuf::new();
    blur_ev.push_blur(SurfaceId::ROOT, label, TimestampUs(2));

    // Verify paragraph run switches to `mono_id` on focus and back on blur.
    assert!(rt.dispatch_events_with_outcome(focus_ev.as_validated()).expect("focus").scene_dirty);
    assert!(rt.tick(0.0).expect("focus tick"));
    {
        let guard = rt.acquire_scene().expect("scene");
        let view = guard.view();
        // SAFETY: `guard` pins the scene view; `label`, `slot`, and `span.run_off` are in bounds.
        let slot = unsafe { *view.node_to_paragraph.add(label.index()) };
        // SAFETY: `slot` came from `node_to_paragraph` for a live paragraph node.
        let span = unsafe { *view.paragraphs.add(slot as usize) };
        // SAFETY: `span.run_off` is within `view.paragraph_runs` for this paragraph.
        let run = unsafe { *view.paragraph_runs.add(span.run_off.0 as usize) };
        assert_eq!(run.font_family, mono_id.raw(), "focused run must carry patched TextRes id");
    }
    assert!(rt.dispatch_events_with_outcome(blur_ev.as_validated()).expect("blur").scene_dirty);
    assert!(rt.tick(0.0).expect("blur tick"));
    // Warm one more cycle so scratch buffers reach steady capacity.
    assert!(rt.dispatch_events_with_outcome(focus_ev.as_validated()).expect("warm focus").scene_dirty);
    assert!(rt.tick(0.0).expect("warm focus tick"));
    assert!(rt.dispatch_events_with_outcome(blur_ev.as_validated()).expect("warm blur").scene_dirty);
    assert!(rt.tick(0.0).expect("warm blur tick"));

    let ((), toggle_allocs) = count_allocs(|| {
        assert!(rt.dispatch_events_with_outcome(focus_ev.as_validated()).expect("hot focus").scene_dirty);
        assert!(rt.tick(0.0).expect("hot focus tick"));
        assert!(rt.dispatch_events_with_outcome(blur_ev.as_validated()).expect("hot blur").scene_dirty);
        assert!(rt.tick(0.0).expect("hot blur tick"));
    });
    assert_eq!(
        toggle_allocs, 0,
        "warm font_family TextRes patch cascade toggle must perform 0 allocs"
    );
}

#[test]
fn warm_compound_media_state_and_peer_publish_overrides_allocate_zero() {
    use nativeview_abi::{EventFlags, InteractionEvent, RawPointerInput, NV_POINTER_TYPE_MOUSE};
    use nativeview_tables::rules::{AttrMatch, NodeSelectors, TargetStateMatch};
    use nativeview_tables::tables::{Accessibility, AriaTriState};

    let mut store = NodeStore::new();
    let mut changes = ChangeSet::default();
    let (peer, target) = {
        let mut tx = store.tx();
        let peer = tx.create();
        tx.edit::<Layout>(peer).width(Length::points(20.0)).height(Length::points(20.0));
        tx.edit::<Interaction>(peer).is_peer(true);
        tx.edit::<Accessibility>(peer).checked(Some(AriaTriState::True));

        let target = tx.create();
        tx.edit::<Layout>(target).width(Length::points(120.0)).height(Length::points(40.0));
        tx.edit::<Visual>(target).background(Rgba::rgb(15, 23, 42));
        tx.edit::<Interaction>(target).listen(InteractionEvent::Press);
        let mut p_hover = RowPatch::new();
        p_hover.set(Visual::BACKGROUND, Rgba::rgb(59, 130, 246));
        tx.edit::<Responsive>(target)
            .selector_meta(Some(&NodeSelectors::new().with_data_attr("mode", "active")))
            .style_rules(Some(&StyleRules::new(vec![StyleRule::new(
                RulePredicate::media(MediaQuery::min_width(300))
                    .with_self_state(InteractionState::HOVER)
                    .with_peer(TargetStateMatch::unnamed(InteractionState::CHECKED))
                    .with_attr(AttrMatch::equals("mode", "active")),
                p_hover,
            )])));
        tx.set_children(NodeId::ROOT, &[peer, target]);
        tx.commit_into(&mut changes);
        (peer, target)
    };
    let _ = peer;
    let mut rt = RuntimeBuilder::new()
        .viewport(vp(400.0))
        .app(Box::new(DirectApp { store, changes, dirty: true }))
        .build();
    assert!(rt.tick(0.0).expect("init"));

    let mut enter = EventBatchBuf::new();
    enter.push_pointer_raw(RawPointerInput {
        surface: SurfaceId::ROOT,
        timestamp: TimestampUs(1),
        event: InteractionEvent::PointerMove,
        x: 40.0,
        y: 30.0,
        pointer_id: 1,
        buttons: 0,
        pointer_type: NV_POINTER_TYPE_MOUSE,
        flags: EventFlags::EMPTY,
    });
    let mut leave = EventBatchBuf::new();
    leave.push_pointer_raw(RawPointerInput {
        surface: SurfaceId::ROOT,
        timestamp: TimestampUs(2),
        event: InteractionEvent::PointerLeave,
        x: 0.0,
        y: 0.0,
        pointer_id: 1,
        buttons: 0,
        pointer_type: NV_POINTER_TYPE_MOUSE,
        flags: EventFlags::EMPTY,
    });

    // Warm 2 hover enter/leave cycles and verify exact published background override!
    for _ in 0..2 {
        let _ = rt.dispatch_events_with_outcome(enter.as_validated()).expect("enter");
        let _ = rt.tick(0.0).expect("enter tick");
        {
            let guard = rt.acquire_scene().expect("scene");
            let words = super::style_cascade::read_table_words::<Visual>(guard.view(), target).unwrap();
            assert_eq!(Visual::BACKGROUND.get(words), Rgba::rgb(59, 130, 246));
        }
        let _ = rt.dispatch_events_with_outcome(leave.as_validated()).expect("leave");
        let _ = rt.tick(0.0).expect("leave tick");
        {
            let guard = rt.acquire_scene().expect("scene");
            let words = super::style_cascade::read_table_words::<Visual>(guard.view(), target).unwrap();
            assert_eq!(Visual::BACKGROUND.get(words), Rgba::rgb(15, 23, 42));
        }
    }

    let ((), allocs) = count_allocs(|| {
        for _ in 0..20 {
            let _ = rt.dispatch_events_with_outcome(enter.as_validated()).expect("hot enter");
            let _ = rt.tick(0.0).expect("hot enter tick");
            let _ = rt.dispatch_events_with_outcome(leave.as_validated()).expect("hot leave");
            let _ = rt.tick(0.0).expect("hot leave tick");
        }
    });
    assert_eq!(
        allocs, 0,
        "warm compound Media∧Hover∧Peer∧DataAttr PublishOverrideBuffers toggle must perform 0 allocs"
    );
}
