#![cfg(not(target_arch = "wasm32"))]
//! Retry backoff, key-rebind trigger recycling, unmounted-bridge guard, and progressive
//! `ActionForm` integration tests for `nativeview-query-view`.

mod common;

use core::cell::RefCell;
use core::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::rc::Rc;
use std::sync::Arc;

use common::{new_web_backend, pump_settled, ControlledTransport, CreateItem, GetItem, Item};
use nativeview_abi::{EventBatchBuf, FrameId, SurfaceId, TimestampUs};
use nativeview_query::{ManualClock, QueryClientConfig, QueryOptions, Shared};
use nativeview_query_view::prelude::*;
use nativeview_reactive::{try_use_context, Callback, Signal};
use nativeview_rpc::DEFAULT_MAX_FORM_FIELDS;
use nativeview_tables::TestIdExt;
use nativeview_view::{ReactiveSurface, Show, Text};
use nativeview_web_html::HtmlFormEventBufExt;

#[test]
fn retry_backoff_with_custom_sleep_keeps_suspense_until_recovery_and_rebind_recycles() {
    let transport = ControlledTransport::new(false);
    transport.state.lock().expect("lock").fail_protocol_count = 1;
    let sleep_calls = Arc::new(AtomicUsize::new(0));
    let sleep_calls_cb = Arc::clone(&sleep_calls);
    let sleep_handle = SleepHandle::new(move |_ms: u32| {
        sleep_calls_cb.fetch_add(1, Ordering::Relaxed);
        Box::pin(async {})
    });

    let client = erased_query_client_with_clock(
        transport,
        Shared::new(ManualClock::new(1_000)),
        QueryClientConfig::default(),
    );
    let bridge_box: Rc<RefCell<Option<QueryBridge>>> = Rc::new(RefCell::new(None));
    let q_box: Rc<RefCell<Option<UseQuery<GetItem>>>> = Rc::new(RefCell::new(None));
    let show_box: Rc<RefCell<Option<Signal<bool>>>> = Rc::new(RefCell::new(None));
    let bb = Rc::clone(&bridge_box);
    let qb = Rc::clone(&q_box);
    let sb = Rc::clone(&show_box);
    let client_mount = client.clone();

    let mut web = new_web_backend();
    let mut surface = ReactiveSurface::new(SurfaceId::ROOT, move || {
        QueryClientProvider::new(client_mount, move || {
            let show = Signal::new(true);
            *sb.borrow_mut() = Some(show);
            *bb.borrow_mut() = try_use_context::<QueryBridge>();
            Show::new(show, move || {
                let qb_inner = Rc::clone(&qb);
                QuerySuspense::new(
                    move || {
                        let q = use_query_with::<GetItem>(
                            7,
                            QueryOptions {
                                max_retries: 2,
                                ..QueryOptions::default()
                            },
                        );
                        *qb_inner.borrow_mut() = Some(q);
                        q.render_suspended(|it| Text(format!("RETRIED:{}", it.name)))
                    },
                    || Text("RETRY_LOADING"),
                )
                .error_fallback(|r, _| Text(format!("SHOULD_NOT_TRIP:{}", r.message)))
            })
        })
        .sleep(sleep_handle)
    });

    let mut frame = 0u64;
    pump_settled(&mut surface, &mut frame);
    surface
        .commit_to(FrameId(frame), &mut web)
        .expect("commit retried");
    let html = web.render_html(surface.store());
    assert!(html.contains("RETRIED:Item#7v0"), "{html}");
    assert!(!html.contains("SHOULD_NOT_TRIP"), "{html}");
    assert_eq!(sleep_calls.load(Ordering::Relaxed), 1);

    // Rebinding across 20 keys recycles detached triggers with zero growth!
    let bridge = bridge_box.borrow().clone().expect("bridge");
    let q = q_box.borrow().expect("q");
    let initial_slots = surface.runtime().trigger_slot_count();
    for next_id in 8..28u64 {
        surface.run_in_runtime(|| {
            q.rebind(next_id, QueryOptions::default());
        });
        pump_settled(&mut surface, &mut frame);
        assert_eq!(bridge.live_trigger_count(), 1);
    }
    assert!(surface.runtime().trigger_slot_count() <= initial_slots + 2);

    surface.run_in_runtime(|| show_box.borrow().expect("show").set(false));
    pump_settled(&mut surface, &mut frame);
    assert_eq!(bridge.live_trigger_count(), 0);
}

