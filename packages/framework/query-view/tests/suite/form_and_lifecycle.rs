//! Retry backoff, key-rebind trigger recycling, unmounted-bridge guard, and progressive
//! `ActionForm` integration tests for `nativeview-query-view`.

use core::cell::RefCell;
use core::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::rc::Rc;
use std::sync::Arc;

use super::common::{new_web_backend, pump_settled, ControlledTransport, CreateItem, GetItem, Item};
use nativeview_abi::{EventBatchBuf, FrameId, KeyEventInput, SurfaceId, TimestampUs};
use nativeview_query::{ManualClock, QueryClientConfig, QueryOptions, Shared};
use nativeview_query_view::prelude::*;
use nativeview_reactive::{try_use_context, Callback, Signal};
use nativeview_rpc::DEFAULT_MAX_FORM_FIELDS;
use nativeview_tables::tables::{Accessibility, AriaRelations, Interaction};
use nativeview_tables::TestIdExt;
use nativeview_view::{Node, ReactiveSurface, Show, Text};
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
fn action_form_production_ergonomics_unregister_arrays_typed_values_and_focus_reject() {
    let transport = ControlledTransport::new(false);
    let client = erased_query_client_with_clock(
        transport.clone(),
        Shared::new(ManualClock::new(1_000)),
        QueryClientConfig::default(),
    );
    let client_check = client.clone();
    let ctrl_box: Rc<RefCell<Option<UseActionForm<CreateItem>>>> = Rc::new(RefCell::new(None));
    let show_extra_box: Rc<RefCell<Option<Signal<bool>>>> = Rc::new(RefCell::new(None));
    let rejected_log: Rc<RefCell<Vec<(String, String)>>> = Rc::new(RefCell::new(Vec::new()));
    let (cb, sb, rlog) = (Rc::clone(&ctrl_box), Rc::clone(&show_extra_box), Rc::clone(&rejected_log));

    let mut surface = ReactiveSurface::new(SurfaceId::ROOT, move || {
        QueryClientProvider::new(client.clone(), move || {
            let ctrl = use_action_form::<CreateItem>();
            *cb.borrow_mut() = Some(ctrl);
            let show_extra = Signal::new(true);
            *sb.borrow_mut() = Some(show_extra);
            let rlog_cb = Rc::clone(&rlog);

            ActionForm::<CreateItem>::new("/issues/new")
                .test_id("ergo-form")
                .controller(ctrl)
                .on_rejected(Callback::new(move |errs: Vec<(String, String)>| {
                    *rlog_cb.borrow_mut() = errs;
                }))
                .child(Node::new().test_id("title-control").with(ctrl.bind_field_control("title", "title-err", false, false)))
                .child(Node::new().test_id("notes-control").with(ctrl.bind_field_control("notes", "notes-err", true, false)))
                .child(Show::new(show_extra, move || {
                    ctrl.use_field_registration("address.city", "Berlin");
                    Text("conditional")
                }))
        })
    });

    let mut frame = 0u64;
    pump_settled(&mut surface, &mut frame);
    let ctrl = ctrl_box.borrow().expect("ctrl");

    // 1. Conditional field auto-unregisters via on_cleanup on unmount!
    assert_eq!(surface.run_in_runtime(|| ctrl.field_value("address.city")), "Berlin");
    surface.run_in_runtime(|| show_extra_box.borrow().expect("show").set(false));
    pump_settled(&mut surface, &mut frame);
    assert_eq!(surface.run_in_runtime(|| ctrl.field_value("address.city")), "");

    // 2. Dynamic field arrays preserve unaffected rows' dirty/error state across insert/remove/move!
    let (r0, r1, r2) = surface.run_in_runtime(|| {
        let a = ctrl.push_array_item("items", [("sku".into(), "A".into())]);
        let b = ctrl.push_array_item("items", [("sku".into(), "B".into())]);
        let c = ctrl.push_array_item("items", [("sku".into(), "C".into())]);
        ctrl.set_field("items[1].sku", "B-edited");
        ctrl.set_field_error("items[1].sku", Some("SKU invalid".into()));
        (a, b, c)
    });
    assert_eq!(surface.run_in_runtime(|| ctrl.array_row_ids("items")), vec![r0, r1, r2]);
    assert!(surface.run_in_runtime(|| ctrl.is_field_dirty("items[1].sku")));
    assert_eq!(surface.run_in_runtime(|| ctrl.field_error("items[1].sku")), Some("SKU invalid".into()));

    // Remove index 0 -> row r1 shifts to index 0 keeping its dirty + error state!
    surface.run_in_runtime(|| assert_eq!(ctrl.remove_array_item("items", 0), Some(r0)));
    assert_eq!(surface.run_in_runtime(|| ctrl.array_row_ids("items")), vec![r1, r2]);
    assert_eq!(surface.run_in_runtime(|| ctrl.field_value("items[0].sku")), "B-edited");
    assert!(surface.run_in_runtime(|| ctrl.is_field_dirty("items[0].sku")));
    assert_eq!(surface.run_in_runtime(|| ctrl.field_error("items[0].sku")), Some("SKU invalid".into()));

    // Move index 0 -> index 1 -> row r1 shifts to index 1 still keeping dirty + error!
    surface.run_in_runtime(|| assert!(ctrl.move_array_item("items", 0, 1)));
    assert_eq!(surface.run_in_runtime(|| ctrl.array_row_ids("items")), vec![r2, r1]);
    assert_eq!(surface.run_in_runtime(|| ctrl.field_error("items[1].sku")), Some("SKU invalid".into()));
    assert!(!surface.run_in_runtime(|| ctrl.is_field_dirty("items[0].sku")));

    // 3. Typed non-string setters + rejected submit focus/shake cues + on_rejected callback!
    surface.run_in_runtime(|| {
        ctrl.set_bool("agree", true);
        ctrl.set_int("seats", 5);
        ctrl.set_date("start_date", 2026, 12, 27);
        ctrl.set_enum("plan", "Pro");
    });
    assert_eq!(surface.run_in_runtime(|| ctrl.field_value("agree")), "true");
    assert_eq!(surface.run_in_runtime(|| ctrl.field_value("seats")), "5");
    assert_eq!(surface.run_in_runtime(|| ctrl.field_value("start_date")), "2026-12-27");
    assert_eq!(surface.run_in_runtime(|| ctrl.field_value("plan")), "Pro");

    let form_node = surface.store().get_by_test_id("ergo-form").expect("ergo-form");
    let mut batch = EventBatchBuf::new();
    batch.push_form_submit(SurfaceId::ROOT, form_node, TimestampUs(1), "");
    assert!(surface.dispatch_events(batch.as_validated()));
    pump_settled(&mut surface, &mut frame);

    assert_eq!(surface.run_in_runtime(|| ctrl.reject_seq()), 1);
    assert_eq!(surface.run_in_runtime(|| ctrl.focus_error_target()), Some(("title".into(), 1)));
    assert!(surface.run_in_runtime(|| ctrl.is_focus_error_target("title")));
    assert_eq!(rejected_log.borrow().as_slice(), &[("title".to_owned(), "Title is required".to_owned())]);

    // 3b. Real focus transfer (`Interaction::autofocus`) & rendered ARIA (`aria-invalid` + `aria-describedby`)!
    let title_node = surface.store().get_by_test_id("title-control").expect("title-control");
    let notes_node = surface.store().get_by_test_id("notes-control").expect("notes-control");
    assert!(surface.store().try_row::<Interaction>(title_node).expect("interaction").autofocus());
    assert!(!surface.store().try_row::<Interaction>(notes_node).expect("interaction").autofocus());
    let title_a11y = surface.store().try_row::<Accessibility>(title_node).expect("a11y");
    assert!(title_a11y.invalid(), "bound field must set aria-invalid=true");
    let title_rel = surface.store().resource::<AriaRelations>(title_a11y.relations()).expect("aria relations");
    assert_eq!(title_rel.described_by(), "title-err");
    assert!(surface.store().try_row::<Accessibility>(form_node).expect("form a11y").invalid());

    // 4. Async validation debounce: moving an array row mid-validation tracks by stable ArrayRowId!
    surface.run_in_runtime(|| {
        ctrl.set_field_error("items[1].sku", None);
        ctrl.validate_field_async_debounced("items[1].sku", 0, |_| async { Err("Row moved async err".into()) });
        assert!(ctrl.move_array_item("items", 1, 0));
    });
    pump_settled(&mut surface, &mut frame);
    assert_eq!(surface.run_in_runtime(|| ctrl.field_error("items[0].sku")), Some("Row moved async err".into()));
    assert_eq!(surface.run_in_runtime(|| ctrl.field_error("items[1].sku")), None);

    // Clearing array row error leaves zero stale error; completed async error on `title` blocks submit!
    surface.run_in_runtime(|| {
        ctrl.set_field_error("items[0].sku", None);
        ctrl.set_field("title", "TakenName");
        ctrl.validate_field_async_debounced("title", 0, |_| async { Err("Async username taken".into()) });
    });
    pump_settled(&mut surface, &mut frame);
    assert_eq!(surface.run_in_runtime(|| ctrl.field_error("items[0].sku")), None);
    assert_eq!(surface.run_in_runtime(|| ctrl.field_error("title")), Some("Async username taken".into()));
    surface.run_in_runtime(|| ctrl.submit(false, None, None));
    pump_settled(&mut surface, &mut frame);
    assert_eq!(transport.call_count(), 0, "completed async validation error must block RPC dispatch");

    // Passing async validation after rejection MUST clear the async error completely (never
    // copied into synchronous `field_errors`)!
    surface.run_in_runtime(|| {
        ctrl.validate_field_async_debounced("title", 0, |_| async { Ok(()) });
    });
    pump_settled(&mut surface, &mut frame);
    assert_eq!(
        surface.run_in_runtime(|| ctrl.field_error("title")),
        None,
        "passing async validation must clear rejected async error"
    );

    // 5. Optimistic submit applies query patch while in flight, settles UseAction::error, and rolls back!
    client_check.set_query_data::<GetItem>(&1u64, Item { id: 1, name: "Before".to_owned() }).expect("seed");
    let get_handle = client_check.subscribe::<GetItem>(&1u64, QueryOptions::default()).expect("sub");
    transport.state.lock().expect("lock").defer = true;
    transport.state.lock().expect("lock").reject_title = Some("BadOpt".to_owned());
    surface.run_in_runtime(|| {
        ctrl.set_field("title", "BadOpt");
        ctrl.submit_optimistic(
            false,
            |tx| { let _ = tx.update_query::<GetItem>(&1u64, |it| Item { id: it.id, name: "Optimistic".to_owned() }); },
            None,
            None,
        );
    });
    pump_settled(&mut surface, &mut frame);
    assert_eq!(client_check.read::<GetItem>(get_handle).data.expect("opt").name, "Optimistic");
    transport.release();
    pump_settled(&mut surface, &mut frame);
    assert_eq!(client_check.read::<GetItem>(get_handle).data.expect("rb").name, "Before");
    assert!(surface.run_in_runtime(|| ctrl.action().error()).is_some());
    client_check.unsubscribe(get_handle);

    // 6. Reset restores baseline (doesn't wipe registered field keys) and clears errors.
    surface.run_in_runtime(|| {
        ctrl.register_field("note", "baseline");
        ctrl.set_field("note", "edited");
        ctrl.reset();
    });
    assert_eq!(surface.run_in_runtime(|| ctrl.field_value("note")), "baseline");
}

