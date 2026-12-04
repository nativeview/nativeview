#![cfg(not(target_arch = "wasm32"))]
//! `QuerySuspense` integration & regression tests for `nativeview-query-view`:
//! - Multi-boundary shared fetch without `SuspendWaiter` + sole wrapper contract
//! - `ErrorBoundary` `retain_live_as_errored()` before child disposal + Reset recovery
//! - Sibling `ErrorBoundary` unmounting a suspending query auto-drops `SuspendGuard`
//! - Nested SSR waterfall `QuerySuspense` + `SsrBoundaryRegistry` atomic settlement
//! - Hoisted `use_query` outside `ErrorBoundary`, outside `Show`, and across sibling
//!   `QuerySuspense` boundaries (reader-scoped `SuspendGuard` & `BoundaryQuerySet` cleanup)

mod common;

use core::cell::{Cell, RefCell};
use std::rc::Rc;

use common::{new_web_backend, pump_settled, ControlledTransport, GetItem};
use nativeview_abi::{FrameId, SurfaceId};
use nativeview_query::{ManualClock, QueryClientConfig, Shared};
use nativeview_query_view::prelude::*;
use nativeview_reactive::{create_effect, provide_context, throw_ui_error, Signal};
use nativeview_view::{ErrorBoundary, Node, ReactiveSurface, Show, Text};
use nativeview_web_html::{StreamBoundary, StreamSlotRole};

#[test]
fn multi_boundary_shared_fetch_without_suspend_waiter_and_sole_wrapper_contract() {
    let transport = ControlledTransport::new(true);
    let client = erased_query_client_with_clock(
        transport.clone(),
        Shared::new(ManualClock::new(1_000)),
        QueryClientConfig::default(),
    );
    let mut web = new_web_backend();
    let client_mount = client.clone();

    let mut surface = ReactiveSurface::new(SurfaceId::ROOT, move || {
        QueryClientProvider::new(client_mount, || {
            Node::new()
                .child(
                    QuerySuspense::new(
                        || {
                            let q = use_query::<GetItem>(42);
                            q.render_suspended(|item| Text(format!("A:{}", item.name)))
                        },
                        || Text("LOADING_A"),
                    )
                    .id("slot-a"),
                )
                .child(
                    QuerySuspense::new(
                        || {
                            let q = use_query::<GetItem>(42);
                            q.render_suspended(|item| Text(format!("B:{}", item.name)))
                        },
                        || Text("LOADING_B"),
                    )
                    .id("slot-b"),
                )
        })
    });

    let mut frame = 0u64;
    pump_settled(&mut surface, &mut frame);
    surface
        .commit_to(FrameId(frame), &mut web)
        .expect("commit suspended");
    let html_pending = web.render_html(surface.store());
    assert!(html_pending.contains("LOADING_A"), "{html_pending}");
    assert!(html_pending.contains("LOADING_B"), "{html_pending}");
    assert!(
        html_pending.contains("data-nv-suspense=\"slot-a\""),
        "{html_pending}"
    );
    assert!(
        html_pending.contains("data-nv-stream-slot=\"slot-a\""),
        "{html_pending}"
    );
    assert!(
        html_pending.contains("data-nv-suspense=\"slot-b\""),
        "{html_pending}"
    );
    assert!(
        html_pending.contains("data-nv-stream-slot=\"slot-b\""),
        "{html_pending}"
    );

    // Verify dedicated `data-nv-suspense` wrapper node has NvStreamSlot as its SOLE direct child!
    for slot_id in ["slot-a", "slot-b"] {
        let wrapper = surface
            .store()
            .live_nodes()
            .find(|&n| {
                surface
                    .store()
                    .try_row::<StreamBoundary>(n)
                    .is_some_and(|b| b.suspense() == slot_id)
            })
            .expect("wrapper node");
        let children = surface.store().children(wrapper);
        assert_eq!(children.len(), 1, "sole direct child for {slot_id}");
        let slot_row = surface
            .store()
            .try_row::<StreamBoundary>(children[0])
            .expect("NvStreamSlot row");
        assert_eq!(slot_row.stream_slot(), slot_id);
        assert_eq!(slot_row.slot_role(), Some(StreamSlotRole::Output));
    }

    // Release the SINGLE shared fetch -> BOTH boundaries resolve from 1 transport call!
    transport.release();
    pump_settled(&mut surface, &mut frame);
    surface
        .commit_to(FrameId(frame), &mut web)
        .expect("commit settled");
    let html_done = web.render_html(surface.store());
    assert!(html_done.contains("A:Item#42v0"), "{html_done}");
    assert!(html_done.contains("B:Item#42v0"), "{html_done}");
    assert!(!html_done.contains("LOADING_A"), "{html_done}");
    assert!(!html_done.contains("LOADING_B"), "{html_done}");
    assert_eq!(
        transport.call_count(),
        1,
        "two sibling QuerySuspense boundaries must share 1 deduplicated fetch"
    );
}

