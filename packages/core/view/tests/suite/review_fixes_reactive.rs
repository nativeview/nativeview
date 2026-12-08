//! Regression tests for reactive, control-flow, boundary, list, and drop-safety fixes
//! (findings #2, #3, #4, #6, #7, #14, #20).

use std::cell::{Cell, RefCell};
use std::ops::Range;
use std::rc::Rc;

use nativeview_abi::{FrameId, SurfaceId};
use nativeview_reactive::{
    on_cleanup, throw_ui_error, try_use_context, LocalSignal, SharedSignal, Signal,
    SuspenseContext, UiError,
};
use nativeview_store::NodeId;
use nativeview_tables::tables::{TextContent, Visual};
use nativeview_view::prelude::*;

#[test]
fn control_flow_and_modifiers_untrack_child_mount_reads() {
    let inner_sig_h = Rc::new(RefCell::new(None::<Signal<u32>>));
    let show_mounts = Rc::new(Cell::new(0u32));
    let for_mounts = Rc::new(Cell::new(0u32));
    let for_keyed_mounts = Rc::new(Cell::new(0u32));
    let err_mounts = Rc::new(Cell::new(0u32));
    let when_mounts = Rc::new(Cell::new(0u32));

    let ish = Rc::clone(&inner_sig_h);
    let sm = Rc::clone(&show_mounts);
    let fm = Rc::clone(&for_mounts);
    let fkm = Rc::clone(&for_keyed_mounts);
    let em = Rc::clone(&err_mounts);
    let wm = Rc::clone(&when_mounts);

    let mut surface = ReactiveSurface::new(SurfaceId::ROOT, move || {
        let inner = Signal::new(1u32);
        let cond = Signal::new(true);
        let items = LocalSignal::new(vec![10u32]);
        let keys = LocalSignal::new(vec![20u32]);
        *ish.borrow_mut() = Some(inner);

        Node::new()
            .when(cond, move || {
                wm.set(wm.get() + 1);
                let _ = inner.get();
                table_fn(|_tx, _n| {})
            })
            .child(Show::new(cond, move || {
                sm.set(sm.get() + 1);
                let _ = inner.get();
                Text("shown")
            }))
            .child(For::new(
                items,
                |x| *x,
                move |_item| {
                    fm.set(fm.get() + 1);
                    let _ = inner.get();
                    Text("row")
                },
            ))
            .child(ForKeyed::new(keys, move |_k| {
                fkm.set(fkm.get() + 1);
                let _ = inner.get();
                Text("keyed")
            }))
            .child(ErrorBoundary::new(
                move || {
                    em.set(em.get() + 1);
                    let _ = inner.get();
                    Text("safe")
                },
                |_r, _reset| Text("fallback"),
            ))
    });

    surface.reconcile(FrameId(1));
    assert_eq!(show_mounts.get(), 1);
    assert_eq!(for_mounts.get(), 1);
    assert_eq!(for_keyed_mounts.get(), 1);
    assert_eq!(err_mounts.get(), 1);
    assert_eq!(when_mounts.get(), 1);

    // Mutating `inner` must NOT re-trigger any outer control-flow / boundary / when effect!
    surface.run_in_runtime(|| inner_sig_h.borrow().expect("inner").set(2));
    surface.reconcile(FrameId(2));
    assert_eq!(show_mounts.get(), 1);
    assert_eq!(for_mounts.get(), 1);
    assert_eq!(for_keyed_mounts.get(), 1);
    assert_eq!(err_mounts.get(), 1);
    assert_eq!(when_mounts.get(), 1);
}

