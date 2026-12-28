use std::cell::RefCell;
use std::ops::Range;
use std::rc::Rc;

use nativeview_abi::{EventBatchBuf, EventFlags, FrameId, InteractionEvent, SurfaceId, TimestampUs};
use nativeview_reactive::{
    on_cleanup, throw_ui_error, try_use_context, ErrorBoundaryReset, LocalSignal, Signal,
    SuspendGuard, SuspenseContext, UiError,
};
use nativeview_store::NodeId;
use nativeview_tables::tables::{DebugId, TextContent};
use nativeview_view::prelude::*;

#[test]
fn show_match_and_keyed_remount_manage_scopes_and_nodes() {
    let show_sig_h = Rc::new(RefCell::new(None::<Signal<bool>>));
    let tab_sig_h = Rc::new(RefCell::new(None::<Signal<u32>>));
    let key_sig_h = Rc::new(RefCell::new(None::<Signal<u32>>));
    let disposed_count = Rc::new(RefCell::new(0u32));

    let s_h = Rc::clone(&show_sig_h);
    let t_h = Rc::clone(&tab_sig_h);
    let k_h = Rc::clone(&key_sig_h);
    let dc = Rc::clone(&disposed_count);

    let mut surface = ReactiveSurface::new(SurfaceId::ROOT, move || {
        let show = Signal::new(true);
        let tab = Signal::new(0u32);
        let key = Signal::new(1u32);
        *s_h.borrow_mut() = Some(show);
        *t_h.borrow_mut() = Some(tab);
        *k_h.borrow_mut() = Some(key);

        let dc1 = Rc::clone(&dc);
        let dc2 = Rc::clone(&dc);

        Node::new()
            .child(
                Show::new(show, move || {
                    let d = Rc::clone(&dc1);
                    on_cleanup(move || *d.borrow_mut() += 1);
                    Text("shown")
                })
                .fallback(|| Text("hidden")),
            )
            .child(Match::new(tab, |&v| match v {
                0 => Text("tab-0"),
                1 => Text("tab-1"),
                _ => Text("tab-other"),
            }))
            .child(KeyedRemount::new(key, move |&k: &u32| {
                let d = Rc::clone(&dc2);
                on_cleanup(move || *d.borrow_mut() += 1);
                Text(format!("key-{k}"))
            }))
    });

    surface.reconcile(FrameId(1));
    let container = surface.store().children(NodeId::ROOT)[0];
    let texts = |s: &ReactiveSurface| -> Vec<String> {
        s.store()
            .children(container)
            .iter()
            .map(|&id| s.store().row::<TextContent>(id).text().to_owned())
            .collect()
    };
    assert_eq!(texts(&surface), vec!["shown", "tab-0", "key-1"]);

    surface.run_in_runtime(|| {
        show_sig_h.borrow().expect("s").set(false);
        tab_sig_h.borrow().expect("t").set(1);
        key_sig_h.borrow().expect("k").set(2);
    });
    surface.reconcile(FrameId(2));
    assert_eq!(texts(&surface), vec!["hidden", "tab-1", "key-2"]);
    assert_eq!(*disposed_count.borrow(), 2);
}

