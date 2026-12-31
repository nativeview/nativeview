//! TDD regression tests for `menu::{SubTrigger, SubContent, Item}` keyboard activation,
//! disabled-leaf corridor isolation, and same-batch leaf-hover close synchronization.

use std::cell::Cell;
use std::rc::Rc;

use nativeview_abi::{
    EventBatchBuf, EventFlags, FrameId, InteractionEvent, KeyEventInput, KeyOutcome,
    PointerEventInput, SurfaceId, TimestampUs, NV_POINTER_TYPE_MOUSE,
};
use nativeview_backend_headless::HeadlessBackend;
use nativeview_interop::traits::{Locale, TraitOverrides};
use nativeview_reactive::Signal;
use nativeview_tables::TestIdExt;
use nativeview_tables::tables::Interaction;
use nativeview_view::{AnyModifier, AnyView, ChildrenFn, ModifierList, Node, Prop, ReactiveSurface, Text, TraitScope, TypedEventModifier};

use crate::menu::{
    Content, Item, Root, Sub, SubContent, SubTrigger, Trigger, attach_leaf_corridor_modifiers,
};

fn mouse_ev_at(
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

fn mouse_ev(node: nativeview_abi::NodeId, event: InteractionEvent, ts: u64) -> PointerEventInput {
    mouse_ev_at(node, event, 0.0, 0.0, ts)
}

/// P1-1 regression: `Enter`, `" "`, and `"Space"` on `menu::SubTrigger` (whether grandchild is
/// open, post hover-back, single submenu open, disabled trigger, `Shift+Space`, or held repeat)
/// must NEVER bubble into `Content`/`SubContent` and activate a child/grandchild leaf (LTR & RTL).
#[test]
fn sub_trigger_enter_and_space_close_grandchild_and_focus_without_activating_ltr_and_rtl() {
    for (lang, open_key) in [("en", "ArrowRight"), ("ar", "ArrowLeft")] {
        let leaf_hits = Rc::new(Cell::new(0u32));
        let ancestor_keys = Rc::new(Cell::new(0u32));
        let hits_for_view = Rc::clone(&leaf_hits);
        let anc_for_view = Rc::clone(&ancestor_keys);
        let mut surface = ReactiveSurface::new(SurfaceId::ROOT, move || {
            let hits = Rc::clone(&hits_for_view);
            let anc = Rc::clone(&anc_for_view);
            let mut wrap_mods = ModifierList::new();
            wrap_mods.push(AnyModifier::new(TypedEventModifier::<Interaction> {
                event: InteractionEvent::KeyDown,
                listener: Rc::new(move |_| anc.set(anc.get() + 1)),
            }));
            let mut ov = TraitOverrides::new();
            ov.set::<Locale>(Locale::new(lang));
            TraitScope::new(
                ov,
                Node::new().with(wrap_mods).child(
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
                                    let hits_c = Rc::clone(&hits);
                                    AnyView::new((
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
                                                        let hb = Rc::clone(&hits_b);
                                                        let hc = Rc::clone(&hits_c);
                                                        AnyView::new((
                                                            Item::builder()
                                                                .test_id("b-1")
                                                                .on_select(move |()| {
                                                                    hb.set(hb.get() + 1);
                                                                })
                                                                .children(AnyView::new(Text("B1")))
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
                                                                        .children(ChildrenFn::new(move || {
                                                                            let hc2 = Rc::clone(&hc);
                                                                            AnyView::new(
                                                                                Item::builder()
                                                                                    .test_id("c-1")
                                                                                    .on_select(move |()| {
                                                                                        hc2.set(hc2.get() + 1);
                                                                                    })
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
                                        Sub::builder()
                                            .id("sub-dis")
                                            .children(AnyView::new((
                                                SubTrigger::builder()
                                                    .disabled(true)
                                                    .test_id("trig-dis")
                                                    .children(AnyView::new(Text("Dis")))
                                                    .build(),
                                                SubContent::builder()
                                                    .test_id("cont-dis")
                                                    .children(ChildrenFn::new(|| {
                                                        AnyView::new(
                                                            Item::builder()
                                                                .test_id("dis-1")
                                                                .children(AnyView::new(Text("D1")))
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
                ),
            )
        });
        let mut headless = HeadlessBackend::new();
        let mut frame = 1u64;
        surface.commit_to(FrameId(frame), &mut headless).unwrap();

        let send = |s: &mut ReactiveSurface,
                    h: &mut HeadlessBackend,
                    f: &mut u64,
                    tid: &str,
                    key: &str,
                    flags: EventFlags| {
            let n = s.store().get_by_test_id(tid).unwrap();
            let mut b = EventBatchBuf::new();
            b.push_key(
                InteractionEvent::KeyDown,
                KeyEventInput {
                    surface: SurfaceId::ROOT,
                    node: n,
                    timestamp: TimestampUs(*f + 1),
                    key,
                    code: key,
                    flags,
                    key_code: 0,
                },
            );
            s.dispatch_events(b.as_validated());
            let outcome = s.take_key_outcome();
            *f += 1;
            s.commit_to(FrameId(*f), h).unwrap();
            outcome
        };
        let hover = |s: &mut ReactiveSurface, h: &mut HeadlessBackend, f: &mut u64, tid: &str| {
            let n = s.store().get_by_test_id(tid).unwrap();
            let mut b = EventBatchBuf::new();
            b.push_pointer(mouse_ev(n, InteractionEvent::PointerEnter, *f + 1));
            s.dispatch_events(b.as_validated());
            *f += 1;
            s.commit_to(FrameId(*f), h).unwrap();
        };

        // Case A: grandchild `cont-c` open -> Enter / " " / "Space" on `trig-b` closes `cont-c`,
        // keeps `cont-b` open, focuses `b-1`, and NEVER activates `c-1` or `b-1`.
        for key in ["Enter", " ", "Space"] {
            hover(&mut surface, &mut headless, &mut frame, "trig-b");
            hover(&mut surface, &mut headless, &mut frame, "trig-c");
            assert!(surface.store().find_by_test_id("cont-c").is_some());

            assert_eq!(
                send(&mut surface, &mut headless, &mut frame, "trig-b", key, EventFlags::EMPTY),
                KeyOutcome::DefaultPrevented,
                "{lang}: {key:?} on trig-b with grandchild open must prevent default"
            );
            assert!(surface.store().find_by_test_id("cont-b").is_some(), "{lang}: {key:?} keeps cont-b");
            assert!(surface.store().find_by_test_id("cont-c").is_none(), "{lang}: {key:?} closes cont-c");
            assert_eq!(leaf_hits.get(), 0, "{lang}: {key:?} on trig-b must NOT activate c-1 or b-1");
            let b1 = surface.store().get_by_test_id("b-1").unwrap();
            assert_eq!(
                surface.store().try_row::<Interaction>(b1).unwrap().tab_index(),
                Some(0),
                "{lang}: {key:?} on trig-b must focus b-1"
            );
        }

        // Case B: hover-back onto `trig-b` (cont-c closed, cont-b open, child highlight cleared)
        // -> Enter / " " on `trig-b` focuses `b-1` without activating `b-1`.
        hover(&mut surface, &mut headless, &mut frame, "trig-b");
        for key in ["Enter", " "] {
            assert_eq!(
                send(&mut surface, &mut headless, &mut frame, "trig-b", key, EventFlags::EMPTY),
                KeyOutcome::DefaultPrevented
            );
            assert!(surface.store().find_by_test_id("cont-b").is_some());
            assert_eq!(leaf_hits.get(), 0, "{lang}: post hover-back {key:?} must NOT activate b-1");
        }

        // Case C: Shift+Space and held repeat Enter/" " on `trig-b` while `cont-c` is open are
        // consumed without closing `cont-c` or activating anything.
        hover(&mut surface, &mut headless, &mut frame, "trig-c");
        assert!(surface.store().find_by_test_id("cont-c").is_some());
        for (key, flags) in [
            (" ", EventFlags::MOD_SHIFT),
            ("Space", EventFlags::MOD_SHIFT),
            ("Enter", EventFlags::MOD_REPEAT),
            (" ", EventFlags::MOD_REPEAT),
        ] {
            assert_eq!(
                send(&mut surface, &mut headless, &mut frame, "trig-b", key, flags),
                KeyOutcome::DefaultPrevented
            );
            assert!(surface.store().find_by_test_id("cont-c").is_some());
            assert_eq!(leaf_hits.get(), 0);
        }

        // Case D: disabled `trig-dis` consumes Enter / " " / open_key without opening or activating.
        for key in ["Enter", " ", "Space", open_key] {
            assert_eq!(
                send(&mut surface, &mut headless, &mut frame, "trig-dis", key, EventFlags::EMPTY),
                KeyOutcome::DefaultPrevented,
                "{lang}: disabled trig-dis must consume {key:?}"
            );
            assert!(surface.store().find_by_test_id("cont-dis").is_none());
            assert_eq!(leaf_hits.get(), 0, "{lang}: disabled trig-dis must not activate child leaf");
        }
        assert_eq!(ancestor_keys.get(), 0, "{lang}: keys leaked to ancestor");
    }
}

/// P2-2 + P2-4 regression:
/// 1. Hovering or pressing a disabled leaf (`menu::Item` or `attach_leaf_corridor_modifiers`) must
///    NOT close an open sibling submenu.
/// 2. Same-batch `PointerEnter(enabled-leaf) + KeyDown("Enter", enabled-leaf)` must NEVER activate
///    the just-closed submenu's item.
/// 3. Reactively disabling a pending sibling in `menu` evicts `pending` without canceling the
///    active hover corridor.
#[test]
fn menu_disabled_leaf_keeps_submenu_open_and_same_batch_leaf_hover_blocks_closed_sub_enter() {
    let sub_hits = Rc::new(Cell::new(0u32));
    let sub_hits_view = Rc::clone(&sub_hits);
    #[cfg(feature = "overlays")]
    let dis_sig_slot: Rc<std::cell::RefCell<Option<Signal<bool>>>> = Rc::default();
    #[cfg(feature = "overlays")]
    let dis_slot_view = Rc::clone(&dis_sig_slot);
    #[cfg(feature = "overlays")]
    let lvl_slot: Rc<std::cell::RefCell<Option<crate::menu::sub::MenuLevel>>> = Rc::default();
    #[cfg(feature = "overlays")]
    let lvl_view = Rc::clone(&lvl_slot);

    let mut surface = ReactiveSurface::new(SurfaceId::ROOT, move || {
        let hits = Rc::clone(&sub_hits_view);
        let leaf_dis = Signal::new(true);
        #[cfg(feature = "overlays")]
        {
            *dis_slot_view.borrow_mut() = Some(leaf_dis);
        }
        #[cfg(feature = "overlays")]
        let lslot = Rc::clone(&lvl_view);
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
                        #[cfg(feature = "overlays")]
                        {
                            *lslot.borrow_mut() =
                                nativeview_reactive::try_use_context::<crate::menu::sub::MenuLevel>();
                        }
                        let hits_inner = Rc::clone(&hits);
                        let mut custom_mods = ModifierList::new();
                        attach_leaf_corridor_modifiers(&mut custom_mods);
                        let custom_dis = Node::new()
                            .test_id("custom-dis-leaf")
                            .with(nativeview_view::table_effect(
                                Prop::Static(true),
                                |tx, node, &dis| {
                                    tx.edit::<Interaction>(node).disabled(dis);
                                },
                            ))
                            .with(custom_mods)
                            .child(Text("CustomDisabled"));
                        AnyView::new((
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
                                            let hb = Rc::clone(&hits_inner);
                                            AnyView::new(
                                                Item::builder()
                                                    .test_id("b-1")
                                                    .on_select(move |()| hb.set(hb.get() + 1))
                                                    .children(AnyView::new(Text("B1")))
                                                    .build(),
                                            )
                                        }))
                                        .build(),
                                )))
                                .build(),
                            Item::builder()
                                .test_id("dis-leaf")
                                .disabled(Prop::Derived(Box::new(move || leaf_dis.get())))
                                .children(AnyView::new(Text("DisabledLeaf")))
                                .build(),
                            Item::builder()
                                .test_id("ok-leaf")
                                .children(AnyView::new(Text("EnabledLeaf")))
                                .build(),
                            custom_dis,
                        ))
                    }))
                    .build(),
            )))
            .build()
    });
    let mut headless = HeadlessBackend::new();
    surface.commit_to(FrameId(1), &mut headless).unwrap();

    // Open sub-b by hover.
    let trig_b = surface.store().get_by_test_id("trig-b").unwrap();
    let mut b = EventBatchBuf::new();
    b.push_pointer(mouse_ev(trig_b, InteractionEvent::PointerEnter, 10));
    surface.dispatch_events(b.as_validated());
    surface.commit_to(FrameId(2), &mut headless).unwrap();
    assert!(surface.store().find_by_test_id("cont-b").is_some());

    // P2-2: hovering or pressing disabled menu::Item OR disabled custom leaf keeps cont-b open!
    for tid in ["dis-leaf", "custom-dis-leaf"] {
        let node = surface.store().get_by_test_id(tid).unwrap();
        let mut b = EventBatchBuf::new();
        b.push_pointer(mouse_ev(node, InteractionEvent::PointerEnter, 20));
        b.push_pointer(mouse_ev(node, InteractionEvent::PointerDown, 21));
        surface.dispatch_events(b.as_validated());
        surface.commit_to(FrameId(3), &mut headless).unwrap();
        assert!(
            surface.store().find_by_test_id("cont-b").is_some(),
            "hovering/pressing disabled leaf {tid} must NOT close open submenu"
        );
    }

    // P2-2 (overlays): pending leaf reactively disabled evicts pending WITHOUT canceling corridor.
    #[cfg(feature = "overlays")]
    {
        use nativeview_abi::LayoutEventInput;
        let leaf_dis = dis_sig_slot.borrow().unwrap();
        let root_lvl = lvl_slot.borrow().clone().unwrap();
        surface.run_in_runtime(|| {
            let _ = leaf_dis.try_set(false);
        });
        surface.commit_to(FrameId(4), &mut headless).unwrap();

        let cont_b = surface.store().get_by_test_id("cont-b").unwrap();
        let dis_leaf_node = surface.store().get_by_test_id("dis-leaf").unwrap();
        let mut b = EventBatchBuf::new();
        for (node, x, width, height) in [(trig_b, 40.0, 160.0, 32.0), (cont_b, 204.0, 160.0, 160.0)] {
            b.push_layout(LayoutEventInput {
                surface: SurfaceId::ROOT,
                node,
                timestamp: TimestampUs(25),
                x,
                y: 100.0,
                width,
                height,
            });
        }
        surface.dispatch_events(b.as_validated());
        surface.commit_to(FrameId(5), &mut headless).unwrap();

        let mut b = EventBatchBuf::new();
        b.push_pointer(mouse_ev_at(trig_b, InteractionEvent::PointerLeave, 140.0, 132.0, 30_000));
        b.push_pointer(mouse_ev_at(dis_leaf_node, InteractionEvent::PointerEnter, 152.0, 142.0, 35_000));
        surface.dispatch_events(b.as_validated());
        surface.run_in_runtime(|| {
            assert!(root_lvl.pending.borrow().is_some(), "enabled leaf queued as pending");
            let _ = leaf_dis.try_set(true);
        });
        surface.commit_to(FrameId(6), &mut headless).unwrap();
        surface.run_in_runtime(|| {
            assert!(root_lvl.pending.borrow().is_none(), "reactive disable must evict pending");
            assert!(
                root_lvl.corridor.is_active(),
                "evicting disabled pending sibling must NOT cancel active hover corridor"
            );
            let _ = root_lvl.commit_pending.try_call(());
            root_lvl.clear_corridor();
        });
        let _ = surface.poll_work(std::task::Waker::noop());
        surface.commit_to(FrameId(7), &mut headless).unwrap();
        assert!(surface.store().find_by_test_id("cont-b").is_some());
    }

    // P2-4: same-batch PointerEnter(ok-leaf) + KeyDown("Enter", ok-leaf) must NOT activate b-1!
    let ok_leaf = surface.store().get_by_test_id("ok-leaf").unwrap();
    let mut b = EventBatchBuf::new();
    b.push_pointer(mouse_ev_at(ok_leaf, InteractionEvent::PointerEnter, 0.0, 0.0, 40_000));
    b.push_key(
        InteractionEvent::KeyDown,
        KeyEventInput {
            surface: SurfaceId::ROOT,
            node: ok_leaf,
            timestamp: TimestampUs(41_000),
            key: "Enter",
            code: "Enter",
            flags: EventFlags::EMPTY,
            key_code: 0,
        },
    );
    surface.dispatch_events(b.as_validated());
    surface.commit_to(FrameId(8), &mut headless).unwrap();
    assert_eq!(
        sub_hits.get(),
        0,
        "same-batch leaf hover + Enter must NEVER activate the just-closed submenu's item"
    );
}

/// P3-2 regression: `menu::Sub`'s reactive sync effect must never panic if its parent's
/// `open_sub` signal is disposed while the child `Sub` effect is queued to run.
#[test]
fn menu_sub_effect_survives_disposed_parent_open_sub() {
    use std::borrow::Cow;
    use nativeview_reactive::{
        FlushMode, ReactiveRuntime, create_child_scope, current_scope_id, dispose_scope, in_scope,
    };
    use nativeview_view::OptTextProp;

    let rt = ReactiveRuntime::with_flush_mode(FlushMode::Manual);
    rt.run(|| {
        let root_scope = current_scope_id();
        let parent_scope = create_child_scope(root_scope).expect("parent scope");
        let parent_lvl = in_scope(parent_scope, crate::menu::sub::MenuLevel::new);
        let child_scope = create_child_scope(root_scope).expect("child scope");
        in_scope(child_scope, || {
            nativeview_reactive::provide_context(parent_lvl.clone());
            let _ = super::Sub::__nv_render(
                OptTextProp::Static(Some(Cow::Borrowed("orphan-sub"))),
                AnyView::new(Node::new()),
            );
        });
        rt.flush();
        // Queue the child Sub effect by changing `parent.open_sub`, then dispose `parent_scope`
        // BEFORE flushing so the effect executes against a disposed `parent.open_sub`.
        let _ = parent_lvl.open_sub.try_set(Some("orphan-sub".to_owned()));
        dispose_scope(parent_scope);
        rt.flush();
        dispose_scope(child_scope);
        rt.flush();
    });
}

/// P2-1 + P2-2: programmatic sibling switch keeps `expect_focus_return` armed (`Manual` & `Auto`),
/// and same-batch `sub-a -> sub-b -> sub-a` bounce never swallows a later deliberate `Focus(trig-b)`.
#[test]
fn programmatic_sibling_switch_and_same_batch_bounce_focus_return_manual_and_auto() {
    use std::cell::RefCell;
    use nativeview_reactive::{FlushMode, ReactiveRuntime};
    use crate::menu::MenuLevelHandle;
    use crate::menu::sub::MenuLevel;

    let root_lvl_slot: Rc<RefCell<Option<MenuLevel>>> = Rc::default();
    let root_cap = Rc::clone(&root_lvl_slot);
    let mut s = ReactiveSurface::new(SurfaceId::ROOT, move || {
        let rcap = Rc::clone(&root_cap);
        Root::builder()
            .default_open(true)
            .children(AnyView::new((
                Trigger::builder().test_id("m-trig").children(AnyView::new(Text("O"))).build(),
                Content::builder()
                    .test_id("m-root")
                    .children(ChildrenFn::new(move || {
                        *rcap.borrow_mut() = nativeview_reactive::try_use_context::<MenuLevel>();
                        let mk = |sid: &'static str, tid: &'static str, cid: &'static str| {
                            Sub::builder()
                                .id(sid)
                                .children(AnyView::new((
                                    SubTrigger::builder().test_id(tid).children(AnyView::new(Text(sid))).build(),
                                    SubContent::builder()
                                        .test_id(cid)
                                        .children(ChildrenFn::new(|| {
                                            AnyView::new(Item::builder().children(AnyView::new(Text("X"))).build())
                                        }))
                                        .build(),
                                )))
                                .build()
                        };
                        AnyView::new((mk("sub-a", "trig-a", "cont-a"), mk("sub-b", "trig-b", "cont-b")))
                    }))
                    .build(),
            )))
            .build()
    });
    let mut h = HeadlessBackend::new();
    let mut f = 1u64;
    s.commit_to(FrameId(f), &mut h).unwrap();
    let trig_a = s.store().get_by_test_id("trig-a").unwrap();
    let trig_b = s.store().get_by_test_id("trig-b").unwrap();
    let root_lvl = root_lvl_slot.borrow().clone().unwrap();

    let mut b = EventBatchBuf::new();
    b.push_pointer(mouse_ev(trig_a, InteractionEvent::PointerEnter, 10));
    s.dispatch_events(b.as_validated());
    f += 1;
    s.commit_to(FrameId(f), &mut h).unwrap();
    assert!(s.store().find_by_test_id("cont-a").is_some());

    // P2-1 (Manual): programmatic open_submenu("sub-b") + Focus(trig-a) keeps cont-b open.
    s.run_in_runtime(|| { let _ = root_lvl.open_sub.try_set(Some("sub-b".to_owned())); });
    f += 1;
    s.commit_to(FrameId(f), &mut h).unwrap();
    assert!(s.store().find_by_test_id("cont-b").is_some() && s.store().find_by_test_id("cont-a").is_none());

    let mut b = EventBatchBuf::new();
    b.push_focus(SurfaceId::ROOT, trig_a, TimestampUs(20));
    s.dispatch_events(b.as_validated());
    f += 1;
    s.commit_to(FrameId(f), &mut h).unwrap();
    assert!(s.store().find_by_test_id("cont-b").is_some(), "P2-1 (Manual): Focus(trig-a) must keep cont-b open");

    // Deliberate Focus(trig-a) closes cont-b; re-open sub-a for P2-2 bounce test.
    let mut b = EventBatchBuf::new();
    b.push_focus(SurfaceId::ROOT, trig_a, TimestampUs(21));
    s.dispatch_events(b.as_validated());
    f += 1;
    s.commit_to(FrameId(f), &mut h).unwrap();
    assert!(s.store().find_by_test_id("cont-b").is_none());

    let mut b = EventBatchBuf::new();
    b.push_pointer(mouse_ev(trig_a, InteractionEvent::PointerEnter, 25));
    s.dispatch_events(b.as_validated());
    f += 1;
    s.commit_to(FrameId(f), &mut h).unwrap();

    // P2-2: same-batch sub-a -> sub-b -> sub-a (cont-b never mounts) -> deliberate Focus(trig-b) closes cont-a!
    let mut b = EventBatchBuf::new();
    b.push_pointer(mouse_ev(trig_b, InteractionEvent::PointerEnter, 30));
    b.push_pointer(mouse_ev(trig_a, InteractionEvent::PointerEnter, 31));
    s.dispatch_events(b.as_validated());
    f += 1;
    s.commit_to(FrameId(f), &mut h).unwrap();
    assert!(s.store().find_by_test_id("cont-a").is_some() && s.store().find_by_test_id("cont-b").is_none());

    let mut b = EventBatchBuf::new();
    b.push_focus(SurfaceId::ROOT, trig_b, TimestampUs(40));
    s.dispatch_events(b.as_validated());
    f += 1;
    s.commit_to(FrameId(f), &mut h).unwrap();
    assert!(s.store().find_by_test_id("cont-a").is_none(), "P2-2: deliberate Focus(trig-b) must close cont-a");

    // P2-1 (FlushMode::Auto): real `Sub::__nv_render` + `on_sub_content_cleanup` run synchronously
    // when `sub-a` closes BEFORE `sub-b`'s effect sets `active_child` -> `Focus(trig-a)` keeps `sub-b` open!
    let rt = ReactiveRuntime::with_flush_mode(FlushMode::Auto);
    rt.run(|| {
        use std::borrow::Cow;
        use nativeview_reactive::{create_child_scope, create_effect, current_scope_id, in_scope};
        use nativeview_view::OptTextProp;
        let handle = MenuLevelHandle::new();
        crate::menu::provide_existing_menu_level(handle.clone());
        let root_auto = nativeview_reactive::try_use_context::<MenuLevel>().unwrap();
        let root_scope = current_scope_id();
        let mount_sub = |sid: &'static str| {
            let sc = create_child_scope(root_scope).unwrap();
            in_scope(sc, || {
                let _ = super::Sub::__nv_render(OptTextProp::Static(Some(Cow::Borrowed(sid))), AnyView::new(()));
                nativeview_reactive::try_use_context::<super::MenuSubContext>().unwrap()
            })
        };
        let (sub_a, _sub_b) = (mount_sub("sub-a"), mount_sub("sub-b"));
        let (ra, sa_open, sa_lvl) = (root_auto.clone(), sub_a.open, sub_a.level.clone());
        create_effect(move || {
            if sa_open.get() {
                sa_lvl.kbd.set_mounted(true);
            } else if sa_lvl.kbd.is_mounted() {
                super::on_sub_content_cleanup(&ra, "sub-a", sa_open, &sa_lvl);
            }
        });
        handle.open_submenu("sub-a");
        assert!(sub_a.level.kbd.is_mounted());
        handle.open_submenu("sub-b");
        assert!(!sub_a.level.kbd.is_mounted());
        root_auto.kbd.focus_trigger(sub_a.open, "trig-a");
        assert_eq!(
            root_auto.open_sub.try_with_untracked(Clone::clone).ok().flatten().as_deref(),
            Some("sub-b"),
            "P2-1 (Auto): programmatic open_submenu('sub-b') + Focus(trig-a) must keep sub-b open"
        );
        // Second deliberate Focus(trig-a) must close sub-b.
        root_auto.kbd.focus_trigger(sub_a.open, "trig-a");
        assert_eq!(root_auto.open_sub.try_with_untracked(Clone::clone).ok().flatten(), None);
    });
}
