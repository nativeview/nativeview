//! Pass 1 Neon review regression tests for validation, server error routing, controller
//! isolation, insert revision bumps, and non-aborting sync validators (P1 #2–#4, #6; P2 #2/#3b).
use super::*;
use core::cell::Cell;
use nativeview_reactive::LocalSignal;
use nativeview_rpc::{BoxFuture, FormPairs, RawCall, RawReply, Transport, TransportError};

#[derive(Default)]
struct FailingTransport {
    calls: Arc<AtomicUsize>,
}

impl Transport for FailingTransport {
    fn call_raw<'a>(&'a self, _req: RawCall) -> BoxFuture<'a, Result<RawReply, TransportError>> {
        self.calls.fetch_add(1, Ordering::Relaxed);
        Box::pin(async { Err(TransportError::network("offline")) })
    }
}

#[derive(Default)]
struct BridgeController {
    title: String,
    extra_pairs: Vec<(String, String)>,
    generation: u64,
    attempts: u32,
    settlements: Vec<String>,
}

impl FormControllerBridge for BridgeController {
    type Snapshot = u64;

    fn prepare_submit(&mut self) -> Option<(FormPairs, u64)> {
        self.attempts += 1;
        let mut pairs = vec![("title".into(), self.title.clone())];
        pairs.extend(self.extra_pairs.clone());
        Some((FormPairs::from_pairs(pairs), self.generation))
    }

    fn settle_submit(&mut self, snapshot: u64, result: FormSettlement<'_>) {
        if snapshot != self.generation {
            return;
        }
        let desc = match result {
            FormSettlement::Succeeded { reset } => {
                if reset {
                    self.title.clear();
                }
                "ok".into()
            }
            FormSettlement::Rejected { fields, message } => {
                if let Some((k, m)) = fields.first() {
                    format!("field:{k}:{m}")
                } else {
                    format!("msg:{}", message.unwrap_or_default())
                }
            }
        };
        self.settlements.push(desc);
    }
}

#[test]
fn validation_enforces_unregistered_async_error_last_wins_pairs_and_registration_order() {
    // 1. Async error on a `value: None` field without register_field/set_field blocks submit.
    let transport = ControlledTransport::new(false);
    let (mut surface, form, mut frame) = mounted_form(transport.clone());
    let rejected = Rc::new(RefCell::new(Vec::new()));
    let log = rejected.clone();
    surface.run_in_runtime(|| {
        form.set_field("title", "valid");
        form.validate_field_async_debounced("username", 0, |_| async {
            Err("Username taken".into())
        });
    });
    pump_settled(&mut surface, &mut frame);
    surface.run_in_runtime(|| {
        form.submit(false, None, None);
        assert_eq!(form.reject_seq(), 1);
        assert_eq!(
            form.field_error("username").as_deref(),
            Some("Username taken")
        );
    });
    pump_settled(&mut surface, &mut frame);
    assert_eq!(
        transport.call_count(),
        0,
        "controlled submit must be blocked by async_error on unregistered value:None field"
    );

    // Uncontrolled pairs omitting "username" (effective value "" == f.current()) also blocked.
    surface.run_in_runtime(|| {
        form.submit_external_pairs(
            vec![("title".into(), "valid".into())],
            false,
            None,
            None,
            Some(Callback::new(move |errs| *log.borrow_mut() = errs)),
        );
    });
    pump_settled(&mut surface, &mut frame);
    assert_eq!(transport.call_count(), 0);
    assert_eq!(
        *rejected.borrow(),
        vec![("username".into(), "Username taken".into())]
    );

    // Uncontrolled pairs supplying a different username ("fresh" != "") are not blocked by stale "".
    surface.run_in_runtime(|| {
        form.submit_external_pairs(
            vec![
                ("title".into(), "valid".into()),
                ("username".into(), "fresh".into()),
            ],
            false,
            None,
            None,
            None,
        );
    });
    pump_settled(&mut surface, &mut frame);
    assert_eq!(transport.call_count(), 1);

    // 2. Repeated FormPairs keys (hidden+checkbox): last-wins semantics, evaluated ONCE.
    let transport2 = ControlledTransport::new(false);
    let (mut surface2, form2, mut frame2) = mounted_form(transport2.clone());
    let eval_calls = Rc::new(Cell::new(0u32));
    let eval_cap = eval_calls.clone();
    let rej2 = Rc::new(RefCell::new(Vec::new()));
    let rej2_cb = rej2.clone();
    surface2.run_in_runtime(|| {
        form2.add_field_validator("agree", move |v| {
            eval_cap.set(eval_cap.get() + 1);
            if v == "true" {
                Ok(())
            } else {
                Err("Must agree".into())
            }
        });
        form2.submit_external_pairs(
            vec![
                ("title".into(), "valid".into()),
                ("agree".into(), "false".into()),
                ("agree".into(), "true".into()),
            ],
            false,
            None,
            None,
            None,
        );
    });
    pump_settled(&mut surface2, &mut frame2);
    assert_eq!(eval_calls.get(), 1, "validator must run once per field");
    assert_eq!(
        transport2.call_count(),
        1,
        "last-wins repeated pair (agree=false, agree=true) must pass validation"
    );

    surface2.run_in_runtime(|| {
        form2.submit_external_pairs(
            vec![
                ("title".into(), "valid".into()),
                ("agree".into(), "true".into()),
                ("agree".into(), "false".into()),
            ],
            false,
            None,
            None,
            Some(Callback::new(move |errs| *rej2_cb.borrow_mut() = errs)),
        );
    });
    pump_settled(&mut surface2, &mut frame2);
    assert_eq!(eval_calls.get(), 2);
    assert_eq!(transport2.call_count(), 1);
    assert_eq!(*rej2.borrow(), vec![("agree".into(), "Must agree".into())]);

    // 3. Unseen registered/bound fields validate in registration/array order, NOT alphabetical BTreeMap.
    let (mut surface3, form3, mut frame3) = mounted_form(ControlledTransport::new(false));
    let order_log = Rc::new(RefCell::new(Vec::new()));
    let order_cb = order_log.clone();
    surface3.run_in_runtime(|| {
        form3.add_field_validator("zeta", |_| Err("z".into()));
        form3.add_field_validator("alpha", |_| Err("a".into()));
        form3.push_array_item(
            "items",
            [("beta".into(), "".into()), ("alpha".into(), "".into())],
        );
        form3.add_field_validator("items[0].beta", |_| Err("ib".into()));
        form3.add_field_validator("items[0].alpha", |_| Err("ia".into()));
        form3.submit_external_pairs(
            vec![("title".into(), "valid".into())],
            false,
            None,
            None,
            Some(Callback::new(move |errs| *order_cb.borrow_mut() = errs)),
        );
    });
    pump_settled(&mut surface3, &mut frame3);
    let names: Vec<String> = order_log.borrow().iter().map(|(k, _)| k.clone()).collect();
    assert_eq!(
        names,
        vec!["zeta", "alpha", "items[0].beta", "items[0].alpha"]
    );
}