#[test]
fn for_lis_reorder_dedup_uncompared_and_for_keyed_range() {
    #[derive(Clone, PartialEq)]
    struct Item {
        id: u32,
        label: String,
    }

    struct NonEqItem {
        id: u32,
        label: String,
    }
    impl Clone for NonEqItem {
        fn clone(&self) -> Self {
            Self {
                id: self.id,
                label: self.label.clone(),
            }
        }
    }

    let items_h = Rc::new(RefCell::new(None::<LocalSignal<Vec<Item>>>));
    let uncmp_h = Rc::new(RefCell::new(None::<LocalSignal<Vec<NonEqItem>>>));
    let range_h = Rc::new(RefCell::new(None::<LocalSignal<Range<usize>>>));
    let mounted_ids = Rc::new(RefCell::new(Vec::<u32>::new()));

    let ih = Rc::clone(&items_h);
    let uh = Rc::clone(&uncmp_h);
    let rh = Rc::clone(&range_h);
    let mid = Rc::clone(&mounted_ids);

    let mut surface = ReactiveSurface::new(SurfaceId::ROOT, move || {
        let items = LocalSignal::new(vec![
            Item { id: 1, label: "a".into() },
            Item { id: 2, label: "b".into() },
            Item { id: 2, label: "dup-b".into() }, // duplicate key skipped!
            Item { id: 3, label: "c".into() },
        ]);
        let uncmp = LocalSignal::new(vec![NonEqItem { id: 10, label: "u10".into() }]);
        let range = LocalSignal::new(0..3usize);

        *ih.borrow_mut() = Some(items);
        *uh.borrow_mut() = Some(uncmp);
        *rh.borrow_mut() = Some(range);

        Node::new()
            .child(Node::new().test_id("for-list").child(For::new(
                items,
                |it| it.id,
                move |item_sig| {
                    let id = nativeview_reactive::untrack(|| item_sig.get().id);
                    mid.borrow_mut().push(id);
                    Text(move || item_sig.with(|it| it.label.clone()))
                },
            )))
            .child(Node::new().test_id("uncmp-list").child(For::new_uncompared(
                uncmp,
                |it| it.id,
                |item_sig| Text(move || item_sig.with(|it| it.label.clone())),
            )))
            .child(
                Node::new()
                    .test_id("range-list")
                    .child(ForKeyed::range(range, |i| Text(format!("r{i}")))),
            )
    });

    surface.reconcile(FrameId(1));
    let outer = surface.store().children(NodeId::ROOT)[0];
    let outer_kids = surface.store().children(outer);
    let for_list = outer_kids[0];
    let uncmp_list = outer_kids[1];
    let range_list = outer_kids[2];

    let read_texts = |s: &ReactiveSurface, parent: NodeId| -> Vec<String> {
        s.store()
            .children(parent)
            .iter()
            .map(|&n| s.store().row::<TextContent>(n).text().to_owned())
            .collect()
    };

    // Duplicate key 2 was skipped; rows 1, 2, 3 mounted once each.
    assert_eq!(read_texts(&surface, for_list), vec!["a", "b", "c"]);
    assert_eq!(*mounted_ids.borrow(), vec![1, 2, 3]);
    let orig_nodes: Vec<NodeId> = surface.store().children(for_list).to_vec();

    // Reorder `[3, 1, 2]` + update item 2's label: ZERO rows remounted; exact same NodeIds moved!
    surface.run_in_runtime(|| {
        items_h.borrow().expect("items").set(vec![
            Item { id: 3, label: "c".into() },
            Item { id: 1, label: "a".into() },
            Item { id: 2, label: "b-updated".into() },
        ]);
        uncmp_h.borrow().expect("uncmp").set(vec![NonEqItem {
            id: 10,
            label: "u10-next".into(),
        }]);
        range_h.borrow().expect("range").set(2..5);
    });
    surface.reconcile(FrameId(2));

    assert_eq!(
        read_texts(&surface, for_list),
        vec!["c", "a", "b-updated"]
    );
    assert_eq!(*mounted_ids.borrow(), vec![1, 2, 3]); // zero remounts!
    let moved_nodes = surface.store().children(for_list);
    assert_eq!(moved_nodes, &[orig_nodes[2], orig_nodes[0], orig_nodes[1]]);

    assert_eq!(read_texts(&surface, uncmp_list), vec!["u10-next"]);
    assert_eq!(read_texts(&surface, range_list), vec!["r2", "r3", "r4"]);

    // Slide range backward (`1..3`) keeping index 2 alive!
    let r2_node = surface.store().children(range_list)[0];
    surface.run_in_runtime(|| range_h.borrow().expect("range").set(1..3));
    surface.reconcile(FrameId(3));
    assert_eq!(read_texts(&surface, range_list), vec!["r1", "r2"]);
    assert_eq!(surface.store().children(range_list)[1], r2_node);
}

