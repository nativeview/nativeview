use super::*;
use crate::widgets::menu::sub::MenuLevel;

#[test]
fn removing_all_items_clears_roving_and_repopulating_batches_cleanly() {
    let rt = nativeview_reactive::ReactiveRuntime::new();
    rt.run(|| {
        let lvl = MenuLevel::new();
        let noop = Callback::new(|()| {});
        lvl.kbd
            .register_item("old-1".to_owned(), false, false, noop);
        lvl.kbd
            .register_item("old-2".to_owned(), false, false, noop);
        assert_eq!(lvl.kbd.focus_first().as_deref(), Some("old-1"));
        assert!(lvl.kbd.has_synced.get());

        lvl.kbd.unregister_item("old-1");
        lvl.kbd.unregister_item("old-2");
        assert!(!lvl.kbd.has_synced.get());
        assert_eq!(lvl.kbd.focus_first(), None);

        lvl.kbd
            .register_item("new-a".to_owned(), false, false, noop);
        lvl.kbd
            .register_item("new-b".to_owned(), false, false, noop);
        assert!(!lvl.kbd.has_synced.get());
        assert_eq!(lvl.kbd.focus_first().as_deref(), Some("new-a"));
        assert_eq!(
            (
                lvl.kbd.tab_index_for("new-a"),
                lvl.kbd.tab_index_for("new-b")
            ),
            (0, -1)
        );
    });
}

#[cfg(feature = "overlays")]
#[test]
fn nested_submenu_keys_and_opening_arrows_cancel_root_hover_and_guard_modifiers_ltr_rtl() {
    use crate::widgets::menu::sub::PendingSubHover;
    use crate::widgets::menu::{Content, Item, Root, Sub, SubContent, SubTrigger};
    use nativeview_abi::{
        EventBatchBuf, EventFlags, FrameId, KeyEventInput, SurfaceId, TimestampUs,
    };
    use nativeview_backend_headless::HeadlessBackend;
    use nativeview_interop::traits::{Locale, TraitOverrides};
    use nativeview_reactive::try_use_context;
    use nativeview_tables::TestIdExt;
    use nativeview_view::{
        AnyView, ChildrenFn, LazyChildren, Node, ReactiveSurface, Text, TraitScope,
    };

    for (lang, open_key) in [("en", "ArrowRight"), ("ar", "ArrowLeft")] {
        let root_lvl_slot: Rc<RefCell<Option<MenuLevel>>> = Rc::new(RefCell::new(None));
        let cap = Rc::clone(&root_lvl_slot);
        let mut surface = ReactiveSurface::new(SurfaceId::ROOT, move || {
            let menu = Root::builder().default_open(true).children(AnyView::new(
                Content::builder().test_id("m").children(ChildrenFn::new(move || {
                    let cap2 = Rc::clone(&cap);
                    AnyView::new((
                        Node::new().child(LazyChildren(move || { *cap2.borrow_mut() = try_use_context::<MenuLevel>(); })),
                        Sub::builder().id("sub-a").children(AnyView::new((
                            SubTrigger::builder().test_id("trig-a").children(AnyView::new(Text("A"))).build(),
                            SubContent::builder().test_id("cont-a").children(ChildrenFn::new(|| {
                                AnyView::new(Sub::builder().id("sub-n").children(AnyView::new((
                                    SubTrigger::builder().test_id("trig-n").children(AnyView::new(Text("N"))).build(),
                                    SubContent::builder().test_id("cont-n").children(ChildrenFn::new(|| {
                                        AnyView::new(Item::builder().test_id("leaf-n").children(AnyView::new(Text("L"))).build())
                                    })).build(),
                                ))).build())
                            })).build(),
                        ))).build(),
                    ))
                })).build(),
            )).build();
            TraitScope::new(
                TraitOverrides::new().with::<Locale>(Locale::new(lang)),
                menu,
            )
        });
        let mut headless = HeadlessBackend::new();
        surface.commit_to(FrameId(1), &mut headless).unwrap();
        let send = |s: &mut ReactiveSurface, tid: &str, key: &str, flags: EventFlags, ts: u64| {
            let n = s.store().get_by_test_id(tid).unwrap();
            let mut b = EventBatchBuf::new();
            b.push_key_down(KeyEventInput {
                surface: SurfaceId::ROOT,
                node: n,
                timestamp: TimestampUs(ts),
                key,
                code: key,
                flags,
                key_code: 0,
            });
            s.dispatch_events(b.as_validated());
        };
        send(&mut surface, "trig-a", open_key, EventFlags::EMPTY, 1);
        surface.commit_to(FrameId(2), &mut headless).unwrap();
        assert!(surface.store().find_by_test_id("cont-a").is_some());

        let root_lvl = root_lvl_slot.borrow().clone().unwrap();
        let b_opens = Rc::new(Cell::new(0u32));
        let bo = Rc::clone(&b_opens);
        surface.run_in_runtime(|| {
            *root_lvl.pending.borrow_mut() = Some(PendingSubHover {
                item_id: None,
                submenu_id: Some("sub-b".to_owned()),
                open_sub: Some(Callback::new(move |()| bo.set(bo.get() + 1))),
                is_disabled: None,
            });
        });
        // Composing & modified opening arrows must NOT open nested child or cancel root hover!
        for bad in [
            EventFlags::COMPOSING,
            EventFlags::MOD_CTRL,
            EventFlags::MOD_ALT,
            EventFlags::MOD_META,
        ] {
            send(&mut surface, "trig-n", open_key, bad, 2);
            surface.commit_to(FrameId(3), &mut headless).unwrap();
            assert!(surface.store().find_by_test_id("cont-n").is_none());
            assert!(root_lvl.pending.borrow().is_some());
        }
        // Unmodified opening arrow cancels root pending hover AND opens nested child!
        send(&mut surface, "trig-n", open_key, EventFlags::EMPTY, 4);
        surface.commit_to(FrameId(4), &mut headless).unwrap();
        assert!(surface.store().find_by_test_id("cont-n").is_some());
        assert!(
            root_lvl.pending.borrow().is_none(),
            "{lang}: nested {open_key} must cancel root hover"
        );
        surface.run_in_runtime(|| {
            let _ = root_lvl.commit_pending.try_call(());
        });
        assert_eq!(b_opens.get(), 0);
    }
}