#[test]
fn server_errors_on_value_none_fields_track_moves_and_respect_stamp_including_insert_adoption() {
    // 1. Bound value:None scalar omitted from pairs receives inline field error (not form_error).
    let transport = ControlledTransport::new(false);
    {
        let mut st = transport.state.lock().expect("lock");
        st.reject_title = Some("taken".into());
        st.reject_field = Some("username".into());
    }
    let (mut surface, form, mut frame) = mounted_form(transport.clone());
    let rej = Rc::new(RefCell::new(Vec::new()));
    let rej_cb = rej.clone();
    surface.run_in_runtime(|| {
        let _ = form.field("username");
        form.register_field("title", "taken");
        form.submit_external_pairs(
            vec![("title".into(), "taken".into())],
            false,
            None,
            None,
            Some(Callback::new(move |e| *rej_cb.borrow_mut() = e)),
        );
    });
    pump_settled(&mut surface, &mut frame);
    surface.run_in_runtime(|| {
        assert_eq!(
            form.field_error("username").as_deref(),
            Some("Title already taken")
        );
        assert_eq!(form.form_error(), None);
        assert_eq!(form.reject_seq(), 1);
    });
    assert_eq!(
        *rej.borrow(),
        vec![("username".into(), "Title already taken".into())]
    );

    // 2. Bound value:None array cell follows row move when omitted from pairs.
    let transport2 = ControlledTransport::new(true);
    {
        let mut st = transport2.state.lock().expect("lock");
        st.reject_title = Some("taken".into());
        st.reject_field = Some("items[0].sku".into());
    }
    let (mut surface2, form2, mut frame2) = mounted_form(transport2.clone());
    let rej2 = Rc::new(RefCell::new(Vec::new()));
    let rej2_cb = rej2.clone();
    surface2.run_in_runtime(|| {
        form2.push_array_item("items", []);
        form2.push_array_item("items", []);
        let _ = form2.field("items[0].sku");
        form2.submit_external_pairs(
            vec![("title".into(), "taken".into())],
            false,
            None,
            None,
            Some(Callback::new(move |e| *rej2_cb.borrow_mut() = e)),
        );
    });
    pump_settled(&mut surface2, &mut frame2);
    surface2.run_in_runtime(|| {
        assert!(form2.move_array_item("items", 0, 1));
    });
    transport2.release();
    pump_settled(&mut surface2, &mut frame2);
    surface2.run_in_runtime(|| {
        assert_eq!(
            form2.field_error("items[1].sku").as_deref(),
            Some("Title already taken")
        );
        assert_eq!(form2.field_error("items[0].sku"), None);
        assert_eq!(form2.form_error(), None);
    });
    assert_eq!(
        *rej2.borrow(),
        vec![("items[1].sku".into(), "Title already taken".into())]
    );

    // 3. Stale server error on pre-registered value:None `items[0].sku` adopted via `insert`
    //    while in flight MUST be dropped (P1 #3 + P2 #2 revision bump).
    let transport3 = ControlledTransport::new(true);
    {
        let mut st = transport3.state.lock().expect("lock");
        st.reject_title = Some("taken".into());
        st.reject_field = Some("items[0].sku".into());
    }
    let (mut surface3, form3, mut frame3) = mounted_form(transport3.clone());
    surface3.run_in_runtime(|| {
        let _ = form3.field("items[0].sku");
        form3.register_field("title", "taken");
        form3.submit(false, None, None);
    });
    pump_settled(&mut surface3, &mut frame3);
    surface3.run_in_runtime(|| {
        form3.push_array_item("items", [("sku".into(), "adopted".into())]);
    });
    transport3.release();
    pump_settled(&mut surface3, &mut frame3);
    surface3.run_in_runtime(|| {
        assert!(
            form3.field_errors().is_empty(),
            "adopted items[0].sku must advance revision and drop stale server error"
        );
        assert_eq!(form3.form_error(), None);
        assert_eq!(form3.reject_seq(), 0);
    });

    // 4. Truly unknown field (neither in pairs nor stamps) still falls back to form_error.
    let transport4 = ControlledTransport::new(false);
    {
        let mut st = transport4.state.lock().expect("lock");
        st.reject_title = Some("taken".into());
        st.reject_field = Some("ghost".into());
    }
    let (mut surface4, form4, mut frame4) = mounted_form(transport4.clone());
    surface4.run_in_runtime(|| {
        form4.register_field("title", "taken");
        form4.submit(false, None, None);
    });
    pump_settled(&mut surface4, &mut frame4);
    surface4.run_in_runtime(|| {
        assert!(
            form4
                .form_error()
                .as_deref()
                .is_some_and(|s| s.contains("ghost: Title already taken"))
        );
    });
}