#[test]
fn for_cleanup_and_table_effect_write_source_local_signal_without_borrow_conflict() {
    let list_h = Rc::new(RefCell::new(None::<LocalSignal<Vec<u32>>>));
    let keyed_h = Rc::new(RefCell::new(None::<LocalSignal<Vec<u32>>>));
    let eff_sig_h = Rc::new(RefCell::new(None::<LocalSignal<u32>>));
    let cleanup_writes = Rc::new(Cell::new(0u32));
    let effect_writes = Rc::new(Cell::new(0u32));

    let lh = Rc::clone(&list_h);
    let kh = Rc::clone(&keyed_h);
    let eh = Rc::clone(&eff_sig_h);
    let cw1 = Rc::clone(&cleanup_writes);
    let cw2 = Rc::clone(&cleanup_writes);
    let ew = Rc::clone(&effect_writes);

    let mut surface = ReactiveSurface::new(SurfaceId::ROOT, move || {
        let list = LocalSignal::new(vec![1u32, 2]);
        let keyed = LocalSignal::new(vec![10u32, 20]);
        let eff_sig = LocalSignal::new(0u32);
        *lh.borrow_mut() = Some(list);
        *kh.borrow_mut() = Some(keyed);
        *eh.borrow_mut() = Some(eff_sig);

        Node::new()
            .with(table_effect(eff_sig, move |_tx, _n, &val: &u32| {
                if val == 1 {
                    // Writing back to the source LocalSignal inside table_effect must NOT panic!
                    eff_sig.set(2);
                    ew.set(ew.get() + 1);
                }
            }))
            .child(For::new(
                list,
                |x| *x,
                move |item| {
                    let id = item.get();
                    let cw = Rc::clone(&cw1);
                    on_cleanup(move || {
                        if id == 2 {
                            // Mutating source `list` during row cleanup must NOT BorrowConflict!
                            list.try_write(|v| {
                                if !v.contains(&99) {
                                    v.push(99);
                                }
                            })
                            .expect("no BorrowConflict on list");
                            cw.set(cw.get() + 1);
                        }
                    });
                    Node::new()
                },
            ))
            .child(ForKeyed::new(keyed, move |k| {
                let cw = Rc::clone(&cw2);
                on_cleanup(move || {
                    if k == 20 {
                        keyed
                            .try_write(|v| {
                                if !v.contains(&999) {
                                    v.push(999);
                                }
                            })
                            .expect("no BorrowConflict on keyed");
                        cw.set(cw.get() + 1);
                    }
                });
                Node::new()
            }))
    });

    surface.reconcile(FrameId(1));
    surface.run_in_runtime(|| {
        list_h.borrow().expect("list").set(vec![1]);
        keyed_h.borrow().expect("keyed").set(vec![10]);
        eff_sig_h.borrow().expect("eff").set(1);
    });
    surface.reconcile(FrameId(2));

    assert_eq!(cleanup_writes.get(), 2);
    assert_eq!(effect_writes.get(), 1);
    surface.run_in_runtime(|| {
        assert_eq!(list_h.borrow().expect("list").get(), vec![1, 99]);
        assert_eq!(keyed_h.borrow().expect("keyed").get(), vec![10, 999]);
        assert_eq!(eff_sig_h.borrow().expect("eff").get(), 2);
    });
}

#[test]
fn dropping_surface_b_inside_surface_a_runtime_preserves_surface_a_triggers() {
    let shared = SharedSignal::new(1u32);
    let shared_a = shared.clone();
    let shared_b = shared.clone();

    let mut surface_a = ReactiveSurface::new(SurfaceId::ROOT, move || {
        let h = shared_a.subscribe();
        Text(move || format!("A={}", h.get()))
    });
    let mut surface_b = ReactiveSurface::new(SurfaceId::from_raw_or_null(2), move || {
        let h = shared_b.subscribe();
        Text(move || format!("B={}", h.get()))
    });

    surface_a.reconcile(FrameId(1));
    surface_b.reconcile(FrameId(1));

    // Drop Surface B WHILE Surface A's runtime is entered!
    surface_a.run_in_runtime(move || {
        drop(surface_b);
    });

    // Mutate `shared` -> Surface A's trigger must still be alive and update cleanly!
    shared.set(77);
    surface_a.reconcile(FrameId(2));
    let node_a = surface_a.store().children(NodeId::ROOT)[0];
    assert_eq!(surface_a.store().row::<TextContent>(node_a).text(), "A=77");
}

