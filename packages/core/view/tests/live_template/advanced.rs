//! Control flow (`if`, `For`, `ForKeyed::retain`), atomic validation rejection, Layer-B
//! per-component literal prop remount, and 10,000-node O(affected subtree) latency tests.

use std::cell::Cell;
use std::rc::Rc;
use std::time::Instant;

use nativeview_reactive::{Callback, LocalSignal, Signal};
use nativeview_style_live::{Expr, LiveTemplate, TemplateOp};
use nativeview_view::{For, ForKeyed, LeafNode, Node, RetainPolicy, view};

use crate::harness::{
    DevBadge, GenericCard, Harness, ProfileCard, StatefulCounter, Tone, text_node, visible_texts,
};

const SRC: &str = include_str!("advanced.rs");

#[test]
fn control_flow_nested_if_for_and_for_keyed_retain_update_live() {
    let show_cell = Rc::new(Cell::new(None::<Signal<bool>>));
    let items_cell = Rc::new(Cell::new(None::<Signal<Vec<u32>>>));
    let pooled_cell = Rc::new(Cell::new(None::<Signal<Vec<u32>>>));
    let show_c = Rc::clone(&show_cell);
    let items_c = Rc::clone(&items_cell);
    let pooled_c = Rc::clone(&pooled_cell);

    let mut h = Harness::new(file!(), SRC, move || {
        let show = Signal::new(true);
        let items = Signal::new(vec![1u32, 2]);
        let pooled = Signal::new(vec![10u32, 20]);
        show_c.set(Some(show));
        items_c.set(Some(items));
        pooled_c.set(Some(pooled));
        view! {
            Node {
                if show.get() {
                    Text("IfA") // @cf-if
                    Text("IfB")
                }
                {For::new(
                    move || items.get(),
                    |i: &u32| *i,
                    |i| view! {
                        Text("RowL") // @cf-row
                        Text({format!("R{}", i.get())})
                    },
                )}
                {ForKeyed::new(
                    move || pooled.get(),
                    |k: u32| view! {
                        Text("PoolA") // @cf-pool
                        Text({format!("P{k}")})
                    },
                ).retain(RetainPolicy::new(4))}
            }
        }
    });

    let show = show_cell.get().unwrap();
    let items = items_cell.get().unwrap();
    let pooled = pooled_cell.get().unwrap();
    assert_eq!(
        visible_texts(&h.surface),
        [
            "IfA", "IfB", "RowL", "R1", "RowL", "R2", "PoolA", "P10", "PoolA", "P20"
        ]
    );

    // Park row P20 in ForKeyed retain pool before editing the pooled template!
    h.surface.run_in_runtime(|| pooled.set(vec![10]));
    h.reconcile();

    let (if_l, if_c, if_h, _, _) = h.site_meta("cf-if", "Text(\"IfA\")");
    let (row_l, row_c, row_h, _, _) = h.site_meta("cf-row", "Text(\"RowL\")");
    let (pool_l, pool_c, pool_h, _, _) = h.site_meta("cf-pool", "Text(\"PoolA\")");

    h.set_template(
        if_l,
        if_c,
        LiveTemplate {
            built_hash: if_h,
            ops: vec![TemplateOp::Keep(1), TemplateOp::Keep(0)],
            texts: vec![],
            styles: vec![],
            props: vec![],
        },
    )
    .unwrap();
    h.set_template(
        row_l,
        row_c,
        LiveTemplate {
            built_hash: row_h,
            ops: vec![TemplateOp::Slot(0), TemplateOp::Keep(0)],
            texts: vec![],
            styles: vec![],
            props: vec![],
        },
    )
    .unwrap();
    h.set_template(
        pool_l,
        pool_c,
        LiveTemplate {
            built_hash: pool_h,
            ops: vec![TemplateOp::Slot(0), TemplateOp::Keep(0)],
            texts: vec![],
            styles: vec![],
            props: vec![],
        },
    )
    .unwrap();

    assert_eq!(
        visible_texts(&h.surface),
        ["IfB", "IfA", "R1", "RowL", "R2", "RowL", "P10", "PoolA"]
    );

    // Add a new For row, reactivate pooled row P20, and toggle `if` off & back on.
    h.surface.run_in_runtime(|| {
        items.set(vec![1, 2, 3]);
        pooled.set(vec![10, 20]);
        show.set(false);
    });
    h.reconcile();
    h.surface.run_in_runtime(|| show.set(true));
    h.reconcile();
    assert_eq!(
        visible_texts(&h.surface),
        [
            "IfB", "IfA", "R1", "RowL", "R2", "RowL", "R3", "RowL", "P10", "PoolA", "P20", "PoolA"
        ]
    );
}