#[test]
fn form_controller_rejections_and_stale_generation_replies_never_pollute_action_form_state() {
    let transport = ControlledTransport::new(true);
    transport.state.lock().expect("lock").reject_title = Some("taken".into());
    let (mut surface, form, mut frame) = mounted_form(transport.clone());
    let err_count = Rc::new(Cell::new(0u32));
    let err_cap = err_count.clone();
    let editor = surface.run_in_runtime(|| {
        let ed = LocalSignal::new(BridgeController::default());
        let on_err = Callback::new(move |_| err_cap.set(err_cap.get() + 1));

        // 1. Local FormDecode rejection (empty title).
        form.submit_controller(ed, false, None, Some(on_err));
        assert!(form.field_errors().is_empty());
        assert_eq!(form.form_error(), None);
        assert_eq!(form.reject_seq(), 0);
        assert_eq!(form.focus_error_target(), None);
        ed.with(|e| assert_eq!(e.settlements, vec!["field:title:Title is required"]));

        // 2. Pair limit overflow rejection.
        ed.with_mut(|e| {
            e.title = "ok".into();
            e.extra_pairs = vec![("x".into(), "1".into()); DEFAULT_MAX_FORM_FIELDS];
        });
        form.submit_controller(ed, false, None, Some(on_err));
        assert!(form.field_errors().is_empty());
        assert_eq!(form.form_error(), None);
        assert_eq!(form.reject_seq(), 0);
        ed.with(|e| assert!(e.settlements.last().is_some_and(|s| s.starts_with("msg:"))));

        // 3. Server domain rejection -> settles to controller without polluting ActionFormState.
        ed.with_mut(|e| {
            e.extra_pairs.clear();
            e.title = "taken".into();
        });
        form.submit_controller(ed, false, None, Some(on_err));
        ed
    });
    transport.release();
    pump_settled(&mut surface, &mut frame);
    surface.run_in_runtime(|| {
        assert_eq!(err_count.get(), 1);
        assert!(form.field_errors().is_empty());
        assert_eq!(form.form_error(), None);
        assert_eq!(form.reject_seq(), 0);
        assert_eq!(form.focus_error_target(), None);
        editor.with(|e| {
            assert_eq!(
                e.settlements.last().map(String::as_str),
                Some("field:title:Title already taken")
            )
        });
    });

    // 4. Failing RPC reply AFTER controller generation advances while in flight!
    transport.state.lock().expect("lock").defer = true;
    surface.run_in_runtime(|| {
        editor.with_mut(|e| {
            e.title = "taken".into();
            e.settlements.clear();
        });
        form.submit_controller(editor, false, None, None);
    });
    pump_settled(&mut surface, &mut frame);
    surface.run_in_runtime(|| {
        editor.with_mut(|e| {
            e.generation += 1;
            e.title = "new-draft".into();
        });
    });
    transport.release();
    pump_settled(&mut surface, &mut frame);
    surface.run_in_runtime(|| {
        editor.with(|e| {
            assert!(e.settlements.is_empty(), "stale generation must be ignored");
            assert_eq!(e.title, "new-draft");
        });
        assert!(form.field_errors().is_empty());
        assert_eq!(form.form_error(), None);
        assert_eq!(form.reject_seq(), 0);
        assert_eq!(form.focus_error_target(), None);
    });

    // 5. Non-field transport error through FormControllerBridge also skips ActionFormState.
    let net_client = erased_query_client(FailingTransport::default());
    let net_slot = Rc::new(RefCell::new(None));
    let net_out = net_slot.clone();
    let mut net_surface = ReactiveSurface::new(SurfaceId::ROOT, move || {
        QueryClientProvider::new(net_client, move || {
            let f = use_action_form::<CreateItem>();
            *net_out.borrow_mut() = Some(f);
            ActionForm::<CreateItem>::new("/items").controller(f)
        })
    });
    let mut net_frame = 0;
    pump_settled(&mut net_surface, &mut net_frame);
    let net_form = net_slot.borrow().expect("net_form");
    let net_ed = net_surface.run_in_runtime(|| {
        let ed = LocalSignal::new(BridgeController {
            title: "valid".into(),
            ..BridgeController::default()
        });
        net_form.submit_controller(ed, false, None, None);
        ed
    });
    pump_settled(&mut net_surface, &mut net_frame);
    net_surface.run_in_runtime(|| {
        net_ed.with(|e| assert!(e.settlements.iter().any(|s| s.starts_with("msg:"))));
        assert_eq!(net_form.form_error(), None);
        assert!(net_form.field_errors().is_empty());
        assert_eq!(net_form.reject_seq(), 0);
    });
}

