//! Optimistic mutation and form settlement.

use super::*;

#[test]
fn use_optimistic_action_sync_update_zero_flicker_on_settled_and_rollback_on_error_and_unmount() {
    let clock = Shared::new(ManualClock::new(1_000));
    let transport = TaskTransport::new(&[(1, "Original", false)]);
    let client =
        erased_query_client_with_clock(transport.clone(), clock, QueryClientConfig::default());
    let entity_store = EntityStore::with_clock(client.clock());
    entity_store.upsert(TaskItem {
        id: 1,
        title: "Original".into(),
        done: false,
    });

    let opt_slot: Rc<RefCell<Option<UseOptimisticAction<UpdateTask>>>> = Rc::new(RefCell::new(None));
    let opt_cap = Rc::clone(&opt_slot);
    let client_mount = client.clone();
    let entities_mount = entity_store.clone();

    let mut surface = ReactiveSurface::new(SurfaceId::ROOT, move || {
        QueryClientProvider::new(client_mount, move || {
            let q = use_query_of_with(
                GetTask,
                1u64,
                QueryOptions::default().stale_time_ms(60_000),
            );
            let ent = use_entity::<TaskItem, _>(EntityId::new("task-1"));
            let act = use_optimistic_action::<UpdateTask>();
            *opt_cap.borrow_mut() = Some(act);
            Text(move || {
                let qt = q.data().map_or_else(|| "none".into(), |t| t.title.clone());
                let et = ent.get().map_or_else(|| "none".into(), |t| t.title.clone());
                let eo = ent.is_optimistic();
                let pk = act.is_pending_key(ActionKey::record("tasks", "task-1"));
                format!("q={qt}|e={et}|eo={eo}|pk={pk}")
            })
        })
        .entity_store(entities_mount)
    });

    let mut frame = 0u64;
    pump_settled(&mut surface, &mut frame);
    assert!(live_texts(surface.store())
        .join("|")
        .contains("q=Original|e=Original|eo=false|pk=false"));

    let act = opt_slot.borrow().expect("optimistic action");

    // 1. Overlapping sibling optimistic mutations: M1 fails, M2 succeeds -> M1 rollback preserves M2!
    let g1 = transport.arm_gate();
    let g2 = transport.arm_gate();
    surface.run_in_runtime(|| {
        act.run(UpdateTaskArgs {
            id: 1,
            title: "WillFail".into(),
            done: false,
            fail: true,
        });
    });
    // Synchronous 0ms update on the very next reconcile (without waiting for transport!).
    frame += 1;
    let _ = surface.reconcile(nativeview_abi::FrameId(frame));
    assert!(live_texts(surface.store())
        .join("|")
        .contains("q=WillFail|e=WillFail|eo=true|pk=true"));

    surface.run_in_runtime(|| {
        act.run(UpdateTaskArgs {
            id: 1,
            title: "SiblingOk".into(),
            done: true,
            fail: false,
        });
    });
    frame += 1;
    let _ = surface.reconcile(nativeview_abi::FrameId(frame));
    assert!(live_texts(surface.store())
        .join("|")
        .contains("q=SiblingOk|e=SiblingOk|eo=true|pk=true"));

    // M1 fails -> rolls back M1 while preserving M2's optimistic overlay on BOTH stores!
    g1.open();
    pump_settled(&mut surface, &mut frame);
    assert!(live_texts(surface.store())
        .join("|")
        .contains("q=SiblingOk|e=SiblingOk|eo=true|pk=true"));

    // M2 succeeds -> `on_settled` commits "SiblingOk (confirmed)" BEFORE overlay retires (0 flicker!)
    g2.open();
    pump_settled(&mut surface, &mut frame);
    assert!(
        live_texts(surface.store())
            .join("|")
            .contains("q=SiblingOk|e=SiblingOk (confirmed)|eo=false|pk=false"),
        "got: {}",
        live_texts(surface.store()).join("|")
    );

    // 2. Unmount / drop while in-flight rolls back BOTH QueryClient and EntityStore atomically!
    let _stuck_gate = transport.arm_gate();
    surface.run_in_runtime(|| {
        act.run(UpdateTaskArgs {
            id: 1,
            title: "CancelledOnUnmount".into(),
            done: false,
            fail: false,
        });
    });
    frame += 1;
    let _ = surface.reconcile(nativeview_abi::FrameId(frame));
    assert_eq!(
        entity_store.get::<TaskItem>("task-1").unwrap().title,
        "CancelledOnUnmount"
    );
    assert!(entity_store.record_status::<TaskItem>("task-1").is_optimistic);

    // Dropping the surface unmounts QueryClientProvider -> cancels task -> rolls back BOTH stores!
    drop(surface);
    assert_eq!(
        entity_store.get::<TaskItem>("task-1").unwrap().title,
        "SiblingOk (confirmed)"
    );
    assert!(!entity_store.record_status::<TaskItem>("task-1").is_optimistic);
    let h = client
        .subscribe::<GetTask>(&1u64, QueryOptions::default())
        .unwrap();
    let snap = client.read::<GetTask>(h);
    assert_eq!(snap.optimistic_count, 0);
    assert_eq!(snap.data.unwrap().title, "SiblingOk");
    client.unsubscribe(h);
}