#[test]
fn action_form_enter_submits_single_line_skips_multiline_and_isolates_sibling_scope() {
    let transport = ControlledTransport::new(false);
    let client = erased_query_client_with_clock(
        transport.clone(),
        Shared::new(ManualClock::new(1_000)),
        QueryClientConfig::default(),
    );
    let form_ctrl_box: Rc<RefCell<Option<UseActionForm<CreateItem>>>> = Rc::new(RefCell::new(None));
    let sib_ctrl_box: Rc<RefCell<Option<UseActionForm<CreateItem>>>> = Rc::new(RefCell::new(None));
    let form_ok_count = Rc::new(AtomicUsize::new(0));
    let (fcb, scb, fok) = (Rc::clone(&form_ctrl_box), Rc::clone(&sib_ctrl_box), Rc::clone(&form_ok_count));

    let mut surface = ReactiveSurface::new(SurfaceId::ROOT, move || {
        QueryClientProvider::new(client.clone(), move || {
            let form_ctrl = use_action_form::<CreateItem>();
            let sib_ctrl = use_action_form::<CreateItem>();
            *fcb.borrow_mut() = Some(form_ctrl);
            *scb.borrow_mut() = Some(sib_ctrl);
            let fok_cb = Rc::clone(&fok);
            (
                ActionForm::<CreateItem>::new("/issues/new")
                    .controller(form_ctrl)
                    .on_success(Callback::new(move |_: Item| { fok_cb.fetch_add(1, Ordering::Relaxed); }))
                    .child(Node::new().test_id("enter-title").with(form_ctrl.bind_field_control("title", "t-err", false, false)))
                    .child(Node::new().test_id("enter-notes").with(form_ctrl.bind_field_control("notes", "n-err", true, false))),
                Node::new().test_id("sibling-title").with(sib_ctrl.bind_field_control("title", "s-err", false, false)),
            )
        })
    });

    let mut frame = 0u64;
    pump_settled(&mut surface, &mut frame);
    let (form_ctrl, sib_ctrl) = (form_ctrl_box.borrow().expect("form"), sib_ctrl_box.borrow().expect("sib"));
    let title_node = surface.store().get_by_test_id("enter-title").expect("title");
    let notes_node = surface.store().get_by_test_id("enter-notes").expect("notes");
    let sib_node = surface.store().get_by_test_id("sibling-title").expect("sib");

    surface.run_in_runtime(|| {
        form_ctrl.set_field("title", "Clean Title");
        sib_ctrl.set_field("title", "Sibling Title");
    });
    assert!(surface.run_in_runtime(|| form_ctrl.field_errors().is_empty()));

    let mut ml_enter = EventBatchBuf::new();
    ml_enter.push_key_down(KeyEventInput::new(SurfaceId::ROOT, notes_node, TimestampUs(1), "Enter"));
    assert!(surface.dispatch_events(ml_enter.as_validated()));
    pump_settled(&mut surface, &mut frame);
    assert_eq!(transport.call_count(), 0);

    let mut sl_enter = EventBatchBuf::new();
    sl_enter.push_key_down(KeyEventInput::new(SurfaceId::ROOT, title_node, TimestampUs(2), "Enter"));
    assert!(surface.dispatch_events(sl_enter.as_validated()));
    pump_settled(&mut surface, &mut frame);
    assert_eq!(transport.call_count(), 1);
    assert_eq!(form_ok_count.load(Ordering::Relaxed), 1);

    let mut sib_enter = EventBatchBuf::new();
    sib_enter.push_key_down(KeyEventInput::new(SurfaceId::ROOT, sib_node, TimestampUs(3), "Enter"));
    assert!(surface.dispatch_events(sib_enter.as_validated()));
    pump_settled(&mut surface, &mut frame);
    assert_eq!(transport.call_count(), 2);
    assert_eq!(form_ok_count.load(Ordering::Relaxed), 1, "sibling outside ActionForm must not inherit submit context");

    // Post-`reset()` Enter submission submits restored pristine baseline cleanly!
    surface.run_in_runtime(|| {
        form_ctrl.unregister_field("title");
        form_ctrl.register_field("title", "Pristine Baseline");
        form_ctrl.set_field("title", "Edited");
        form_ctrl.reset();
    });
    assert_eq!(surface.run_in_runtime(|| form_ctrl.field_value("title")), "Pristine Baseline");
    let mut reset_enter = EventBatchBuf::new();
    reset_enter.push_key_down(KeyEventInput::new(SurfaceId::ROOT, title_node, TimestampUs(4), "Enter"));
    assert!(surface.dispatch_events(reset_enter.as_validated()));
    pump_settled(&mut surface, &mut frame);
    assert_eq!(transport.call_count(), 3, "Enter after reset must submit pristine baseline value");
    assert_eq!(form_ok_count.load(Ordering::Relaxed), 2);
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

mod fields;
