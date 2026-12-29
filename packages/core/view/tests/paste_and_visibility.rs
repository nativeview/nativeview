//! End-to-end `ReactiveSurface` tests for `.on_paste(...)`, `.on_visible(...)`,
//! `.on_visible_with(...)`, stacked `VisibilityObserver` option restoration, `prevent_default()`
//! bubbling, and positive-controlled zero-allocation guards (`CountingAlloc`).

use std::cell::{Cell, RefCell};
use std::rc::Rc;

use nativeview_abi::{
    EventBatchBuf, EventFlags, EventSet, FrameId, InteractionEvent, LayoutEvent, NodeId,
    PasteEventInput, PasteFileInput, SurfaceId, TimestampUs, VisibilityEventInput,
    VisibilityOptions,
};
use nativeview_backend_headless::HeadlessBackend;
use nativeview_engine::{read_visibility_options, StoreBackend, Viewport};
use nativeview_reactive::Signal;
use nativeview_store::{ChangeSet, Length, NodeStore};
use nativeview_tables::tables::{
    register_core_tables, FlexDirection, Interaction, Layout, Overflow, Scroll, ScrollAxes, Visual,
};
use nativeview_test_support::{count_allocs, install_counting_allocator};
use nativeview_view::{use_node_ref, Node, NodeRef, ReactiveSurface, Show};

install_counting_allocator!();

#[test]
fn on_paste_delivers_text_sanitized_html_files_and_prevent_default() {
    register_core_tables();
    let parent_ref_slot: Rc<RefCell<Option<NodeRef>>> = Rc::new(RefCell::new(None));
    let child_ref_slot: Rc<RefCell<Option<NodeRef>>> = Rc::new(RefCell::new(None));
    type CapturedPaste = (
        String,
        Option<String>,
        Option<String>,
        Vec<(String, String, Vec<u8>)>,
    );
    let captured: Rc<RefCell<Vec<CapturedPaste>>> = Rc::new(RefCell::new(Vec::new()));
    let parent_seen = Rc::new(Cell::new(0u32));

    let cap_c = Rc::clone(&captured);
    let p_seen = Rc::clone(&parent_seen);
    let p_slot = Rc::clone(&parent_ref_slot);
    let c_slot = Rc::clone(&child_ref_slot);
    let mut surface = ReactiveSurface::new(SurfaceId::ROOT, move || {
        let p_ref = use_node_ref();
        let c_ref = use_node_ref();
        *p_slot.borrow_mut() = Some(p_ref);
        *c_slot.borrow_mut() = Some(c_ref);
        let cap = Rc::clone(&cap_c);
        let ps = Rc::clone(&p_seen);
        Node::new()
            .node_ref(p_ref)
            .on_paste(move |_cx| {
                ps.set(ps.get() + 1);
            })
            .children(
                Node::new()
                    .node_ref(c_ref)
                    .on_paste(move |cx| {
                        let p = cx.paste_payload().expect("paste payload");
                        let text = p.text().unwrap_or("").to_owned();
                        let raw = p.html_raw().map(str::to_owned);
                        let san = p.html_sanitized().map(|s| s.into_owned());
                        let files = p
                            .files()
                            .map(|f| (f.name.to_owned(), f.mime.to_owned(), f.bytes.to_vec()))
                            .collect();
                        cap.borrow_mut().push((text, raw, san, files));
                        cx.prevent_default();
                    }),
            )
    });
    surface.reconcile(FrameId(1));

    let (pid, cid) = surface.run_in_runtime(|| {
        (
            parent_ref_slot.borrow().expect("p_ref").get().expect("parent mounted"),
            child_ref_slot.borrow().expect("c_ref").get().expect("child mounted"),
        )
    });
    assert!(surface.store().row::<Interaction>(cid).listeners().contains(InteractionEvent::Paste));
    assert!(surface.store().row::<Interaction>(pid).listeners().contains(InteractionEvent::Paste));

    let png = [0x89u8, b'P', b'N', b'G', 0x0D, 0x0A];
    let files = [PasteFileInput { name: "clip.png", mime: "image/png", bytes: &png }];
    let mut batch = EventBatchBuf::new();
    batch
        .try_push_paste(PasteEventInput {
            surface: SurfaceId::ROOT,
            node: cid,
            timestamp: TimestampUs(10),
            text: Some("hello"),
            html: Some("<p><b>hi</b><script>bad()</script></p>"),
            files: &files,
            truncated: false,
            flags: EventFlags::EMPTY,
        })
        .expect("push paste");

    assert!(surface.dispatch_events(batch.as_validated()));
    assert!(surface.take_default_prevented(), "prevent_default must propagate out of surface");
    assert_eq!(parent_seen.get(), 1, "paste must bubble from child to parent");

    let rows = captured.borrow();
    assert_eq!(rows.len(), 1);
    assert_eq!(rows[0].0, "hello");
    assert_eq!(rows[0].1.as_deref(), Some("<p><b>hi</b><script>bad()</script></p>"));
    assert_eq!(rows[0].2.as_deref(), Some("<p><b>hi</b></p>"));
    assert_eq!(rows[0].3, vec![("clip.png".to_owned(), "image/png".to_owned(), png.to_vec())]);
}

