//! Pass 4 TDD regressions for `menu` hover-back cleared-child root dispatch (P2-1),
//! synchronous sibling submenu switching & corridor preemption on direct `open_cb` press (P2-2).

use std::cell::{Cell, RefCell};
use std::rc::Rc;

use nativeview_abi::{
    EventBatchBuf, EventFlags, FrameId, InteractionEvent, KeyEventInput, KeyOutcome,
    PointerEventInput, SurfaceId, TimestampUs, NV_POINTER_TYPE_MOUSE,
};
use nativeview_backend_headless::HeadlessBackend;
use nativeview_interop::traits::{Locale, TraitOverrides};
use nativeview_reactive::Signal;
use nativeview_tables::TestIdExt;
use nativeview_view::{AnyView, ChildrenFn, Prop, ReactiveSurface, Text, TraitScope};

use crate::menu::sub::MenuLevel;
use crate::menu::{Content, Item, Root, Sub, SubContent, SubTrigger, Trigger};

fn mouse_at(
    node: nativeview_abi::NodeId,
    event: InteractionEvent,
    x: f32,
    y: f32,
    ts: u64,
) -> PointerEventInput {
    PointerEventInput {
        pointer_type: NV_POINTER_TYPE_MOUSE,
        ..PointerEventInput::at(SurfaceId::ROOT, node, TimestampUs(ts), event, x, y)
    }
}

fn key_ev(
    node: nativeview_abi::NodeId,
    key: &'static str,
    flags: EventFlags,
    ts: u64,
) -> KeyEventInput<'static> {
    KeyEventInput {
        surface: SurfaceId::ROOT,
        node,
        timestamp: TimestampUs(ts),
        key,
        code: key,
        flags,
        key_code: 0,
    }
}

