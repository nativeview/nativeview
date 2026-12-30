//! Pass 1 Neon review regression tests for Enter handling (P1 #1) and repeated rejection
//! focus transfer across scope depths (P1 #5).
use super::*;
use nativeview_reactive::LocalSignal;
use nativeview_rpc::FormPairs;
use nativeview_tables::tables::FocusRequestToken;

#[derive(Default)]
struct EnterBridgeController {
    title: String,
    attempts: u32,
}

impl FormControllerBridge for EnterBridgeController {
    type Snapshot = u64;

    fn prepare_submit(&mut self) -> Option<(FormPairs, u64)> {
        self.attempts += 1;
        Some((
            FormPairs::from_pairs(vec![("title".into(), self.title.clone())]),
            0,
        ))
    }

    fn settle_submit(&mut self, _snapshot: u64, _result: FormSettlement<'_>) {}
}

#[test]
fn enter_in_dom_mode_preserves_native_submit_while_controlled_and_busy_prevent_default() {
    let transport = ControlledTransport::new(false);
    let client = erased_query_client(transport.clone());
    let slot = Rc::new(RefCell::new(None));
    let out = slot.clone();
    let mut surface = ReactiveSurface::new(SurfaceId::ROOT, move || {
        QueryClientProvider::new(client, move || {
            let form = use_action_form::<CreateItem>();
            *out.borrow_mut() = Some(form);
            ActionForm::<CreateItem>::new("/items")
                .test_id("form")
                .controller(form)
                .child(
                    Node::new()
                        .test_id("input")
                        .with(form.bind_field_control("title", "err", false, false)),
                )
                .child(
                    Node::new()
                        .test_id("notes")
                        .with(form.bind_field_control("notes", "nerr", true, false)),
                )
        })
    });
    let mut frame = 0;
    pump_settled(&mut surface, &mut frame);
    let form = slot.borrow().expect("form");
    let form_node = surface.store().get_by_test_id("form").expect("form node");
    let input = surface.store().get_by_test_id("input").expect("input");
    let notes = surface.store().get_by_test_id("notes").expect("notes");

    // 1. Uncontrolled DOM-driven form: Enter must NOT prevent_default or submit empty pairs.
    let mut enter = EventBatchBuf::new();
    enter.push_key_down(KeyEventInput::new(
        SurfaceId::ROOT,
        input,
        TimestampUs(1),
        "Enter",
    ));
    assert!(surface.dispatch_events(enter.as_validated()));
    assert!(
        !surface.take_default_prevented(),
        "Enter in DOM-driven form must let native submit fire"
    );
    pump_settled(&mut surface, &mut frame);
    assert_eq!(transport.call_count(), 0);
    surface.run_in_runtime(|| {
        assert_eq!(form.reject_seq(), 0);
        assert!(form.field_errors().is_empty());
    });

    // Native form submit delivers serialized DOM pairs cleanly.
    let mut dom_submit = EventBatchBuf::new();
    dom_submit.push_form_submit(SurfaceId::ROOT, form_node, TimestampUs(2), "title=DomVal");
    assert!(surface.dispatch_events(dom_submit.as_validated()));
    pump_settled(&mut surface, &mut frame);
    assert_eq!(transport.call_count(), 1);

    // 2. After a non-empty DOM submit following a controlled edit, Enter must STILL allow native submit.
    surface.run_in_runtime(|| form.set_field("title", "ControlledOld"));
    let mut dom_override = EventBatchBuf::new();
    dom_override.push_form_submit(
        SurfaceId::ROOT,
        form_node,
        TimestampUs(3),
        "title=DomOverride",
    );
    assert!(surface.dispatch_events(dom_override.as_validated()));
    pump_settled(&mut surface, &mut frame);
    assert_eq!(transport.call_count(), 2);

    let mut enter_after_dom = EventBatchBuf::new();
    enter_after_dom.push_key_down(KeyEventInput::new(
        SurfaceId::ROOT,
        input,
        TimestampUs(4),
        "Enter",
    ));
    assert!(surface.dispatch_events(enter_after_dom.as_validated()));
    assert!(
        !surface.take_default_prevented(),
        "Enter after DOM submit must not prevent native submit or wipe DOM values"
    );
    pump_settled(&mut surface, &mut frame);
    surface.run_in_runtime(|| {
        assert_eq!(form.reject_seq(), 0);
        assert!(form.field_errors().is_empty());
    });

    // 3. While pending in DOM mode: Enter on single-line prevents duplicate native submit without
    //    calling ctx.submit(""); multiline Enter is untouched.
    transport.state.lock().expect("lock").defer = true;
    let mut pending_submit = EventBatchBuf::new();
    pending_submit.push_form_submit(SurfaceId::ROOT, form_node, TimestampUs(5), "title=InFlight");
    assert!(surface.dispatch_events(pending_submit.as_validated()));
    pump_settled(&mut surface, &mut frame);
    assert!(surface.run_in_runtime(|| form.is_pending()));

    let mut enter_pending = EventBatchBuf::new();
    enter_pending.push_key_down(KeyEventInput::new(
        SurfaceId::ROOT,
        input,
        TimestampUs(6),
        "Enter",
    ));
    assert!(surface.dispatch_events(enter_pending.as_validated()));
    assert!(
        surface.take_default_prevented(),
        "Enter while pending must prevent duplicate native submit"
    );
    let mut notes_pending = EventBatchBuf::new();
    notes_pending.push_key_down(KeyEventInput::new(
        SurfaceId::ROOT,
        notes,
        TimestampUs(7),
        "Enter",
    ));
    assert!(surface.dispatch_events(notes_pending.as_validated()));
    assert!(!surface.take_default_prevented());
    transport.release();
    pump_settled(&mut surface, &mut frame);
    assert_eq!(transport.call_count(), 3);
    assert_eq!(surface.run_in_runtime(|| form.reject_seq()), 0);

    // 4. While validating in DOM mode: Enter prevents duplicate native submit without rejecting.
    surface.run_in_runtime(|| {
        form.validate_field_async_debounced("title", 0, |_| std::future::pending());
        assert!(form.is_validating());
    });
    let mut enter_val = EventBatchBuf::new();
    enter_val.push_key_down(KeyEventInput::new(
        SurfaceId::ROOT,
        input,
        TimestampUs(8),
        "Enter",
    ));
    assert!(surface.dispatch_events(enter_val.as_validated()));
    assert!(
        surface.take_default_prevented(),
        "Enter while validating must prevent duplicate native submit"
    );
    assert_eq!(surface.run_in_runtime(|| form.reject_seq()), 0);
    surface.run_in_runtime(|| form.reset());

    // 5. Controlled mode: Enter prevents default and dispatches controlled values.
    surface.run_in_runtime(|| form.set_field("title", "ControlledEnter"));
    let mut enter_ctrl = EventBatchBuf::new();
    enter_ctrl.push_key_down(KeyEventInput::new(
        SurfaceId::ROOT,
        input,
        TimestampUs(9),
        "Enter",
    ));
    assert!(surface.dispatch_events(enter_ctrl.as_validated()));
    assert!(surface.take_default_prevented());
    pump_settled(&mut surface, &mut frame);
    assert_eq!(transport.call_count(), 4);

    // 6. External controller mode: Enter prevents default and submits; pending Enter does not re-prepare.
    let c_transport = ControlledTransport::new(true);
    let c_client = erased_query_client(c_transport.clone());
    let ed_slot = Rc::new(RefCell::new(None));
    let ed_out = ed_slot.clone();
    let mut c_surface = ReactiveSurface::new(SurfaceId::ROOT, move || {
        QueryClientProvider::new(c_client, move || {
            let form = use_action_form::<CreateItem>();
            let ed = LocalSignal::new(EnterBridgeController {
                title: "CtrlTitle".into(),
                attempts: 0,
            });
            *ed_out.borrow_mut() = Some(ed);
            ActionForm::<CreateItem>::new("/items")
                .controller(form)
                .form_controller(ed)
                .child(
                    Node::new()
                        .test_id("c-input")
                        .with(form.bind_field_control("title", "err", false, false)),
                )
        })
    });
    let mut c_frame = 0;
    pump_settled(&mut c_surface, &mut c_frame);
    let ed = ed_slot.borrow().expect("ed");
    let c_input = c_surface
        .store()
        .get_by_test_id("c-input")
        .expect("c-input");

    let mut c_enter1 = EventBatchBuf::new();
    c_enter1.push_key_down(KeyEventInput::new(
        SurfaceId::ROOT,
        c_input,
        TimestampUs(1),
        "Enter",
    ));
    assert!(c_surface.dispatch_events(c_enter1.as_validated()));
    assert!(c_surface.take_default_prevented());
    let mut c_enter2 = EventBatchBuf::new();
    c_enter2.push_key_down(KeyEventInput::new(
        SurfaceId::ROOT,
        c_input,
        TimestampUs(2),
        "Enter",
    ));
    assert!(c_surface.dispatch_events(c_enter2.as_validated()));
    assert!(c_surface.take_default_prevented());
    c_surface.run_in_runtime(|| ed.with(|e| assert_eq!(e.attempts, 1)));
    c_transport.release();
    pump_settled(&mut c_surface, &mut c_frame);
    assert_eq!(c_transport.call_count(), 1);
}

#[test]
fn repeated_rejection_focus_transfer_advances_token_across_scope_depths() {
    let client = erased_query_client(ControlledTransport::new(false));
    let form_slot = Rc::new(RefCell::new(None));
    let show_slot = Rc::new(RefCell::new(None));
    let revealed = Rc::new(RefCell::new(Vec::new()));
    let (fs, ss, rev) = (form_slot.clone(), show_slot.clone(), revealed.clone());

    let mut surface = ReactiveSurface::new(SurfaceId::ROOT, move || {
        QueryClientProvider::new(client, move || {
            let form = use_action_form::<CreateItem>();
            let show_first = Signal::new(false);
            let always = Signal::new(true);
            for name in ["first", "second"] {
                form.register_field(name, "");
                form.add_field_validator(name, |_| Err("required".into()));
            }
            *fs.borrow_mut() = Some(form);
            *ss.borrow_mut() = Some(show_first);
            let rev_a = rev.clone();
            let rev_b = rev.clone();
            ActionForm::<CreateItem>::new("/items")
                .controller(form)
                // Shallower scope (depth D+1), earlier in DOM, mounted SECOND (larger token).
                .child(Show::new(show_first, move || {
                    let rev_a = rev_a.clone();
                    Node::new().test_id("first").with(
                        form.field("first")
                            .control()
                            .reveal_with(move |n| rev_a.borrow_mut().push(n)),
                    )
                }))
                // Deeper scope (depth D+2), later in DOM, mounted FIRST (smaller token).
                .child(Show::new(always, move || {
                    let rev_b = rev_b.clone();
                    Show::new(always, move || {
                        let rev_b = rev_b.clone();
                        Node::new().test_id("second").with(
                            form.field("second")
                                .control()
                                .reveal_with(move |n| rev_b.borrow_mut().push(n)),
                        )
                    })
                }))
        })
    });

    let mut frame = 0;
    pump_settled(&mut surface, &mut frame);
    surface.run_in_runtime(|| show_slot.borrow().expect("show").set(true));
    pump_settled(&mut surface, &mut frame);

    let form = form_slot.borrow().expect("form");
    let first = surface.store().get_by_test_id("first").expect("first");
    let second = surface.store().get_by_test_id("second").expect("second");

    // Rejection 1: redirects from `second` (depth D+2) to `first` (depth D+1), emitting token A.
    surface.run_in_runtime(|| form.submit(false, None, None));
    pump_settled(&mut surface, &mut frame);
    let i1 = surface
        .store()
        .try_row::<Interaction>(first)
        .expect("first interaction");
    assert!(i1.autofocus());
    assert_eq!(i1.focus_request(), FocusRequestToken::A);
    assert!(
        !surface
            .store()
            .try_row::<Interaction>(second)
            .expect("second interaction")
            .autofocus()
    );

    // Rejection 2 (without focusing first in between): wave 1 clears `first`'s autofocus before
    // wave 2 redirects back to `first` — token MUST still advance A -> B!
    surface.run_in_runtime(|| form.submit(false, None, None));
    pump_settled(&mut surface, &mut frame);
    let i2 = surface
        .store()
        .try_row::<Interaction>(first)
        .expect("first interaction");
    assert!(i2.autofocus());
    assert_eq!(
        i2.focus_request(),
        FocusRequestToken::B,
        "repeated rejection across scope depths must advance focus_request token"
    );

    // Focus event clears target/autofocus; Rejection 3 must advance token B -> C!
    let mut focus_ev = EventBatchBuf::new();
    focus_ev.push_focus(SurfaceId::ROOT, first, TimestampUs(1));
    assert!(surface.dispatch_events(focus_ev.as_validated()));
    pump_settled(&mut surface, &mut frame);
    surface.run_in_runtime(|| form.submit(false, None, None));
    pump_settled(&mut surface, &mut frame);
    let i3 = surface
        .store()
        .try_row::<Interaction>(first)
        .expect("first interaction");
    assert!(i3.autofocus());
    assert_eq!(i3.focus_request(), FocusRequestToken::C);
    assert_eq!(*revealed.borrow(), vec![first, first, first]);
}