#[test]
fn on_visible_options_once_stacked_restoration_and_cleanup() {
    register_core_tables();
    let show_outer: Rc<Cell<Option<Signal<bool>>>> = Rc::new(Cell::new(None));
    let show_inner: Rc<Cell<Option<Signal<bool>>>> = Rc::new(Cell::new(None));
    let target_slot: Rc<RefCell<Option<NodeRef>>> = Rc::new(RefCell::new(None));
    let once_slot: Rc<RefCell<Option<NodeRef>>> = Rc::new(RefCell::new(None));
    let log: Rc<RefCell<Vec<(bool, f32, bool)>>> = Rc::new(RefCell::new(Vec::new()));
    let once_hits = Rc::new(Cell::new(0u32));

    let so_slot = Rc::clone(&show_outer);
    let si_slot = Rc::clone(&show_inner);
    let log_c = Rc::clone(&log);
    let once_c = Rc::clone(&once_hits);
    let t_slot = Rc::clone(&target_slot);
    let o_slot = Rc::clone(&once_slot);
    let mut surface = ReactiveSurface::new(SurfaceId::ROOT, move || {
        let outer = Signal::new(true);
        let inner = Signal::new(true);
        let t_ref = use_node_ref();
        let o_ref = use_node_ref();
        so_slot.set(Some(outer));
        si_slot.set(Some(inner));
        *t_slot.borrow_mut() = Some(t_ref);
        *o_slot.borrow_mut() = Some(o_ref);
        let log_inner = Rc::clone(&log_c);
        let once_inner = Rc::clone(&once_c);
        Node::new().children((
            Node::new()
                .node_ref(t_ref)
                .when(outer, move || {
                    let l = Rc::clone(&log_inner);
                    nativeview_view::on_visible_with(
                        VisibilityOptions::new().threshold(0.25).root_margin_all(24.0),
                        move |cx| {
                            if let Some(vc) = cx.visibility_change() {
                                l.borrow_mut().push((vc.visible, vc.ratio, vc.initial));
                            }
                        },
                    )
                })
                .when(inner, || {
                    nativeview_view::on_visible_with(
                        VisibilityOptions::new().threshold(0.75).root_margin_all(96.0),
                        |_| {},
                    )
                }),
            Show::new(outer, move || {
                let oh = Rc::clone(&once_inner);
                Node::new()
                    .node_ref(o_ref)
                    .on_visible_with(VisibilityOptions::new().once(true), move |_cx| {
                        oh.set(oh.get() + 1);
                    })
            }),
        ))
    });
    surface.reconcile(FrameId(1));

    let (tid, oid) = surface.run_in_runtime(|| {
        (
            target_slot.borrow().expect("t_ref").get().expect("target"),
            once_slot.borrow().expect("o_ref").get().expect("once node"),
        )
    });
    assert!(surface.store().row::<Layout>(tid).listeners().contains(LayoutEvent::Visibility));
    assert!(surface.store().has_visibility_observer(tid));
    // Innermost LIFO owner (0.75, 96px, persistent) overrides outer (0.25, 24px, persistent):
    assert_eq!(
        read_visibility_options(surface.store(), tid),
        VisibilityOptions::new().threshold(0.75).root_margin_all(96.0)
    );

    // Turning off inner conditional modifier restores outer modifier's exact options instead of detaching!
    surface.run_in_runtime(|| show_inner.get().expect("inner").set(false));
    surface.reconcile(FrameId(2));
    assert!(surface.store().row::<Layout>(tid).listeners().contains(LayoutEvent::Visibility));
    assert!(surface.store().has_visibility_observer(tid));
    assert_eq!(
        read_visibility_options(surface.store(), tid),
        VisibilityOptions::new().threshold(0.25).root_margin_all(24.0)
    );

    let mut batch = EventBatchBuf::new();
    batch.push_visibility(VisibilityEventInput {
        surface: SurfaceId::ROOT,
        node: tid,
        timestamp: TimestampUs(1),
        visible: true,
        ratio: 0.75,
        visible_width: 100.0,
        visible_height: 50.0,
        initial: true,
    });
    batch.push_visibility(VisibilityEventInput {
        surface: SurfaceId::ROOT,
        node: oid,
        timestamp: TimestampUs(2),
        visible: false,
        ratio: 0.0,
        visible_width: 0.0,
        visible_height: 0.0,
        initial: true,
    });
    batch.push_visibility(VisibilityEventInput {
        surface: SurfaceId::ROOT,
        node: oid,
        timestamp: TimestampUs(3),
        visible: true,
        ratio: 1.0,
        visible_width: 40.0,
        visible_height: 40.0,
        initial: false,
    });
    batch.push_visibility(VisibilityEventInput {
        surface: SurfaceId::ROOT,
        node: oid,
        timestamp: TimestampUs(4),
        visible: true,
        ratio: 1.0,
        visible_width: 40.0,
        visible_height: 40.0,
        initial: false,
    });
    surface.dispatch_events(batch.as_validated());

    assert_eq!(*log.borrow(), vec![(true, 0.75, true)]);
    assert_eq!(once_hits.get(), 1, "once: true must fire strictly once on visible=true");

    // Flipping outer false removes last listener AND detaches sparse VisibilityObserver row.
    surface.run_in_runtime(|| show_outer.get().expect("outer").set(false));
    surface.reconcile(FrameId(3));
    assert!(!surface.store().row::<Layout>(tid).listeners().contains(LayoutEvent::Visibility));
    assert!(!surface.store().has_visibility_observer(tid));
}

