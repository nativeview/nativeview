use super::*;

#[test]
fn multi_file_save_surfaces_saved_filenames_in_status_note() {
    let answer = SourceAnswer {
        saved: vec!["src/card.rs".into(), "src/recipe.rs".into()],
        can_undo: true,
        ..SourceAnswer::default()
    };
    let transport = Rc::new(RefCell::new(FnTransport(
        move |req: &DevToolsRequest| match req {
            DevToolsRequest::GetTree { .. } => DevToolsResponse::Tree(Source::tree(3)),
            DevToolsRequest::GetNodeDetail { node_id, .. } => {
                DevToolsResponse::NodeDetail(Source::default().detail(*node_id))
            }
            DevToolsRequest::Source(SourceRequest::Undo) => {
                DevToolsResponse::Source(answer.clone())
            }
            _ => DevToolsResponse::Source(SourceAnswer::default()),
        },
    )));
    let surface = SurfaceId::from_raw_or_null(PANEL);
    let (mut app, state) = build_devtools_app(
        surface,
        transport,
        DevToolsDockMode::Right,
        DevToolsCallbacks::default(),
    );
    let _ = app.surface_mut().reconcile_frame(FrameId(1));
    app.surface().run_in_runtime(|| state.undo_source());
    let _ = app.surface_mut().reconcile_frame(FrameId(2));
    let store = app.surface().store();
    let note = store
        .find_by_test_id("nv-dt-note")
        .expect("multi-file save note rendered");
    let mut text = String::new();
    let mut stack = vec![note];
    while let Some(id) = stack.pop() {
        let t = store
            .row::<nativeview_tables::tables::TextContent>(id)
            .text();
        if !t.is_empty() {
            text.push_str(t);
        }
        stack.extend(store.children(id).iter().rev().copied());
    }
    assert_eq!(text, "Saved 2 files (card.rs, recipe.rs)");
}

#[test]
fn new_variant_flow_and_three_group_source_display_with_shared_readout() {
    let variant_added: Rc<RefCell<Option<String>>> = Rc::new(RefCell::new(None));
    let added_cb = Rc::clone(&variant_added);
    let transport = Rc::new(RefCell::new(FnTransport(
        move |req: &DevToolsRequest| match req {
            DevToolsRequest::GetTree { .. } => DevToolsResponse::Tree(Source::tree(3)),
            DevToolsRequest::GetNodeDetail { node_id, .. } => {
                let active = added_cb.borrow().clone();
                let field = |name: &str, p: SourcePlace| WireFieldSnapshot {
                    name: name.into(),
                    kind: 0,
                    optional: false,
                    effects: 0,
                    is_default: false,
                    is_explicit: true,
                    value: WireValue::F32(1.0),
                    is_flags: false,
                    variants: Vec::new(),
                    places: vec![p],
                };
                let class_place = match active.as_deref() {
                    Some(v) => valued_variant(14, "\"p-4\"".into(), "class", "p-4", Some(v)),
                    None => valued(4, "\"p-4\"".into(), "class", "p-4"),
                };
                let fields = vec![
                    field("padding_top", class_place),
                    field("gap", valued(5, "gap(2.0)".into(), "gap", "2.0")),
                ];
                DevToolsResponse::NodeDetail(NodeDetailInfo {
                    node_id: nativeview_abi::NodeId::from_raw_or_null(*node_id),
                    parent_id: nativeview_abi::NodeId::NULL,
                    children: Vec::new(),
                    primary_table: "nv.visual".into(),
                    test_id: None,
                    components: vec![ComponentUse {
                        name: "Card".into(),
                        defined: Some(place(2, "Card(title: String)".into())),
                        used: Some(place(20, "Card::new(\"Plans\")".into())),
                        inputs: vec![(
                            "title".into(),
                            valued(20, "Card::new(\"Plans\")".into(), "title", "Plans"),
                        )],
                    }],
                    place: Some(place(4, "Node(".into())),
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
                        fields,
                    }],
                })
            }
            DevToolsRequest::Source(SourceRequest::Edit(edit)) => match &edit.change {
                SourceChange::AddVariant { name } if name == "bad" => DevToolsResponse::Error {
                    code: 400,
                    message: "variant name must be a PascalCase Rust identifier".into(),
                },
                SourceChange::AddVariant { name } => {
                    *added_cb.borrow_mut() = Some(name.clone());
                    DevToolsResponse::Source(SourceAnswer {
                        saved: vec!["src/card.rs".into()],
                        can_undo: true,
                        shared: vec![place(6, "TypedStyle::new().gap(2.0)".into())],
                        ..SourceAnswer::default()
                    })
                }
                _ => DevToolsResponse::Source(SourceAnswer::default()),
            },
            _ => DevToolsResponse::Source(SourceAnswer::default()),
        },
    )));

    let surface = SurfaceId::from_raw_or_null(PANEL);
    let (app, state) = build_devtools_app(
        surface,
        transport,
        DevToolsDockMode::Right,
        DevToolsCallbacks::default(),
    );
    let mut panel = Panel {
        app,
        state,
        source: Rc::new(RefCell::new(Source::default())),
        time: 0,
    };
    panel.draw();

    // 1. "New variant" button opens form; Escape cancels it.
    assert!(panel.has("nv-dt-source-new-variant"));
    assert!(!panel.has("nv-dt-variant-form"));
    panel.press("nv-dt-source-new-variant");
    assert!(panel.has("nv-dt-variant-form"));
    panel.escape("nv-dt-variant-name");
    assert!(!panel.has("nv-dt-variant-form"));

    // 2. Invalid variant name surfaces inline error without closing the form.
    panel.press("nv-dt-source-new-variant");
    panel.type_text("nv-dt-variant-name", "bad");
    panel.enter("nv-dt-variant-name", "bad");
    assert!(panel.has("nv-dt-variant-form"));
    assert!(panel.text("nv-dt-variant-error").contains("PascalCase"));

    // 3. Valid variant name creates variant, closes form, displays all 3 groups + shared readout!
    panel.type_text("nv-dt-variant-name", "Compact");
    panel.enter("nv-dt-variant-name", "Compact");
    assert!(!panel.has("nv-dt-variant-form"));
    assert_eq!(variant_added.borrow().as_deref(), Some("Compact"));
    assert_eq!(panel.text("nv-dt-source-this-use"), "This Card");
    assert_eq!(panel.text("nv-dt-source-variant"), "Card \u{00b7} Compact");
    assert_eq!(
        panel.text("nv-dt-source-all-uses"),
        "Every Card: 3 on screen"
    );
    assert!(panel.has("nv-dt-source-shared"));
    assert!(
        panel
            .text("nv-dt-source-shared")
            .contains("Shared by all variants")
    );
    assert!(
        panel
            .text("nv-dt-source-shared")
            .contains("TypedStyle::new().gap(2.0)")
    );
}