#[test]
fn progressive_action_form_validates_locally_submits_cbor_and_handles_server_field_errors() {
    let transport = ControlledTransport::new(false);
    transport.state.lock().expect("lock").reject_title = Some("Duplicate".to_owned());
    let client = erased_query_client_with_clock(
        transport.clone(),
        Shared::new(ManualClock::new(1_000)),
        QueryClientConfig::default(),
    );

    let ctrl_box: Rc<RefCell<Option<UseActionForm<CreateItem>>>> = Rc::new(RefCell::new(None));
    let succeeded = Rc::new(AtomicBool::new(false));
    let cb = Rc::clone(&ctrl_box);
    let sc = Rc::clone(&succeeded);
    let client_mount = client.clone();

    let mut web = new_web_backend();
    let mut surface = ReactiveSurface::new(SurfaceId::ROOT, move || {
        QueryClientProvider::new(client_mount, move || {
            let ctrl = use_action_form::<CreateItem>();
            *cb.borrow_mut() = Some(ctrl);
            let on_ok = Callback::new(move |_item: Item| {
                sc.store(true, Ordering::Relaxed);
            });
            ActionForm::<CreateItem>::new("/issues/new")
                .test_id("create-form")
                .controller(ctrl)
                .reset_on_success(true)
                .on_success(on_ok)
                .child(Text(move || {
                    ctrl.field_error("title")
                        .unwrap_or_else(|| "NO_ERR".to_owned())
                }))
        })
    });

    let mut frame = 0u64;
    pump_settled(&mut surface, &mut frame);
    surface
        .commit_to(FrameId(frame), &mut web)
        .expect("commit form");
    let html = web.render_html(surface.store());
    assert!(html.contains("<form "), "{html}");
    assert!(html.contains("action=\"/issues/new\""), "{html}");
    assert!(html.contains("method=\"post\""), "{html}");
    assert!(html.contains(" novalidate"), "{html}");

    let form_node = surface
        .store()
        .get_by_test_id("create-form")
        .expect("form node");

    // 1. Empty title -> 0ms local FormDecode validation, 0 network calls!
    let mut batch = EventBatchBuf::new();
    batch.push_form_submit(SurfaceId::ROOT, form_node, TimestampUs(1), "title=+");
    assert!(surface.dispatch_events(batch.as_validated()));
    pump_settled(&mut surface, &mut frame);
    assert_eq!(transport.call_count(), 0);
    let ctrl = ctrl_box.borrow().expect("ctrl");
    assert_eq!(
        surface.run_in_runtime(|| ctrl.field_error("title")),
        Some("Title is required".to_owned())
    );

    // 2. Server DomainStatus::field_errors() -> inline field error preserved!
    let mut batch2 = EventBatchBuf::new();
    batch2.push_form_submit(SurfaceId::ROOT, form_node, TimestampUs(2), "title=Duplicate");
    assert!(surface.dispatch_events(batch2.as_validated()));
    pump_settled(&mut surface, &mut frame);
    assert_eq!(transport.call_count(), 1);
    assert_eq!(
        surface.run_in_runtime(|| ctrl.field_error("title")),
        Some("Title already taken".to_owned())
    );
    assert!(!succeeded.load(Ordering::Relaxed));

    // 3. Valid controlled submit -> CBOR RPC succeeds, clears errors, invokes on_success, resets!
    surface.run_in_runtime(|| ctrl.set_field("title", "Ship M3-C"));
    let mut batch3 = EventBatchBuf::new();
    batch3.push_form_submit(SurfaceId::ROOT, form_node, TimestampUs(3), "");
    assert!(surface.dispatch_events(batch3.as_validated()));
    pump_settled(&mut surface, &mut frame);
    assert_eq!(transport.call_count(), 2);
    assert!(succeeded.load(Ordering::Relaxed));
    assert_eq!(surface.run_in_runtime(|| ctrl.field_error("title")), None);
    assert_eq!(surface.run_in_runtime(|| ctrl.field_value("title")), "");
    assert_eq!(surface.run_in_runtime(|| ctrl.submit_count()), 1);
}

