mod focus_within;
mod menu_inputs;
mod pointer_owner;

use std::cell::RefCell;
use std::rc::Rc;
use std::task::{Context, Poll, Waker};

use nativeview_abi::{
    DragDropEvent, DragEventInput, DragEventMeta, DragPayload, EventBatchBuf, EventFlags, FrameId,
    InteractionEvent, KeyOutcome, SurfaceId, TimestampUs, NV_TABLE_INTERACTION,
};
use nativeview_reactive::{on_cleanup, try_use_context, Signal, SuspendGuard, SuspenseContext};
use nativeview_store::NodeId;
use nativeview_tables::tables::TextContent;
use nativeview_view::prelude::*;


#[test]
fn event_bubbling_stop_propagation_reentrant_and_drag_payload() {
    let log = Rc::new(RefCell::new(Vec::<String>::new()));
    let leaf_ref_h = Rc::new(RefCell::new(None::<NodeRef>));
    let mid_ref_h = Rc::new(RefCell::new(None::<NodeRef>));

    let l1 = Rc::clone(&log);
    let l2 = Rc::clone(&log);
    let l3 = Rc::clone(&log);
    let l4 = Rc::clone(&log);
    let l_drag = Rc::clone(&log);
    let lr = Rc::clone(&leaf_ref_h);
    let mr = Rc::clone(&mid_ref_h);

    let mut surface = ReactiveSurface::new(SurfaceId::ROOT, move || {
        let leaf_ref = use_node_ref();
        let mid_ref = use_node_ref();
        *lr.borrow_mut() = Some(leaf_ref);
        *mr.borrow_mut() = Some(mid_ref);

        Node::new()
            .on_pointer(InteractionEvent::PointerDown, move |_| {
                l1.borrow_mut().push("root".into());
            })
            .child(
                Node::new()
                    .node_ref(mid_ref)
                    .on_pointer(InteractionEvent::PointerDown, move |cx| {
                        l2.borrow_mut().push("mid".into());
                        if cx.event().x() > 50.0 {
                            cx.stop_propagation();
                        }
                    })
                    .on_pointer(InteractionEvent::PointerUp, move |_| {
                        l4.borrow_mut().push("mid-reentrant-up".into());
                    })
                    .child(
                        Node::new()
                            .node_ref(leaf_ref)
                            .on_pointer(InteractionEvent::PointerDown, move |cx| {
                                l3.borrow_mut().push("leaf".into());
                                if cx.event().y() > 50.0 {
                                    // Emit a re-entrant PointerUp onto `mid`!
                                    let target = cx.target();
                                    cx.reentrant_buf().push_table_event(nativeview_abi::TableEventInput { table: NV_TABLE_INTERACTION, surface: SurfaceId::ROOT, node: target, timestamp: TimestampUs(99), flags: EventFlags::EMPTY, payload: [0; 6] }, InteractionEvent::PointerUp.event_id(), &[]);
                                }
                            })
                            .on_drag(DragDropEvent::Drop, move |cx| {
                                let view = cx.decode_drag_payload().expect("decode drag");
                                l_drag
                                    .borrow_mut()
                                    .push(format!("drop:{}:{}", view.mime(), view.text().unwrap_or("")));
                            }),
                    ),
            )
    });

    surface.reconcile(FrameId(1));
    let leaf = surface
        .run_in_runtime(|| leaf_ref_h.borrow().expect("lr").get())
        .expect("leaf mounted");

    // 1. Full bubble leaf -> mid -> root.
    let mut batch = EventBatchBuf::new();
    batch.push_table_event(nativeview_abi::TableEventInput { table: NV_TABLE_INTERACTION, surface: SurfaceId::ROOT, node: leaf, timestamp: TimestampUs(1), flags: EventFlags::EMPTY, payload: [10.0f32.to_bits(), 10.0f32.to_bits(), 0, 0, 0, 0] }, InteractionEvent::PointerDown.event_id(), &[]);
    assert!(surface.dispatch_events(batch.as_validated()));
    assert_eq!(*log.borrow(), vec!["leaf", "mid", "root"]);

    // 2. Stop propagation at mid + re-entrant PointerUp drained cleanly right after!
    log.borrow_mut().clear();
    batch.clear();
    batch.push_table_event(nativeview_abi::TableEventInput { table: NV_TABLE_INTERACTION, surface: SurfaceId::ROOT, node: leaf, timestamp: TimestampUs(2), flags: EventFlags::EMPTY, payload: [100.0f32.to_bits(), 100.0f32.to_bits(), 0, 0, 0, 0] }, InteractionEvent::PointerDown.event_id(), &[]);
    assert!(surface.dispatch_events(batch.as_validated()));
    assert_eq!(*log.borrow(), vec!["leaf", "mid", "mid-reentrant-up"]);

    // 3. DragPayloadView zero-alloc decode on Drop.
    log.borrow_mut().clear();
    batch.clear();
    let payload = DragPayload {
        mime: "text/plain".into(),
        text: Some("hello-drop".into()),
        ..DragPayload::default()
    };
    let encoded = payload.encode_to_vec_bounded().expect("encode");
    batch.push_drop(
        DragEventInput {
            surface: SurfaceId::ROOT,
            node: leaf,
            timestamp: TimestampUs(3),
            x: 5.0,
            y: 5.0,
            meta: DragEventMeta::default(),
            flags: EventFlags::EMPTY,
        },
        &encoded,
    );
    assert!(surface.dispatch_events(batch.as_validated()));
    assert_eq!(*log.borrow(), vec!["drop:text/plain:hello-drop"]);
}