#[test]
fn suspense_boundary_fallback_inherits_outer_context_not_self() {
    let outer_ctx_h = Rc::new(RefCell::new(None::<SuspenseContext>));
    let inner_ctx_h = Rc::new(RefCell::new(None::<SuspenseContext>));
    let fallback_ctx_is_outer = Rc::new(Cell::new(false));
    let standalone_fb_has_ctx = Rc::new(Cell::new(true));

    let och = Rc::clone(&outer_ctx_h);
    let ich = Rc::clone(&inner_ctx_h);
    let fbo = Rc::clone(&fallback_ctx_is_outer);
    let sfb = Rc::clone(&standalone_fb_has_ctx);
    let och_for_fb = Rc::clone(&outer_ctx_h);
    let ich_for_fb = Rc::clone(&inner_ctx_h);

    let mut surface = ReactiveSurface::new(SurfaceId::ROOT, move || {
        Node::new()
            .child(SuspenseBoundary::new(
                Node::new()
                    .with(table_fn(move |_tx, _n| {
                        *och.borrow_mut() = try_use_context::<SuspenseContext>();
                    }))
                    .child(SuspenseBoundary::new(
                        Node::new().with(table_fn(move |_tx, _n| {
                            *ich.borrow_mut() = try_use_context::<SuspenseContext>();
                        })),
                        move || {
                            // Inner fallback must see OUTER's SuspenseContext, NOT inner's!
                            if let Some(fb_ctx) = try_use_context::<SuspenseContext>() {
                                let outer_guard = fb_ctx.suspend();
                                let outer_susp = och_for_fb
                                    .borrow()
                                    .as_ref()
                                    .is_some_and(SuspenseContext::is_suspended);
                                let inner_before_drop = ich_for_fb
                                    .borrow()
                                    .as_ref()
                                    .is_some_and(SuspenseContext::is_suspended);
                                drop(outer_guard);
                                // Outer suspended when fb_ctx suspended, proving fb_ctx == outer.
                                fbo.set(outer_susp && inner_before_drop);
                            }
                            Text("inner-fallback")
                        },
                    )),
                || Text("outer-fallback"),
            ))
            .child(SuspenseBoundary::new(
                Node::new(),
                move || {
                    sfb.set(try_use_context::<SuspenseContext>().is_some());
                    Text("standalone-fb")
                },
            ))
    });

    surface.reconcile(FrameId(1));
    let inner_ctx = inner_ctx_h.borrow().clone().expect("inner ctx");
    let guard = surface.run_in_runtime(|| inner_ctx.suspend());
    surface.reconcile(FrameId(2));

    assert!(
        fallback_ctx_is_outer.get(),
        "inner SuspenseBoundary fallback must inherit outer SuspenseContext, not self"
    );
    surface.run_in_runtime(|| drop(guard));
    surface.reconcile(FrameId(3));
}

#[test]
fn for_lists_clean_up_on_panic_and_stop_on_non_unwinding_fault() {
    // 1. Non-unwinding fault (`Result::Err` / `throw_ui_error`) stops mounting remaining rows!
    let mounted_for = Rc::new(RefCell::new(Vec::<u32>::new()));
    let mounted_keyed = Rc::new(RefCell::new(Vec::<u32>::new()));
    let mounted_range = Rc::new(RefCell::new(Vec::<usize>::new()));

    let mf = Rc::clone(&mounted_for);
    let mk = Rc::clone(&mounted_keyed);
    let mr = Rc::clone(&mounted_range);

    let mut surface = ReactiveSurface::new(SurfaceId::ROOT, move || {
        Node::new()
            .child(ErrorBoundary::new(
                move || {
                    let mf = Rc::clone(&mf);
                    For::new(vec![0u32, 1, 2, 3, 4], |x| *x, move |sig| {
                        let v = sig.get();
                        mf.borrow_mut().push(v);
                        if v == 1 {
                            Err::<Node, _>(UiError::new("row-1-fault"))
                        } else {
                            Ok(Node::new())
                        }
                    })
                },
                |_, _| Text("for-fb"),
            ))
            .child(ErrorBoundary::new(
                move || {
                    let mk = Rc::clone(&mk);
                    ForKeyed::new(vec![0u32, 1, 2, 3], move |k| {
                        mk.borrow_mut().push(k);
                        if k == 1 {
                            throw_ui_error("keyed-1-fault");
                        }
                        Node::new()
                    })
                },
                |_, _| Text("keyed-fb"),
            ))
            .child(ErrorBoundary::new(
                move || {
                    let mr = Rc::clone(&mr);
                    ForKeyed::range(0..5usize, move |idx| {
                        mr.borrow_mut().push(idx);
                        if idx == 2 {
                            throw_ui_error("range-2-fault");
                        }
                        Node::new()
                    })
                },
                |_, _| Text("range-fb"),
            ))
    });

    surface.reconcile(FrameId(1));
    assert_eq!(*mounted_for.borrow(), vec![0, 1]);
    assert_eq!(*mounted_keyed.borrow(), vec![0, 1]);
    assert_eq!(*mounted_range.borrow(), vec![0, 1, 2]);

    let root = surface.store().children(NodeId::ROOT)[0];
    let kids = surface.store().children(root);
    assert_eq!(kids.len(), 3);
    assert_eq!(surface.store().row::<TextContent>(kids[0]).text(), "for-fb");
    assert_eq!(
        surface.store().row::<TextContent>(kids[1]).text(),
        "keyed-fb"
    );
    assert_eq!(
        surface.store().row::<TextContent>(kids[2]).text(),
        "range-fb"
    );

    // 2. Panic mid-update inside `ForKeyed` / `ForKeyedRange` cleans up unattached region/scope
    //    and preserves consistent live rows without dangling freed regions.
    let keys_h = Rc::new(RefCell::new(None::<LocalSignal<Vec<u32>>>));
    let kh = Rc::clone(&keys_h);
    let mut panic_surface = ReactiveSurface::new(SurfaceId::ROOT, move || {
        let keys = LocalSignal::new(vec![1u32, 2]);
        *kh.borrow_mut() = Some(keys);
        ErrorBoundary::new(
            move || {
                ForKeyed::new(keys, |k| {
                    if k == 99 {
                        panic!("boom on row 99");
                    }
                    Text(format!("k={k}"))
                })
            },
            |_, _| Text("panic-recovered"),
        )
    });
    panic_surface.reconcile(FrameId(1));
    panic_surface.run_in_runtime(|| keys_h.borrow().expect("keys").set(vec![2, 99, 100]));
    panic_surface.reconcile(FrameId(2));
    let root_kids = panic_surface.store().children(NodeId::ROOT);
    assert_eq!(root_kids.len(), 1);
    assert_eq!(
        panic_surface.store().row::<TextContent>(root_kids[0]).text(),
        "panic-recovered"
    );
}

