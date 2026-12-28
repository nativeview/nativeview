//! Binary framing (`NV_DEVTOOLS`) roundtrip tests for [`DevToolsRequest`] and [`DevToolsResponse`].

use crate::LayoutRect;
use crate::devtools::types::{
    BoxEdgesWire, DevToolsRequest, DevToolsResponse, HitTestResult, NodeDetailInfo, TreeNodeInfo,
    TreeSnapshot, WarningEntry, WireFieldSnapshot, WireTableSnapshot, WireValue,
};
use crate::devtools::{
    ComponentAxisMeta, ComponentCatalogEntry, ComponentCatalogProp, ComponentInfo,
    ComponentPageAxisInfo, ComponentPageRequest, ComponentPageStatus, ComponentPageSurroundings,
    ComponentPropInfo, ComponentQuery, ComponentRecipeInfo, ComponentUse, ComponentUseSite,
    DEVTOOLS_WIRE_VERSION, DevToolsDecodeError, SourceAnswer, SourceChange, SourceEdit,
    SourcePlace, SourcePlacement, SourceQuestion, SourceRequest, SourceValue,
};

fn place(line: u32, code: Option<&str>) -> SourcePlace {
    SourcePlace {
        file: "src/app.rs".into(),
        line,
        col: 9,
        code: code.map(str::to_owned),
        now: code.map(|_| (line + 2, 11)),
        value: code.map(|code| SourceValue {
            name: "class".into(),
            text: code.to_owned(),
            variant: (line == 3).then(|| "Compact".into()),
        }),
    }
}