#[test]
fn query_suspense_error_boundary_retains_live_handles_before_dispose_and_recovers_on_reset() {
    let transport = ControlledTransport::new(false);
    transport.state.lock().expect("lock").fail_once_ids.push(2);
    let client = erased_query_client_with_clock(
        transport.clone(),
        Shared::new(ManualClock::new(1_000)),
        QueryClientConfig::default(),
    );
    let registry = SsrBoundaryRegistry::new();
    let reset_box: Rc<RefCell<Option<ErrorBoundaryReset>>> = Rc::new(RefCell::new(None));
    let on_err_calls = Rc::new(Cell::new(0usize));

    let rb = Rc::clone(&reset_box);
    let oec = Rc::clone(&on_err_calls);
    let reg_mount = registry.clone();
    let client_mount = client.clone();

    let mut web = new_web_backend();
    let mut surface = ReactiveSurface::new(SurfaceId::ROOT, move || {
        provide_context(reg_mount);
        QueryClientProvider::new(client_mount, move || {
            let rb_fb = Rc::clone(&rb);
            let oec_cb = Rc::clone(&oec);
            QuerySuspense::new(
                || {
                    // Sibling query #1 succeeds while sibling query #2 fails on first attempt!
                    let q1 = use_query::<GetItem>(1);
                    let q2 = use_query::<GetItem>(2);
                    Node::new()
                        .child(q1.render_suspended(|it| Text(format!("OK1:{}", it.name))))
                        .child(q2.render_suspended(|it| Text(format!("OK2:{}", it.name))))
                },
                || Text("LOADING"),
            )
            .id("err-recover")
            .on_error(move |_report| {
                oec_cb.set(oec_cb.get() + 1);
            })
            .error_fallback(move |report, reset| {
                *rb_fb.borrow_mut() = Some(reset);
                Text(format!("CAUGHT:{}", report.message))
            })
        })
    });

    let mut frame = 0u64;
    pump_settled(&mut surface, &mut frame);
    surface
        .commit_to(FrameId(frame), &mut web)
        .expect("commit errored");
    let html_err = web.render_html(surface.store());
    assert!(html_err.contains("CAUGHT:"), "{html_err}");
    assert_eq!(on_err_calls.get(), 1);

    let entry = registry.entry("err-recover").expect("boundary entry");
    assert_eq!(
        entry.query_handles().len(),
        2,
        "retain_live_as_errored must preserve both ok sibling #1 and errored #2 after child scope disposal"
    );

    surface.run_in_runtime(|| {
        reset_box.borrow().clone().expect("reset handle").reset();
    });
    pump_settled(&mut surface, &mut frame);
    surface
        .commit_to(FrameId(frame), &mut web)
        .expect("commit recovered");
    let html_ok = web.render_html(surface.store());
    assert!(html_ok.contains("OK1:Item#1v0"), "{html_ok}");
    assert!(html_ok.contains("OK2:Item#2v0"), "{html_ok}");
}

