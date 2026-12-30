//! Field registration, validation and settlement through real reactive scopes.
use super::*;

mod enter_and_focus;
mod settlement;
mod validation_and_errors;

type Form = UseActionForm<CreateItem>;

fn mounted_form(transport: ControlledTransport) -> (ReactiveSurface, Form, u64) {
    let client = erased_query_client(transport);
    let slot = Rc::new(RefCell::new(None));
    let out = slot.clone();
    let mut surface = ReactiveSurface::new(SurfaceId::ROOT, move || {
        QueryClientProvider::new(client, move || {
            let form = use_action_form::<CreateItem>();
            *out.borrow_mut() = Some(form);
            ActionForm::<CreateItem>::new("/items").controller(form)
        })
    });
    let mut frame = 0;
    pump_settled(&mut surface, &mut frame);
    let form = slot.borrow().expect("mounted");
    (surface, form, frame)
}

#[test]
fn unregister_cell_removes_its_value_errors_and_validators_without_positional_shadows() {
    let transport = ControlledTransport::new(false);
    let (mut surface, form, mut frame) = mounted_form(transport.clone());
    surface.run_in_runtime(|| {
        form.register_field("title", "valid");
        form.push_array_item("items", [("sku".into(), "first".into())]);
        form.push_array_item("items", [("sku".into(), "second".into())]);
        let key = "items[0].sku";
        form.register_field(key, "shadow");
        form.set_field(key, "edited");
        form.touch(key);
        form.set_field_error(key, Some("bad sku".into()));
        form.add_field_validator(key, |_| Err("blocked".into()));
        assert!(form.move_array_item("items", 0, 1));
        assert!(form.unregister_field("items[1].sku"));
        assert!(!form.unregister_field("items[1].sku"));
        assert_eq!(form.field_value("items[1].sku"), "");
        assert!(!form.is_field_dirty("items[1].sku"));
        assert!(!form.is_touched("items[1].sku"));
        assert!(form.field_errors().is_empty());
        assert_eq!(form.field_value(key), "second");
        form.remove_array_item("items", 1);
        form.remove_array_item("items", 0);
        assert_eq!(form.field_value(key), "");
        form.submit(false, None, None);
    });
    pump_settled(&mut surface, &mut frame);
    assert_eq!(transport.call_count(), 1);
}

use nativeview_reactive::{create_child_scope, current_scope_id, dispose_scope, in_scope};

#[test]
fn unregister_cell_on_scope_cleanup_follows_row_and_ignores_new_owner() {
    let (surface, form, _) = mounted_form(ControlledTransport::new(false));
    surface.run_in_runtime(|| {
        for sku in ["A", "B"] {
            form.push_array_item("items", [("sku".into(), sku.into())]);
        }
        let child = create_child_scope(current_scope_id()).expect("child");
        in_scope(child, || {
            form.use_field_registration("items[0].sku", "ignored");
            form.use_field_registration("title", "old");
        });
        form.move_array_item("items", 0, 1);
        form.unregister_field("title");
        form.register_field("title", "fresh");
        dispose_scope(child);
        assert_eq!(form.field_value("title"), "fresh");
        assert_eq!(form.field_value("items[0].sku"), "B");
        assert_eq!(form.field_value("items[1].sku"), "");
    });
}

#[test]
fn validation_scope_disposal_releases_submit_guard_even_before_first_poll() {
    for poll in [false, true] {
        let transport = ControlledTransport::new(false);
        let (mut surface, form, mut frame) = mounted_form(transport.clone());
        let child = surface.run_in_runtime(|| {
            form.set_field("title", "available");
            let child = create_child_scope(current_scope_id()).expect("child");
            in_scope(child, || {
                form.validate_field_async_debounced("title", 0, |_| std::future::pending());
            });
            assert!(form.is_validating());
            child
        });
        if poll {
            pump_settled(&mut surface, &mut frame);
        }
        surface.run_in_runtime(|| {
            dispose_scope(child);
            assert!(!form.is_validating());
            form.submit(false, None, None);
        });
        pump_settled(&mut surface, &mut frame);
        assert_eq!(transport.call_count(), 1);
    }
}

#[test]
fn interleaved_replacements_keep_only_the_latest_async_result() {
    let (mut surface, form, mut frame) = mounted_form(ControlledTransport::new(false));
    surface.run_in_runtime(|| {
        form.register_field("title", "first");
        form.validate_field_async_debounced("title", 0, move |_| async move {
            form.unregister_field("title");
            form.register_field("title", "replacement");
            form.validate_field_async_debounced("title", 0, |_| std::future::pending());
            Err("obsolete".into())
        });
    });
    pump_settled(&mut surface, &mut frame);
    surface.run_in_runtime(|| {
        assert_eq!(form.field_error("title"), None);
        assert!(form.is_validating());
        form.reset();
        assert!(!form.is_validating());
        form.validate_field_async_debounced("title", 0, move |_| async move {
            form.set_field("title", "newer");
            Err("wrong version".into())
        });
    });
    pump_settled(&mut surface, &mut frame);
    surface.run_in_runtime(|| {
        assert_eq!(form.field_value("title"), "newer");
        assert_eq!(form.field_error("title"), None);
        assert!(!form.is_validating());
    });
}