/// P2-1 regression: after hovering back onto `trig-b` (closing grandchild `cont-c` and clearing
/// `cont-b`'s highlight), (a) dirty roving re-sync inside `cont-b` must NOT resurrect `b-1`'s
/// highlight, (b) `Shift+Space` / repeat keys on `m-root` must stay no-ops, (c) `Enter`, `" "`,
/// `"Space"`, and `open_key` dispatched to `m-root` (LTR & RTL) must focus `b-1` WITHOUT invoking
/// `b-1`'s `on_select`, and (d) a subsequent `Enter` once focused activates `b-1`.
#[test]
fn menu_hover_back_cleared_child_root_dispatch_focuses_without_activating_and_resists_resync() {
    for (lang, open_key) in [("en", "ArrowRight"), ("ar", "ArrowLeft")] {
        let b1_hits = Rc::new(Cell::new(0u32));
        let b1_view = Rc::clone(&b1_hits);
        let extra_dis_slot: Rc<RefCell<Option<Signal<bool>>>> = Rc::default();
        let extra_view = Rc::clone(&extra_dis_slot);
        let sub_b_lvl_slot: Rc<RefCell<Option<MenuLevel>>> = Rc::default();
        let sub_b_view = Rc::clone(&sub_b_lvl_slot);

        let mut surface = ReactiveSurface::new(SurfaceId::ROOT, move || {
            let hits = Rc::clone(&b1_view);
            let extra_dis = Signal::new(false);
            *extra_view.borrow_mut() = Some(extra_dis);
            let sub_b_cap = Rc::clone(&sub_b_view);
            let mut ov = TraitOverrides::new();
            ov.set::<Locale>(Locale::new(lang));
            TraitScope::new(
                ov,
                Root::builder()
                    .default_open(true)
                    .children(AnyView::new((
                        Trigger::builder()
                            .test_id("m-trig")
                            .children(AnyView::new(Text("Open")))
                            .build(),
                        Content::builder()
                            .test_id("m-root")
                            .children(ChildrenFn::new(move || {
                                let hits_b = Rc::clone(&hits);
                                let sub_b_cap = Rc::clone(&sub_b_cap);
                                AnyView::new(
                                    Sub::builder()
                                        .id("sub-b")
                                        .children(AnyView::new((
                                            SubTrigger::builder()
                                                .test_id("trig-b")
                                                .children(AnyView::new(Text("B")))
                                                .build(),
                                            SubContent::builder()
                                                .test_id("cont-b")
                                                .children(ChildrenFn::new(move || {
                                                    *sub_b_cap.borrow_mut() =
                                                        nativeview_reactive::try_use_context::<MenuLevel>();
                                                    let hb = Rc::clone(&hits_b);
                                                    AnyView::new((
                                                        Item::builder()
                                                            .test_id("b-1")
                                                            .on_select(move |()| hb.set(hb.get() + 1))
                                                            .children(AnyView::new(Text("B1")))
                                                            .build(),
                                                        Item::builder()
                                                            .test_id("b-extra")
                                                            .disabled(Prop::Derived(Box::new(move || {
                                                                extra_dis.get()
                                                            })))
                                                            .children(AnyView::new(Text("Extra")))
                                                            .build(),
                                                        Sub::builder()
                                                            .id("sub-c")
                                                            .children(AnyView::new((
                                                                SubTrigger::builder()
                                                                    .test_id("trig-c")
                                                                    .children(AnyView::new(Text("C")))
                                                                    .build(),
                                                                SubContent::builder()
                                                                    .test_id("cont-c")
                                                                    .children(ChildrenFn::new(|| {
                                                                        AnyView::new(
                                                                            Item::builder()
                                                                                .test_id("c-1")
                                                                                .children(AnyView::new(Text("C1")))
                                                                                .build(),
                                                                        )
                                                                    }))
                                                                    .build(),
                                                            )))
                                                            .build(),
                                                    ))
                                                }))
                                                .build(),
                                        )))
                                        .build(),
                                )
                            }))
                            .build(),
                    )))
                    .build(),
            )
        });
        let mut headless = HeadlessBackend::new();
        let mut frame = 1u64;
        surface.commit_to(FrameId(frame), &mut headless).unwrap();

        let hover = |s: &mut ReactiveSurface, h: &mut HeadlessBackend, f: &mut u64, tid: &str| {
            let n = s.store().get_by_test_id(tid).unwrap();
            let mut b = EventBatchBuf::new();
            b.push_pointer(mouse_at(n, InteractionEvent::PointerEnter, 0.0, 0.0, *f + 1));
            s.dispatch_events(b.as_validated());
            *f += 1;
            s.commit_to(FrameId(*f), h).unwrap();
        };
        let send_root = |s: &mut ReactiveSurface,
                         h: &mut HeadlessBackend,
                         f: &mut u64,
                         key: &'static str,
                         flags: EventFlags| {
            let n = s.store().get_by_test_id("m-root").unwrap();
            let mut b = EventBatchBuf::new();
            b.push_key(InteractionEvent::KeyDown, key_ev(n, key, flags, *f + 1));
            s.dispatch_events(b.as_validated());
            let out = s.take_key_outcome();
            *f += 1;
            s.commit_to(FrameId(*f), h).unwrap();
            out
        };

        hover(&mut surface, &mut headless, &mut frame, "trig-b");
        hover(&mut surface, &mut headless, &mut frame, "trig-c");
        hover(&mut surface, &mut headless, &mut frame, "trig-b");
        let sub_b_lvl = sub_b_lvl_slot.borrow().clone().unwrap();
        let extra_dis = extra_dis_slot.borrow().unwrap();

        // Dirty re-sync inside cont-b must NOT resurrect b-1's highlight while cleared.
        surface.run_in_runtime(|| {
            let _ = extra_dis.try_set(true);
        });
        frame += 1;
        surface.commit_to(FrameId(frame), &mut headless).unwrap();
        surface.run_in_runtime(|| {
            assert!(
                !sub_b_lvl.kbd.is_active_id("b-1"),
                "{lang}: dirty re-sync after hover-back must not resurrect b-1 highlight"
            );
        });

        // Shift+Space and repeat Enter/open_key on m-root must leave cont-b cleared & unactivated.
        for (k, fl) in [
            (" ", EventFlags::MOD_SHIFT),
            ("Space", EventFlags::MOD_SHIFT),
            ("Enter", EventFlags::MOD_REPEAT),
            (open_key, EventFlags::MOD_REPEAT),
        ] {
            assert_eq!(send_root(&mut surface, &mut headless, &mut frame, k, fl), KeyOutcome::DefaultPrevented);
            assert_eq!(b1_hits.get(), 0, "{lang}: {k:?} ({fl:?}) must not activate b-1");
            surface.run_in_runtime(|| {
                assert!(!sub_b_lvl.kbd.is_active_id("b-1"), "{lang}: {k:?} ({fl:?}) must keep cont-b cleared");
            });
        }

        // Fresh Enter / " " / "Space" / open_key on m-root each focus b-1 WITHOUT activating b-1.
        for key in ["Enter", " ", "Space", open_key] {
            hover(&mut surface, &mut headless, &mut frame, "trig-c");
            hover(&mut surface, &mut headless, &mut frame, "trig-b");
            surface.run_in_runtime(|| {
                assert!(!sub_b_lvl.kbd.is_active_id("b-1"));
            });
            assert_eq!(
                send_root(&mut surface, &mut headless, &mut frame, key, EventFlags::EMPTY),
                KeyOutcome::DefaultPrevented,
                "{lang}: {key:?} on m-root must be consumed"
            );
            assert_eq!(b1_hits.get(), 0, "{lang}: {key:?} on cleared cont-b must focus b-1, NOT activate it");
            surface.run_in_runtime(|| {
                assert!(
                    sub_b_lvl.kbd.is_active_id("b-1"),
                    "{lang}: {key:?} on cleared cont-b must focus b-1"
                );
            });
        }

        // Now that b-1 IS active, a second Enter activates b-1 cleanly.
        assert_eq!(
            send_root(&mut surface, &mut headless, &mut frame, "Enter", EventFlags::EMPTY),
            KeyOutcome::DefaultPrevented
        );
        assert_eq!(b1_hits.get(), 1, "{lang}: second Enter after focusing b-1 must activate b-1");
    }
}