/// `prevent_default()` and `stop_propagation()` reach the host as distinct key outcomes: only
/// `prevent_default()` suppresses the platform default (browser focus move / native text edit,
/// engine `Tab` traversal); `stop_propagation()` alone consumes the key and keeps the default.
#[test]
fn key_down_outcome_keeps_prevent_default_distinct_from_stop_propagation() {
    let mut surface = ReactiveSurface::new(SurfaceId::ROOT, move || {
        Node::new().global_key_target(true).on_key(InteractionEvent::KeyDown, move |cx| {
            let key = cx.event().key();
            if matches!(key, "p" | "ps") {
                cx.prevent_default();
            }
            if matches!(key, "s" | "ps") {
                cx.stop_propagation();
            }
        })
    });
    surface.reconcile(FrameId(1));

    let mut batch = EventBatchBuf::new();
    for (ts, key, expected) in [
        (1, "p", KeyOutcome::DefaultPrevented),
        (2, "ps", KeyOutcome::DefaultPrevented),
        (3, "s", KeyOutcome::Consumed),
        (4, "n", KeyOutcome::Unconsumed),
        (5, "Escape", KeyOutcome::Unconsumed),
    ] {
        batch.clear();
        batch.push_key_down(nativeview_abi::KeyEventInput { surface: SurfaceId::ROOT, node: NodeId::NULL, timestamp: TimestampUs(ts), key, code: "", flags: EventFlags::IN_TEXT_INPUT, key_code: 0 });
        assert!(surface.dispatch_events(batch.as_validated()), "{key}");
        assert_eq!(surface.take_key_outcome(), expected, "{key}");
        // Only an unconsumed close key is a close request.
        assert_eq!(surface.take_close_request(), key == "Escape", "{key}");
    }
    // The last key down of a batch decides its outcome.
    batch.clear();
    for (ts, key) in [(6, "p"), (7, "n")] {
        batch.push_key_down(nativeview_abi::KeyEventInput { surface: SurfaceId::ROOT, node: NodeId::NULL, timestamp: TimestampUs(ts), key, code: "", flags: EventFlags::EMPTY, key_code: 0 });
    }
    assert!(surface.dispatch_events(batch.as_validated()));
    assert_eq!(surface.take_key_outcome(), KeyOutcome::Unconsumed);
}