#[test]
fn on_visible_cross_surface_isolation_and_concurrent_once_plus_persistent() {
    register_core_tables();
    // 1. Two separate surfaces on the same thread mounting nodes with identical NodeIds must NOT
    //    contaminate each other's VisibilityObserver option stacks.
    let s1_ref: Rc<RefCell<Option<NodeRef>>> = Rc::new(RefCell::new(None));
    let s2_ref: Rc<RefCell<Option<NodeRef>>> = Rc::new(RefCell::new(None));
    let s2_show: Rc<Cell<Option<Signal<bool>>>> = Rc::new(Cell::new(None));
    let r1 = Rc::clone(&s1_ref);
    let mut surf1 = ReactiveSurface::new(SurfaceId::ROOT, move || {
        let nr = use_node_ref();
        *r1.borrow_mut() = Some(nr);
        Node::new()
            .node_ref(nr)
            .on_visible_with(VisibilityOptions::new().threshold(0.8).root_margin_all(12.0), |_| {})
    });
    let r2 = Rc::clone(&s2_ref);
    let s2s = Rc::clone(&s2_show);
    let mut surf2 = ReactiveSurface::new(SurfaceId::ROOT, move || {
        let nr = use_node_ref();
        let flag = Signal::new(true);
        *r2.borrow_mut() = Some(nr);
        s2s.set(Some(flag));
        Node::new().node_ref(nr).when(flag, || {
            nativeview_view::on_visible_with(
                VisibilityOptions::new().threshold(0.2).root_margin_all(48.0),
                |_| {},
            )
        })
    });
    surf1.reconcile(FrameId(1));
    surf2.reconcile(FrameId(1));
    let id1 = surf1.run_in_runtime(|| s1_ref.borrow().expect("r1").get().expect("n1"));
    let id2 = surf2.run_in_runtime(|| s2_ref.borrow().expect("r2").get().expect("n2"));
    assert_eq!(id1, id2, "separate fresh surfaces allocate the same NodeId");
    assert_eq!(
        read_visibility_options(surf1.store(), id1),
        VisibilityOptions::new().threshold(0.8).root_margin_all(12.0)
    );
    assert_eq!(
        read_visibility_options(surf2.store(), id2),
        VisibilityOptions::new().threshold(0.2).root_margin_all(48.0)
    );
    // Disposing surf2's modifier must leave surf1's options completely untouched.
    surf2.run_in_runtime(|| s2_show.get().expect("flag").set(false));
    surf2.reconcile(FrameId(2));
    assert!(!surf2.store().has_visibility_observer(id2));
    assert_eq!(
        read_visibility_options(surf1.store(), id1),
        VisibilityOptions::new().threshold(0.8).root_margin_all(12.0)
    );

    // 2. Single-active-owner LIFO stack on one node: mounting inner (0.25, once=true) overrides
    //    outer (0.50, once=false) and suspends outer callbacks; unmounting inner restores outer's
    //    exact 0.50 row and resumes outer transitions cleanly.
    let node_slot: Rc<RefCell<Option<NodeRef>>> = Rc::new(RefCell::new(None));
    let show_inner_slot: Rc<Cell<Option<Signal<bool>>>> = Rc::new(Cell::new(None));
    let outer_log: Rc<RefCell<Vec<bool>>> = Rc::new(RefCell::new(Vec::new()));
    let inner_hits = Rc::new(Cell::new(0u32));
    let ns = Rc::clone(&node_slot);
    let sis = Rc::clone(&show_inner_slot);
    let ol = Rc::clone(&outer_log);
    let ih = Rc::clone(&inner_hits);
    let mut surf = ReactiveSurface::new(SurfaceId::ROOT, move || {
        let nr = use_node_ref();
        let show_inner = Signal::new(true);
        *ns.borrow_mut() = Some(nr);
        sis.set(Some(show_inner));
        let ol = Rc::clone(&ol);
        let ih = Rc::clone(&ih);
        Node::new()
            .node_ref(nr)
            .on_visible_with(VisibilityOptions::new().threshold(0.5), move |cx| {
                if let Some(vc) = cx.visibility_change() {
                    ol.borrow_mut().push(vc.visible);
                }
            })
            .when(
                move || show_inner.get(),
                move || {
                    let ih = Rc::clone(&ih);
                    nativeview_view::on_visible_with(
                        VisibilityOptions::new().threshold(0.25).once(true),
                        move |_| {
                            ih.set(ih.get() + 1);
                        },
                    )
                },
            )
    });
    surf.reconcile(FrameId(1));
    let nid = surf.run_in_runtime(|| node_slot.borrow().expect("nr").get().expect("mounted"));
    assert_eq!(
        read_visibility_options(surf.store(), nid),
        VisibilityOptions::new().threshold(0.25).once(true),
        "inner LIFO modifier owns the node's sparse VisibilityObserver row while mounted"
    );

    let mut batch = EventBatchBuf::new();
    // While inner is active, inner receives visibility events and suspended outer does NOT.
    batch.push_visibility(VisibilityEventInput {
        surface: SurfaceId::ROOT, node: nid, timestamp: TimestampUs(1),
        visible: true, ratio: 0.30, visible_width: 30.0, visible_height: 100.0, initial: true,
    });
    surf.dispatch_events(batch.as_validated());
    assert_eq!(inner_hits.get(), 1);
    assert!(outer_log.borrow().is_empty(), "outer must stay suspended while inner owns LIFO stack");

    // Unmount inner -> pops stack, restores outer's 0.50 persistent row, and reactivates outer.
    surf.run_in_runtime(|| show_inner_slot.get().expect("sig").set(false));
    surf.reconcile(FrameId(2));
    assert_eq!(
        read_visibility_options(surf.store(), nid),
        VisibilityOptions::new().threshold(0.5),
        "disposing inner modifier must restore outer owner's exact VisibilityOptions"
    );

    batch.clear();
    batch.push_visibility(VisibilityEventInput {
        surface: SurfaceId::ROOT, node: nid, timestamp: TimestampUs(2),
        visible: true, ratio: 0.60, visible_width: 60.0, visible_height: 100.0, initial: false,
    });
    surf.dispatch_events(batch.as_validated());
    batch.clear();
    batch.push_visibility(VisibilityEventInput {
        surface: SurfaceId::ROOT, node: nid, timestamp: TimestampUs(3),
        visible: false, ratio: 0.0, visible_width: 0.0, visible_height: 0.0, initial: false,
    });
    surf.dispatch_events(batch.as_validated());
    assert_eq!(inner_hits.get(), 1);
    assert_eq!(*outer_log.borrow(), vec![true, false]);

    // 3. Two identical-option `once: true` LIFO registrations on the same node: popping the inner
    //    owner must dirty `VisibilityObserver` so backends reset `fired_once`/`last_visible`, and
    //    the restored outer identical-option `once` owner fires cleanly once on re-observation.
    let same_slot: Rc<RefCell<Option<NodeRef>>> = Rc::new(RefCell::new(None));
    let same_toggle: Rc<Cell<Option<Signal<bool>>>> = Rc::new(Cell::new(None));
    let same_outer = Rc::new(Cell::new(0u32));
    let same_inner = Rc::new(Cell::new(0u32));
    let ss = Rc::clone(&same_slot);
    let st = Rc::clone(&same_toggle);
    let so = Rc::clone(&same_outer);
    let si = Rc::clone(&same_inner);
    let identical_opts = VisibilityOptions::new().threshold(0.25).once(true);
    let mut surf_id = ReactiveSurface::new(SurfaceId::ROOT, move || {
        let nr = use_node_ref();
        let show = Signal::new(true);
        *ss.borrow_mut() = Some(nr);
        st.set(Some(show));
        let so = Rc::clone(&so);
        let si = Rc::clone(&si);
        Node::new()
            .node_ref(nr)
            .on_visible_with(identical_opts, move |_| so.set(so.get() + 1))
            .when(
                move || show.get(),
                move || {
                    let si = Rc::clone(&si);
                    nativeview_view::on_visible_with(identical_opts, move |_| si.set(si.get() + 1))
                },
            )
    });
    surf_id.reconcile(FrameId(1));
    let sid = surf_id.run_in_runtime(|| same_slot.borrow().expect("nr").get().expect("mounted"));
    batch.clear();
    batch.push_visibility(VisibilityEventInput {
        surface: SurfaceId::ROOT, node: sid, timestamp: TimestampUs(10),
        visible: true, ratio: 0.5, visible_width: 50.0, visible_height: 50.0, initial: true,
    });
    surf_id.dispatch_events(batch.as_validated());
    assert_eq!((same_inner.get(), same_outer.get()), (1, 0));

    // Unmount inner identical-option owner -> `VisibilityObserver` MUST appear in ChangeSet!
    surf_id.run_in_runtime(|| same_toggle.get().expect("sig").set(false));
    let pop_changes = surf_id.reconcile(FrameId(2));
    let vis_dirty = pop_changes.visibility_observer_dirty.contains(&sid);
    assert!(vis_dirty, "LIFO pop between identical-option owners must dirty VisibilityObserver");

    // Backend re-emits after reset -> outer identical-option `once` fires strictly once!
    batch.clear();
    batch.push_visibility(VisibilityEventInput {
        surface: SurfaceId::ROOT, node: sid, timestamp: TimestampUs(11),
        visible: true, ratio: 0.5, visible_width: 50.0, visible_height: 50.0, initial: true,
    });
    batch.push_visibility(VisibilityEventInput {
        surface: SurfaceId::ROOT, node: sid, timestamp: TimestampUs(12),
        visible: true, ratio: 0.5, visible_width: 50.0, visible_height: 50.0, initial: false,
    });
    surf_id.dispatch_events(batch.as_validated());
    assert_eq!((same_inner.get(), same_outer.get()), (1, 1));
}