#[test]
fn sync_validator_calling_touch_register_error_or_hidden_does_not_abort_submit() {
    let transport = ControlledTransport::new(false);
    let (mut surface, form, mut frame) = mounted_form(transport.clone());
    let fail_mode = Rc::new(Cell::new(false));
    let fail_cap = fail_mode.clone();

    surface.run_in_runtime(|| {
        form.register_field("title", "valid");
        form.register_field("other", "x");
        form.push_array_item("items", [("sku".into(), "A".into())]);
        form.add_field_validator("title", move |_| {
            form.touch("title");
            form.touch("items[0].sku");
            form.register_field("title", "ignored");
            form.set_field_error("other", Some("auxiliary".into()));
            form.set_field_hidden("other", true);
            if fail_cap.get() {
                Err("Title rejected".into())
            } else {
                Ok(())
            }
        });
        form.submit(false, None, None);
        assert!(form.is_pending(), "valid submit must dispatch RPC");
        assert!(form.is_touched("title"));
        assert!(form.is_touched("items[0].sku"));
    });
    pump_settled(&mut surface, &mut frame);
    assert_eq!(
        transport.call_count(),
        1,
        "validator calling touch/register_field/set_field_error/set_field_hidden must not abort submit"
    );
    surface.run_in_runtime(|| {
        assert_eq!(form.submit_count(), 1);
        assert!(
            !form.is_touched("title"),
            "successful submit commits pristine baseline and clears touched"
        );
    });

    // Same calls inside a rejecting validator must record rejection rather than silently aborting.
    fail_mode.set(true);
    surface.run_in_runtime(|| {
        form.submit(false, None, None);
        assert!(form.is_touched("title"));
        assert!(form.is_touched("items[0].sku"));
        assert_eq!(form.reject_seq(), 1);
        assert_eq!(form.field_error("title").as_deref(), Some("Title rejected"));
    });
    pump_settled(&mut surface, &mut frame);
    assert_eq!(transport.call_count(), 1);
}