/// A `KeyDown` a `ViewInputInterceptor` consumes never reaches the app's listeners, and its
/// outcome is the interceptor's: `ConsumedPreventDefault` reports `DefaultPrevented`, `Consumed`
/// reports `Consumed` (never a stale outcome from an earlier key).
#[test]
fn key_down_consumed_by_view_interceptor_reports_its_outcome() {
    use nativeview_engine::ext::input::{Disposition, InputInterceptor, InputPriority, KEY_DOWN};
    use nativeview_view::events::ViewInputCtx;

    struct ByKey;
    impl<'a> InputInterceptor<ViewInputCtx<'a>> for ByKey {
        fn intercept(&mut self, ev: &nativeview_abi::ValidatedEvent<'_>, _cx: &mut ViewInputCtx<'a>) -> Disposition {
            match ev.key() {
                "p" => Disposition::ConsumedPreventDefault,
                "c" => Disposition::Consumed,
                _ => Disposition::PassThrough,
            }
        }
    }

    let hits = Rc::new(RefCell::new(Vec::<String>::new()));
    let h = Rc::clone(&hits);
    let mut surface = ReactiveSurface::new(SurfaceId::ROOT, move || {
        let h = Rc::clone(&h);
        Node::new().global_key_target(true).on_key(InteractionEvent::KeyDown, move |cx| {
            h.borrow_mut().push(cx.event().key().to_owned());
            cx.prevent_default();
        })
    });
    surface.reconcile(FrameId(1));
    surface.add_input_interceptor_with_priority(KEY_DOWN, InputPriority::NORMAL, Box::new(ByKey));

    let mut batch = EventBatchBuf::new();
    // `x` reaches the app (DefaultPrevented), then each intercepted key reports its own outcome.
    for (ts, key, expected) in [
        (1, "x", KeyOutcome::DefaultPrevented),
        (2, "c", KeyOutcome::Consumed),
        (3, "p", KeyOutcome::DefaultPrevented),
        (4, "c", KeyOutcome::Consumed),
    ] {
        batch.clear();
        batch.push_key_down(nativeview_abi::KeyEventInput { surface: SurfaceId::ROOT, node: NodeId::NULL, timestamp: TimestampUs(ts), key, code: "", flags: EventFlags::EMPTY, key_code: 0 });
        assert!(surface.dispatch_events(batch.as_validated()), "{key}");
        assert_eq!(surface.take_key_outcome(), expected, "{key}");
        assert!(!surface.take_close_request(), "{key}");
    }
    // A batch whose last key down an interceptor prevented reports `DefaultPrevented` even after
    // an earlier app-consumed key.
    batch.clear();
    for (ts, key) in [(5, "c"), (6, "p")] {
        batch.push_key_down(nativeview_abi::KeyEventInput { surface: SurfaceId::ROOT, node: NodeId::NULL, timestamp: TimestampUs(ts), key, code: "", flags: EventFlags::EMPTY, key_code: 0 });
    }
    assert!(surface.dispatch_events(batch.as_validated()));
    assert_eq!(surface.take_key_outcome(), KeyOutcome::DefaultPrevented);
    assert_eq!(*hits.borrow(), vec!["x"]);
}