/// P2-2 regression:
/// - Repro A: in `FlushMode::Manual`, switching from open `sub-a` to sibling `sub-b` (via hover or
///   keyboard) and dispatching `KeyDown("Enter", m-root)` in the SAME batch before flush must
///   NEVER activate `a-1`.
/// - Repro B: activating sibling `trig-b` via touch/a11y press (`open_cb`) while `sub-a`'s hover
///   corridor has a pending leaf `c` must cancel `parent.corridor` & `pending` so dwell never
///   closes `sub-b`.
#[test]
fn menu_sibling_switch_same_batch_and_press_preempts_active_corridor() {
    let a_hits = Rc::new(Cell::new(0u32));
    let a_view = Rc::clone(&a_hits);
    let root_lvl_slot: Rc<RefCell<Option<MenuLevel>>> = Rc::default();
    let root_view = Rc::clone(&root_lvl_slot);

    let mut surface = ReactiveSurface::new(SurfaceId::ROOT, move || {
        let ha = Rc::clone(&a_view);
        let rcap = Rc::clone(&root_view);
        Root::builder()
            .default_open(true)
            .children(AnyView::new((
                Trigger::builder()
                    .test_id("m-trig")
                    .children(AnyView::new(Text("Open")))
                    .build(),
                Content::builder()
                    .test_id("m-root")
                    .children(ChildrenFn::new(move || {
                        *rcap.borrow_mut() = nativeview_reactive::try_use_context::<MenuLevel>();
                        let ha = Rc::clone(&ha);
                        AnyView::new((
                            Sub::builder()
                                .id("sub-a")
                                .children(AnyView::new((
                                    SubTrigger::builder()
                                        .test_id("trig-a")
                                        .children(AnyView::new(Text("A")))
                                        .build(),
                                    SubContent::builder()
                                        .test_id("cont-a")
                                        .children(ChildrenFn::new(move || {
                                            let ha2 = Rc::clone(&ha);
                                            AnyView::new(
                                                Item::builder()
                                                    .test_id("a-1")
                                                    .on_select(move |()| ha2.set(ha2.get() + 1))
                                                    .children(AnyView::new(Text("A1")))
                                                    .build(),
                                            )
                                        }))
                                        .build(),
                                )))
                                .build(),
                            Sub::builder()
                                .id("sub-b")
                                .children(AnyView::new((
                                    SubTrigger::builder()
                                        .test_id("trig-b")
                                        .children(AnyView::new(Text("B")))
                                        .build(),
                                    SubContent::builder()
                                        .test_id("cont-b")
                                        .children(ChildrenFn::new(|| {
                                            AnyView::new(
                                                Item::builder()
                                                    .test_id("b-1")
                                                    .children(AnyView::new(Text("B1")))
                                                    .build(),
                                            )
                                        }))
                                        .build(),
                                )))
                                .build(),
                            Item::builder()
                                .test_id("leaf-c")
                                .children(AnyView::new(Text("C")))
                                .build(),
                        ))
                    }))
                    .build(),
            )))
            .build()
    });
    let mut headless = HeadlessBackend::new();
    let mut frame = 1u64;
    surface.commit_to(FrameId(frame), &mut headless).unwrap();

    // Repro A (hover switch + Enter in same batch, then key switch + Enter in same batch).
    for use_key in [false, true] {
        let trig_a = surface.store().get_by_test_id("trig-a").unwrap();
        let mut b = EventBatchBuf::new();
        b.push_pointer(mouse_at(trig_a, InteractionEvent::PointerEnter, 10.0, 10.0, frame + 1));
        surface.dispatch_events(b.as_validated());
        frame += 1;
        surface.commit_to(FrameId(frame), &mut headless).unwrap();
        assert!(surface.store().find_by_test_id("cont-a").is_some());

        let trig_b = surface.store().get_by_test_id("trig-b").unwrap();
        let m_root = surface.store().get_by_test_id("m-root").unwrap();
        let mut b = EventBatchBuf::new();
        if use_key {
            b.push_key(InteractionEvent::KeyDown, key_ev(trig_b, "ArrowRight", EventFlags::EMPTY, frame + 2));
        } else {
            b.push_pointer(mouse_at(trig_b, InteractionEvent::PointerEnter, 10.0, 40.0, frame + 2));
        }
        b.push_key(InteractionEvent::KeyDown, key_ev(m_root, "Enter", EventFlags::EMPTY, frame + 3));
        surface.dispatch_events(b.as_validated());
        frame += 1;
        surface.commit_to(FrameId(frame), &mut headless).unwrap();
        assert_eq!(
            a_hits.get(),
            0,
            "same-batch switch (use_key={use_key}) + Enter must NEVER activate old sub-a's a-1"
        );
        assert!(surface.store().find_by_test_id("cont-b").is_some());
        assert!(surface.store().find_by_test_id("cont-a").is_none());
    }

    // Repro B (overlays): open sub-a, arm corridor with pending leaf-c, then fire touch Press on
    // trig-b (`open_cb`) -> corridor & pending must be canceled so dwell never closes sub-b!
    #[cfg(feature = "overlays")]
    {
        use nativeview_abi::{LayoutEventInput, NV_POINTER_TYPE_TOUCH};
        let trig_a = surface.store().get_by_test_id("trig-a").unwrap();
        let trig_b = surface.store().get_by_test_id("trig-b").unwrap();
        let leaf_c = surface.store().get_by_test_id("leaf-c").unwrap();
        let mut b = EventBatchBuf::new();
        b.push_pointer(mouse_at(trig_a, InteractionEvent::PointerEnter, 100.0, 116.0, 10_000));
        surface.dispatch_events(b.as_validated());
        frame += 1;
        surface.commit_to(FrameId(frame), &mut headless).unwrap();
        let cont_a = surface.store().get_by_test_id("cont-a").unwrap();

        let mut b = EventBatchBuf::new();
        for (node, x, width, height) in [(trig_a, 40.0, 160.0, 32.0), (cont_a, 204.0, 160.0, 160.0)] {
            b.push_layout(LayoutEventInput {
                surface: SurfaceId::ROOT,
                node,
                timestamp: TimestampUs(11_000),
                x,
                y: 100.0,
                width,
                height,
            });
        }
        surface.dispatch_events(b.as_validated());
        frame += 1;
        surface.commit_to(FrameId(frame), &mut headless).unwrap();

        let mut b = EventBatchBuf::new();
        b.push_pointer(mouse_at(trig_a, InteractionEvent::PointerLeave, 140.0, 132.0, 12_000));
        b.push_pointer(mouse_at(leaf_c, InteractionEvent::PointerEnter, 152.0, 142.0, 14_000));
        surface.dispatch_events(b.as_validated());
        let root_lvl = root_lvl_slot.borrow().clone().unwrap();
        surface.run_in_runtime(|| {
            assert!(root_lvl.corridor.is_active());
            assert!(root_lvl.pending.borrow().is_some());
        });

        // Touch/a11y press (TOUCH PointerDown + PointerUp + Press) fires Pressable::on_press
        // (`open_cb`) without hitting the mouse-only `on_item_down` path.
        let mut b = EventBatchBuf::new();
        b.push_pointer(PointerEventInput {
            pointer_type: NV_POINTER_TYPE_TOUCH,
            pointer_id: 2,
            ..PointerEventInput::at(SurfaceId::ROOT, trig_b, TimestampUs(15_000), InteractionEvent::PointerDown, 80.0, 150.0)
        });
        b.push_pointer(PointerEventInput {
            pointer_type: NV_POINTER_TYPE_TOUCH,
            pointer_id: 2,
            ..PointerEventInput::at(SurfaceId::ROOT, trig_b, TimestampUs(16_000), InteractionEvent::PointerUp, 80.0, 150.0)
        });
        b.push_press(SurfaceId::ROOT, trig_b, TimestampUs(16_000), 80.0, 150.0);
        surface.dispatch_events(b.as_validated());
        frame += 1;
        surface.commit_to(FrameId(frame), &mut headless).unwrap();
        assert!(surface.store().find_by_test_id("cont-b").is_some(), "touch press opens sub-b");
        surface.run_in_runtime(|| {
            assert!(!root_lvl.corridor.is_active(), "open_cb press must cancel parent corridor");
            assert!(root_lvl.pending.borrow().is_none(), "open_cb press must clear parent pending");
        });
        std::thread::sleep(std::time::Duration::from_millis(360));
        let _ = surface.poll_work(std::task::Waker::noop());
        frame += 1;
        surface.commit_to(FrameId(frame), &mut headless).unwrap();
        assert!(
            surface.store().find_by_test_id("cont-b").is_some(),
            "old sub-a dwell timer must NOT close sub-b after touch press"
        );
    }
}

