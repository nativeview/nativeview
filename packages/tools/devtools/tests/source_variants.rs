//! Regression tests for M9 (DevTools New variant pending/in-flight lock) and M10 (clearing
//! stale "Shared by all variants" when an answer has an empty `shared` list, e.g. after Undo).
#![cfg(test)]

use std::cell::RefCell;
use std::rc::Rc;

use nativeview_abi::{EventBatchBuf, FrameId, SurfaceId, TimestampUs};
use nativeview_app::ReactiveRuntimeApp;
use nativeview_devtools::{
    build_devtools_app, DevToolsCallbacks, DevToolsDockMode, DevToolsState, FnTransport,
    SourceReply,
};
use nativeview_engine::devtools::{
    ComponentUse, DevToolsRequest, DevToolsResponse, NodeDetailInfo, SourceAnswer, SourceChange,
    SourcePlace, SourceRequest, SourceValue, TreeNodeInfo, TreeSnapshot, WireFieldSnapshot,
    WireTableSnapshot, WireValue,
};
use nativeview_tables::TestIdExt;
use nativeview_test_support::text::{test_id_text, TextScope};
use nativeview_text_input::TextInputEventBufExt;

const PANEL: u32 = 101;

fn place(file: &str, line: u32, col: u32, code: &str) -> SourcePlace {
    SourcePlace {
        file: file.into(),
        line,
        col,
        code: Some(code.into()),
        ..SourcePlace::default()
    }
}

fn card_detail() -> NodeDetailInfo {
    let variant_place = SourcePlace {
        value: Some(SourceValue {
            name: "class".into(),
            text: "p-4".into(),
            variant: Some("Compact".into()),
        }),
        ..place("app/src/card.rs", 4, 15, "\"p-4\"")
    };
    NodeDetailInfo {
        node_id: 7,
        parent_id: 0,
        children: Vec::new(),
        primary_table: "nv.visual".into(),
        test_id: Some("card".into()),
        components: vec![ComponentUse {
            name: "Card".into(),
            defined: Some(place("app/src/card.rs", 3, 8, "Card()")),
            used: Some(place("app/src/page.rs", 10, 9, "Card()")),
            inputs: Vec::new(),
        }],
        place: Some(place("app/src/card.rs", 4, 9, "Node(")),
        rect: None,
        box_edges: None,
        warnings: 0,
        stacking_reasons: 0,
        z_index: None,
        dirty_commits: 0,
        paint_reemits: 0,
        layout_commits: 0,
        forced_pseudo: 0,
        overridden_fields: Vec::new(),
        tables: vec![WireTableSnapshot {
            key: 1,
            name: "nv.layout".into(),
            inherited: false,
            events: Vec::new(),
            fields: vec![WireFieldSnapshot {
                name: "padding_top".into(),
                kind: 0,
                optional: false,
                effects: 0,
                is_default: false,
                is_explicit: true,
                value: WireValue::F32(16.0),
                is_flags: false,
                variants: Vec::new(),
                places: vec![variant_place],
            }],
        }],
    }
}

fn card_tree() -> TreeSnapshot {
    TreeSnapshot {
        viewport_w: 400.0,
        viewport_h: 300.0,
        scale_factor: 1.0,
        total_live_nodes: 1,
        overlay_flags: 0,
        selected_node: Some(7),
        hovered_node: None,
        nodes: vec![TreeNodeInfo {
            node_id: 7,
            parent_id: 0,
            depth: 0,
            child_count: 0,
            primary_table: "nv.visual".into(),
            component: Some("Card".into()),
            test_id: Some("card".into()),
            text_preview: None,
            place: None,
            rect: None,
            warnings: 0,
            dirty_commits: 0,
            has_overrides: false,
        }],
    }
}