#[test]
fn stale_index_cannot_block_submission_or_alias_a_scalar_validator() {
    let transport = ControlledTransport::new(false);
    let (mut surface, form, mut frame) = mounted_form(transport.clone());
    surface.run_in_runtime(|| {
        form.set_field("title", "ready");
        let row = form.push_array_item("items", [("sku".into(), "available".into())]);
        let literal = format!("items#row:{row}.sku");
        form.set_field(literal.clone(), "literal");
        form.add_field_validator(literal.clone(), |_| Err("scalar".into()));
        form.remove_array_item("items", 0);
        form.set_field("items[0].sku", "stale");
        form.add_field_validator("items[0].sku", |_| Err("stale".into()));
        assert_eq!(form.field_value("items[0].sku"), "");
        form.submit(false, None, None);
        assert_eq!(form.field_error(&literal).as_deref(), Some("scalar"));
        form.unregister_field(&literal);
        form.submit(false, None, None);
    });
    pump_settled(&mut surface, &mut frame);
    assert_eq!(transport.call_count(), 1);
}

#[test]
fn older_rejection_cannot_shake_focus_or_clear_an_edited_field() {
    for controlled in [true, false] {
        let transport = ControlledTransport::new(true);
        transport.state.lock().expect("lock").reject_title = Some("taken".into());
        let (mut surface, form, mut frame) = mounted_form(transport.clone());
        let rejects = Rc::new(RefCell::new(Vec::new()));
        let log = rejects.clone();
        surface.run_in_runtime(|| {
            form.register_field("title", "taken");
            if controlled {
                form.submit(false, None, None);
            } else {
                form.submit_external_pairs(
                    vec![("title".into(), "taken".into())],
                    false,
                    None,
                    None,
                    Some(Callback::new(move |list| *log.borrow_mut() = list)),
                );
            }
        });
        pump_settled(&mut surface, &mut frame);
        surface.run_in_runtime(|| {
            form.unregister_field("title");
            form.register_field("title", "current");
            form.set_field_error("title", Some("new local diagnostic".into()));
        });
        transport.release();
        pump_settled(&mut surface, &mut frame);
        surface.run_in_runtime(|| {
            assert_eq!(form.reject_seq(), 0);
            assert_eq!(form.focus_error_target(), None);
            assert_eq!(
                form.field_error("title").as_deref(),
                Some("new local diagnostic")
            );
            assert!(rejects.borrow().is_empty());
        });
    }
}

#[test]
fn pending_guard_precedes_limit_checks_and_reentrant_validation() {
    let transport = ControlledTransport::new(true);
    let (mut surface, form, mut frame) = mounted_form(transport.clone());
    let calls = Rc::new(std::cell::Cell::new(0));
    let observed = calls.clone();
    surface.run_in_runtime(|| {
        form.set_field("title", "valid");
        form.add_field_validator("title", move |_| {
            observed.set(observed.get() + 1);
            if observed.get() == 1 {
                form.submit(false, None, None);
            }
            Ok(())
        });
        form.submit(true, None, None);
        form.submit_external_pairs(
            vec![("a".into(), "1".into()); DEFAULT_MAX_FORM_FIELDS + 1],
            false,
            None,
            None,
            None,
        );
        let duplicate = Rc::new(std::cell::Cell::new(false));
        let applied = duplicate.clone();
        form.submit_optimistic(false, move |_| applied.set(true), None, None);
        assert!(!duplicate.get());
        assert!(form.is_pending());
        assert_eq!(form.reject_seq(), 0);
        assert_eq!(calls.get(), 1);
        form.set_field("title", "changed");
        form.set_field_error("title", Some("current error".into()));
    });
    transport.release();
    pump_settled(&mut surface, &mut frame);
    assert_eq!(transport.call_count(), 1);
    surface.run_in_runtime(|| {
        assert_eq!(form.field_value("title"), "changed");
        assert_eq!(form.field_error("title").as_deref(), Some("current error"));
        assert!(form.is_field_dirty("title"));
    });
}