#[test]
fn suspense_boundary_preserves_content_scope_toggles_connected_and_isolates_inactive_mutations() {
    let guard_holder = Rc::new(RefCell::new(None::<SuspendGuard>));
    let ctx_holder = Rc::new(RefCell::new(None::<SuspenseContext>));
    let inner_toggle_h = Rc::new(RefCell::new(None::<Signal<bool>>));
    let content_ref_h = Rc::new(RefCell::new(None::<NodeRef>));

    let gh = Rc::clone(&guard_holder);
    let ch = Rc::clone(&ctx_holder);
    let it = Rc::clone(&inner_toggle_h);
    let cr = Rc::clone(&content_ref_h);

    let mut surface = ReactiveSurface::new(SurfaceId::ROOT, move || {
        let inner_toggle = Signal::new(false);
        let content_ref = use_node_ref();
        *it.borrow_mut() = Some(inner_toggle);
        *cr.borrow_mut() = Some(content_ref);

        Node::new().test_id("host").child(SuspenseBoundary::new(
            {
                let ch2 = Rc::clone(&ch);
                Node::new()
                    .node_ref(content_ref)
                    .test_id("content")
                    .with(table_fn(move |_tx, _n| {
                        *ch2.borrow_mut() = try_use_context::<SuspenseContext>();
                    }))
                    .child(Show::new(inner_toggle, || Text("extra-inner")))
            },
            || Text("loading...").test_id("fallback"),
        ))
    });

    surface.reconcile(FrameId(1));
    let host = surface.store().children(NodeId::ROOT)[0];
    let content_node = surface
        .run_in_runtime(|| content_ref_h.borrow().expect("ref").get())
        .expect("content mounted");

    // Zero wrapper node: `host`'s direct child is `content_node`!
    assert_eq!(surface.store().children(host), &[content_node]);
    assert!(surface.store().is_connected(content_node));

    // Suspend: `Region::Switch` flips to fallback; `content_node` stays LIVE but DISCONNECTED!
    surface.run_in_runtime(|| {
        let g = ctx_holder.borrow().as_ref().expect("ctx").suspend();
        *gh.borrow_mut() = Some(g);
    });
    surface.reconcile(FrameId(2));

    assert!(surface.store().is_live(content_node));
    assert!(!surface.store().is_connected(content_node));
    let fb_kids = surface.store().children(host).to_vec();
    assert_eq!(fb_kids.len(), 1);
    assert_eq!(surface.store().row::<DebugId>(fb_kids[0]).test_id(), "fallback");
    assert!(surface.store().is_connected(fb_kids[0]));

    // Mutate `Show` inside the INACTIVE suspended `content` branch:
    // `host` MUST NOT be marked dirty / reparented while suspended!
    surface.run_in_runtime(|| inner_toggle_h.borrow().expect("toggle").set(true));
    let reparented_host = surface.reconcile(FrameId(3)).children.contains(&host);
    assert!(!reparented_host, "inactive branch mutation must not dirty `host`");
    assert_eq!(surface.store().children(host), fb_kids);
    assert!(!surface.store().is_connected(content_node));

    // Resolve suspension: EXACT same `content_node` reconnects with its updated inner child!
    surface.run_in_runtime(|| {
        let g = guard_holder.borrow_mut().take().expect("guard");
        g.resolve();
    });
    surface.reconcile(FrameId(4));

    assert_eq!(surface.store().children(host), &[content_node]);
    assert!(surface.store().is_connected(content_node));
    let inner_kids = surface.store().children(content_node);
    assert_eq!(inner_kids.len(), 1);
    assert_eq!(
        surface.store().row::<TextContent>(inner_kids[0]).text(),
        "extra-inner"
    );
}

