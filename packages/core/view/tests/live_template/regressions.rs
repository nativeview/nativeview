//! Targeted regression tests for Slice 4B adversarial review findings
//! (C1, C2, C3, C4, H5, H6, H7, H9, H10, M11, M12, M16, M17, L18, L19).

use std::cell::Cell;
use std::rc::Rc;

use nativeview_codec::NvEncode;
use nativeview_reactive::{LocalSignal, Signal, create_effect, provide_context, try_use_context};
use nativeview_style::ThemeValues;
use nativeview_style_live::{
    Code, Edit, Expr, LiveTemplate, TemplateOp, call_program, class_program,
};
use nativeview_view::origins::template::{built_site_at, parse_variant_case, validate_style_expr};
use nativeview_view::{
    AnyView, ErrorBoundary, ScopedTheme, Show, Text, TextProp, View, component, view,
};

use crate::harness::{Harness, StatefulCounter, node_by_test_id, text_node, visible_texts};

const SRC: &str = include_str!("regressions.rs");

#[derive(Clone, Copy)]
struct BannerTag(&'static str);

#[component]
fn ContextBanner(children: AnyView) -> impl View {
    provide_context(BannerTag("from-comp-ctx"));
    view! {
        Node(test_id: "ctx-banner") {
            {children}
        }
    }
}

/// As the root of a dialog: a prop that is a literal, and a context for the parts.
#[component]
fn TitledBanner(title: TextProp, children: AnyView) -> impl View {
    provide_context(BannerTag("from-titled"));
    view! {
        Text(move || title.get().into_owned());
        {children}
    }
}

#[component]
fn BannerReader() -> impl View {
    let label = try_use_context::<BannerTag>().map_or("missing", |b| b.0);
    view! { Text({label.to_owned()}) }
}

#[component]
fn ToggleCard(show: bool, title: TextProp, children: AnyView) -> impl View {
    let body = if show { children } else { AnyView::empty() };
    view! {
        Node(test_id: "toggle-card") {
            Text(move || title.get().into_owned());
            {body}
        }
    }
}

#[component]
fn PairCard(first: TextProp, second: TextProp) -> impl View {
    view! {
        Text(move || format!("{}+{}", first.get(), second.get()))
    }
}

#[test]
fn c1_new_component_children_inherit_component_context_and_reject_opus_f8() {
    ContextBanner::__nv_register_dev_component();
    BannerReader::__nv_register_dev_component();

    let mut h = Harness::new(file!(), SRC, || {
        view! {
            Text("Base"); // @c1-anchor
            {Text("SlotA")}
        }
    });
    let (line, col, hash, _, _) = h.site_meta("c1-anchor", "Text(\"Base\")");

    // 1. NewComponent with children MUST mount children inside ContextBanner's scope so
    //    `BannerReader` sees `provide_context(BannerTag("from-comp-ctx"))`!
    h.set_template(
        line,
        col,
        LiveTemplate {
            built_hash: hash,
            ops: vec![
                TemplateOp::NewComponent {
                    name: "ContextBanner".into(),
                    props_start: 0,
                    props_len: 0,
                    has_children: true,
                    line,
                    col,
                },
                TemplateOp::NewComponent {
                    name: "BannerReader".into(),
                    props_start: 0,
                    props_len: 0,
                    has_children: false,
                    line,
                    col,
                },
                TemplateOp::CloseComponent,
            ],
            texts: vec![],
            styles: vec![],
            props: vec![],
        },
    )
    .unwrap();
    assert_eq!(visible_texts(&h.surface), ["from-comp-ctx"]);

    // 2. Opus F8 guard: nesting compiled Keep(0) or Slot(0) inside NewComponent { has_children: true }
    //    MUST be rejected upfront without mutating the live tree!
    for nested_op in [TemplateOp::Keep(0), TemplateOp::Slot(0)] {
        let bad = LiveTemplate {
            built_hash: hash,
            ops: vec![
                TemplateOp::NewComponent {
                    name: "ContextBanner".into(),
                    props_start: 0,
                    props_len: 0,
                    has_children: true,
                    line,
                    col,
                },
                nested_op,
                TemplateOp::CloseComponent,
            ],
            texts: vec![],
            styles: vec![],
            props: vec![],
        };
        assert!(h.set_template(line, col, bad).is_err());
        h.edits.clear();
        assert_eq!(visible_texts(&h.surface), ["from-comp-ctx"]);
    }
}

#[test]
fn children_see_what_a_component_with_a_literal_prop_provides() {
    let h = Harness::new(file!(), SRC, || {
        view! {
            TitledBanner(title: "Title") {
                BannerReader()
            }
        }
    });
    assert_eq!(visible_texts(&h.surface), ["Title", "from-titled"]);
}

#[test]
fn c2_and_m17_validate_style_expr_and_bool_variant_strictness() {
    // C2: bare scalars & non-style blocks MUST be rejected!
    assert!(validate_style_expr(&Expr::Str("p-4".into())).is_err());
    assert!(validate_style_expr(&Expr::Int(42)).is_err());
    assert!(validate_style_expr(&Expr::Bool(true)).is_err());
    assert!(validate_style_expr(&Expr::Block(vec![Expr::Str("p-4".into())])).is_err());
    assert!(validate_style_expr(&class_program("p-4").unwrap()).is_ok());
    assert!(validate_style_expr(&class_program("").unwrap()).is_ok());
    assert!(validate_style_expr(&call_program("padding(8.0)").unwrap()).is_ok());

    // M17: bool VariantCases MUST reject Expr::Str("true" | "false")!
    assert_eq!(parse_variant_case::<bool>(&Expr::Bool(true)), Ok(true));
    assert_eq!(parse_variant_case::<bool>(&Expr::Bool(false)), Ok(false));
    assert!(parse_variant_case::<bool>(&Expr::Str("true".into())).is_err());
    assert!(parse_variant_case::<bool>(&Expr::Str("false".into())).is_err());
}

#[test]
fn c3_and_h9_conditional_remount_parks_omitted_child_and_reparents_component_trace() {
    let child_sig = Rc::new(Cell::new(None::<Signal<i32>>));
    let child_loc = Rc::new(Cell::new(None::<LocalSignal<i32>>));
    let effect_runs = Rc::new(Cell::new(0u32));
    let cs = Rc::clone(&child_sig);
    let cl = Rc::clone(&child_loc);
    let runs_c = Rc::clone(&effect_runs);

    let mut h = Harness::new(file!(), SRC, move || {
        let watched = nativeview_view::ViewFn::new(move |cx, target| {
            let s = Signal::new(10);
            let l = LocalSignal::new(3);
            cs.set(Some(s));
            cl.set(Some(l));
            let r = Rc::clone(&runs_c);
            create_effect(move || {
                let _ = s.get();
                r.set(r.get() + 1);
            });
            StatefulCounter::builder()
                .prefix("kid".to_owned())
                .sig_out(Rc::new(Cell::new(None)))
                .local_out(Rc::new(Cell::new(None)))
                .build()
                .mount(cx, target);
            Text(move || format!("eff:{}/{}", s.get(), l.get())).mount(cx, target);
        });
        view! {
            ToggleCard(
                show: true, // @c3-show
                title: "Before", // @c3-title
            ) {
                {watched}
            }
        }
    });

    assert_eq!(
        visible_texts(&h.surface),
        ["Before", "kid:10/1", "eff:10/3"]
    );
    let kid_node = text_node(&h.surface, "kid:10/1");
    let eff_node = text_node(&h.surface, "eff:10/3");
    assert_eq!(effect_runs.get(), 1);
    let stack_before = h
        .surface
        .component_trace()
        .unwrap()
        .component_stack(kid_node);
    assert_eq!(stack_before, ["ToggleCard", "StatefulCounter"]);

    // 1. H9: Layer-B title edit remounts ToggleCard and reparents ComponentTrace parent stack!
    h.set_value("c3-title", "title:", "\"After\"").unwrap();
    assert_eq!(visible_texts(&h.surface), ["After", "kid:10/1", "eff:10/3"]);
    assert_eq!(text_node(&h.surface, "kid:10/1"), kid_node);
    let stack_after = h
        .surface
        .component_trace()
        .unwrap()
        .component_stack(kid_node);
    assert_eq!(stack_after, ["ToggleCard", "StatefulCounter"]);

    // 2. C3: Conditional remount `show: true -> false` parks & suspends omitted live child!
    h.set_value("c3-show", "show:", "false").unwrap();
    assert_eq!(visible_texts(&h.surface), ["After"]);
    let s = child_sig.get().unwrap();
    let l = child_loc.get().unwrap();
    h.surface.run_in_runtime(|| {
        s.set(20);
        l.set(9);
    });
    h.reconcile();
    assert_eq!(
        effect_runs.get(),
        1,
        "parked live child slot effect must stay suspended while omitted"
    );

    // 3. C3: Conditional remount `show: false -> true` revives child with same NodeId & state!
    h.set_value("c3-show", "show:", "true").unwrap();
    assert_eq!(visible_texts(&h.surface), ["After", "kid:10/1", "eff:20/9"]);
    assert_eq!(text_node(&h.surface, "eff:20/9"), eff_node);
    h.surface.run_in_runtime(|| s.set(21));
    h.reconcile();
    assert_eq!(visible_texts(&h.surface), ["After", "kid:10/1", "eff:21/9"]);
    assert!(effect_runs.get() >= 2);
}

#[test]
fn h5_and_m11_open_slot_node_kind_rejection_and_collect_active_slots() {
    let inner_runs = Rc::new(Cell::new(0u32));
    let inner_sig = Rc::new(Cell::new(None::<Signal<i32>>));
    let runs_c = Rc::clone(&inner_runs);
    let sig_c = Rc::clone(&inner_sig);

    let mut h = Harness::new(file!(), SRC, move || {
        let inner_slot = nativeview_view::ViewFn::new(move |cx, target| {
            let s = Signal::new(1);
            sig_c.set(Some(s));
            let r = Rc::clone(&runs_c);
            create_effect(move || {
                let _ = s.get();
                r.set(r.get() + 1);
            });
            Text(move || format!("inner:{}", s.get())).mount(cx, target);
        });
        view! {
            Node(test_id: "h5-open", is_group: true) { // @h5-anchor
                {inner_slot}
            }
        }
    });

    let (line, col, hash, slots, _statics) = h.site_meta("h5-anchor", "Node(");
    assert_eq!(slots, 2);
    assert_eq!(visible_texts(&h.surface), ["inner:1"]);

    // H5: Slot(0) targeting compiled OpenSlotNode(0) MUST be rejected!
    let bad = LiveTemplate {
        built_hash: hash,
        ops: vec![TemplateOp::Slot(0)],
        texts: vec![],
        styles: vec![],
        props: vec![],
    };
    assert!(h.set_template(line, col, bad).is_err());
    h.edits.clear();
    assert_eq!(visible_texts(&h.surface), ["inner:1"]);
}

#[test]
fn h6_error_boundary_fault_during_mount_skips_standing_template_without_panic() {
    let show_cell = Rc::new(Cell::new(None::<Signal<bool>>));
    let sc = Rc::clone(&show_cell);
    let mut h = Harness::new(file!(), SRC, move || {
        let show = Signal::new(false);
        sc.set(Some(show));
        Show::new(
            move || show.get(),
            || {
                ErrorBoundary::new(
                    || {
                        let panicker = nativeview_view::ViewFn::new(|_, _| -> () {
                            panic!("boom inside slot");
                        });
                        view! {
                            Text("BeforeBoom"); // @h6-anchor
                            {panicker}
                            Text("AfterBoom")
                        }
                    },
                    |_, _| Text("Recovered"),
                )
            },
        )
    });

    let (line, col) = h.pos_of("h6-anchor", "Text(\"BeforeBoom\")");
    // Install a standing template BEFORE the faulting branch mounts.
    h.set_template(
        line,
        col,
        LiveTemplate {
            built_hash: 0,
            ops: vec![TemplateOp::Keep(1), TemplateOp::Keep(0)],
            texts: vec![],
            styles: vec![],
            props: vec![],
        },
    )
    .unwrap();

    let show = show_cell.get().unwrap();
    h.surface.run_in_runtime(|| show.set(true));
    h.reconcile();
    assert_eq!(visible_texts(&h.surface), ["Recovered"]);
    assert!(
        built_site_at(file!(), line, col).is_none(),
        "faulted incomplete LiveTemplateInstance must not register in BUILT_SITES"
    );
}

#[test]
fn h7_and_m16_sibling_synthetic_scopes_isolated_and_stamp_user_source_place() {
    let mut h = Harness::new(file!(), SRC, || {
        let a = view! {
            Text("A") // @h7-a
        };
        let b = view! {
            Text("B") // @h7-b
        };
        (a, b)
    });
    let (la, ca, ha, _, _) = h.site_meta("h7-a", "Text(\"A\")");
    let (lb, cb, hb, _, _) = h.site_meta("h7-b", "Text(\"B\")");

    let tpl_a = LiveTemplate {
        built_hash: ha,
        ops: vec![
            TemplateOp::OpenNode {
                style: None,
                props_start: 0,
                props_len: 1,
                line: la,
                col: ca,
            },
            TemplateOp::Text {
                text: 0,
                style: None,
                props_start: 0,
                props_len: 0,
                line: la,
                col: ca,
            },
            TemplateOp::CloseNode,
        ],
        texts: vec!["SynA".into()],
        styles: vec![],
        props: vec![("test_id".into(), Expr::Str("syn-box-a".into()))],
    };
    let tpl_b = LiveTemplate {
        built_hash: hb,
        ops: vec![TemplateOp::Text {
            text: 0,
            style: None,
            props_start: 0,
            props_len: 0,
            line: lb,
            col: cb,
        }],
        texts: vec!["SynB".into()],
        styles: vec![],
        props: vec![],
    };

    h.edits.push(Edit {
        file: file!().into(),
        line: la,
        column: ca,
        code: Code::Template(tpl_a),
    });
    h.edits.push(Edit {
        file: file!().into(),
        line: lb,
        column: cb,
        code: Code::Template(tpl_b),
    });
    h.send().unwrap();
    assert_eq!(visible_texts(&h.surface), ["SynA", "SynB"]);

    // M16: synthetic nodes MUST stamp the user's source file, NEVER `apply.rs`!
    let syn_box = node_by_test_id(&h.surface, "syn-box-a").expect("syn-box-a");
    let syn_text = text_node(&h.surface, "SynA");
    for node in [syn_box, syn_text] {
        let origin = h.surface.origin_of(node, false);
        let place = origin.place.expect("synthetic node has source place");
        assert!(
            place.file.ends_with("regressions.rs"),
            "synthetic node leaked engine path: {}",
            place.file
        );
    }
}

#[test]
fn h10_delayed_standing_template_mismatch_surfaces_refusal() {
    let show_cell = Rc::new(Cell::new(None::<Signal<bool>>));
    let sc = Rc::clone(&show_cell);

    let mut h = Harness::new(file!(), SRC, move || {
        let show = Signal::new(false);
        sc.set(Some(show));
        Show::new(
            move || show.get(),
            || {
                view! {
                    Text("LazyBranch") // @h10-lazy
                }
            },
        )
    });

    let (line, col) = h.pos_of("h10-lazy", "Text(\"LazyBranch\")");
    // Branch is unmounted so `set_source_edits` accepts, then mounting later detects wrong hash!
    h.set_template(
        line,
        col,
        LiveTemplate {
            built_hash: 0xDEAD_BEEF_CAFE_BABEu64,
            ops: vec![TemplateOp::Keep(0)],
            texts: vec![],
            styles: vec![],
            props: vec![],
        },
    )
    .unwrap();
    assert!(h.surface.take_live_template_refusal().is_none());

    // Now mount the branch: built layout renders cleanly AND refusal is surfaced!
    let show = show_cell.get().unwrap();
    h.surface.run_in_runtime(|| show.set(true));
    h.reconcile();
    assert_eq!(visible_texts(&h.surface), ["LazyBranch"]);
    let refusal = h.surface.take_live_template_refusal();
    assert!(
        refusal.is_some(),
        "delayed standing template hash mismatch must surface refusal"
    );
}

#[test]
fn m12_unwrapping_nested_static_node_binds_scoped_token_palette() {
    let mut h = Harness::new(file!(), SRC, || {
        ScopedTheme::new(ThemeValues::light()).child(
            ScopedTheme::new(ThemeValues::dark())
                .theme_id("dark-unwrap")
                .child(view! {
                    Node { // @m12-anchor
                        Text("Promoted")
                    }
                }),
        )
    });
    let (line, col, hash, _, _) = h.site_meta("m12-anchor", "Node {");
    let promoted_id = text_node(&h.surface, "Promoted");
    assert!(
        h.surface
            .store()
            .tokens()
            .node_theme_attr(promoted_id)
            .is_none(),
        "nested static node originally inherited palette from its parent Node"
    );

    // Unwrap: promote inner static Text (Keep(1)) directly to top-level active_region!
    h.set_template(
        line,
        col,
        LiveTemplate {
            built_hash: hash,
            ops: vec![TemplateOp::Keep(1)],
            texts: vec![],
            styles: vec![],
            props: vec![],
        },
    )
    .unwrap();
    assert_eq!(visible_texts(&h.surface), ["Promoted"]);
    assert_eq!(
        h.surface.store().tokens().node_theme_attr(promoted_id),
        Some("dark-unwrap"),
        "promoted root node must bind the live template's scoped TokenPaletteId"
    );
}

#[test]
fn l18_and_l19_rejects_duplicate_template_edits_and_shared_place_positional_args() {
    let mut h = Harness::new(file!(), SRC, || {
        view! {
            Text("DupSite"); // @l18-anchor
            {PairCard::new("Left", "Right")} // @l19-positional
        }
    });
    let (line, col, hash, _, _) = h.site_meta("l18-anchor", "Text(\"DupSite\")");

    // L18: duplicate template edits for the exact same (file, line, col) MUST be rejected!
    let tpl = LiveTemplate {
        built_hash: hash,
        ops: vec![TemplateOp::Keep(0), TemplateOp::Slot(0)],
        texts: vec![],
        styles: vec![],
        props: vec![],
    };
    let dup_bytes = vec![
        Edit {
            file: file!().into(),
            line,
            column: col,
            code: Code::Template(tpl.clone()),
        },
        Edit {
            file: file!().into(),
            line,
            column: col,
            code: Code::Template(tpl),
        },
    ]
    .encode_to_vec()
    .unwrap();
    assert!(
        h.surface.set_source_edits(&dup_bytes).is_err(),
        "duplicate template edits for one site must be rejected"
    );

    // L19: multi-arg positional `PairCard::new("Left", "Right")` shares one `Place` across two
    // inputs and MUST refuse live prop edit cleanly (`NeedsBuild`) instead of clobbering both!
    let err = h.set_value("l19-positional", "PairCard::new", "\"Clobbered\"");
    assert!(
        err.is_err(),
        "shared-place positional component inputs must refuse live remount"
    );
    h.edits.clear();
    assert_eq!(visible_texts(&h.surface), ["DupSite", "Left+Right"]);
}