#[test]
fn sibling_error_boundary_unmounting_suspending_query_auto_drops_guard_without_deadlock() {
    let transport = ControlledTransport::new(true);
    let client = erased_query_client_with_clock(
        transport,
        Shared::new(ManualClock::new(1_000)),
        QueryClientConfig::default(),
    );
    let trip_sig: Rc<RefCell<Option<Signal<bool>>>> = Rc::new(RefCell::new(None));
    let ts = Rc::clone(&trip_sig);
    let client_mount = client.clone();

    let mut web = new_web_backend();
    let mut surface = ReactiveSurface::new(SurfaceId::ROOT, move || {
        QueryClientProvider::new(client_mount, move || {
            let trip = Signal::new(false);
            *ts.borrow_mut() = Some(trip);
            QuerySuspense::new(
                move || {
                    ErrorBoundary::new(
                        move || {
                            let q = use_query::<GetItem>(99);
                            create_effect(move || {
                                if trip.get() {
                                    throw_ui_error("sibling tripped");
                                }
                            });
                            q.render_suspended(|it| Text(format!("NEVER:{}", it.name)))
                        },
                        |report, _| Text(format!("INNER_ERR:{}", report.message)),
                    )
                },
                || Text("OUTER_SUSPENDED"),
            )
            .id("outer-guard-drop")
        })
    });

    let mut frame = 0u64;
    pump_settled(&mut surface, &mut frame);
    surface
        .commit_to(FrameId(frame), &mut web)
        .expect("commit suspended");
    assert!(web.render_html(surface.store()).contains("OUTER_SUSPENDED"));

    surface.run_in_runtime(|| {
        trip_sig.borrow().expect("sig").set(true);
    });
    pump_settled(&mut surface, &mut frame);
    surface
        .commit_to(FrameId(frame), &mut web)
        .expect("commit unsuspended");
    let html = web.render_html(surface.store());
    assert!(html.contains("INNER_ERR:sibling tripped"), "{html}");
    assert!(!html.contains("OUTER_SUSPENDED"), "{html}");
}

#[test]
fn nested_ssr_waterfall_resolves_atomically_without_nested_stream_slots() {
    let transport = ControlledTransport::new(false);
    let client = erased_ssr_query_client(transport);
    let registry = SsrBoundaryRegistry::new();
    let reg_mount = registry.clone();
    let client_mount = client.clone();

    let mut web = new_web_backend();
    let mut surface = ReactiveSurface::new(SurfaceId::ROOT, move || {
        provide_context(reg_mount);
        QueryClientProvider::new(client_mount, || {
            QuerySuspense::new(
                || {
                    let q1 = use_query::<GetItem>(1);
                    q1.render_suspended(|first| {
                        let next_id = first.id + 1;
                        let first_name = first.name.clone();
                        Node::new()
                            .child(Text(format!("STEP1:{first_name}")))
                            .child(
                                QuerySuspense::new(
                                    move || {
                                        let q2 = use_query::<GetItem>(next_id);
                                        q2.render_suspended(|second| {
                                            Text(format!("STEP2:{}", second.name))
                                        })
                                    },
                                    || Text("INNER_NEVER_SLOT"),
                                )
                                .id("nested-wf"),
                            )
                    })
                },
                || Text("OUTER_LOADING"),
            )
            .id("outer-wf")
        })
    });

    let mut frame = 0u64;
    pump_settled(&mut surface, &mut frame);
    surface
        .commit_to(FrameId(frame), &mut web)
        .expect("commit ssr");
    let html = web.render_html(surface.store());
    assert!(html.contains("STEP1:Item#1v0"), "{html}");
    assert!(html.contains("STEP2:Item#2v0"), "{html}");
    assert!(!html.contains("INNER_NEVER_SLOT"), "{html}");

    let boundaries = registry.boundaries();
    assert_eq!(boundaries.len(), 1);
    assert_eq!(boundaries[0].slot_id, "outer-wf");
    assert!(boundaries[0].is_ready_to_flush());
    assert_eq!(boundaries[0].query_handles().len(), 2);
}

