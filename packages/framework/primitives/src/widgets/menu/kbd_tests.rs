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
                submenu_id: Some("sub-b".to_owned()),
                open_sub: Some(Callback::new(move |()| bo.set(bo.get() + 1))),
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
