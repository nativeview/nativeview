//! Deferred RPC settlement and hydrated controller handoff.
use super::*;
use nativeview_reactive::LocalSignal;
use nativeview_rpc::FormPairs;

#[test]
fn server_error_follows_a_move_but_does_not_cross_a_replacement_or_reset() {
    for case in ["move", "replace", "remove", "reset", "edit"] {
        let transport = ControlledTransport::new(true);
        {
            let mut state = transport.state.lock().expect("lock");
            state.reject_title = Some("taken".into());
            state.reject_field = Some("items[0].name".into());
        }
        let (mut surface, form, mut frame) = mounted_form(transport.clone());
        let rejected = Rc::new(RefCell::new(Vec::new()));
        let log = rejected.clone();
        surface.run_in_runtime(|| {
            form.push_array_item("items", [("name".into(), "a".into())]);
            form.push_array_item("items", [("name".into(), "b".into())]);
            form.submit_external_pairs(
                vec![
                    ("title".into(), "taken".into()),
                    ("items[0].name".into(), "a".into()),
                ],
                false,
                None,
                None,
                Some(Callback::new(move |errors| *log.borrow_mut() = errors)),
            );
        });
        pump_settled(&mut surface, &mut frame);
        surface.run_in_runtime(|| {
            form.move_array_item("items", 0, 1);
            let name = "items[1].name";
            match case {
                "replace" => {
                    form.unregister_field(name);
                    form.register_field(name, "a");
                }
                "remove" => {
                    form.remove_array_item("items", 1);
                }
                "reset" => form.reset(),
                "edit" => {
                    form.set_field(name, "new");
                    form.set_field(name, "a");
                }
                _ => {}
            }
        });
        transport.release();
        pump_settled(&mut surface, &mut frame);
        surface.run_in_runtime(|| {
            let expected = if case == "move" {
                vec![("items[1].name".into(), "Title already taken".into())]
            } else {
                vec![]
            };
            assert_eq!(form.field_errors(), expected, "{case}");
            assert_eq!(*rejected.borrow(), expected, "{case}");
            assert_eq!(form.reject_seq(), u32::from(case == "move"), "{case}");
            form.set_field("items[1].name", "corrected");
            assert!(form.field_errors().is_empty());
            assert!(form.focus_error_target().is_none());
        });
    }
}

#[test]
fn hydrated_submit_and_enter_use_the_same_controller_and_ignore_a_second_submit() {
    let transport = ControlledTransport::new(false);
    let client = erased_query_client(transport.clone());
    let out = Rc::new(RefCell::new(None));
    let slot = out.clone();
    let mut surface = ReactiveSurface::new(SurfaceId::ROOT, move || {
        QueryClientProvider::new(client, move || {
            let form = use_action_form::<CreateItem>();
            let editor = LocalSignal::new(Editor {
                title: "controller".into(),
                ..Editor::default()
            });
            *slot.borrow_mut() = Some(editor);
            ActionForm::<CreateItem>::new("/items")
                .controller(form)
                .form_controller(editor)
                .test_id("form")
                .reset_on_success(true)
                .child(
                    Node::new()
                        .test_id("input")
                        .with(form.bind_field_control("title", "err", false, false)),
                )
        })
    });
    let mut frame = 0;
    pump_settled(&mut surface, &mut frame);
    let editor = out.borrow().expect("editor");
    let form = surface.store().get_by_test_id("form").expect("form");
    let input = surface.store().get_by_test_id("input").expect("input");
    let mut batch = EventBatchBuf::new();
    batch.push_key_down(KeyEventInput::new(
        SurfaceId::ROOT,
        input,
        TimestampUs(1),
        "Enter",
    ));
    batch.push_form_submit(SurfaceId::ROOT, form, TimestampUs(2), "title=dom");
    assert!(surface.dispatch_events(batch.as_validated()));
    pump_settled(&mut surface, &mut frame);
    surface.run_in_runtime(|| {
        editor.with(|e| {
            assert_eq!(e.attempts, 1);
            assert!(e.title.is_empty());
            assert_eq!(e.result.as_deref(), Some("saved"));
        })
    });
    let mut batch = EventBatchBuf::new();
    batch.push_form_submit(SurfaceId::ROOT, form, TimestampUs(3), "title=dom");
    assert!(surface.dispatch_events(batch.as_validated()));
    pump_settled(&mut surface, &mut frame);
    surface.run_in_runtime(|| {
        editor.with(|e| {
            assert_eq!(e.attempts, 2);
            assert_eq!(e.result.as_deref(), Some("Title is required"));
        })
    });
    assert_eq!(transport.call_count(), 1);
}