#[test]
fn global_key_targets_skip_disconnected_nodes_and_track_close_request() {
    let hits = Rc::new(RefCell::new(0u32));
    let ctx_h = Rc::new(RefCell::new(None::<SuspenseContext>));
    let guard_h = Rc::new(RefCell::new(None::<SuspendGuard>));

    let h1 = Rc::clone(&hits);
    let ch = Rc::clone(&ctx_h);

    let mut surface = ReactiveSurface::new(SurfaceId::ROOT, move || {
        Node::new().child(SuspenseBoundary::new(
            Node::new()
                .global_key_target(true)
                .with(table_fn(move |_tx, _n| {
                    *ch.borrow_mut() = try_use_context::<SuspenseContext>();
                }))
                .on_key(InteractionEvent::KeyDown, move |cx| {
                    *h1.borrow_mut() += 1;
                    if cx.event().key() == "k" {
                        cx.prevent_default();
                    }
                }),
            || Text("suspended"),
        ))
    });

    surface.reconcile(FrameId(1));

    // Send unhandled Escape key down targeting NULL -> reaches connected global_key_target,
    // which does NOT prevent_default -> `close_request == true` and `KeyOutcome::Unconsumed`!
    let mut batch = EventBatchBuf::new();
    batch.push_key_down(nativeview_abi::KeyEventInput { surface: SurfaceId::ROOT, node: NodeId::NULL, timestamp: TimestampUs(1), key: "Escape", code: "Escape", flags: EventFlags::EMPTY, key_code: 0 });
    assert!(surface.dispatch_events(batch.as_validated()));
    assert_eq!(*hits.borrow(), 1);
    assert!(surface.take_close_request());
    assert_eq!(surface.take_key_outcome(), KeyOutcome::Unconsumed);

    // Send "k" key down -> handler calls `prevent_default()` -> consumed, default prevented.
    batch.clear();
    batch.push_key_down(nativeview_abi::KeyEventInput { surface: SurfaceId::ROOT, node: NodeId::NULL, timestamp: TimestampUs(2), key: "k", code: "KeyK", flags: EventFlags::EMPTY, key_code: 0 });
    assert!(surface.dispatch_events(batch.as_validated()));
    assert_eq!(*hits.borrow(), 2);
    assert!(!surface.take_close_request());
    assert_eq!(surface.take_key_outcome(), KeyOutcome::DefaultPrevented);
    assert_eq!(surface.take_key_outcome(), KeyOutcome::Consumed, "taking resets it");

    // Suspend the branch -> global_key_target is now DISCONNECTED -> must be SKIPPED!
    surface.run_in_runtime(|| {
        let g = ctx_h.borrow().as_ref().expect("ctx").suspend();
        *guard_h.borrow_mut() = Some(g);
    });
    surface.reconcile(FrameId(2));

    batch.clear();
    batch.push_key_down(nativeview_abi::KeyEventInput { surface: SurfaceId::ROOT, node: NodeId::NULL, timestamp: TimestampUs(3), key: "Escape", code: "Escape", flags: EventFlags::EMPTY, key_code: 0 });
    assert!(!surface.dispatch_events(batch.as_validated()));
    assert_eq!(*hits.borrow(), 2); // skipped because disconnected!
    assert!(surface.take_close_request());
    assert_eq!(surface.take_key_outcome(), KeyOutcome::Unconsumed);
}