#[test]
fn invalid_templates_are_rejected_atomically_without_mutation() {
    DevBadge::__nv_register_dev_component();
    let mut h = Harness::new(file!(), SRC, || {
        view! {
            Text("Static"); // @val-anchor
            {LeafNode::new().test_id("slot-leaf")}
        }
    });
    let (line, col, hash, _, _) = h.site_meta("val-anchor", "Text(\"Static\")");
    let before_texts = visible_texts(&h.surface);

    let bad_cases = vec![
        LiveTemplate {
            built_hash: hash ^ 0xDEAD,
            ops: vec![TemplateOp::Keep(0), TemplateOp::Slot(0)],
            texts: vec![],
            styles: vec![],
            props: vec![],
        },
        LiveTemplate {
            built_hash: hash,
            ops: vec![TemplateOp::Slot(0), TemplateOp::Slot(0)],
            texts: vec![],
            styles: vec![],
            props: vec![],
        },
        LiveTemplate {
            built_hash: hash,
            ops: vec![TemplateOp::Keep(0), TemplateOp::Keep(0)],
            texts: vec![],
            styles: vec![],
            props: vec![],
        },
        LiveTemplate {
            built_hash: hash,
            ops: vec![TemplateOp::OpenSlotNode(0), TemplateOp::CloseNode],
            texts: vec![],
            styles: vec![],
            props: vec![],
        },
        LiveTemplate {
            built_hash: hash,
            ops: vec![TemplateOp::NewComponent {
                name: "DoesNotExist".into(),
                props_start: 0,
                props_len: 0,
                has_children: false,
                line,
                col,
            }],
            texts: vec![],
            styles: vec![],
            props: vec![],
        },
        LiveTemplate {
            built_hash: hash,
            ops: vec![TemplateOp::NewComponent {
                name: "DevBadge".into(),
                props_start: 0,
                props_len: 1,
                has_children: false,
                line,
                col,
            }],
            texts: vec![],
            styles: vec![],
            props: vec![("label".into(), Expr::Int(123))],
        },
        LiveTemplate {
            built_hash: hash,
            ops: vec![TemplateOp::NewComponent {
                name: "DevBadge".into(),
                props_start: 0,
                props_len: 0,
                has_children: false,
                line,
                col,
            }],
            texts: vec![],
            styles: vec![],
            props: vec![],
        },
        LiveTemplate {
            built_hash: hash,
            ops: vec![TemplateOp::NewComponent {
                name: "DevBadge".into(),
                props_start: 0,
                props_len: 2,
                has_children: false,
                line,
                col,
            }],
            texts: vec![],
            styles: vec![],
            props: vec![
                ("label".into(), Expr::Str("ok".into())),
                ("no_such_prop".into(), Expr::Int(1)),
            ],
        },
    ];

    for (idx, bad) in bad_cases.into_iter().enumerate() {
        let res = h.set_template(line, col, bad);
        assert!(res.is_err(), "bad case #{idx} must be rejected");
        h.edits.clear();
        assert_eq!(
            visible_texts(&h.surface),
            before_texts,
            "bad case #{idx} must not mutate tree"
        );
    }
}