#[test]
fn m9_and_m10_variant_form_locks_while_in_flight_and_clears_stale_shared_on_undo() {
    let pending_reply: Rc<RefCell<Option<SourceReply>>> = Rc::new(RefCell::new(None));
    let add_variant_count = Rc::new(RefCell::new(0usize));
    let has_shared = Rc::new(RefCell::new(true));

    let pending_cb = Rc::clone(&pending_reply);
    let count_cb = Rc::clone(&add_variant_count);
    let shared_cb = Rc::clone(&has_shared);

    let source_fn = Rc::new(move |req: SourceRequest, reply: SourceReply| match req {
        SourceRequest::Read(asked) => {
            let mut ans = SourceAnswer {
                can_undo: *shared_cb.borrow(),
                can_redo: false,
                ..SourceAnswer::default()
            };
            ans.places = asked.into_iter().map(|q| q.place).collect();
            if *shared_cb.borrow() {
                ans.shared.push(place("app/src/card.rs", 5, 9, "TypedStyle::new().gap(4.0)"));
            }
            reply(DevToolsResponse::Source(ans));
        }
        SourceRequest::Edit(edit) if matches!(edit.change, SourceChange::AddVariant { .. }) => {
            *count_cb.borrow_mut() += 1;
            // Hold reply to simulate an in-flight Tier-2 build!
            *pending_cb.borrow_mut() = Some(reply);
        }
        SourceRequest::Undo => {
            *shared_cb.borrow_mut() = false;
            reply(DevToolsResponse::Source(SourceAnswer {
                saved: vec!["app/src/card.rs".into()],
                can_undo: false,
                can_redo: true,
                shared: Vec::new(),
                ..SourceAnswer::default()
            }));
        }
        _ => reply(DevToolsResponse::Source(SourceAnswer::default())),
    });

    let transport = Rc::new(RefCell::new(FnTransport(|req: &DevToolsRequest| match req {
        DevToolsRequest::GetTree { .. } => DevToolsResponse::Tree(card_tree()),
        DevToolsRequest::GetNodeDetail { .. } => DevToolsResponse::NodeDetail(card_detail()),
        _ => DevToolsResponse::Ack { ok: true, message: String::new() },
    })));
    let callbacks = DevToolsCallbacks { source: Some(source_fn), ..DevToolsCallbacks::default() };
    let surface = SurfaceId::from_raw_or_null(PANEL);
    let (mut app, _state): (ReactiveRuntimeApp, DevToolsState) =
        build_devtools_app(surface, transport, DevToolsDockMode::Right, callbacks);
    let mut time = 1u64;
    let draw = |app: &mut ReactiveRuntimeApp, t: &mut u64| {
        *t += 1;
        let _ = app.surface_mut().reconcile_frame(FrameId(*t));
    };
    draw(&mut app, &mut time);

    let send = |app: &mut ReactiveRuntimeApp,
                t: &mut u64,
                id: &str,
                push: &dyn Fn(&mut EventBatchBuf, SurfaceId, nativeview_abi::NodeId, TimestampUs)| {
        let node = app
            .surface()
            .store()
            .find_by_test_id(id)
            .unwrap_or_else(|| panic!("missing `{id}`"));
        let mut batch = EventBatchBuf::new();
        push(&mut batch, surface, node, TimestampUs(*t));
        app.surface_mut().dispatch_events(batch.as_validated());
        draw(app, t);
    };

    // Initially shared section is visible.
    assert!(app.surface().store().find_by_test_id("nv-dt-source-shared").is_some());

    // Open New variant form and submit "Dense".
    send(&mut app, &mut time, "nv-dt-source-new-variant", &|b, s, n, ts| {
        b.push_press(s, n, ts, 1.0, 1.0);
    });
    send(&mut app, &mut time, "nv-dt-variant-name", &|b, s, n, ts| {
        b.push_submit(s, n, ts, "Dense");
    });

    // M9: While in flight, pending indicator is shown, Create/Cancel buttons are hidden, and a
    // second Enter MUST NOT send a duplicate AddVariant request!
    assert_eq!(*add_variant_count.borrow(), 1);
    assert!(app.surface().store().find_by_test_id("nv-dt-variant-pending").is_some());
    assert_eq!(
        test_id_text(app.surface().store(), "nv-dt-variant-pending", TextScope::All),
        "Building variant..."
    );
    assert!(app.surface().store().find_by_test_id("nv-dt-variant-submit").is_none());
    assert!(app.surface().store().find_by_test_id("nv-dt-variant-cancel").is_none());

    send(&mut app, &mut time, "nv-dt-variant-name", &|b, s, n, ts| {
        b.push_submit(s, n, ts, "Dense");
    });
    assert_eq!(
        *add_variant_count.borrow(),
        1,
        "second Enter while building must not duplicate request"
    );

    // Complete the in-flight request cleanly inside the reactive runtime.
    let reply = pending_reply.borrow_mut().take().expect("pending reply");
    app.surface().run_in_runtime(|| {
        reply(DevToolsResponse::Source(SourceAnswer {
            saved: vec!["app/src/card.rs".into()],
            can_undo: true,
            shared: vec![place("app/src/card.rs", 5, 9, "TypedStyle::new().gap(4.0)")],
            ..SourceAnswer::default()
        }));
    });
    draw(&mut app, &mut time);
    assert!(app.surface().store().find_by_test_id("nv-dt-variant-form").is_none());
    assert!(app.surface().store().find_by_test_id("nv-dt-source-shared").is_some());

    // M10: Undo returns empty `shared` -> stale "Shared by all variants" section MUST clear!
    send(&mut app, &mut time, "nv-dt-source-undo", &|b, s, n, ts| {
        b.push_press(s, n, ts, 1.0, 1.0);
    });
    assert!(
        app.surface().store().find_by_test_id("nv-dt-source-shared").is_none(),
        "stale shared section must clear when Undo returns empty shared list"
    );
}