#[test]
fn error_boundary_handles_mount_flush_and_event_errors_with_on_error_before_dispose() {
    let order = Rc::new(RefCell::new(Vec::<&'static str>::new()));
    let mode_h = Rc::new(RefCell::new(None::<Signal<u32>>));
    let reset_h = Rc::new(RefCell::new(None::<ErrorBoundaryReset>));
    let btn_ref_h = Rc::new(RefCell::new(None::<NodeRef>));

    let o_mount = Rc::clone(&order);
    let o_err = Rc::clone(&order);
    let mh = Rc::clone(&mode_h);
    let rh = Rc::clone(&reset_h);
    let br = Rc::clone(&btn_ref_h);

    let mut surface = ReactiveSurface::new(SurfaceId::ROOT, move || {
        // mode: 0 = mount Result::Err, 1 = healthy -> flush throw, 2 = healthy -> event throw
        let mode = Signal::new(0u32);
        let flush_boom = Signal::new(false);
        *mh.borrow_mut() = Some(mode);

        let rh2 = Rc::clone(&rh);
        let br2 = Rc::clone(&br);

        ErrorBoundary::new(
            move || {
                let om = Rc::clone(&o_mount);
                on_cleanup(move || om.borrow_mut().push("child-disposed"));

                let m = nativeview_reactive::untrack(|| mode.get());
                if m == 0 {
                    return AnyView::new(Err::<(), UiError>(UiError::new("mount-boom")));
                }

                let btn_ref = use_node_ref();
                *br2.borrow_mut() = Some(btn_ref);

                AnyView::new(
                    Node::new()
                        .node_ref(btn_ref)
                        .with(table_effect(flush_boom, move |_tx, _n, &boom| {
                            if boom && nativeview_reactive::untrack(|| mode.get() == 1) {
                                throw_ui_error("flush-boom");
                            }
                        }))
                        .on_press(move |_| {
                            if mode.get() == 1 {
                                flush_boom.set(true);
                            } else {
                                throw_ui_error("event-boom");
                            }
                        })
                        .child(Text("healthy")),
                )
            },
            move |report, reset| {
                *rh2.borrow_mut() = Some(reset);
                Text(format!("fallback:{}", report.message))
            },
        )
        .on_error(move |_report| {
            o_err.borrow_mut().push("on-error");
        })
    });

    // 1. Mount error (`Result::Err`) caught in Frame 1, with `on_error` BEFORE `child-disposed`!
    surface.reconcile(FrameId(1));
    let kids = surface.store().children(NodeId::ROOT);
    assert_eq!(kids.len(), 1);
    assert_eq!(
        surface.store().row::<TextContent>(kids[0]).text(),
        "fallback:mount-boom"
    );
    assert_eq!(*order.borrow(), vec!["on-error", "child-disposed"]);

    // 2. Recover to mode 1 (`healthy`), trigger flush error via press -> signal write!
    order.borrow_mut().clear();
    surface.run_in_runtime(|| {
        mode_h.borrow().expect("mode").set(1);
        reset_h.borrow().as_ref().expect("reset").reset();
    });
    surface.reconcile(FrameId(2));
    let btn = surface
        .run_in_runtime(|| btn_ref_h.borrow().expect("btn").get())
        .expect("btn mounted");
    assert_eq!(
        surface
            .store()
            .row::<TextContent>(surface.store().children(btn)[0])
            .text(),
        "healthy"
    );

    let mut batch = EventBatchBuf::new();
    batch.push_table_event(nativeview_abi::TableEventInput { table: nativeview_abi::NV_TABLE_INTERACTION, surface: SurfaceId::ROOT, node: btn, timestamp: TimestampUs(1), flags: EventFlags::EMPTY, payload: [0; 6] }, nativeview_abi::EventEnum::event_id(InteractionEvent::Press), &[]);
    assert!(surface.dispatch_events(batch.as_validated()));
    surface.reconcile(FrameId(3));
    let kids = surface.store().children(NodeId::ROOT);
    assert_eq!(
        surface.store().row::<TextContent>(kids[0]).text(),
        "fallback:flush-boom"
    );
    assert_eq!(*order.borrow(), vec!["on-error", "child-disposed"]);

    // 3. Recover to mode 2 (`healthy`), trigger direct event error!
    order.borrow_mut().clear();
    surface.run_in_runtime(|| {
        mode_h.borrow().expect("mode").set(2);
        reset_h.borrow().as_ref().expect("reset").reset();
    });
    surface.reconcile(FrameId(4));
    let btn2 = surface
        .run_in_runtime(|| btn_ref_h.borrow().expect("btn").get())
        .expect("btn2 mounted");

    batch.clear();
    batch.push_table_event(nativeview_abi::TableEventInput { table: nativeview_abi::NV_TABLE_INTERACTION, surface: SurfaceId::ROOT, node: btn2, timestamp: TimestampUs(2), flags: EventFlags::EMPTY, payload: [0; 6] }, nativeview_abi::EventEnum::event_id(InteractionEvent::Press), &[]);
    assert!(surface.dispatch_events(batch.as_validated()));
    surface.reconcile(FrameId(5));
    let kids = surface.store().children(NodeId::ROOT);
    assert_eq!(
        surface.store().row::<TextContent>(kids[0]).text(),
        "fallback:event-boom"
    );
    assert_eq!(*order.borrow(), vec!["on-error", "child-disposed"]);
}

#[test]
fn suspense_direct_child_mutation_inside_inactive_switch_branch_does_not_dirty_parent() {
    let ctx_h = Rc::new(RefCell::new(None::<SuspenseContext>));
    let guard_h = Rc::new(RefCell::new(None::<SuspendGuard>));
    let toggle_h = Rc::new(RefCell::new(None::<Signal<bool>>));

    let ch = Rc::clone(&ctx_h);
    let th = Rc::clone(&toggle_h);

    let mut surface = ReactiveSurface::new(SurfaceId::ROOT, move || {
        let toggle = Signal::new(false);
        *th.borrow_mut() = Some(toggle);

        Node::new().child(SuspenseBoundary::new(
            (
                Node::new().with(table_fn(move |_tx, _n| {
                    *ch.borrow_mut() = try_use_context::<SuspenseContext>();
                })),
                // Direct `Show` child inside `host`'s inactive Switch branch!
                Show::new(toggle, || Text("added-while-suspended")),
            ),
            || Text("fallback"),
        ))
    });

    surface.reconcile(FrameId(1));
    let host = surface.store().children(NodeId::ROOT)[0];
    assert_eq!(surface.store().children(host).len(), 1);

    // Suspend branch 0 -> host shows fallback.
    surface.run_in_runtime(|| {
        let g = ctx_h.borrow().as_ref().expect("ctx").suspend();
        *guard_h.borrow_mut() = Some(g);
    });
    surface.reconcile(FrameId(2));
    let fb = surface.store().children(host).to_vec();
    assert_eq!(fb.len(), 1);

    // Toggle `Show` directly inside inactive Switch branch 0:
    // Must update in-memory `ChildGroup` WITHOUT marking `host` dirty!
    #[cfg(feature = "probe")]
    let commits_before = surface.probe().parent_commits;

    surface.run_in_runtime(|| toggle_h.borrow().expect("toggle").set(true));
    let changes = surface.reconcile(FrameId(3));
    assert!(
        !changes.children.contains(&host),
        "mutating inactive Region::Switch branch must not mark parent dirty"
    );
    #[cfg(feature = "probe")]
    assert_eq!(surface.probe().parent_commits, commits_before);
    assert_eq!(surface.store().children(host), fb);

    // Resolve suspension: both original node and newly added `Show` text appear immediately!
    surface.run_in_runtime(|| {
        guard_h.borrow_mut().take().expect("guard").resolve();
    });
    surface.reconcile(FrameId(4));
    let resolved_kids = surface.store().children(host);
    assert_eq!(resolved_kids.len(), 2);
    assert_eq!(
        surface.store().row::<TextContent>(resolved_kids[1]).text(),
        "added-while-suspended"
    );
}

#[cfg(panic = "unwind")]
#[test]
fn error_boundary_catches_native_mount_panic() {
    let mut surface = ReactiveSurface::new(SurfaceId::ROOT, || {
        ErrorBoundary::new(
            || -> AnyView {
                panic!("native-mount-panic");
            },
            |report, _reset| Text(format!("caught:{}", report.message)),
        )
    });
    surface.reconcile(FrameId(1));
    let kids = surface.store().children(NodeId::ROOT);
    assert_eq!(kids.len(), 1);
    assert!(
        surface
            .store()
            .row::<TextContent>(kids[0])
            .text()
            .contains("native-mount-panic")
    );
}

#[test]
fn error_boundary_try_new_context_report_stale_guard_and_reset_key() {
    let key_h = Rc::new(RefCell::new(None::<Signal<u32>>));
    let should_fail_h = Rc::new(RefCell::new(None::<Signal<bool>>));
    let captured_ctx_h = Rc::new(RefCell::new(None::<ErrorBoundaryContext>));
    let reset_counts = Rc::new(RefCell::new(Vec::<u32>::new()));
    let mount_count = Rc::new(RefCell::new(0u32));

    let kh = Rc::clone(&key_h);
    let sf = Rc::clone(&should_fail_h);
    let ch = Rc::clone(&captured_ctx_h);
    let rc = Rc::clone(&reset_counts);
    let mc = Rc::clone(&mount_count);

    let mut surface = ReactiveSurface::new(SurfaceId::ROOT, move || {
        let route_key = Signal::new(1u32);
        let should_fail = Signal::new(true);
        *kh.borrow_mut() = Some(route_key);
        *sf.borrow_mut() = Some(should_fail);

        let rc_cb = nativeview_reactive::Callback::new(move |n: u32| {
            rc.borrow_mut().push(n);
        });
        let ch2 = Rc::clone(&ch);
        let mc2 = Rc::clone(&mc);

        ErrorBoundary::try_new(
            move || -> Result<AnyView, String> {
                *mc2.borrow_mut() += 1;
                if nativeview_reactive::untrack(|| should_fail.get()) {
                    return Err("fallible-mount-err".to_owned());
                }
                *ch2.borrow_mut() = use_error_boundary();
                let k = nativeview_reactive::untrack(|| route_key.get());
                Ok(AnyView::new(Text(format!("ok-key-{k}"))))
            },
            |report, _reset| Text(format!("fb:{}:r{}", report.message, report.reset_count)),
        )
        .reset_key(route_key)
        .on_reset(rc_cb)
    });

    // 1. Initial mount fails via `try_new` (Result::Err(String)) without panicking; no spurious reset.
    surface.reconcile(FrameId(1));
    let root_text = |s: &ReactiveSurface| {
        let kids = s.store().children(NodeId::ROOT);
        assert_eq!(kids.len(), 1);
        s.store().row::<TextContent>(kids[0]).text().to_owned()
    };
    assert_eq!(root_text(&surface), "fb:fallible-mount-err:r0");
    assert!(reset_counts.borrow().is_empty());

    // 2. Changing `reset_key` (1 -> 2) while tripped resets cleanly and mounts healthy child!
    surface.run_in_runtime(|| {
        should_fail_h.borrow().expect("sf").set(false);
        key_h.borrow().expect("key").set(2);
    });
    surface.reconcile(FrameId(2));
    assert_eq!(root_text(&surface), "ok-key-2");
    assert_eq!(*reset_counts.borrow(), vec![1]);
    let ctx_first_mount = captured_ctx_h.borrow().clone().expect("captured ErrorBoundaryContext");
    assert!(surface.run_in_runtime(|| ctx_first_mount.is_alive()));

    // 3. Changing `reset_key` (2 -> 3) while healthy MUST NOT reset or remount!
    let mounts_before = *mount_count.borrow();
    surface.run_in_runtime(|| key_h.borrow().expect("key").set(3));
    surface.reconcile(FrameId(3));
    assert_eq!(*mount_count.borrow(), mounts_before);
    assert_eq!(*reset_counts.borrow(), vec![1]);

    // 4. Async/deferred error via `ErrorBoundaryContext::report_result` trips boundary cleanly!
    surface.run_in_runtime(|| {
        let ok: Option<u32> = ctx_first_mount.report_result(Ok::<u32, &str>(7));
        assert_eq!(ok, Some(7));
        let err: Option<u32> = ctx_first_mount.report_result(Err::<u32, &str>("async-fetch-failed"));
        assert_eq!(err, None);
    });
    surface.reconcile(FrameId(4));
    assert_eq!(root_text(&surface), "fb:async-fetch-failed:r1");
    assert!(
        !surface.run_in_runtime(|| ctx_first_mount.is_alive()),
        "disposed child scope must mark captured context stale"
    );

    // 5. Recover via `reset_key` (3 -> 2), then verify stale `ctx_first_mount` is a safe no-op!
    surface.run_in_runtime(|| key_h.borrow().expect("key").set(2));
    surface.reconcile(FrameId(5));
    assert_eq!(root_text(&surface), "ok-key-2");
    assert_eq!(*reset_counts.borrow(), vec![1, 2]);

    surface.run_in_runtime(|| {
        assert!(
            !ctx_first_mount.report_message("stale-async-error"),
            "stale context from disposed child scope must be ignored"
        );
    });
    surface.reconcile(FrameId(6));
    assert_eq!(root_text(&surface), "ok-key-2");
}

#[test]
fn error_boundary_reset_key_infers_signal_local_memo_closure_and_static_without_turbofish() {
    let local_h = Rc::new(RefCell::new(None::<nativeview_reactive::LocalSignal<String>>));
    let memo_src_h = Rc::new(RefCell::new(None::<Signal<u32>>));
    let closure_src_h = Rc::new(RefCell::new(None::<Signal<u32>>));
    let fail_local_h = Rc::new(RefCell::new(None::<Signal<bool>>));
    let fail_memo_h = Rc::new(RefCell::new(None::<Signal<bool>>));
    let fail_closure_h = Rc::new(RefCell::new(None::<Signal<bool>>));

    let lh = Rc::clone(&local_h);
    let msh = Rc::clone(&memo_src_h);
    let csh = Rc::clone(&closure_src_h);
    let flh = Rc::clone(&fail_local_h);
    let fmh = Rc::clone(&fail_memo_h);
    let fch = Rc::clone(&fail_closure_h);

    let mut surface = ReactiveSurface::new(SurfaceId::ROOT, move || {
        let local_key = nativeview_reactive::LocalSignal::new("a".to_owned());
        let memo_src = Signal::new(1u32);
        let memo_key = nativeview_reactive::Memo::new(move || memo_src.get() * 10);
        let closure_src = Signal::new(100u32);

        let fail_local = Signal::new(true);
        let fail_memo = Signal::new(true);
        let fail_closure = Signal::new(true);

        *lh.borrow_mut() = Some(local_key);
        *msh.borrow_mut() = Some(memo_src);
        *csh.borrow_mut() = Some(closure_src);
        *flh.borrow_mut() = Some(fail_local);
        *fmh.borrow_mut() = Some(fail_memo);
        *fch.borrow_mut() = Some(fail_closure);

        let b_local = ErrorBoundary::try_new(
            move || -> Result<AnyView, &'static str> {
                if nativeview_reactive::untrack(|| fail_local.get()) {
                    return Err("local-err");
                }
                Ok(AnyView::new(Text("local-ok")))
            },
            |r, _| Text(format!("local-fb:{}", r.message)),
        )
        .reset_key(local_key);

        let b_memo = ErrorBoundary::try_new(
            move || -> Result<AnyView, &'static str> {
                if nativeview_reactive::untrack(|| fail_memo.get()) {
                    return Err("memo-err");
                }
                Ok(AnyView::new(Text("memo-ok")))
            },
            |r, _| Text(format!("memo-fb:{}", r.message)),
        )
        .reset_key(memo_key);

        let b_closure = ErrorBoundary::try_new(
            move || -> Result<AnyView, &'static str> {
                if nativeview_reactive::untrack(|| fail_closure.get()) {
                    return Err("closure-err");
                }
                Ok(AnyView::new(Text("closure-ok")))
            },
            |r, _| Text(format!("closure-fb:{}", r.message)),
        )
        .reset_key(move || closure_src.get());

        // Static key values compile cleanly without turbofish too.
        let b_static_int = ErrorBoundary::new(|| Text("static-int"), |_, _| Text("fb"))
            .reset_key(42u32);
        let b_static_str = ErrorBoundary::new(|| Text("static-str"), |_, _| Text("fb"))
            .reset_key("route-a");
        let b_static_owned = ErrorBoundary::new(|| Text("static-owned"), |_, _| Text("fb"))
            .reset_key(String::from("route-b"));

        (b_local, b_memo, b_closure, b_static_int, b_static_str, b_static_owned)
    });

    let texts = |s: &ReactiveSurface| -> Vec<String> {
        s.store()
            .children(NodeId::ROOT)
            .iter()
            .map(|&n| s.store().row::<TextContent>(n).text().to_owned())
            .collect()
    };

    surface.reconcile(FrameId(1));
    assert_eq!(
        texts(&surface),
        vec![
            "local-fb:local-err",
            "memo-fb:memo-err",
            "closure-fb:closure-err",
            "static-int",
            "static-str",
            "static-owned",
        ]
    );

    surface.run_in_runtime(|| {
        fail_local_h.borrow().expect("fl").set(false);
        fail_memo_h.borrow().expect("fm").set(false);
        fail_closure_h.borrow().expect("fc").set(false);
        local_h.borrow().expect("lk").set("b".to_owned());
        memo_src_h.borrow().expect("ms").set(2);
        closure_src_h.borrow().expect("cs").set(101);
    });
    surface.reconcile(FrameId(2));
    assert_eq!(
        texts(&surface),
        vec![
            "local-ok",
            "memo-ok",
            "closure-ok",
            "static-int",
            "static-str",
            "static-owned",
        ]
    );
}