/// Regression: an ancestor `KeyDown` listener that inspects a key without calling
/// `prevent_default()` or `stop_propagation()` (e.g. an app-root shortcut listener)
/// must not block disconnected-subtree `global_key_target` listeners such as a
/// router `SystemBackBridge` handling `"GoBack"`. Conversely, `prevent_default()` or
/// `stop_propagation()` stops fallback, and a `global_key_target` already in the
/// bubble chain is never invoked twice.
#[test]
fn global_key_targets_receive_unhandled_keys_after_ancestor_listener() {
    let log = Rc::new(RefCell::new(Vec::<&'static str>::new()));
    let leaf_ref_h = Rc::new(RefCell::new(None::<NodeRef>));

    let l_root = Rc::clone(&log);
    let l_bridge = Rc::clone(&log);
    let lr = Rc::clone(&leaf_ref_h);

    let mut surface = ReactiveSurface::new(SurfaceId::ROOT, move || {
        let leaf_ref = use_node_ref();
        *lr.borrow_mut() = Some(leaf_ref);

        Node::new()
            .global_key_target(true)
            .on_key(InteractionEvent::KeyDown, move |cx| {
                l_root.borrow_mut().push("root");
                if cx.event().key() == "s" {
                    cx.stop_propagation();
                } else if cx.event().key() == "p" {
                    cx.prevent_default();
                }
            })
            .child(Node::new().node_ref(leaf_ref))
            .child(
                Node::new()
                    .global_key_target(true)
                    .on_key(InteractionEvent::KeyDown, move |cx| {
                        l_bridge.borrow_mut().push("bridge");
                        if cx.event().key() == "GoBack" {
                            cx.prevent_default();
                        }
                    }),
            )
    });

    surface.reconcile(FrameId(1));
    let leaf = surface
        .run_in_runtime(|| leaf_ref_h.borrow().expect("lr").get())
        .expect("leaf mounted");

    let mut batch = EventBatchBuf::new();

    // 1. GoBack targeting a focused leaf bubbles through root (which ignores it),
    //    then falls through to the sibling `global_key_target` bridge without
    //    re-invoking root, and the bridge consumes it with `DefaultPrevented`.
    batch.push_key_down(nativeview_abi::KeyEventInput {
        surface: SurfaceId::ROOT,
        node: leaf,
        timestamp: TimestampUs(1),
        key: "GoBack",
        code: "GoBack",
        flags: EventFlags::EMPTY,
        key_code: 0,
    });
    assert!(surface.dispatch_events(batch.as_validated()));
    assert_eq!(*log.borrow(), vec!["root", "bridge"]);
    assert_eq!(surface.take_key_outcome(), KeyOutcome::DefaultPrevented);
    assert!(!surface.take_close_request());

    // 2. If root calls `stop_propagation()`, sibling `global_key_target` is skipped.
    log.borrow_mut().clear();
    batch.clear();
    batch.push_key_down(nativeview_abi::KeyEventInput {
        surface: SurfaceId::ROOT,
        node: leaf,
        timestamp: TimestampUs(2),
        key: "s",
        code: "KeyS",
        flags: EventFlags::EMPTY,
        key_code: 0,
    });
    assert!(surface.dispatch_events(batch.as_validated()));
    assert_eq!(*log.borrow(), vec!["root"]);
    assert_eq!(surface.take_key_outcome(), KeyOutcome::Consumed);

    // 3. If root calls `prevent_default()`, sibling `global_key_target` is skipped.
    log.borrow_mut().clear();
    batch.clear();
    batch.push_key_down(nativeview_abi::KeyEventInput {
        surface: SurfaceId::ROOT,
        node: leaf,
        timestamp: TimestampUs(3),
        key: "p",
        code: "KeyP",
        flags: EventFlags::EMPTY,
        key_code: 0,
    });
    assert!(surface.dispatch_events(batch.as_validated()));
    assert_eq!(*log.borrow(), vec!["root"]);
    assert_eq!(surface.take_key_outcome(), KeyOutcome::DefaultPrevented);
}

#[test]
fn non_modal_global_key_listeners_fire_oldest_first_behind_open_modals() {
    let log: Rc<RefCell<Vec<&'static str>>> = Rc::new(RefCell::new(Vec::new()));
    let l1 = Rc::clone(&log);
    let l2 = Rc::clone(&log);
    let mut surface = ReactiveSurface::new(SurfaceId::ROOT, move || {
        Node::new()
            .child(
                Node::new()
                    .global_key_target(true)
                    .on_key(InteractionEvent::KeyDown, move |_| {
                        l1.borrow_mut().push("first");
                    }),
            )
            .child(
                Node::new()
                    .global_key_target(true)
                    .on_key(InteractionEvent::KeyDown, move |_| {
                        l2.borrow_mut().push("second");
                    }),
            )
    });
    surface.reconcile(FrameId(1));

    let mut batch = EventBatchBuf::new();
    batch.push_key_down(nativeview_abi::KeyEventInput {
        surface: SurfaceId::ROOT,
        node: NodeId::NULL,
        timestamp: TimestampUs(1),
        key: "x",
        code: "KeyX",
        flags: EventFlags::EMPTY,
        key_code: 0,
    });
    assert!(surface.dispatch_events(batch.as_validated()));
    assert_eq!(
        *log.borrow(),
        vec!["first", "second"],
        "non-modal global key listeners must preserve oldest-first (FIFO) dispatch order"
    );
}

#[test]
fn surface_poll_work_wait_for_work_state_snapshot_and_drop_cleanup_safety() {
    let waker = Waker::noop();
    let drop_write_ok = Rc::new(RefCell::new(false));
    let dwo = Rc::clone(&drop_write_ok);
    let sig_h = Rc::new(RefCell::new(None::<Signal<u32>>));
    let sh = Rc::clone(&sig_h);

    let snapshot = {
        let mut surface = ReactiveSurface::new(SurfaceId::ROOT, move || {
            let count = Signal::persisted("counter", 1u32);
            *sh.borrow_mut() = Some(count);
            on_cleanup(move || {
                // Calling `try_write` inside Drop cleanup must NOT panic with `NoCurrentRuntime`!
                let _ = count.try_write(|v| *v += 1);
                *dwo.borrow_mut() = true;
            });
            Text(move || format!("count={}", count.get()))
        });

        // Before first reconcile: `poll_work` returns true WITHOUT opening a NodeStore tx!
        assert!(surface.poll_work(waker));
        assert!(surface.store().children(NodeId::ROOT).is_empty());

        surface.reconcile(FrameId(1));
        assert!(!surface.poll_work(waker));

        // `wait_for_work` stays Pending when idle.
        let mut fut = std::pin::pin!(surface.wait_for_work());
        let mut cx = Context::from_waker(waker);
        assert!(matches!(fut.as_mut().poll(&mut cx), Poll::Pending));

        // Mutate signal -> `poll_work` becomes true, `reconcile` updates text.
        surface.run_in_runtime(|| sig_h.borrow().expect("sig").set(42));
        assert!(surface.poll_work(waker));
        let mut nv02 = Vec::new();
        surface.render_nv02(FrameId(2), &mut nv02);
        assert!(!nv02.is_empty());

        let node = surface.store().children(NodeId::ROOT)[0];
        assert_eq!(surface.store().row::<TextContent>(node).text(), "count=42");

        surface.dump_all_state()
    };

    // Surface dropped cleanly with runtime entered across `dispose_scope(ScopeId::ROOT)`!
    assert!(*drop_write_ok.borrow());

    // Hydrate a brand new surface from `snapshot`!
    let mut restored =
        ReactiveSurface::with_state_snapshot(SurfaceId::ROOT, &snapshot, || {
            let count = Signal::persisted("counter", 1u32);
            Text(move || format!("count={}", count.get()))
        })
        .expect("load snapshot");
    restored.reconcile(FrameId(1));
    let node = restored.store().children(NodeId::ROOT)[0];
    assert_eq!(restored.store().row::<TextContent>(node).text(), "count=42");
}

/// W3C `hasPointerCapture` from the app side: implicit touch capture inside its `pointerdown`,
/// inside `gotpointercapture`, sequential set / release semantics within one dispatch (a release
/// of a node that does not hold the capture keeps an earlier set), and nothing after the release.
#[test]
fn has_pointer_capture_follows_implicit_capture_got_events_and_sequential_requests() {
    use nativeview_abi::{NvEvent, ValidatedEvent, NV_POINTER_TYPE_TOUCH};
    use nativeview_engine::tracker::{PointerCaptureRequest, PointerKey, PointerType};

    type CaptureLog = Rc<RefCell<Vec<(InteractionEvent, bool, bool)>>>;
    let seen: CaptureLog = Rc::new(RefCell::new(Vec::new()));
    let refs = Rc::new(RefCell::new(None::<(NodeRef, NodeRef)>));
    let (s, r) = (Rc::clone(&seen), Rc::clone(&refs));
    let mut surface = ReactiveSurface::new(SurfaceId::ROOT, move || {
        let (leaf_ref, other_ref) = (use_node_ref(), use_node_ref());
        *r.borrow_mut() = Some((leaf_ref, other_ref));
        let log = |s: &CaptureLog, kind| {
            let s = Rc::clone(s);
            move |cx: &mut EventCx<'_, ValidatedEvent<'_>>| {
                let (leaf, other) = (leaf_ref.get().expect("leaf"), other_ref.get().expect("other"));
                if kind == InteractionEvent::PointerMove && cx.event().flags().contains(EventFlags::CAPTURE) {
                    assert!(cx.set_pointer_capture(other));
                    assert!(cx.release_pointer_capture(leaf), "a pointer event accepts the call");
                }
                s.borrow_mut().push((kind, cx.has_pointer_capture(leaf), cx.has_pointer_capture(other)));
            }
        };
        let mut leaf = Node::new().node_ref(leaf_ref);
        for kind in [InteractionEvent::PointerDown, InteractionEvent::GotPointerCapture, InteractionEvent::PointerMove, InteractionEvent::PointerUp] {
            leaf = leaf.on_pointer(kind, log(&s, kind));
        }
        Node::new().child(leaf).child(Node::new().node_ref(other_ref))
    });
    surface.reconcile(FrameId(1));
    let (leaf_ref, other_ref) = (*refs.borrow()).expect("refs");
    let (leaf, other) = surface.run_in_runtime(|| (leaf_ref.get().expect("leaf"), other_ref.get().expect("other")));
    let push = |batch: &mut EventBatchBuf, kind, flags| {
        let ev = NvEvent::pointer(nativeview_abi::PointerEventInput {
            pointer_id: 4,
            buttons: 1,
            pointer_type: NV_POINTER_TYPE_TOUCH,
            primary: true,
            flags,
            ..nativeview_abi::PointerEventInput::at(SurfaceId::ROOT, leaf, TimestampUs(1), kind, 1.0, 1.0)
        });
        batch.try_push_pointer(ev, None, &[]).expect("pointer event");
    };
    let captured = EventFlags::CAPTURE.union(EventFlags::NO_BUBBLE);
    let mut batch = EventBatchBuf::new();
    push(&mut batch, InteractionEvent::PointerDown, EventFlags::CAPTURE);
    push(&mut batch, InteractionEvent::GotPointerCapture, EventFlags::EMPTY);
    push(&mut batch, InteractionEvent::PointerMove, captured);
    let _ = surface.dispatch_events(batch.as_validated());
    let mut reqs = Vec::new();
    surface.drain_pointer_capture_requests(&mut |r| reqs.push(r));
    let key = PointerKey::new(PointerType::Touch, 4);
    assert_eq!(reqs, [PointerCaptureRequest { key, node: other, capture: true, after_down: true }], "set(other) survives release(leaf)");

    batch.clear();
    push(&mut batch, InteractionEvent::PointerUp, captured);
    push(&mut batch, InteractionEvent::PointerMove, EventFlags::EMPTY);
    let _ = surface.dispatch_events(batch.as_validated());
    assert_eq!(
        *seen.borrow(),
        vec![
            (InteractionEvent::PointerDown, true, false),
            (InteractionEvent::GotPointerCapture, true, false),
            (InteractionEvent::PointerMove, false, true),
            (InteractionEvent::PointerUp, true, false),
            (InteractionEvent::PointerMove, false, false),
        ],
        "implicit capture holds in pointerdown, a captured sample names its target, a release ends it"
    );
}

#[test]
fn surface_state_is_created_once_per_key_and_type_checked() {
    let mut reg = nativeview_view::EventRegistry::new();
    let made = Rc::new(std::cell::Cell::new(0));
    let m = Rc::clone(&made);
    let a = reg.surface_state(7, move || {
        m.set(m.get() + 1);
        RefCell::new(vec![1u8])
    });
    let a = a.expect("first use creates");
    a.borrow_mut().push(2);
    let b = reg.surface_state(7, || -> RefCell<Vec<u8>> { unreachable!("created once") }).expect("same type");
    assert!(Rc::ptr_eq(&a, &b) && *b.borrow() == [1, 2] && made.get() == 1);
    assert!(reg.surface_state(7, || 0u32).is_none(), "another type under the key");
    assert_eq!(*reg.surface_state(8, || 5u32).expect("another key"), 5);
}