#[test]
fn lazy_shared_signal_props_construct_outside_runtime_and_bind_to_child_scope() {
    let op_shared = SharedSignal::new(0.25f32);
    let text_shared = SharedSignal::new(String::from("hello"));
    let opt_shared = SharedSignal::new(Some(String::from("tid-1")));

    // Construct views completely OUTSIDE `runtime.enter()`!
    let prebuilt_node = Node::new()
        .opacity(op_shared.clone())
        .test_id(opt_shared.clone())
        .child(Text(text_shared.clone()));

    let show_h = Rc::new(RefCell::new(None::<Signal<bool>>));
    let sh = Rc::clone(&show_h);
    let prebuilt_slot = Rc::new(RefCell::new(Some(prebuilt_node)));

    let mut surface = ReactiveSurface::new(SurfaceId::ROOT, move || {
        let show = Signal::new(true);
        *sh.borrow_mut() = Some(show);
        let slot = Rc::clone(&prebuilt_slot);
        Node::new().child(Show::new(show, move || {
            slot.borrow_mut().take().unwrap_or_default()
        }))
    });

    surface.reconcile(FrameId(1));
    let outer = surface.store().children(NodeId::ROOT)[0];
    let mounted = surface.store().children(outer)[0];
    let txt = surface.store().children(mounted)[0];
    assert!((surface.store().row::<Visual>(mounted).opacity() - 0.25).abs() < 1e-6);
    assert_eq!(surface.store().row::<TextContent>(txt).text(), "hello");

    op_shared.set(0.75);
    text_shared.set(String::from("updated"));
    surface.reconcile(FrameId(2));
    assert!((surface.store().row::<Visual>(mounted).opacity() - 0.75).abs() < 1e-6);
    assert_eq!(surface.store().row::<TextContent>(txt).text(), "updated");

    // Flipping `Show` off disposes the child scope and unsubscribes the lazy `SharedSignal`s cleanly.
    surface.run_in_runtime(|| show_h.borrow().expect("show").set(false));
    surface.reconcile(FrameId(3));
    assert!(surface.store().children(outer).is_empty());
}