#[test]
fn use_error_boundary_escalates_from_tripped_fallback_and_is_safe_outside_or_across_runtimes() {
    // 1. Outside any entered ReactiveRuntime, `use_error_boundary()` returns None without panicking.
    assert!(use_error_boundary().is_none());

    let fallback_ctx_h = Rc::new(RefCell::new(None::<ErrorBoundaryContext>));
    let fch = Rc::clone(&fallback_ctx_h);

    let mut surface = ReactiveSurface::new(SurfaceId::ROOT, move || {
        let fch2 = Rc::clone(&fch);
        ErrorBoundary::new(
            move || {
                let fch3 = Rc::clone(&fch2);
                ErrorBoundary::try_new(
                    || -> Result<AnyView, &'static str> { Err("inner-boom") },
                    move |inner_rep, _reset| {
                        // Inside inner fallback: inner boundary is tripped, so `use_error_boundary()`
                        // MUST resolve to the enclosing untripped outer ErrorBoundary!
                        *fch3.borrow_mut() = use_error_boundary();
                        Text(format!("inner-fb:{}", inner_rep.message))
                    },
                )
            },
            |outer_rep, _reset| Text(format!("outer-fb:{}", outer_rep.message)),
        )
    });

    let root_text = |s: &ReactiveSurface| {
        let kids = s.store().children(NodeId::ROOT);
        assert_eq!(kids.len(), 1);
        s.store().row::<TextContent>(kids[0]).text().to_owned()
    };

    surface.reconcile(FrameId(1));
    assert_eq!(root_text(&surface), "inner-fb:inner-boom");

    let outer_ctx = fallback_ctx_h
        .borrow()
        .clone()
        .expect("fallback inside nested ErrorBoundary must resolve outer boundary");

    // 2. Outside any runtime: `is_alive()` and `report_message()` must return false (never panic!).
    assert!(!outer_ctx.is_alive());
    assert!(!outer_ctx.report_message("outside-runtime-ignored"));

    // 3. Inside a DIFFERENT surface's runtime: must return false (never cross-talk or false-positive!).
    let other_surface = ReactiveSurface::new(SurfaceId::new(99, 1), || Text("other"));
    other_surface.run_in_runtime(|| {
        assert!(!outer_ctx.is_alive());
        assert!(!outer_ctx.report_message("wrong-runtime-ignored"));
    });
    surface.reconcile(FrameId(2));
    assert_eq!(root_text(&surface), "inner-fb:inner-boom");

    // 4. Inside the owning surface's runtime: escalates cleanly to the enclosing outer boundary!
    surface.run_in_runtime(|| {
        assert!(outer_ctx.is_alive());
        assert!(outer_ctx.report_message("fallback-async-boom"));
    });
    surface.reconcile(FrameId(3));
    assert_eq!(root_text(&surface), "outer-fb:fallback-async-boom");
}