#[test]
fn devtools_protocol_roundtrips_requests_and_responses() {
    let reqs = vec![
        DevToolsRequest::GetTree {
            root: Some(12),
            max_depth: 8,
        },
        DevToolsRequest::GetNodeDetail {
            node_id: 5,
            include_defaults: true,
        },
        DevToolsRequest::HitTest {
            x: 120.5,
            y: 84.25,
            select: true,
        },
        DevToolsRequest::GetWarnings,
        DevToolsRequest::SetOverlay {
            flags: Some(0x1F),
            selected: Some(Some(9)),
            hovered: Some(None),
        },
        DevToolsRequest::SetFieldOverride {
            node_id: 7,
            table: "nv.visual".into(),
            field: "background".into(),
            value: WireValue::Color(0xFF55_00FF),
            raw_text: Some("#ff0055".into()),
        },
        DevToolsRequest::ResetOverrides { node_id: None },
        DevToolsRequest::Source(SourceRequest::Preview(SourceEdit {
            place: place(3, None),
            change: SourceChange::Classes {
                remove: vec!["p-4".into()],
                add: vec!["p-6".into(), "gap-1".into()],
            },
            component: Some(place(1, Some("fn card()"))),
        })),
        DevToolsRequest::Source(SourceRequest::Edit(SourceEdit {
            place: place(3, None),
            change: SourceChange::Argument {
                index: 0,
                value: "8.0".into(),
            },
            component: None,
        })),
        DevToolsRequest::Source(SourceRequest::Read(vec![
            SourceQuestion {
                place: place(3, None),
                input: None,
                component: None,
            },
            SourceQuestion {
                place: place(4, None),
                input: Some("title".into()),
                component: Some(place(1, None)),
            },
        ])),
        DevToolsRequest::Source(SourceRequest::Edit(SourceEdit {
            place: place(3, None),
            change: SourceChange::Type {
                input: Some("title".into()),
                text: "Prices".into(),
            },
            component: None,
        })),
        DevToolsRequest::Source(SourceRequest::Edit(SourceEdit {
            place: place(9, None),
            change: SourceChange::AddVariant {
                name: "Compact".into(),
            },
            component: Some(place(1, None)),
        })),
        DevToolsRequest::Source(SourceRequest::Undo),
        DevToolsRequest::Source(SourceRequest::Open(place(8, None))),
        DevToolsRequest::Source(SourceRequest::Component(ComponentQuery::Name(
            "Card".into(),
        ))),
        DevToolsRequest::Source(SourceRequest::ListComponents),
        DevToolsRequest::Source(SourceRequest::Edit(SourceEdit {
            place: place(5, None),
            change: SourceChange::Insert {
                placement: SourcePlacement::Before,
                tag: "Text".into(),
                props: vec![("class".into(), "\"text-sm\"".into())],
                text: Some("Hello".into()),
            },
            component: None,
        })),
        DevToolsRequest::Source(SourceRequest::Edit(SourceEdit {
            place: place(5, None),
            change: SourceChange::Insert {
                placement: SourcePlacement::InsideAt(2),
                tag: "Node".into(),
                props: vec![],
                text: None,
            },
            component: None,
        })),
        DevToolsRequest::Source(SourceRequest::Edit(SourceEdit {
            place: place(6, None),
            change: SourceChange::Remove,
            component: None,
        })),
        DevToolsRequest::Source(SourceRequest::Edit(SourceEdit {
            place: place(6, None),
            change: SourceChange::Move {
                target: place(10, None),
                placement: SourcePlacement::InsideFirst,
            },
            component: None,
        })),
        DevToolsRequest::Source(SourceRequest::Edit(SourceEdit {
            place: place(7, None),
            change: SourceChange::Wrap {
                tag: "Card".into(),
                props: vec![("class".into(), "\"p-4\"".into())],
            },
            component: None,
        })),
        DevToolsRequest::Source(SourceRequest::Edit(SourceEdit {
            place: place(7, None),
            change: SourceChange::Unwrap { force: true },
            component: None,
        })),
        DevToolsRequest::Source(SourceRequest::Edit(SourceEdit {
            place: place(8, None),
            change: SourceChange::ExtractComponent {
                name: "HeroHeader".into(),
            },
            component: None,
        })),
        DevToolsRequest::SetForcedPseudo {
            node_id: 4,
            pseudo_mask: 0x05,
        },
        DevToolsRequest::SetComponentPage(ComponentPageRequest::Open {
            node_id: Some(7),
            defined: Some(place(1, None)),
            stack_index: Some(1),
            surroundings: ComponentPageSurroundings {
                dark: Some(true),
                high_contrast: Some(false),
                text_scale: Some(1.25),
                preview_width: Some(640.0),
                interactive: false,
            },
            meta: None,
        }),
        DevToolsRequest::SetComponentPage(ComponentPageRequest::Close),
    ];
    for req in &reqs {
        let bytes = req.to_bytes().unwrap();
        assert_eq!(DevToolsRequest::from_bytes(&bytes).unwrap(), *req);
        assert!(DevToolsResponse::from_bytes(&bytes).is_err());
    }

    let resps = vec![
        DevToolsResponse::Tree(TreeSnapshot {
            viewport_w: 1280.0,
            viewport_h: 720.0,
            scale_factor: 2.0,
            total_live_nodes: 3,
            overlay_flags: crate::devtools::OverlayFlags(0x09),
            selected_node: Some(2),
            hovered_node: None,
            nodes: vec![TreeNodeInfo {
                node_id: nativeview_abi::NodeId::from_raw_or_null(2),
                parent_id: nativeview_abi::NodeId::from_raw_or_null(1),
                depth: 1,
                child_count: 0,
                primary_table: "nv.text".into(),
                component: Some("Header".into()),
                test_id: Some("title".into()),
                text_preview: Some("Hello".into()),
                place: Some(place(42, Some("Text(title)"))),
                component_used: Some(place(12, Some("Header()"))),
                rect: Some(LayoutRect {
                    x: 10.0,
                    y: 20.0,
                    width: 100.0,
                    height: 24.0,
                }),
                warnings: 0x02,
                dirty_commits: 4,
                has_overrides: true,
            }],
        }),
        DevToolsResponse::NodeDetail(NodeDetailInfo {
            node_id: nativeview_abi::NodeId::from_raw_or_null(2),
            parent_id: nativeview_abi::NodeId::from_raw_or_null(1),
            children: vec![3, 4],
            primary_table: "container".into(),
            test_id: Some("card".into()),
            components: vec![
                ComponentUse {
                    name: "App".into(),
                    ..ComponentUse::default()
                },
                ComponentUse {
                    name: "Card".into(),
                    defined: Some(place(3, None)),
                    used: Some(place(9, Some("Card(title: \"Hi\")"))),
                    inputs: vec![
                        ("title".into(), place(9, None)),
                        ("on_press".into(), place(10, None)),
                    ],
                },
            ],
            place: Some(place(5, None)),
            rect: Some(LayoutRect {
                x: 0.0,
                y: 0.0,
                width: 320.0,
                height: 180.0,
            }),
            box_edges: Some(BoxEdgesWire {
                margin: [4.0, 8.0, 4.0, 8.0],
                border: [1.0, 1.0, 1.0, 1.0],
                padding: [12.0, 16.0, 12.0, 16.0],
                content_w: 286.0,
                content_h: 154.0,
            }),
            warnings: 0,
            stacking_reasons: 1,
            z_index: Some(nativeview_abi::ZIndex(10)),
            dirty_commits: 2,
            paint_reemits: 1,
            layout_commits: 1,
            forced_pseudo: 1,
            overridden_fields: vec![(0x1234, "background".into())],
            tables: vec![WireTableSnapshot {
                key: 0x1234,
                name: "nv.visual".into(),
                inherited: false,
                events: vec!["Click".into()],
                fields: vec![WireFieldSnapshot {
                    name: "opacity".into(),
                    kind: 2,
                    optional: false,
                    effects: 8,
                    is_default: false,
                    is_explicit: false,
                    value: WireValue::F32(0.75),
                    is_flags: false,
                    variants: vec![],
                    places: vec![place(6, Some("\"p-4 opacity-75\"")), place(5, None)],
                }],
            }],
        }),
        DevToolsResponse::HitTest(HitTestResult {
            hit_node: Some(2),
            ancestors: vec![1, 2],
            components: vec![ComponentUse {
                name: "App".into(),
                ..ComponentUse::default()
            }],
            place: Some(place(5, None)),
            rect: None,
        }),
        DevToolsResponse::Warnings(vec![WarningEntry {
            node_id: nativeview_abi::NodeId::from_raw_or_null(2),
            primary_table: "container".into(),
            component: None,
            test_id: None,
            place: None,
            warnings: 1,
            rect: None,
        }]),
        DevToolsResponse::Source(SourceAnswer {
            places: vec![place(3, Some("\"p-4\"")), place(9, None)],
            saved: vec!["src/app.rs".into(), "src/card.rs".into()],
            needs_build: Some("a style was added".into()),
            can_undo: true,
            can_redo: false,
            shared: vec![place(12, Some("TypedStyle::new().gap(4.0)"))],
            customized: Some("Customized · nativeview-ui v0.1.0".into()),
            components: vec![
                ComponentCatalogEntry {
                    name: "Node".into(),
                    source: "primitive".into(),
                    accepts_children: true,
                    file: None,
                    props: vec![ComponentCatalogProp {
                        name: "class".into(),
                        ty: "&str".into(),
                        required: false,
                    }],
                },
                ComponentCatalogEntry {
                    name: "Button".into(),
                    source: "library".into(),
                    accepts_children: true,
                    file: Some("nativeview-ui/src/components/inputs/actions/button.rs".into()),
                    props: vec![ComponentCatalogProp {
                        name: "label".into(),
                        ty: "OptTextProp".into(),
                        required: false,
                    }],
                },
            ],
            focus_place: Some(place(5, Some("Text(\"Hello\")"))),
        }),
        DevToolsResponse::ComponentPage(ComponentPageStatus {
            open: true,
            component: Some("Card".into()),
            defined: Some(place(1, None)),
            active_uses: 3,
            repeatable: true,
            missing_inputs: vec![],
            axes: vec![ComponentPageAxisInfo {
                name: "variant".into(),
                is_bool: false,
                cases: vec!["Default".into(), "Compact".into()],
                active_case: Some(1),
            }],
            surroundings: ComponentPageSurroundings::default(),
            overlay_root: Some(42),
        }),
        DevToolsResponse::Component(ComponentInfo {
            name: "Card".into(),
            file: "src/card.rs".into(),
            line: 10,
            col: 8,
            props: vec![ComponentPropInfo {
                name: "title".into(),
                ty: "TextProp".into(),
                default: None,
                required: true,
            }],
            recipe: Some(ComponentRecipeInfo {
                name: "CardRecipe".into(),
                slots: vec!["root".into(), "title".into()],
                axes: vec![ComponentAxisMeta {
                    name: "variant".into(),
                    enum_name: "CardVariant".into(),
                    cases: vec!["Default".into(), "Compact".into()],
                    default: Some("Default".into()),
                }],
            }),
            uses: vec![ComponentUseSite {
                file: "src/app.rs".into(),
                line: 22,
                col: 9,
                args: vec![("title".into(), "\"Hello\"".into())],
            }],
            shared: vec![place(15, Some("TypedStyle::new().gap(4.0)"))],
        }),
        DevToolsResponse::Ack {
            ok: true,
            message: "applied".into(),
        },
        DevToolsResponse::Error {
            code: 404,
            message: "missing".into(),
        },
    ];
    for resp in &resps {
        let bytes = resp.to_bytes().unwrap();
        assert_eq!(DevToolsResponse::from_bytes(&bytes).unwrap(), *resp);
        assert!(DevToolsRequest::from_bytes(&bytes).is_err());
    }
}