#[test]
fn for_caches_computed_key_once_and_show_skips_empty_fallback_scope() {
    let key_calls = Rc::new(Cell::new(0u32));
    let kc = Rc::clone(&key_calls);
    let list_h = Rc::new(RefCell::new(None::<LocalSignal<Vec<u32>>>));
    let show_h = Rc::new(RefCell::new(None::<Signal<bool>>));
    let lh = Rc::clone(&list_h);
    let sh = Rc::clone(&show_h);

    let mut surface = ReactiveSurface::new(SurfaceId::ROOT, move || {
        let items = LocalSignal::new(vec![1u32, 2, 3]);
        let show = Signal::new(false);
        *lh.borrow_mut() = Some(items);
        *sh.borrow_mut() = Some(show);
        Node::new()
            .child(For::new(
                items,
                move |x| {
                    kc.set(kc.get() + 1);
                    *x
                },
                |_sig| Node::new(),
            ))
            .child(Show::new(show, Node::new))
    });

    surface.reconcile(FrameId(1));
    // 3 initial items -> `key_fn` called strictly 3 times (never twice per new row!).
    assert_eq!(key_calls.get(), 3);

    // Insert 1 new item -> 4 items in list -> strictly 4 calls (total 7).
    surface.run_in_runtime(|| list_h.borrow().expect("list").set(vec![1, 2, 3, 4]));
    surface.reconcile(FrameId(2));
    assert_eq!(key_calls.get(), 7);

    // Toggle `Show` (with no fallback) false -> true -> false cleanly.
    surface.run_in_runtime(|| show_h.borrow().expect("show").set(true));
    surface.reconcile(FrameId(3));
    let root = surface.store().children(NodeId::ROOT)[0];
    assert_eq!(surface.store().children(root).len(), 5);
    surface.run_in_runtime(|| show_h.borrow().expect("show").set(false));
    surface.reconcile(FrameId(4));
    assert_eq!(surface.store().children(root).len(), 4);
    let _ = Range::<usize>::default();
}

#[test]
fn trait_value_scope_reads_parent_not_self_across_updates() {
    use nativeview_interop::traits::{
        use_trait, ReactiveTraitStore, SafeAreaEdges, SafeAreaInsets, TraitStore,
    };
    use nativeview_tables::tables::TextContent;
    use nativeview_view::{Text, TraitProvider, TraitValueScope};

    let mut raw = TraitStore::new();
    raw.set::<SafeAreaInsets>(SafeAreaInsets::new(59.0, 0.0, 34.0, 0.0));
    let store = ReactiveTraitStore::new_root(raw);
    let store_for_mount = store.clone();

    let mut surface = ReactiveSurface::new(SurfaceId::ROOT, move || {
        TraitProvider::new(
            store_for_mount,
            TraitValueScope::<SafeAreaInsets, _>::new(
                || use_trait::<SafeAreaInsets>().consuming(SafeAreaEdges::TOP),
                Text(|| {
                    let s = use_trait::<SafeAreaInsets>();
                    format!("{}:{}:{}:{}", s.top, s.right, s.bottom, s.left)
                }),
            ),
        )
    });

    surface.reconcile(FrameId(1));
    let text_node = surface.store().children(NodeId::ROOT)[0];
    assert_eq!(
        surface.store().row::<TextContent>(text_node).text(),
        "0:0:34:0"
    );

    // Rotate portrait -> landscape: override closure must re-read parent store, never its own layer.
    surface.run_in_runtime(|| {
        assert!(store.set::<SafeAreaInsets>(SafeAreaInsets::new(0.0, 59.0, 21.0, 59.0)));
    });
    surface.reconcile(FrameId(2));
    assert_eq!(
        surface.store().row::<TextContent>(text_node).text(),
        "0:59:21:59"
    );

    // Rotate back to portrait: top stays consumed, bottom restores to 34.
    surface.run_in_runtime(|| {
        assert!(store.set::<SafeAreaInsets>(SafeAreaInsets::new(47.0, 0.0, 34.0, 0.0)));
    });
    surface.reconcile(FrameId(3));
    assert_eq!(
        surface.store().row::<TextContent>(text_node).text(),
        "0:0:34:0"
    );
}