#[test]
fn hoisted_use_query_outside_error_boundary_drops_guard_on_reader_unmount() {
    let transport = ControlledTransport::new(true); // stays deferred forever!
    let client = erased_query_client_with_clock(
        transport,
        Shared::new(ManualClock::new(1_000)),
        QueryClientConfig::default(),
    );
    let trip_sig: Rc<RefCell<Option<Signal<bool>>>> = Rc::new(RefCell::new(None));
    let ts = Rc::clone(&trip_sig);
    let client_mount = client.clone();

    let mut web = new_web_backend();
    let mut surface = ReactiveSurface::new(SurfaceId::ROOT, move || {
        QueryClientProvider::new(client_mount, move || {
            let trip = Signal::new(false);
            *ts.borrow_mut() = Some(trip);
            // Hoist `use_query` OUTSIDE `QuerySuspense` AND OUTSIDE `ErrorBoundary`!
            let hoisted_q = use_query::<GetItem>(77);
            QuerySuspense::new(
                move || {
                    ErrorBoundary::new(
                        move || {
                            create_effect(move || {
                                if trip.get() {
                                    throw_ui_error("hoisted err");
                                }
                            });
                            hoisted_q.render_suspended(|it| Text(format!("NEVER:{}", it.name)))
                        },
                        |report, _| Text(format!("HOISTED_ERR:{}", report.message)),
                    )
                },
                || Text("HOISTED_LOADING"),
            )
            .id("hoisted-eb")
        })
    });

    let mut frame = 0u64;
    pump_settled(&mut surface, &mut frame);
    surface
        .commit_to(FrameId(frame), &mut web)
        .expect("commit suspended");
    assert!(web.render_html(surface.store()).contains("HOISTED_LOADING"));

    // Tripping the inner ErrorBoundary disposes the reader scope while `hoisted_q`'s scope stays
    // alive -> reader's `on_cleanup_in_scope` drops its `SuspendGuard` so `QuerySuspense` unsuspends!
    surface.run_in_runtime(|| {
        trip_sig.borrow().expect("sig").set(true);
    });
    pump_settled(&mut surface, &mut frame);
    surface
        .commit_to(FrameId(frame), &mut web)
        .expect("commit unsuspended");
    let html = web.render_html(surface.store());
    assert!(html.contains("HOISTED_ERR:hoisted err"), "{html}");
    assert!(!html.contains("HOISTED_LOADING"), "{html}");
}

#[test]
fn hoisted_use_query_outside_show_drops_guard_and_forgets_boundary_on_hide() {
    let transport = ControlledTransport::new(true); // stays deferred forever!
    let client = erased_query_client_with_clock(
        transport,
        Shared::new(ManualClock::new(1_000)),
        QueryClientConfig::default(),
    );
    let registry = SsrBoundaryRegistry::new();
    let show_sig: Rc<RefCell<Option<Signal<bool>>>> = Rc::new(RefCell::new(None));
    let ss = Rc::clone(&show_sig);
    let reg_mount = registry.clone();
    let client_mount = client.clone();

    let mut web = new_web_backend();
    let mut surface = ReactiveSurface::new(SurfaceId::ROOT, move || {
        provide_context(reg_mount);
        QueryClientProvider::new(client_mount, move || {
            let show = Signal::new(true);
            *ss.borrow_mut() = Some(show);
            // Hoist `use_query` OUTSIDE `Show`!
            let hoisted_q = use_query::<GetItem>(88);
            QuerySuspense::new(
                move || {
                    Node::new()
                        .child(Text("READY_SHELL"))
                        .child(Show::new(show, move || {
                            hoisted_q.render_suspended(|it| Text(format!("SHOW:{}", it.name)))
                        }))
                },
                || Text("SHOW_LOADING"),
            )
            .id("hoisted-show")
        })
    });

    let mut frame = 0u64;
    pump_settled(&mut surface, &mut frame);
    surface
        .commit_to(FrameId(frame), &mut web)
        .expect("commit suspended");
    assert!(web.render_html(surface.store()).contains("SHOW_LOADING"));
    assert_eq!(
        registry
            .entry("hoisted-show")
            .expect("entry")
            .query_handles()
            .len(),
        1
    );

    // Hiding `Show` disposes the reader scope -> guard drops AND boundary handle is forgotten!
    surface.run_in_runtime(|| {
        show_sig.borrow().expect("show").set(false);
    });
    pump_settled(&mut surface, &mut frame);
    surface
        .commit_to(FrameId(frame), &mut web)
        .expect("commit unsuspended");
    let html = web.render_html(surface.store());
    assert!(html.contains("READY_SHELL"), "{html}");
    assert!(!html.contains("SHOW_LOADING"), "{html}");
    assert_eq!(
        registry
            .entry("hoisted-show")
            .expect("entry")
            .query_handles()
            .len(),
        0,
        "BoundaryQuerySet must forget handle when hoisted reader unmounts"
    );
}