/// P1-1 & P3-1 regression: primitive `menu::{Content, SubTrigger, SubContent}` call
/// `prevent_default()` on consumed keys and suppress held repeat `Escape` / `GoBack` / `close_key`
/// both inside submenus and immediately post-close on root, without blocking fresh root `Escape`.
#[test]
fn primitive_menu_prevents_default_and_suppresses_held_repeat_close_keys_ltr_and_rtl() {
    use crate::widgets::menu::{Content, Item, Root, Sub, SubContent, SubTrigger};
    use nativeview_abi::{
        EventBatchBuf, EventFlags, FrameId, InteractionEvent, KeyEventInput, KeyOutcome, SurfaceId,
        TimestampUs,
    };
    use nativeview_backend_headless::HeadlessBackend;
    use nativeview_interop::traits::{Locale, TraitOverrides};
    use nativeview_tables::TestIdExt;
    use nativeview_view::{AnyView, ChildrenFn, Node, ReactiveSurface, Text, TraitScope};

    for (lang, open_key, close_key) in [
        ("en", "ArrowRight", "ArrowLeft"),
        ("ar", "ArrowLeft", "ArrowRight"),
    ] {
        let ancestor_keys = Rc::new(Cell::new(0u32));
        let ak = Rc::clone(&ancestor_keys);
        let mut surface = ReactiveSurface::new(SurfaceId::ROOT, move || {
            let ak = Rc::clone(&ak);
            let menu = Node::new()
                .test_id("ancestor")
                .on_key(InteractionEvent::KeyDown, move |_| {
                    ak.set(ak.get() + 1);
                })
                .child(
                    Root::builder()
                        .default_open(true)
                        .children(AnyView::new(
                            Content::builder()
                                .test_id("m-root")
                                .children(ChildrenFn::new(|| {
                                    AnyView::new((
                                        Item::builder()
                                            .test_id("root-leaf")
                                            .children(AnyView::new(Text("Leaf")))
                                            .build(),
                                        Sub::builder()
                                            .id("sub-a")
                                            .children(AnyView::new((
                                                SubTrigger::builder()
                                                    .test_id("trig-a")
                                                    .children(AnyView::new(Text("A")))
                                                    .build(),
                                                SubContent::builder()
                                                    .test_id("cont-a")
                                                    .children(ChildrenFn::new(|| {
                                                        AnyView::new((
                                                            Item::builder()
                                                                .test_id("a-leaf")
                                                                .children(AnyView::new(Text("A1")))
                                                                .build(),
                                                            Sub::builder()
                                                                .id("sub-n")
                                                                .children(AnyView::new((
                                                                    SubTrigger::builder()
                                                                        .test_id("trig-n")
                                                                        .children(AnyView::new(Text("N")))
                                                                        .build(),
                                                                    SubContent::builder()
                                                                        .test_id("cont-n")
                                                                        .children(ChildrenFn::new(|| {
                                                                            AnyView::new(
                                                                                Item::builder()
                                                                                    .test_id("leaf-n")
                                                                                    .children(AnyView::new(Text("L")))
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
                                    ))
                                }))
                                .build(),
                        ))
                        .build(),
                );
            TraitScope::new(
                TraitOverrides::new().with::<Locale>(Locale::new(lang)),
                menu,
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
                    flags: EventFlags|
         -> KeyOutcome {
            let n = s.store().get_by_test_id(tid).unwrap();
            let mut b = EventBatchBuf::new();
            b.push_key_down(KeyEventInput {
                surface: SurfaceId::ROOT,
                node: n,
                timestamp: TimestampUs(*f + 1),
                key,
                code: key,
                flags,
                key_code: 0,
            });
            s.dispatch_events(b.as_validated());
            let outcome = s.take_key_outcome();
            *f += 1;
            s.commit_to(FrameId(*f), h).unwrap();
            outcome
        };

        // P3-1: root Content navigation, SubTrigger open_key, and SubContent navigation all prevent_default().
        assert_eq!(
            send(&mut surface, &mut headless, &mut frame, "m-root", "ArrowDown", EventFlags::EMPTY),
            KeyOutcome::DefaultPrevented,
            "{lang}: Content ArrowDown must prevent default"
        );
        assert_eq!(
            send(&mut surface, &mut headless, &mut frame, "trig-a", open_key, EventFlags::EMPTY),
            KeyOutcome::DefaultPrevented,
            "{lang}: SubTrigger {open_key} must prevent default"
        );
        assert!(surface.store().find_by_test_id("cont-a").is_some());
        assert_eq!(
            send(&mut surface, &mut headless, &mut frame, "cont-a", "ArrowDown", EventFlags::EMPTY),
            KeyOutcome::DefaultPrevented,
            "{lang}: SubContent ArrowDown must prevent default"
        );
        assert_eq!(
            send(&mut surface, &mut headless, &mut frame, "trig-n", open_key, EventFlags::EMPTY),
            KeyOutcome::DefaultPrevented
        );
        assert!(surface.store().find_by_test_id("cont-n").is_some());
        assert_eq!(ancestor_keys.get(), 0);

        // Fresh close_key closes sub-n only and prevents default.
        assert_eq!(
            send(&mut surface, &mut headless, &mut frame, "cont-n", close_key, EventFlags::EMPTY),
            KeyOutcome::DefaultPrevented
        );
        assert!(surface.store().find_by_test_id("cont-n").is_none());
        assert!(surface.store().find_by_test_id("cont-a").is_some());

        // P1-1: held repeat Escape / GoBack / close_key while sub-a is open stay consumed.
        for key in ["Escape", "GoBack", close_key] {
            assert_eq!(
                send(&mut surface, &mut headless, &mut frame, "cont-a", key, EventFlags::MOD_REPEAT),
                KeyOutcome::DefaultPrevented,
                "{lang}: repeat {key} inside SubContent must be consumed"
            );
            assert!(surface.store().find_by_test_id("cont-a").is_some());
            assert_eq!(ancestor_keys.get(), 0, "{lang}: repeat {key} leaked from SubContent");
        }

        // Fresh Escape closes sub-a; post-close repeat Escape/GoBack/close_key on root must be consumed!
        assert_eq!(
            send(&mut surface, &mut headless, &mut frame, "cont-a", "Escape", EventFlags::EMPTY),
            KeyOutcome::DefaultPrevented
        );
        assert!(surface.store().find_by_test_id("cont-a").is_none());
        for key in ["Escape", "GoBack", close_key] {
            assert_eq!(
                send(&mut surface, &mut headless, &mut frame, "m-root", key, EventFlags::MOD_REPEAT),
                KeyOutcome::DefaultPrevented,
                "{lang}: post-close repeat {key} on root Content must be consumed"
            );
            assert_eq!(ancestor_keys.get(), 0, "{lang}: post-close repeat {key} leaked from root");
        }

        // Control: fresh Escape on root without open submenu bubbles for host close-request.
        assert_eq!(
            send(&mut surface, &mut headless, &mut frame, "m-root", "Escape", EventFlags::EMPTY),
            KeyOutcome::Unconsumed
        );
        assert_eq!(ancestor_keys.get(), 1);
    }
}

/// P1-2, P2-1, P2-2 regression for primitive `menu` / `DropdownMenu`:
/// - `open_key` on a submenu leaf (`b-2`) never falls through to parent `root` (which has roving on
///   `trig-a`) to switch submenus, and never leaks on leaves or disabled triggers (LTR & RTL).
/// - Held repeat `open_key` never cascades open nested submenus.
/// - Hover-back or re-entering `trig-b` while grandchild `sub-c` is open closes `sub-c`.
#[test]
fn menu_open_key_isolation_repeat_guard_and_grandchild_close_ltr_and_rtl() {
    use crate::widgets::menu::{Content, Item, Root, Sub, SubContent, SubTrigger};
    use nativeview_abi::{
        EventBatchBuf, EventFlags, FrameId, InteractionEvent, KeyEventInput, KeyOutcome,
        PointerEventInput, SurfaceId, TimestampUs,
    };
    use nativeview_backend_headless::HeadlessBackend;
    use nativeview_interop::traits::{Locale, TraitOverrides};
    use nativeview_tables::TestIdExt;
    use nativeview_view::{AnyView, ChildrenFn, Node, ReactiveSurface, Text, TraitScope};

    for (lang, open_key) in [("en", "ArrowRight"), ("ar", "ArrowLeft")] {
        let ancestor_keys = Rc::new(Cell::new(0u32));
        let ak = Rc::clone(&ancestor_keys);
        let mut surface = ReactiveSurface::new(SurfaceId::ROOT, move || {
            let ak = Rc::clone(&ak);
            let menu = Node::new()
                .test_id("ancestor")
                .on_key(InteractionEvent::KeyDown, move |_| {
                    ak.set(ak.get() + 1);
                })
                .child(
                    Root::builder()
                        .default_open(true)
                        .children(AnyView::new(
                            Content::builder()
                                .test_id("m-root")
                                .children(ChildrenFn::new(|| {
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
                                                    .children(ChildrenFn::new(|| {
                                                        AnyView::new(
                                                            Item::builder()
                                                                .test_id("a-1")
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
                                                        AnyView::new((
                                                            Item::builder()
                                                                .test_id("b-1")
                                                                .children(AnyView::new(Text("B1")))
                                                                .build(),
                                                            Item::builder()
                                                                .test_id("b-2")
                                                                .children(AnyView::new(Text("B2")))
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
                                        Sub::builder()
                                            .id("sub-dis")
                                            .children(AnyView::new((
                                                SubTrigger::builder()
                                                    .test_id("trig-dis")
                                                    .disabled(true)
                                                    .children(AnyView::new(Text("Dis")))
                                                    .build(),
                                                SubContent::builder()
                                                    .test_id("cont-dis")
                                                    .children(ChildrenFn::new(|| {
                                                        AnyView::new(
                                                            Item::builder()
                                                                .test_id("d-1")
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
                        ))
                        .build(),
                );
            TraitScope::new(
                TraitOverrides::new().with::<Locale>(Locale::new(lang)),
                menu,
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
                    flags: EventFlags|
         -> KeyOutcome {
            let n = s.store().get_by_test_id(tid).unwrap();
            let mut b = EventBatchBuf::new();
            b.push_key_down(KeyEventInput {
                surface: SurfaceId::ROOT,
                node: n,
                timestamp: TimestampUs(*f + 1),
                key,
                code: key,
                flags,
                key_code: 0,
            });
            s.dispatch_events(b.as_validated());
            let outcome = s.take_key_outcome();
            *f += 1;
            s.commit_to(FrameId(*f), h).unwrap();
            outcome
        };
        let hover = |s: &mut ReactiveSurface, h: &mut HeadlessBackend, f: &mut u64, tid: &str| {
            let n = s.store().get_by_test_id(tid).unwrap();
            let mut b = EventBatchBuf::new();
            b.push_pointer(PointerEventInput::at(
                SurfaceId::ROOT,
                n,
                TimestampUs(*f + 1),
                InteractionEvent::PointerEnter,
                0.0,
                0.0,
            ));
            s.dispatch_events(b.as_validated());
            *f += 1;
            s.commit_to(FrameId(*f), h).unwrap();
        };

        // P1-2: root roving starts on `trig-a`; hover `trig-b` -> ArrowDown to `b-2` -> open_key on `b-2`
        // must NOT fall through to parent `root` and open `cont-a`!
        hover(&mut surface, &mut headless, &mut frame, "trig-b");
        assert!(surface.store().find_by_test_id("cont-b").is_some());
        assert_eq!(
            send(&mut surface, &mut headless, &mut frame, "cont-b", "ArrowDown", EventFlags::EMPTY),
            KeyOutcome::DefaultPrevented
        );
        assert_eq!(
            send(&mut surface, &mut headless, &mut frame, "b-2", open_key, EventFlags::EMPTY),
            KeyOutcome::DefaultPrevented,
            "{lang}: open_key on submenu leaf b-2 must be consumed"
        );
        assert!(surface.store().find_by_test_id("cont-b").is_some(), "{lang}: cont-b must stay open");
        assert!(surface.store().find_by_test_id("cont-a").is_none(), "{lang}: cont-a must NOT open");
        assert_eq!(ancestor_keys.get(), 0, "{lang}: open_key leaked from leaf b-2");

        // P2-1: ArrowDown to `trig-c` -> held repeat open_key must NOT cascade-open `cont-c`.
        assert_eq!(
            send(&mut surface, &mut headless, &mut frame, "cont-b", "ArrowDown", EventFlags::EMPTY),
            KeyOutcome::DefaultPrevented
        );
        assert_eq!(
            send(&mut surface, &mut headless, &mut frame, "trig-c", open_key, EventFlags::MOD_REPEAT),
            KeyOutcome::DefaultPrevented,
            "{lang}: repeat {open_key} on trig-c must be consumed"
        );
        assert!(surface.store().find_by_test_id("cont-c").is_none(), "{lang}: repeat must not open cont-c");
        assert_eq!(ancestor_keys.get(), 0);

        // Fresh open_key opens `cont-c`.
        assert_eq!(
            send(&mut surface, &mut headless, &mut frame, "trig-c", open_key, EventFlags::EMPTY),
            KeyOutcome::DefaultPrevented
        );
        assert!(surface.store().find_by_test_id("cont-c").is_some());

        // P2-2: hovering back onto `trig-b` closes grandchild `cont-c` while keeping `cont-b` open
        // and restoring root focus/roving highlight to `trig-b`.
        hover(&mut surface, &mut headless, &mut frame, "trig-b");
        assert!(surface.store().find_by_test_id("cont-b").is_some(), "{lang}: cont-b stays open on hover-back");
        assert!(surface.store().find_by_test_id("cont-c").is_none(), "{lang}: grandchild cont-c must close on hover-back");
        let trig_b_node = surface.store().get_by_test_id("trig-b").unwrap();
        assert_eq!(
            surface
                .store()
                .try_row::<nativeview_tables::tables::Interaction>(trig_b_node)
                .unwrap()
                .tab_index(),
            Some(0),
            "{lang}: hover-back must sync root roving active item onto trig-b"
        );

        // Reopen `cont-c`, then press open_key on `trig-b` -> grandchild `cont-c` closes too!
        hover(&mut surface, &mut headless, &mut frame, "trig-c");
        assert!(surface.store().find_by_test_id("cont-c").is_some());
        assert_eq!(
            send(&mut surface, &mut headless, &mut frame, "trig-b", open_key, EventFlags::EMPTY),
            KeyOutcome::DefaultPrevented
        );
        assert!(surface.store().find_by_test_id("cont-b").is_some());
        assert!(surface.store().find_by_test_id("cont-c").is_none(), "{lang}: re-entering trig-b closes cont-c");

        // P1-2: open_key on disabled SubTrigger is consumed without opening or leaking.
        assert_eq!(
            send(&mut surface, &mut headless, &mut frame, "trig-dis", open_key, EventFlags::EMPTY),
            KeyOutcome::DefaultPrevented,
            "{lang}: open_key on disabled trigger must be consumed"
        );
        assert!(surface.store().find_by_test_id("cont-dis").is_none());
        assert_eq!(ancestor_keys.get(), 0);
    }
}

/// P3-1 & P3-2 regression: `close_active_child` must not track `own_open_sub` inside an effect,
/// and disposed `MenuLevelHandle` / child signals must never panic.
#[test]
fn menu_close_active_child_is_untracked_and_disposed_signals_never_panic() {
    use crate::widgets::menu::MenuLevelHandle;
    use nativeview_reactive::{
        FlushMode, ReactiveRuntime, create_child_scope, create_effect, current_scope_id,
        dispose_scope, in_scope,
    };

    let rt = ReactiveRuntime::with_flush_mode(FlushMode::Auto);
    rt.run(|| {
        // P3-1: effect calling `close_active_child()` must NOT subscribe to `own_open_sub`.
        let root = MenuLevel::new();
        let child = MenuLevel::new();
        let child_open = LocalSignal::new(true);
        let _ = root.open_sub.try_set(Some("sub-1".to_owned()));
        root.kbd.set_active_child(Some(ActiveChildSub {
            id: "sub-1".to_owned(),
            open: child_open,
            level: child,
            parent_trigger_id: Some("trig-1".to_owned()),
        }));
        let runs = Rc::new(Cell::new(0u32));
        let runs_eff = Rc::clone(&runs);
        let root_eff = root.clone();
        create_effect(move || {
            runs_eff.set(runs_eff.get() + 1);
            root_eff.kbd.close_active_child();
        });
        assert_eq!(runs.get(), 1);
        let _ = root.open_sub.try_set(Some("sub-2".to_owned()));
        assert_eq!(runs.get(), 1, "close_active_child must not track own_open_sub");

        // P3-2: disposed MenuLevelHandle and disposed child Sub never panic on queries/keys.
        let child_scope = create_child_scope(current_scope_id()).expect("child scope");
        let (handle, disposed_child, disposed_open) = in_scope(child_scope, || {
            (MenuLevelHandle::new(), MenuLevel::new(), LocalSignal::new(true))
        });
        root.kbd.set_active_child(Some(ActiveChildSub {
            id: "disposed".to_owned(),
            open: disposed_open,
            level: disposed_child,
            parent_trigger_id: None,
        }));
        dispose_scope(child_scope);
        assert!(!handle.has_open_submenu());
        assert!(!root.kbd.handle_active_child_key("ArrowLeft", false, false, false));
    });
}