#[test]
fn reset_in_validator_aborts_the_obsolete_snapshot_without_sending_or_rejecting() {
    let transport = ControlledTransport::new(false);
    let (mut surface, form, mut frame) = mounted_form(transport.clone());
    surface.run_in_runtime(|| {
        form.register_field("title", "baseline");
        form.set_field("title", "obsolete");
        form.add_field_validator("title", move |_| {
            form.reset();
            Err("obsolete".into())
        });
        form.submit(false, None, None);
        assert_eq!(form.field_value("title"), "baseline");
        assert_eq!(form.reject_seq(), 0);
        assert!(form.field_errors().is_empty());
    });
    pump_settled(&mut surface, &mut frame);
    assert_eq!(transport.call_count(), 0);
}

#[test]
fn ordered_focus_and_repeated_rejections_follow_moves_and_ignore_hidden_or_removed_fields() {
    let (surface, form, _) = mounted_form(ControlledTransport::new(false));
    surface.run_in_runtime(|| {
        form.register_field("title", "ok");
        form.register_field("hidden", "value");
        form.set_field_hidden("hidden", true);
        form.add_field_validator("hidden", |_| Err("hidden".into()));
        for value in ["a", "b"] {
            form.push_array_item(
                "items",
                [("z".into(), value.into()), ("a".into(), "".into())],
            );
        }
        let key = "items[0].z";
        form.add_field_validator("items[0].a", |_| Err("second".into()));
        form.add_field_validator(key, |_| Err("first".into()));
        form.submit(false, None, None);
        assert_eq!(form.focus_error_target(), Some((key.into(), 1)));
        form.submit(false, None, None);
        assert_eq!(form.focus_error_target(), Some((key.into(), 2)));
        form.move_array_item("items", 0, 1);
        assert_eq!(form.focus_error_target(), Some(("items[1].z".into(), 2)));
        form.remove_array_item("items", 1);
        assert!(form.focus_error_target().is_none());
        assert!(form.first_error_field().is_none());
        form.unregister_field("hidden");
        assert!(form.field_errors().is_empty());
    });
}

use nativeview_abi::EventFlags;
use nativeview_tables::tables::DebugId;
use nativeview_test_support::text::live_texts;

#[test]
fn field_handle_follows_registration_and_does_not_resurrect_a_removed_row() {
    let (surface, form, _) = mounted_form(ControlledTransport::new(false));
    surface.run_in_runtime(|| {
        form.push_array_item("items", [("sku".into(), "first".into())]);
        form.push_array_item("items", [("sku".into(), "second".into())]);
        let field = form.field("items[1].sku");
        form.move_array_item("items", 1, 0);
        field.set("👨‍👩‍👧‍👦é");
        assert_eq!(field.name().as_deref(), Some("items[0].sku"));
        assert_eq!(field.value(), "👨‍👩‍👧‍👦é");
        assert_eq!(
            field.label_for_id(),
            form.field("items[0].sku").label_for_id()
        );
        form.set_field_error("items[0].sku", Some("invalid".into()));
        let (_, allocs) = nativeview_test_support::count_allocs(|| {
            for _ in 0..64 {
                assert_eq!(field.with_caption("hint", |s| s == "invalid"), Some(true));
            }
        });
        assert_eq!(allocs, 0);
        form.remove_array_item("items", 0);
        field.set("stale");
        field.focus();
        assert_eq!(field.name(), None);
        assert!(field.error().is_none());
        assert_eq!(form.field_value("items[0].sku"), "first");
    });
}