#[test]
fn view_safe_area_pads_consumes_and_exposes_window_insets_without_ui() {
    use nativeview_abi::EdgeInsets;
    use nativeview_interop::traits::{ReactiveTraitStore, TraitStore};
    use nativeview_tables::tables::{Layout, TextContent};
    use nativeview_tables::TestIdExt;
    use nativeview_view::{
        use_safe_area_insets, use_window_safe_area_insets, SafeArea, SafeAreaEdges,
        SafeAreaInsets, Text, TraitProvider,
    };

    let mut raw = TraitStore::new();
    raw.set::<SafeAreaInsets>(SafeAreaInsets::new(59.0, 0.0, 34.0, 0.0));
    let store = ReactiveTraitStore::new_root(raw);
    let store_for_mount = store.clone();

    let mut surface = ReactiveSurface::new(SurfaceId::ROOT, move || {
        TraitProvider::new(
            store_for_mount,
            SafeArea::new()
                .test_id("outer-sa")
                .edges(SafeAreaEdges::TOP | SafeAreaEdges::HORIZONTAL)
                .base_padding(EdgeInsets::all(8.0))
                .children((
                    Text(|| {
                        let s = use_safe_area_insets();
                        format!("{}:{}:{}:{}", s.top, s.right, s.bottom, s.left)
                    })
                    .test_id("scoped"),
                    Text(|| {
                        let s = use_window_safe_area_insets();
                        format!("{}:{}:{}:{}", s.top, s.right, s.bottom, s.left)
                    })
                    .test_id("raw"),
                    SafeArea::new()
                        .test_id("inner-sa")
                        .child(Text("inner")),
                )),
        )
    });

    surface.reconcile(FrameId(1));
    let outer = surface.store().find_by_test_id("outer-sa").expect("outer");
    let outer_l = surface.store().try_row::<Layout>(outer).expect("layout");
    assert_eq!(outer_l.padding_top().value(), 67.0);
    assert_eq!(outer_l.padding_bottom().value(), 8.0);

    let scoped = surface.store().find_by_test_id("scoped").expect("scoped");
    let raw_node = surface.store().find_by_test_id("raw").expect("raw");
    assert_eq!(surface.store().row::<TextContent>(scoped).text(), "0:0:34:0");
    assert_eq!(surface.store().row::<TextContent>(raw_node).text(), "59:0:34:0");

    let inner = surface.store().find_by_test_id("inner-sa").expect("inner");
    let inner_l = surface.store().try_row::<Layout>(inner).expect("inner layout");
    assert_eq!(inner_l.padding_top().value(), 0.0);
    assert_eq!(inner_l.padding_bottom().value(), 34.0);
}

#[test]
fn view_safe_area_caller_nv_style_padding_merges_additively_with_insets() {
    use nativeview_abi::EdgeInsets;
    use nativeview_interop::traits::{ReactiveTraitStore, TraitStore};
    use nativeview_style::TypedStyle;
    use nativeview_tables::tables::Layout;
    use nativeview_tables::TestIdExt;
    use nativeview_view::{SafeArea, SafeAreaEdges, SafeAreaInsets, Text, TraitProvider};

    let mut raw = TraitStore::new();
    raw.set::<SafeAreaInsets>(SafeAreaInsets::new(59.0, 20.0, 34.0, 16.0));
    let store = ReactiveTraitStore::new_root(raw);
    let store_for_mount = store.clone();

    let mut surface = ReactiveSurface::new(SurfaceId::ROOT, move || {
        TraitProvider::new(
            store_for_mount,
            (
                SafeArea::new()
                    .test_id("sa-all")
                    .nv_style(TypedStyle::new().padding(12.0))
                    .child(Text("all")),
                SafeArea::new()
                    .test_id("sa-partial")
                    .edges(SafeAreaEdges::TOP | SafeAreaEdges::HORIZONTAL)
                    .base_padding(EdgeInsets::all(8.0))
                    .nv_style(TypedStyle::new().padding_top(12.0))
                    .child(Text("partial")),
            ),
        )
    });

    surface.reconcile(FrameId(1));
    let sa_all = surface.store().find_by_test_id("sa-all").expect("sa-all");
    let all_l = surface.store().try_row::<Layout>(sa_all).expect("layout");
    assert_eq!(all_l.padding_top().value(), 71.0);
    assert_eq!(all_l.padding_right().value(), 32.0);
    assert_eq!(all_l.padding_bottom().value(), 46.0);
    assert_eq!(all_l.padding_left().value(), 28.0);

    let sa_partial = surface
        .store()
        .find_by_test_id("sa-partial")
        .expect("sa-partial");
    let part_l = surface
        .store()
        .try_row::<Layout>(sa_partial)
        .expect("layout");
    assert_eq!(part_l.padding_top().value(), 71.0);
    assert_eq!(part_l.padding_right().value(), 28.0);
    assert_eq!(part_l.padding_bottom().value(), 8.0);
    assert_eq!(part_l.padding_left().value(), 24.0);

    // Rotate to zero insets: caller padding stays intact while safe-area drops cleanly to 0.
    surface.run_in_runtime(|| {
        assert!(store.set::<SafeAreaInsets>(SafeAreaInsets::ZERO));
    });
    surface.reconcile(FrameId(2));
    let all_l2 = surface.store().try_row::<Layout>(sa_all).expect("layout");
    assert_eq!(all_l2.padding_top().value(), 12.0);
    assert_eq!(all_l2.padding_right().value(), 12.0);
    assert_eq!(all_l2.padding_bottom().value(), 12.0);
    assert_eq!(all_l2.padding_left().value(), 12.0);
}