/// P1-1 regression: switching from `sub-a` to sibling `sub-b` must survive host focus return
/// (`Focus(trig-a)`) across ALL 4 interleaved sequences:
/// 1. `PointerDown(trig-b)` inside `sub-a`'s corridor + `Press(trig-b)` -> commit -> `Focus(trig-a)`
/// 2. `PointerEnter(trig-b)` + `Focus(trig-b)` -> commit -> `Focus(trig-a)`
/// 3. `PointerEnter(trig-b)` + `KeyDown("ArrowDown", m-root)` -> commit -> `Focus(trig-a)`
/// 4. `PointerEnter(trig-b)` -> commit -> `Focus(b-1)` -> `Focus(trig-a)`
///
/// Followed by verifying a subsequent deliberate `Focus(trig-a)` DOES close `sub-b`.
#[test]
fn menu_sibling_switch_focus_return_survives_all_interleaved_sequences() {
    let build = || {
        let mut s = ReactiveSurface::new(SurfaceId::ROOT, || {
            Root::builder()
                .default_open(true)
                .children(AnyView::new((
                    Trigger::builder().test_id("m-trig").children(AnyView::new(Text("Open"))).build(),
                    Content::builder()
                        .test_id("m-root")
                        .children(ChildrenFn::new(|| {
                            AnyView::new((
                                Sub::builder()
                                    .id("sub-a")
                                    .children(AnyView::new((
                                        SubTrigger::builder().test_id("trig-a").children(AnyView::new(Text("A"))).build(),
                                        SubContent::builder()
                                            .test_id("cont-a")
                                            .children(ChildrenFn::new(|| {
                                                AnyView::new(Item::builder().test_id("a-1").children(AnyView::new(Text("A1"))).build())
                                            }))
                                            .build(),
                                    )))
                                    .build(),
                                Sub::builder()
                                    .id("sub-b")
                                    .children(AnyView::new((
                                        SubTrigger::builder().test_id("trig-b").children(AnyView::new(Text("B"))).build(),
                                        SubContent::builder()
                                            .test_id("cont-b")
                                            .children(ChildrenFn::new(|| {
                                                AnyView::new(Item::builder().test_id("b-1").children(AnyView::new(Text("B1"))).build())
                                            }))
                                            .build(),
                                    )))
                                    .build(),
                            ))
                        }))
                        .build(),
                )))
                .build()
        });
        let mut h = HeadlessBackend::new();
        s.commit_to(FrameId(1), &mut h).unwrap();
        let trig_a = s.store().get_by_test_id("trig-a").unwrap();
        let mut b = EventBatchBuf::new();
        b.push_pointer(mouse_at(trig_a, InteractionEvent::PointerEnter, 100.0, 116.0, 10));
        s.dispatch_events(b.as_validated());
        s.commit_to(FrameId(2), &mut h).unwrap();
        assert!(s.store().find_by_test_id("cont-a").is_some());
        (s, h)
    };

    for seq in ["down_press", "enter_focus_b", "enter_keydown", "enter_focus_b1"] {
        let (mut s, mut h) = build();
        let mut f = 2u64;
        let trig_a = s.store().get_by_test_id("trig-a").unwrap();
        let trig_b = s.store().get_by_test_id("trig-b").unwrap();
        let m_root = s.store().get_by_test_id("m-root").unwrap();

        match seq {
            "down_press" => {
                #[cfg(feature = "overlays")]
                {
                    use nativeview_abi::LayoutEventInput;
                    let cont_a = s.store().get_by_test_id("cont-a").unwrap();
                    let mut b = EventBatchBuf::new();
                    for (node, x, w, ht) in [(trig_a, 40.0, 160.0, 32.0), (cont_a, 204.0, 160.0, 160.0)] {
                        b.push_layout(LayoutEventInput {
                            surface: SurfaceId::ROOT, node, timestamp: TimestampUs(20), x, y: 100.0, width: w, height: ht,
                        });
                    }
                    s.dispatch_events(b.as_validated());
                    f += 1;
                    s.commit_to(FrameId(f), &mut h).unwrap();
                    let mut b = EventBatchBuf::new();
                    b.push_pointer(mouse_at(trig_a, InteractionEvent::PointerLeave, 140.0, 132.0, 30));
                    b.push_pointer(mouse_at(trig_b, InteractionEvent::PointerEnter, 152.0, 142.0, 40));
                    s.dispatch_events(b.as_validated());
                }
                let mut b = EventBatchBuf::new();
                b.push_pointer(mouse_at(trig_b, InteractionEvent::PointerDown, 152.0, 142.0, 50));
                b.push_pointer(mouse_at(trig_b, InteractionEvent::PointerUp, 152.0, 142.0, 51));
                b.push_press(SurfaceId::ROOT, trig_b, TimestampUs(51), 152.0, 142.0);
                s.dispatch_events(b.as_validated());
                let _ = s.poll_work(std::task::Waker::noop());
                f += 1;
                s.commit_to(FrameId(f), &mut h).unwrap();
            }
            "enter_focus_b" => {
                let mut b = EventBatchBuf::new();
                b.push_pointer(mouse_at(trig_b, InteractionEvent::PointerEnter, 80.0, 150.0, 30));
                b.push_focus(SurfaceId::ROOT, trig_b, TimestampUs(31));
                s.dispatch_events(b.as_validated());
                f += 1;
                s.commit_to(FrameId(f), &mut h).unwrap();
            }
            "enter_keydown" => {
                let mut b = EventBatchBuf::new();
                b.push_pointer(mouse_at(trig_b, InteractionEvent::PointerEnter, 80.0, 150.0, 30));
                b.push_key(InteractionEvent::KeyDown, key_ev(m_root, "ArrowDown", EventFlags::EMPTY, 31));
                s.dispatch_events(b.as_validated());
                f += 1;
                s.commit_to(FrameId(f), &mut h).unwrap();
            }
            "enter_focus_b1" => {
                let mut b = EventBatchBuf::new();
                b.push_pointer(mouse_at(trig_b, InteractionEvent::PointerEnter, 80.0, 150.0, 30));
                s.dispatch_events(b.as_validated());
                f += 1;
                s.commit_to(FrameId(f), &mut h).unwrap();
                let b1 = s.store().get_by_test_id("b-1").unwrap();
                let mut b = EventBatchBuf::new();
                b.push_focus(SurfaceId::ROOT, b1, TimestampUs(35));
                s.dispatch_events(b.as_validated());
                f += 1;
                s.commit_to(FrameId(f), &mut h).unwrap();
            }
            _ => unreachable!(),
        }
        assert!(s.store().find_by_test_id("cont-b").is_some(), "{seq}: cont-b opened");

        // Simulated panel-teardown Focus(trig-a): must be ignored ONCE so cont-b stays open!
        let mut b = EventBatchBuf::new();
        b.push_focus(SurfaceId::ROOT, trig_a, TimestampUs(60));
        s.dispatch_events(b.as_validated());
        f += 1;
        s.commit_to(FrameId(f), &mut h).unwrap();
        assert!(
            s.store().find_by_test_id("cont-b").is_some(),
            "P1-1 ({seq}): Focus(trig-a) from unmounted cont-a must NOT close cont-b"
        );

        // A second deliberate Focus(trig-a) IS real navigation and closes cont-b.
        let mut b = EventBatchBuf::new();
        b.push_focus(SurfaceId::ROOT, trig_a, TimestampUs(70));
        s.dispatch_events(b.as_validated());
        f += 1;
        s.commit_to(FrameId(f), &mut h).unwrap();
        assert!(
            s.store().find_by_test_id("cont-b").is_none(),
            "P1-1 ({seq}): subsequent deliberate Focus(trig-a) must close cont-b"
        );
    }
}