#[test]
fn action_form_optimistic_with_args_and_with_default_optimism_and_rollback() {
    let clock = Shared::new(ManualClock::new(1_000));
    let transport = TaskTransport::new(&[(1, "InitialForm", false)]);
    let client =
        erased_query_client_with_clock(transport.clone(), clock, QueryClientConfig::default());
    let entity_store = EntityStore::with_clock(client.clock());
    entity_store.upsert(TaskItem {
        id: 1,
        title: "InitialForm".into(),
        done: false,
    });

    let ctrl_slot: Rc<RefCell<Option<UseActionForm<UpdateTask>>>> = Rc::new(RefCell::new(None));
    let ctrl_cap = Rc::clone(&ctrl_slot);
    let seen_args: Rc<RefCell<Vec<String>>> = Rc::new(RefCell::new(Vec::new()));
    let seen_cap = Rc::clone(&seen_args);
    let client_mount = client.clone();
    let entities_mount = entity_store.clone();

    let mut surface = ReactiveSurface::new(SurfaceId::ROOT, move || {
        QueryClientProvider::new(client_mount, move || {
            let q = use_query_of_with(
                GetTask,
                1u64,
                QueryOptions::default().stale_time_ms(60_000),
            );
            let ent = use_entity::<TaskItem, _>(EntityId::new("task-1"));
            let ctrl = use_action_form::<UpdateTask>();
            ctrl.register_field("id", "1");
            ctrl.register_field("title", "");
            *ctrl_cap.borrow_mut() = Some(ctrl);
            let seen_for_opt = Rc::clone(&seen_cap);
            Node::new()
                .child(Text(move || {
                    let qt = q.data().map_or_else(|| "none".into(), |t| t.title.clone());
                    let et = ent.get().map_or_else(|| "none".into(), |t| t.title.clone());
                    format!("q={qt}|e={et}|err={}", ctrl.field_error("title").unwrap_or_default())
                }))
                .child(
                    ActionForm::<UpdateTask>::new("/rpc/update")
                        .test_id("opt-form")
                        .controller(ctrl)
                        .optimistic(move |args, tx| {
                            seen_for_opt.borrow_mut().push(args.title.clone());
                            let title = args.title.clone();
                            let _ = tx.update_query::<GetTask>(&args.id, move |p| TaskItem {
                                id: p.id,
                                title: format!("FormOpt:{title}"),
                                done: p.done,
                            });
                        })
                        .child(
                            Node::new()
                                .test_id("title-field")
                                .with(ctrl.bind_field_control("title", "title-err", false, false)),
                        ),
                )
                .child(
                    ActionForm::<UpdateTask>::new("/rpc/update-default")
                        .test_id("default-opt-form")
                        .controller(ctrl)
                        .with_default_optimism(),
                )
        })
        .entity_store(entities_mount)
    });

    let mut frame = 0u64;
    pump_settled(&mut surface, &mut frame);
    let ctrl = ctrl_slot.borrow().expect("ctrl");

    // 1. Custom `ActionForm::optimistic` receives validated `&P::Args`, updates immediately, and
    //    rolls back + surfaces server field error on failure!
    let gate_err = transport.arm_gate();
    let form_node = surface
        .store()
        .get_by_test_id("opt-form")
        .expect("opt-form");
    surface.run_in_runtime(|| {
        ctrl.set_field("title", "RejectedDraft");
        ctrl.set_field("fail", "true");
    });
    let mut submit_err_batch = EventBatchBuf::new();
    submit_err_batch.push_form_submit(SurfaceId::ROOT, form_node, TimestampUs(1), "");
    assert!(surface.dispatch_events(submit_err_batch.as_validated()));
    frame += 1;
    let _ = surface.reconcile(nativeview_abi::FrameId(frame));
    assert_eq!(seen_args.borrow().as_slice(), &["RejectedDraft"]);
    assert!(live_texts(surface.store())
        .join("|")
        .contains("q=FormOpt:RejectedDraft|e=InitialForm|err="));

    gate_err.open();
    pump_settled(&mut surface, &mut frame);
    assert!(live_texts(surface.store())
        .join("|")
        .contains("q=InitialForm|e=InitialForm|err=Server rejected title"));

    // 2. `ActionForm::with_default_optimism()` updates BOTH query + entity synchronously via
    //    `OptimisticAction`, then commits `on_settled`!
    let gate_ok = transport.arm_gate();
    let default_form_node = surface
        .store()
        .get_by_test_id("default-opt-form")
        .expect("default-opt-form");
    surface.run_in_runtime(|| {
        ctrl.set_field("title", "DefaultOptTitle");
        ctrl.set_field("fail", "false");
    });
    let mut submit_ok_batch = EventBatchBuf::new();
    submit_ok_batch.push_form_submit(SurfaceId::ROOT, default_form_node, TimestampUs(2), "");
    assert!(surface.dispatch_events(submit_ok_batch.as_validated()));
    frame += 1;
    let _ = surface.reconcile(nativeview_abi::FrameId(frame));
    assert!(live_texts(surface.store())
        .join("|")
        .contains("q=DefaultOptTitle|e=DefaultOptTitle|err="));

    gate_ok.open();
    pump_settled(&mut surface, &mut frame);
    assert!(live_texts(surface.store())
        .join("|")
        .contains("q=DefaultOptTitle|e=DefaultOptTitle (confirmed)|err="));

    // 3. `UseActionForm::submit_optimistic_with_args` + Enter submission path!
    let gate_args = transport.arm_gate();
    let ok_flag = Rc::new(RefCell::new(false));
    let ok_cb_flag = Rc::clone(&ok_flag);
    let ok_cb = surface.run_in_runtime(|| {
        Callback::new(move |_out: TaskItem| {
            *ok_cb_flag.borrow_mut() = true;
        })
    });
    surface.run_in_runtime(|| {
        ctrl.set_field("title", "WithArgsTitle");
        ctrl.submit_optimistic_with_args(
            false,
            |args, tx| {
                let preview = format!("Preview:{}", args.title);
                let _ = tx.update_query::<GetTask>(&args.id, move |p| TaskItem {
                    id: p.id,
                    title: preview.clone(),
                    done: p.done,
                });
            },
            Some(ok_cb),
            None,
        );
    });
    frame += 1;
    let _ = surface.reconcile(nativeview_abi::FrameId(frame));
    assert!(live_texts(surface.store())
        .join("|")
        .contains("q=Preview:WithArgsTitle"));
    gate_args.open();
    pump_settled(&mut surface, &mut frame);
    assert!(*ok_flag.borrow());
    assert!(live_texts(surface.store())
        .join("|")
        .contains("q=WithArgsTitle"));

    // 4. Enter key inside field bound to `.optimistic(...)` form ALSO runs optimistic closure!
    let gate_enter = transport.arm_gate();
    let field_node = surface
        .store()
        .get_by_test_id("title-field")
        .expect("title-field");
    surface.run_in_runtime(|| {
        ctrl.set_field("title", "EnterSubmit");
    });
    let mut enter_batch = EventBatchBuf::new();
    enter_batch.push_key_down(KeyEventInput::new(
        SurfaceId::ROOT,
        field_node,
        TimestampUs(3),
        "Enter",
    ));
    assert!(surface.dispatch_events(enter_batch.as_validated()));
    frame += 1;
    let _ = surface.reconcile(nativeview_abi::FrameId(frame));
    assert!(live_texts(surface.store())
        .join("|")
        .contains("q=FormOpt:EnterSubmit"));
    gate_enter.open();
    pump_settled(&mut surface, &mut frame);
    assert!(live_texts(surface.store())
        .join("|")
        .contains("q=EnterSubmit"));
}