#[test]
fn hoisted_use_query_across_sibling_query_suspense_boundaries_isolates_guards_and_attribution() {
    let transport = ControlledTransport::new(true);
    let client = erased_query_client_with_clock(
        transport.clone(),
        Shared::new(ManualClock::new(1_000)),
        QueryClientConfig::default(),
    );
    let registry = SsrBoundaryRegistry::new();
    let show_a_sig: Rc<RefCell<Option<Signal<bool>>>> = Rc::new(RefCell::new(None));
    let sa = Rc::clone(&show_a_sig);
    let reg_mount = registry.clone();
    let client_mount = client.clone();

    let mut web = new_web_backend();
    let mut surface = ReactiveSurface::new(SurfaceId::ROOT, move || {
        provide_context(reg_mount);
        QueryClientProvider::new(client_mount, move || {
            let show_a = Signal::new(true);
            *sa.borrow_mut() = Some(show_a);
            // Single hoisted `UseQuery` shared across TWO sibling `QuerySuspense` boundaries!
            let shared_q = use_query::<GetItem>(55);
            Node::new()
                .child(
                    QuerySuspense::new(
                        move || {
                            Node::new()
                                .child(Text("SHELL_A"))
                                .child(Show::new(show_a, move || {
                                    shared_q.render_suspended(|it| Text(format!("SIB_A:{}", it.name)))
                                }))
                        },
                        || Text("SIB_LOAD_A"),
                    )
                    .id("sib-a"),
                )
                .child(
                    QuerySuspense::new(
                        move || shared_q.render_suspended(|it| Text(format!("SIB_B:{}", it.name))),
                        || Text("SIB_LOAD_B"),
                    )
                    .id("sib-b"),
                )
        })
    });

    let mut frame = 0u64;
    pump_settled(&mut surface, &mut frame);
    surface
        .commit_to(FrameId(frame), &mut web)
        .expect("commit both suspended");
    let html_both = web.render_html(surface.store());
    assert!(html_both.contains("SIB_LOAD_A"), "{html_both}");
    assert!(html_both.contains("SIB_LOAD_B"), "{html_both}");
    assert_eq!(registry.entry("sib-a").expect("a").query_handles().len(), 1);
    assert_eq!(registry.entry("sib-b").expect("b").query_handles().len(), 1);

    // Unmounting reader inside sib-a unsuspends ONLY sib-a; sib-b remains suspended and attributed!
    surface.run_in_runtime(|| {
        show_a_sig.borrow().expect("show_a").set(false);
    });
    pump_settled(&mut surface, &mut frame);
    surface
        .commit_to(FrameId(frame), &mut web)
        .expect("commit a unsuspended");
    let html_mid = web.render_html(surface.store());
    assert!(html_mid.contains("SHELL_A"), "{html_mid}");
    assert!(!html_mid.contains("SIB_LOAD_A"), "{html_mid}");
    assert!(html_mid.contains("SIB_LOAD_B"), "{html_mid}");
    assert_eq!(registry.entry("sib-a").expect("a").query_handles().len(), 0);
    assert_eq!(registry.entry("sib-b").expect("b").query_handles().len(), 1);

    // Releasing the single shared fetch resolves sib-b cleanly!
    transport.release();
    pump_settled(&mut surface, &mut frame);
    surface
        .commit_to(FrameId(frame), &mut web)
        .expect("commit settled");
    let html_done = web.render_html(surface.store());
    assert!(html_done.contains("SIB_B:Item#55v0"), "{html_done}");
    assert!(!html_done.contains("SIB_LOAD_B"), "{html_done}");
    assert_eq!(transport.call_count(), 1);
}