/// P3-1 + P3-2 regressions:
/// - P3-1: `close_active_child_descendants` clears `auto_focus_pending` so async-mounted items
///   never steal focus back into a hover-back-cleared submenu.
/// - P3-2: `Enter`/`Space`/`open_key` on a cleared submenu whose items are all disabled notifies
///   `"{sid}-content"` matching `open_submenu_now`.
#[test]
fn hover_back_clears_auto_focus_pending_and_all_disabled_cleared_child_focuses_content() {
    use nativeview_reactive::{Callback, LocalSignal, ReactiveRuntime, provide_context};
    use crate::focus::{FocusScope, current_focused_id};
    use crate::menu::sub_kbd::ActiveChildSub;

    let rt = ReactiveRuntime::new();
    rt.run(|| {
        provide_context(LocalSignal::new(FocusScope::new()));

        // P3-1: empty async submenu -> focus_first arms auto_focus_pending -> hover-back clears it ->
        // late async item registration must NOT steal focus away from `trig-b`.
        let root = MenuLevel::new();
        let child = MenuLevel::with_parent(Some(&root));
        let child_open = LocalSignal::new(true);
        root.kbd.register_item("trig-b".to_owned(), false, true, Callback::new(|()| {}));
        root.kbd.set_active_child(Some(ActiveChildSub {
            id: "sub-b".to_owned(),
            open: child_open,
            level: child.clone(),
            parent_trigger_id: Some("trig-b".to_owned()),
        }));
        assert!(child.kbd.focus_first().is_none());
        root.kbd.close_active_child_descendants("sub-b");
        assert_eq!(current_focused_id().as_deref(), Some("trig-b"));
        child.kbd.register_item("async-1".to_owned(), false, false, Callback::new(|()| {}));
        assert_eq!(
            current_focused_id().as_deref(),
            Some("trig-b"),
            "P3-1: async item must NOT steal focus after hover-back cleared child"
        );

        // P3-2: all-disabled cleared child -> Enter / " " / "Space" / open_key focuses `sub-d-content`.
        let child_dis = MenuLevel::with_parent(Some(&root));
        let child_dis_open = LocalSignal::new(true);
        child_dis.kbd.register_item("d-1".to_owned(), true, false, Callback::new(|()| {}));
        root.kbd.set_active_child(Some(ActiveChildSub {
            id: "sub-d".to_owned(),
            open: child_dis_open,
            level: child_dis.clone(),
            parent_trigger_id: Some("trig-b".to_owned()),
        }));
        for key in ["Enter", " ", "Space", "ArrowRight"] {
            root.kbd.close_active_child_descendants("sub-d");
            assert_eq!(current_focused_id().as_deref(), Some("trig-b"));
            assert!(root.kbd.dispatch_root_content_key(key, false, false, false));
            assert_eq!(
                current_focused_id().as_deref(),
                Some("sub-d-content"),
                "P3-2: {key:?} on cleared all-disabled child must notify sub-d-content"
            );
        }
    });
}