#[test]
fn bound_label_and_caption_share_control_ids_and_focus_does_not_shake() {
    let transport = ControlledTransport::new(false);
    let client = erased_query_client(transport.clone());
    let slot = Rc::new(RefCell::new(None));
    let out = slot.clone();
    let revealed = Rc::new(RefCell::new(Vec::new()));
    let log = revealed.clone();
    let mut surface = ReactiveSurface::new(SurfaceId::ROOT, move || {
        QueryClientProvider::new(client, move || {
            let form = use_action_form::<CreateItem>();
            form.register_field("title", "");
            let field = form.field("title");
            *out.borrow_mut() = Some((form, field));
            ActionForm::<CreateItem>::new("/items")
                .controller(form)
                .child(field.label("Title").test_id("label"))
                .child(
                    Node::new().test_id("input").with(
                        field
                            .control()
                            .reveal_with(move |node| log.borrow_mut().push(node)),
                    ),
                )
                .child(field.caption("Pick one").test_id("caption"))
        })
    });
    let mut frame = 0;
    pump_settled(&mut surface, &mut frame);
    let (form, field) = slot.borrow().expect("mounted");
    let label = surface.store().get_by_test_id("label").expect("label");
    let input = surface.store().get_by_test_id("input").expect("input");
    let caption = surface.store().get_by_test_id("caption").expect("caption");
    assert_eq!(
        surface.store().try_row::<DebugId>(input).expect("id").id(),
        field.label_for_id()
    );
    assert_eq!(
        surface.store().try_row::<DebugId>(label).expect("id").id(),
        field.label_id()
    );
    assert_eq!(
        surface
            .store()
            .try_row::<DebugId>(caption)
            .expect("id")
            .id(),
        field.caption_id()
    );
    let aria = surface
        .store()
        .try_row::<Accessibility>(input)
        .expect("aria");
    let rel = surface
        .store()
        .resource::<AriaRelations>(aria.relations())
        .expect("relations");
    assert_eq!(rel.labelled_by(), field.label_id());
    assert_eq!(rel.described_by(), field.caption_id());
    let mut click = EventBatchBuf::new();
    click.push_press(SurfaceId::ROOT, label, TimestampUs(1), 0., 0.);
    assert!(surface.dispatch_events(click.as_validated()));
    pump_settled(&mut surface, &mut frame);
    assert_eq!(*revealed.borrow(), [input]);
    assert!(
        surface
            .store()
            .try_row::<Interaction>(input)
            .expect("focus")
            .focus_request()
            .is_some()
    );
    let mut keys = EventBatchBuf::new();
    keys.push_focus(SurfaceId::ROOT, input, TimestampUs(2));
    keys.push_blur(SurfaceId::ROOT, input, TimestampUs(3));
    for flags in [
        EventFlags::COMPOSING,
        EventFlags::MOD_REPEAT,
        EventFlags::MOD_SHIFT,
    ] {
        let mut key = KeyEventInput::new(SurfaceId::ROOT, input, TimestampUs(4), "Enter");
        key.flags = flags;
        keys.push_key_down(key);
    }
    assert!(surface.dispatch_events(keys.as_validated()));
    pump_settled(&mut surface, &mut frame);
    surface.run_in_runtime(|| {
        assert_eq!(form.reject_seq(), 0);
        assert!(form.is_touched("title"));
        form.submit(false, None, None);
    });
    pump_settled(&mut surface, &mut frame);
    let text = live_texts(surface.store());
    assert!(text.iter().any(|s| s == "Title is required"));
    assert!(!text.iter().any(|s| s == "Pick one"));
    surface.run_in_runtime(|| form.submit(false, None, None));
    pump_settled(&mut surface, &mut frame);
    assert_eq!(*revealed.borrow(), [input, input, input]);
    surface.run_in_runtime(|| field.set("valid"));
    pump_settled(&mut surface, &mut frame);
    let text = live_texts(surface.store());
    assert!(text.iter().any(|s| s == "Pick one"));
    assert!(!text.iter().any(|s| s == "Title is required"));
    assert_eq!(transport.call_count(), 0);
}

#[test]
fn missing_provider_reports_through_error_boundary() {
    let mut surface = ReactiveSurface::new(SurfaceId::ROOT, || {
        nativeview_view::ErrorBoundary::new(
            || {
                let form = use_action_form::<CreateItem>();
                assert!(!form.is_pending());
                Text("inside")
            },
            |report, _| Text(report.message.to_string()),
        )
    });
    let mut frame = 0;
    pump_settled(&mut surface, &mut frame);
    assert!(
        live_texts(surface.store())
            .iter()
            .any(|s| s.contains("QueryClientProvider"))
    );
}

#[test]
fn view_rejection_skips_hidden_ancestors_and_follows_control_order() {
    let client = erased_query_client(ControlledTransport::new(false));
    let out = Rc::new(RefCell::new(None));
    let slot = out.clone();
    let mut surface = ReactiveSurface::new(SurfaceId::ROOT, move || {
        QueryClientProvider::new(client, move || {
            let form = use_action_form::<CreateItem>();
            *slot.borrow_mut() = Some(form);
            for name in ["last", "hidden", "first"] {
                form.register_field(name, "");
                form.add_field_validator(name, |_| Err("invalid".into()));
            }
            let input = move |name: &'static str| {
                Node::new()
                    .test_id(name)
                    .with(form.bind_field_control(name, "error", false, false))
            };
            ActionForm::<CreateItem>::new("/items")
                .controller(form)
                .child(
                    Node::new()
                        .aria(nativeview_view::AriaProps::new().hidden(true))
                        .child(input("hidden")),
                )
                .child(input("first"))
                .child(input("last"))
        })
    });
    let mut frame = 0;
    pump_settled(&mut surface, &mut frame);
    let form = out.borrow().expect("form");
    surface.run_in_runtime(|| form.submit(false, None, None));
    pump_settled(&mut surface, &mut frame);
    surface.run_in_runtime(|| {
        assert_eq!(form.reject_seq(), 1);
        assert!(form.is_focus_error_target("first"));
        assert_eq!(form.first_error_field().as_deref(), Some("first"));
    });
}