#[test]
fn success_reset_cancels_validation_started_after_submit_on_the_same_value() {
    let transport = ControlledTransport::new(true);
    let (mut surface, form, mut frame) = mounted_form(transport.clone());
    surface.run_in_runtime(|| {
        form.register_field("title", "valid");
        form.submit(true, None, None);
        form.validate_field_async_debounced("title", 0, |_| std::future::pending());
        assert!(form.is_validating());
    });
    pump_settled(&mut surface, &mut frame);
    transport.release();
    pump_settled(&mut surface, &mut frame);
    surface.run_in_runtime(|| {
        assert_eq!(form.field_value("title"), "");
        assert!(!form.is_validating());
        assert_eq!(form.submit_count(), 1);
    });
}

#[derive(Default)]
struct Editor {
    title: String,
    generation: u64,
    attempts: u32,
    result: Option<String>,
}

impl FormControllerBridge for Editor {
    type Snapshot = u64;
    fn prepare_submit(&mut self) -> Option<(FormPairs, u64)> {
        self.attempts += 1;
        (self.title != "blocked").then(|| {
            (
                FormPairs::from_pairs(vec![
                    ("title".into(), "ignored".into()),
                    ("title".into(), self.title.clone()),
                ]),
                self.generation,
            )
        })
    }
    fn settle_submit(&mut self, snapshot: u64, result: FormSettlement<'_>) {
        if snapshot != self.generation {
            return;
        }
        self.result = match result {
            FormSettlement::Succeeded { reset } => {
                if reset {
                    self.title.clear();
                }
                Some("saved".into())
            }
            FormSettlement::Rejected { fields, message } => fields
                .first()
                .map(|(_, msg)| msg.clone())
                .or_else(|| message.map(str::to_owned)),
        };
    }
}

#[test]
fn external_controller_validates_once_and_owns_revision_aware_settlement() {
    let transport = ControlledTransport::new(true);
    transport.state.lock().expect("lock").reject_title = Some("taken".into());
    let (mut surface, form, mut frame) = mounted_form(transport.clone());
    let editor = surface.run_in_runtime(|| {
        let editor = LocalSignal::new(Editor::default());
        let submit = || form.submit_controller(editor, true, None, None);
        editor.with_mut(|e| e.title = "blocked".into());
        submit();
        assert_eq!(form.reject_seq(), 0);
        editor.with_mut(|e| e.title.clear());
        submit();
        editor.with(|e| assert_eq!(e.result.as_deref(), Some("Title is required")));
        editor.with_mut(|e| e.title = "valid".into());
        submit();
        submit();
        editor.with_mut(|e| {
            assert_eq!(e.attempts, 3);
            e.title = "new draft".into();
            e.generation += 1;
            e.result = None;
        });
        editor
    });
    transport.release();
    pump_settled(&mut surface, &mut frame);
    surface.run_in_runtime(|| {
        editor.with_mut(|e| {
            assert_eq!(e.title, "new draft");
            assert!(e.result.is_none());
            e.title = "taken".into();
        });
        form.submit_controller(editor, true, None, None);
    });
    pump_settled(&mut surface, &mut frame);
    surface.run_in_runtime(|| {
        editor.with_mut(|e| {
            assert_eq!(e.result.as_deref(), Some("Title already taken"));
            e.title = "saved".into();
        });
        form.submit_controller(editor, true, None, None);
    });
    pump_settled(&mut surface, &mut frame);
    surface.run_in_runtime(|| {
        editor.with(|e| {
            assert_eq!(e.result.as_deref(), Some("saved"));
            assert!(e.title.is_empty());
        })
    });
    assert_eq!(transport.call_count(), 3);
}