struct MoveOnlyToken(&'static str);

#[nativeview_view::component]
fn NonCloneCard(
    title: nativeview_view::TextProp,
    token: MoveOnlyToken,
) -> impl nativeview_view::View {
    let tag = token.0;
    view! {
        Text(move || format!("{}:{tag}", title.get()))
    }
}

#[test]
fn component_literal_prop_remount_preserves_signal_and_children_and_refuses_generic() {
    let card_sig = Rc::new(Cell::new(None::<Signal<i32>>));
    let child_sig = Rc::new(Cell::new(None::<Signal<i32>>));
    let child_loc = Rc::new(Cell::new(None::<LocalSignal<i32>>));
    let card_c = Rc::clone(&card_sig);
    let child_s = Rc::clone(&child_sig);
    let child_l = Rc::clone(&child_loc);

    let mut h = Harness::new(file!(), SRC, move || {
        view! {
            Node {
                ProfileCard(
                    title: "Plans", // @card-title
                    tone: Tone::Neutral, // @card-tone
                    on_sig: Callback::new(move |s| card_c.set(Some(s))),
                ) {
                    StatefulCounter(prefix: "child".to_owned(), sig_out: child_s, local_out: child_l)
                }
                GenericCard(
                    val: 42i32, // @generic-val
                )
                NonCloneCard(
                    title: "Locked", // @nonclone-title
                    token: MoveOnlyToken("tok"),
                )
            }
        }
    });

    let cs = card_sig.get().unwrap();
    let ch_s = child_sig.get().unwrap();
    let ch_l = child_loc.get().unwrap();
    h.surface.run_in_runtime(|| {
        cs.set(99);
        ch_s.set(55);
        ch_l.set(7);
    });
    h.reconcile();
    let child_text_id = text_node(&h.surface, "child:55/7");
    assert_eq!(
        visible_texts(&h.surface),
        ["Plans:Neutral:99", "child:55/7", "gen:42", "Locked:tok"]
    );

    // Layer-B edit: title "Plans" -> "Prices"
    h.set_value("card-title", "title:", "\"Prices\"").unwrap();
    assert_eq!(
        visible_texts(&h.surface),
        ["Prices:Neutral:99", "child:55/7", "gen:42", "Locked:tok"]
    );
    assert_eq!(
        text_node(&h.surface, "child:55/7"),
        child_text_id,
        "live child must be O(1)-reparented, not remounted"
    );

    // Layer-B edit: enum variant Tone::Neutral -> Tone::Accent
    h.set_value_raw("card-tone", "tone:", Expr::Const("Tone::Accent".into()))
        .unwrap();
    assert_eq!(
        visible_texts(&h.surface),
        ["Prices:Accent:99", "child:55/7", "gen:42", "Locked:tok"]
    );

    // Non-repeatable generic AND move-only (!Clone) components refuse prop edits cleanly!
    let err = h.set_value("generic-val", "val:", "100");
    assert!(
        err.is_err(),
        "non-repeatable generic component must refuse prop edit"
    );
    h.edits.pop();

    let err2 = h.set_value("nonclone-title", "title:", "\"Unlocked\"");
    assert!(
        err2.is_err(),
        "move-only (!Clone) component must refuse prop edit"
    );
    h.edits.pop();

    // Undo restores original props while keeping internal Signal == 99 and child live!
    h.undo_all();
    assert_eq!(
        visible_texts(&h.surface),
        ["Plans:Neutral:99", "child:55/7", "gen:42", "Locked:tok"]
    );
    assert_eq!(text_node(&h.surface, "child:55/7"), child_text_id);
}

#[test]
fn ten_thousand_node_surface_live_restructure_is_o_affected_subtree() {
    let mut h = Harness::new(file!(), SRC, || {
        Node::new()
            .child(For::new(
                || (0..5_000u32).collect::<Vec<_>>(),
                |i| *i,
                |_| Node::new().child(LeafNode::new()),
            ))
            .child(view! {
                Text("First"); // @perf-target
                {LeafNode::new().test_id("perf-slot")}
                Text("Second")
            })
    });
    assert!(h.surface.store().live_nodes().count() >= 10_000);
    let (line, col, hash, _, _) = h.site_meta("perf-target", "Text(\"First\")");

    let swap_a = LiveTemplate {
        built_hash: hash,
        ops: vec![
            TemplateOp::Keep(1),
            TemplateOp::Slot(0),
            TemplateOp::Keep(0),
        ],
        texts: vec![],
        styles: vec![],
        props: vec![],
    };
    let swap_b = LiveTemplate {
        built_hash: hash,
        ops: vec![
            TemplateOp::Keep(0),
            TemplateOp::Slot(0),
            TemplateOp::Keep(1),
        ],
        texts: vec![],
        styles: vec![],
        props: vec![],
    };
    h.set_template(line, col, swap_a.clone()).unwrap();
    h.set_template(line, col, swap_b.clone()).unwrap();

    let mut samples_us = Vec::with_capacity(21);
    for i in 0..21 {
        let tpl = if i % 2 == 0 {
            swap_a.clone()
        } else {
            swap_b.clone()
        };
        let t0 = Instant::now();
        h.set_template(line, col, tpl).unwrap();
        samples_us.push(t0.elapsed().as_micros());
    }
    samples_us.sort_unstable();
    let median_us = samples_us[samples_us.len() / 2];
    assert!(
        median_us < 50_000,
        "10k-node live swap regressed unexpectedly (debug median {median_us}us)"
    );
}