#[test]
fn action_form_enforces_max_form_fields_and_does_not_resurrect_stale_controlled_values() {
    let transport = ControlledTransport::new(false);
    transport.state.lock().expect("lock").reject_title = Some("Duplicate".to_owned());
    let client = erased_query_client_with_clock(
        transport.clone(),
        Shared::new(ManualClock::new(1_000)),
        QueryClientConfig::default(),
    );

    let ctrl_box: Rc<RefCell<Option<UseActionForm<CreateItem>>>> = Rc::new(RefCell::new(None));
    let cb = Rc::clone(&ctrl_box);
    let client_mount = client.clone();

    let mut surface = ReactiveSurface::new(SurfaceId::ROOT, move || {
        QueryClientProvider::new(client_mount, move || {
            let ctrl = use_action_form::<CreateItem>();
            *cb.borrow_mut() = Some(ctrl);
            ActionForm::<CreateItem>::new("/issues/new")
                .test_id("bounded-form")
                .controller(ctrl)
                .child(Text("form"))
        })
    });

    let mut frame = 0u64;
    pump_settled(&mut surface, &mut frame);
    let form_node = surface
        .store()
        .get_by_test_id("bounded-form")
        .expect("form node");
    let ctrl = ctrl_box.borrow().expect("ctrl");

    // 1. Pair-flood exceeding DEFAULT_MAX_FORM_FIELDS surfaces `form_error` with 0 network calls.
    let mut flood = String::new();
    for i in 0..=DEFAULT_MAX_FORM_FIELDS {
        if i > 0 {
            flood.push('&');
        }
        flood.push_str("a=1");
    }
    let mut flood_batch = EventBatchBuf::new();
    flood_batch.push_form_submit(SurfaceId::ROOT, form_node, TimestampUs(1), &flood);
    assert!(surface.dispatch_events(flood_batch.as_validated()));
    pump_settled(&mut surface, &mut frame);
    assert_eq!(transport.call_count(), 0);
    assert!(
        surface.run_in_runtime(|| ctrl.form_error()).is_some(),
        "exceeding DEFAULT_MAX_FORM_FIELDS must set form_error"
    );

    // 2. Stale controlled value must NOT be silently resurrected on an empty DOM submit after a
    //    DOM-serialized submit has taken over!
    surface.run_in_runtime(|| ctrl.set_field("title", "Stale Controlled"));
    let mut dom_batch = EventBatchBuf::new();
    dom_batch.push_form_submit(SurfaceId::ROOT, form_node, TimestampUs(2), "title=Duplicate");
    assert!(surface.dispatch_events(dom_batch.as_validated()));
    pump_settled(&mut surface, &mut frame);
    assert_eq!(transport.call_count(), 1);

    let mut empty_dom_batch = EventBatchBuf::new();
    empty_dom_batch.push_form_submit(SurfaceId::ROOT, form_node, TimestampUs(3), "");
    assert!(surface.dispatch_events(empty_dom_batch.as_validated()));
    pump_settled(&mut surface, &mut frame);
    assert_eq!(
        transport.call_count(),
        1,
        "empty DOM submit must validate empty FormPairs instead of submitting stale controlled values"
    );
    assert_eq!(
        surface.run_in_runtime(|| ctrl.field_error("title")),
        Some("Title is required".to_owned())
    );
}

#[test]
fn unmounted_query_bridge_acquire_slot_trigger_returns_dead_trigger_without_allocating() {
    let transport = ControlledTransport::new(false);
    let client = erased_query_client_with_clock(
        transport,
        Shared::new(ManualClock::new(1_000)),
        QueryClientConfig::default(),
    );
    let bridge_box: Rc<RefCell<Option<QueryBridge>>> = Rc::new(RefCell::new(None));
    let show_box: Rc<RefCell<Option<Signal<bool>>>> = Rc::new(RefCell::new(None));
    let bb = Rc::clone(&bridge_box);
    let sb = Rc::clone(&show_box);

    let mut surface = ReactiveSurface::new(SurfaceId::ROOT, move || {
        let show = Signal::new(true);
        *sb.borrow_mut() = Some(show);
        Show::new(show, move || {
            let bb_inner = Rc::clone(&bb);
            QueryClientProvider::new(client.clone(), move || {
                *bb_inner.borrow_mut() = try_use_context::<QueryBridge>();
                Text("mounted")
            })
        })
    });

    let mut frame = 0u64;
    pump_settled(&mut surface, &mut frame);
    let bridge = bridge_box.borrow().clone().expect("bridge");
    let handle = bridge
        .client()
        .subscribe::<GetItem>(&99u64, QueryOptions::default())
        .expect("subscribe handle for slot id");

    // Unmount provider -> `mark_unmounted()` runs.
    surface.run_in_runtime(|| show_box.borrow().expect("show").set(false));
    pump_settled(&mut surface, &mut frame);
    let slots_before = surface.runtime().trigger_slot_count();

    let trig = surface.run_in_runtime(|| bridge.acquire_slot_trigger(handle.slot, 1));
    assert!(
        !surface.run_in_runtime(|| trig.is_alive()),
        "unmounted QueryBridge must return an already-disposed sentinel Trigger"
    );
    assert_eq!(bridge.live_trigger_count(), 0);
    assert_eq!(
        surface.runtime().trigger_slot_count(),
        slots_before,
        "unmounted QueryBridge::acquire_slot_trigger must not allocate a new Trigger slot"
    );
    bridge.client().unsubscribe(handle);
}