#[test]
fn paste_visibility_and_native_intersection_zero_alloc_with_positive_control() {
    register_core_tables();
    // Positive control: proves `count_allocs` observes real heap allocations.
    let (_probe, pos_allocs) = count_allocs(|| vec![1u8; 64]);
    assert!(pos_allocs > 0, "positive control must record allocations");

    let node_slot: Rc<RefCell<Option<NodeRef>>> = Rc::new(RefCell::new(None));
    let seen_len = Rc::new(Cell::new(0usize));
    let seen_vis = Rc::new(Cell::new(0u32));

    let sl = Rc::clone(&seen_len);
    let sv = Rc::clone(&seen_vis);
    let ns = Rc::clone(&node_slot);
    let mut surface = ReactiveSurface::new(SurfaceId::ROOT, move || {
        let nr = use_node_ref();
        *ns.borrow_mut() = Some(nr);
        let sl = Rc::clone(&sl);
        let sv = Rc::clone(&sv);
        Node::new()
            .node_ref(nr)
            .on_paste(move |cx| {
                if let Some(p) = cx.paste_payload() {
                    let mut total = p.text().map_or(0, str::len);
                    if let Some(san) = p.html_sanitized() {
                        total += san.len();
                    }
                    for f in p.files() {
                        total += f.bytes.len();
                    }
                    sl.set(sl.get() + total);
                }
            })
            .on_visible(move |cx| {
                if cx.is_visible() == Some(true) {
                    sv.set(sv.get() + 1);
                }
            })
    });
    surface.reconcile(FrameId(1));
    let nid = surface
        .run_in_runtime(|| node_slot.borrow().expect("ref").get())
        .expect("mounted");

    let img = [1u8, 2, 3, 4];
    let files = [PasteFileInput { name: "a.png", mime: "image/png", bytes: &img }];
    let clean_html = "<p><a href=\"https://example.com/a\" title=\"ok\">clean</a></p>";
    let mut batch = EventBatchBuf::with_capacity(4, 512);
    // Warm serialization once.
    batch
        .try_push_paste(PasteEventInput {
            surface: SurfaceId::ROOT,
            node: nid,
            timestamp: TimestampUs(1),
            text: Some("abc"),
            html: Some(clean_html),
            files: &files,
            truncated: false,
            flags: EventFlags::EMPTY,
        })
        .expect("push paste");
    batch.push_visibility(VisibilityEventInput {
        surface: SurfaceId::ROOT,
        node: nid,
        timestamp: TimestampUs(2),
        visible: true,
        ratio: 1.0,
        visible_width: 100.0,
        visible_height: 50.0,
        initial: false,
    });
    surface.dispatch_events(batch.as_validated());

    // 1. Steady-state paste serialization into a warm EventBatchBuf -> 0 allocs!
    let ((), ser_allocs) = count_allocs(|| {
        for _ in 0..8 {
            batch.clear();
            let _ = batch.try_push_paste(PasteEventInput {
                surface: SurfaceId::ROOT,
                node: nid,
                timestamp: TimestampUs(1),
                text: Some("abc"),
                html: Some(clean_html),
                files: &files,
                truncated: false,
                flags: EventFlags::EMPTY,
            });
            batch.push_visibility(VisibilityEventInput {
                surface: SurfaceId::ROOT,
                node: nid,
                timestamp: TimestampUs(2),
                visible: true,
                ratio: 1.0,
                visible_width: 100.0,
                visible_height: 50.0,
                initial: false,
            });
        }
    });
    assert_eq!(ser_allocs, 0, "steady-state paste + visibility serialization must be 0-alloc");

    // 2. Steady-state dispatch + clean-HTML sanitization with attributes -> 0 allocs!
    let ((), dispatch_allocs) = count_allocs(|| {
        for _ in 0..8 {
            surface.dispatch_events(batch.as_validated());
        }
    });
    assert_eq!(dispatch_allocs, 0, "steady-state paste + visibility dispatch must be 0-alloc");
    assert_eq!(seen_vis.get(), 9);
    assert!(seen_len.get() > 0);

    // 3. Steady-state native LaidOutScene intersection + scroll evaluation -> 0 allocs!
    let mut store = NodeStore::new();
    let mut ch = ChangeSet::default();
    let sc = {
        let mut tx = store.tx();
        tx.edit::<Layout>(NodeId::ROOT)
            .width(Length::points(300.0))
            .height(Length::points(200.0))
            .flex_direction(FlexDirection::Column);
        let sc = tx.create();
        let spacer = tx.create();
        let card = tx.create();
        tx.edit::<Layout>(sc)
            .width(Length::points(300.0))
            .height(Length::points(200.0))
            .flex_direction(FlexDirection::Column);
        tx.edit::<Visual>(sc).overflow_y(Overflow::Scroll);
        tx.edit::<Scroll>(sc).axes(ScrollAxes::Vertical);
        tx.edit::<Layout>(spacer)
            .width(Length::points(300.0))
            .height(Length::points(240.0))
            .flex_shrink(0.0);
        tx.edit::<Layout>(card)
            .width(Length::points(300.0))
            .height(Length::points(100.0))
            .flex_shrink(0.0)
            .listeners(EventSet::one(LayoutEvent::Visibility));
        tx.set_children(sc, &[spacer, card]);
        tx.set_children(NodeId::ROOT, &[sc]);
        tx.commit_into(&mut ch);
        sc
    };
    let mut backend = HeadlessBackend::new();
    backend.set_viewport(SurfaceId::ROOT, Viewport { width: 300.0, height: 200.0, scale_factor: 1.0 });
    backend.commit(&store, &ch).expect("commit headless scene");
    let mut vis_out = EventBatchBuf::with_capacity(4, 0);
    backend.set_scroll_offset(sc, 0.0, 120.0);
    let entered = backend
        .scene_mut()
        .push_visibility_events(&store, SurfaceId::ROOT, TimestampUs(2), &mut vis_out);
    assert_eq!(entered, 1, "scrolling card into viewport must emit visibility enter");

    let ((), native_vis_allocs) = count_allocs(|| {
        for step in 0..6 {
            let y = if step % 2 == 0 { 0.0 } else { 120.0 };
            backend.set_scroll_offset(sc, 0.0, y);
            vis_out.clear();
            let emitted = backend.scene_mut().push_visibility_events(
                &store,
                SurfaceId::ROOT,
                TimestampUs(3 + step),
                &mut vis_out,
            );
            assert_eq!(emitted, 1);
        }
    });
    assert_eq!(native_vis_allocs, 0, "steady-state native scroll + visibility pass must be 0-alloc");
}