#[test]
fn devtools_wire_version_8_roundtrips_all_placements_and_rejects_v7() {
    assert_eq!(DEVTOOLS_WIRE_VERSION, 8);
    for placement in [
        SourcePlacement::Before,
        SourcePlacement::After,
        SourcePlacement::InsideFirst,
        SourcePlacement::InsideLast,
        SourcePlacement::InsideAt(0),
        SourcePlacement::InsideAt(7),
    ] {
        let req = DevToolsRequest::Source(SourceRequest::Edit(SourceEdit {
            place: place(4, None),
            change: SourceChange::Move {
                target: place(9, None),
                placement,
            },
            component: None,
        }));
        let mut bytes = req.to_bytes().unwrap();
        assert_eq!(DevToolsRequest::from_bytes(&bytes).unwrap(), req);

        // Downgrading wire version byte (offset 16, immediately after 16-byte magic) to v7 must fail.
        bytes[16] = 7;
        assert_eq!(
            DevToolsRequest::from_bytes(&bytes),
            Err(DevToolsDecodeError::UnsupportedVersion(7))
        );
    }

    let list_req = DevToolsRequest::Source(SourceRequest::ListComponents);
    let list_bytes = list_req.to_bytes().unwrap();
    assert_eq!(DevToolsRequest::from_bytes(&list_bytes).unwrap(), list_req);

    let unwrap_req = DevToolsRequest::Source(SourceRequest::Edit(SourceEdit {
        place: place(3, None),
        change: SourceChange::Unwrap { force: false },
        component: None,
    }));
    let unwrap_bytes = unwrap_req.to_bytes().unwrap();
    assert_eq!(
        DevToolsRequest::from_bytes(&unwrap_bytes).unwrap(),
        unwrap_req
    );
}
