//! Core structural operations: Swap, Wrap, Unwrap, Insert (`Node`/`LeafNode`/`Text`/
//! `NewComponent`), Remove + Undo slot suspension, and `OpenSlotNode`.

use std::cell::Cell;
use std::rc::Rc;

use nativeview_abi::{EventBatchBuf, SurfaceId, TimestampUs};
use nativeview_reactive::{LocalSignal, Signal, create_effect};
use nativeview_style_live::{Expr, LiveTemplate, TemplateOp, class_program};
use nativeview_tables::tables::{Layout, Visual};
use nativeview_view::origins::template::{list_dev_components, lookup_dev_component};
use nativeview_view::{Text, View, view};

use crate::harness::{
    DevBadge, Harness, StatefulCounter, node_by_test_id, text_node, visible_texts,
};

const SRC: &str = include_str!("structural.rs");

#[test]
fn swap_wrap_unwrap_insert_and_undo_preserve_state_and_static_identity() {
    DevBadge::__nv_register_dev_component();
    assert!(lookup_dev_component("DevBadge").is_ok());
    assert!(list_dev_components().iter().any(|e| e.name == "DevBadge"));

    let sig_cell = Rc::new(Cell::new(None));
    let loc_cell = Rc::new(Cell::new(None));
    let sig_c = Rc::clone(&sig_cell);
    let loc_c = Rc::clone(&loc_cell);

    let mut h = Harness::new(file!(), SRC, move || {
        let owned_once = String::from("live");
        let once_view = StatefulCounter::new(owned_once, sig_c, loc_c);
        view! {
            Text("Header"); // @swap-anchor
            {once_view}
            Text("Footer")
        }
    });

    let (line, col, hash, slots, statics) = h.site_meta("swap-anchor", "Text(\"Header\")");
    assert_eq!((slots, statics), (1, 2));

    let header_id = text_node(&h.surface, "Header");
    let footer_id = text_node(&h.surface, "Footer");
    let sig = sig_cell.get().unwrap();
    let loc = loc_cell.get().unwrap();

    h.surface.run_in_runtime(|| {
        sig.set(42);
        loc.set(7);
    });
    h.reconcile();
    assert_eq!(visible_texts(&h.surface), ["Header", "live:42/7", "Footer"]);

    // 1. Swap: [Keep(1), Slot(0), Keep(0)]
    h.set_template(
        line,
        col,
        LiveTemplate {
            built_hash: hash,
            ops: vec![
                TemplateOp::Keep(1),
                TemplateOp::Slot(0),
                TemplateOp::Keep(0),
            ],
            texts: vec![],
            styles: vec![],
            props: vec![],
        },
    )
    .unwrap();
    assert_eq!(visible_texts(&h.surface), ["Footer", "live:42/7", "Header"]);
    assert_eq!(text_node(&h.surface, "Header"), header_id);
    assert_eq!(text_node(&h.surface, "Footer"), footer_id);

    // 2. Wrap: synthetic Node(class: "p-4", test_id: "wrap") around [Slot(0), Keep(0)]
    h.set_template(
        line,
        col,
        LiveTemplate {
            built_hash: hash,
            ops: vec![
                TemplateOp::OpenNode {
                    style: Some(0),
                    props_start: 0,
                    props_len: 1,
                    line,
                    col,
                },
                TemplateOp::Slot(0),
                TemplateOp::Keep(0),
                TemplateOp::CloseNode,
                TemplateOp::Keep(1),
            ],
            texts: vec![],
            styles: vec![class_program("p-4").unwrap()],
            props: vec![("test_id".into(), Expr::Str("wrap".into()))],
        },
    )
    .unwrap();
    assert_eq!(visible_texts(&h.surface), ["live:42/7", "Header", "Footer"]);
    let wrap_id = node_by_test_id(&h.surface, "wrap").expect("wrap node created");
    assert_eq!(
        h.surface.store().row::<Layout>(wrap_id).padding_top(),
        nativeview_store::Length::points(16.0)
    );

    // 3. Unwrap: rescue children before synthetic wrap is disposed!
    h.set_template(
        line,
        col,
        LiveTemplate {
            built_hash: hash,
            ops: vec![
                TemplateOp::Slot(0),
                TemplateOp::Keep(0),
                TemplateOp::Keep(1),
            ],
            texts: vec![],
            styles: vec![],
            props: vec![],
        },
    )
    .unwrap();
    assert!(node_by_test_id(&h.surface, "wrap").is_none());
    assert_eq!(visible_texts(&h.surface), ["live:42/7", "Header", "Footer"]);
    assert_eq!(text_node(&h.surface, "Header"), header_id);

    // 4. Insert LeafNode, Text, and NewComponent("DevBadge", ...) with children
    h.set_template(
        line,
        col,
        LiveTemplate {
            built_hash: hash,
            ops: vec![
                TemplateOp::Keep(0),
                TemplateOp::Leaf {
                    style: None,
                    props_start: 0,
                    props_len: 2,
                    line,
                    col,
                },
                TemplateOp::Text {
                    text: 0,
                    style: None,
                    props_start: 0,
                    props_len: 0,
                    line,
                    col,
                },
                TemplateOp::NewComponent {
                    name: "DevBadge".into(),
                    props_start: 2,
                    props_len: 2,
                    has_children: true,
                    line,
                    col,
                },
                TemplateOp::Text {
                    text: 1,
                    style: None,
                    props_start: 0,
                    props_len: 0,
                    line,
                    col,
                },
                TemplateOp::CloseComponent,
                TemplateOp::Slot(0),
                TemplateOp::Keep(1),
            ],
            texts: vec!["Inserted".into(), "inside-badge".into()],
            styles: vec![],
            props: vec![
                ("test_id".into(), Expr::Str("ins-leaf".into())),
                ("opacity".into(), Expr::Float(0.25)),
                ("label".into(), Expr::Str("New".into())),
                ("tone".into(), Expr::Const("Tone::Accent".into())),
            ],
        },
    )
    .unwrap();
    let leaf_id = node_by_test_id(&h.surface, "ins-leaf").expect("inserted leaf");
    assert_eq!(h.surface.store().row::<Visual>(leaf_id).opacity(), 0.25);
    assert_eq!(
        visible_texts(&h.surface),
        [
            "Header",
            "Inserted",
            "[accent] New",
            "inside-badge",
            "live:42/7",
            "Footer"
        ]
    );

    // 5. Undo restores original built template with exact original NodeIds & live signals
    h.undo_all();
    assert_eq!(visible_texts(&h.surface), ["Header", "live:42/7", "Footer"]);
    assert_eq!(text_node(&h.surface, "Header"), header_id);
    assert_eq!(text_node(&h.surface, "Footer"), footer_id);
}

#[test]
fn remove_suspends_slot_effects_and_undo_revives_intact() {
    let source = Rc::new(Cell::new(None::<Signal<i32>>));
    let local_cell = Rc::new(Cell::new(None::<LocalSignal<i32>>));
    let effect_runs = Rc::new(Cell::new(0u32));
    let source_c = Rc::clone(&source);
    let local_c = Rc::clone(&local_cell);
    let runs_c = Rc::clone(&effect_runs);

    let mut h = Harness::new(file!(), SRC, move || {
        let ext = Signal::new(1);
        source_c.set(Some(ext));
        let moved_box = Box::new(String::from("box"));
        let slot_view = nativeview_view::ViewFn::new(move |cx, target| {
            let loc = LocalSignal::new(77);
            local_c.set(Some(loc));
            let r = Rc::clone(&runs_c);
            create_effect(move || {
                let _ = ext.get();
                r.set(r.get() + 1);
            });
            let label = *moved_box;
            Text(move || format!("{label}:{}:{}", ext.get(), loc.get())).mount(cx, target);
        });
        view! {
            Text("KeepMe"); // @remove-anchor
            {slot_view}
        }
    });

    let (line, col, hash, _, _) = h.site_meta("remove-anchor", "Text(\"KeepMe\")");
    let ext = source.get().unwrap();
    let loc = local_cell.get().unwrap();
    assert_eq!(visible_texts(&h.surface), ["KeepMe", "box:1:77"]);
    assert_eq!(effect_runs.get(), 1);

    // Remove Slot(0): parked in inactive switch branch & suspended!
    h.set_template(
        line,
        col,
        LiveTemplate {
            built_hash: hash,
            ops: vec![TemplateOp::Keep(0)],
            texts: vec![],
            styles: vec![],
            props: vec![],
        },
    )
    .unwrap();
    assert_eq!(visible_texts(&h.surface), ["KeepMe"]);

    // Updating signal while suspended must NOT run the suspended slot's effect!
    h.surface.run_in_runtime(|| {
        ext.set(2);
        loc.set(88);
    });
    h.reconcile();
    assert_eq!(effect_runs.get(), 1, "suspended slot effect must not run");

    // Undo revives the slot intact with updated signal + preserved LocalSignal & Box capture.
    h.undo_all();
    assert_eq!(visible_texts(&h.surface), ["KeepMe", "box:2:88"]);
    h.surface.run_in_runtime(|| ext.set(3));
    h.reconcile();
    assert_eq!(visible_texts(&h.surface), ["KeepMe", "box:3:88"]);
    assert!(effect_runs.get() >= 2, "revived slot effect must resume");
}

#[test]
fn open_slot_node_preserves_handler_and_builder_children_order() {
    let presses = Rc::new(Cell::new(0u32));
    let presses_c = Rc::clone(&presses);

    let mut h = Harness::new(file!(), SRC, move || {
        view! {
            Node( // @open-anchor
                test_id: "host",
                on_press: move |_| presses_c.set(presses_c.get() + 1),
                child: Text("builder-first"),
            ) {
                Text("a")
                Text("b")
            }
        }
    });

    let (line, col, hash, slots, statics) = h.site_meta("open-anchor", "Node(");
    assert_eq!((slots, statics), (1, 2));
    let host_id = node_by_test_id(&h.surface, "host").expect("host node");
    assert_eq!(visible_texts(&h.surface), ["builder-first", "a", "b"]);

    // Rearrange children inside OpenSlotNode(0): wrap Keep(1) ("b") before Keep(0) ("a").
    h.set_template(
        line,
        col,
        LiveTemplate {
            built_hash: hash,
            ops: vec![
                TemplateOp::OpenSlotNode(0),
                TemplateOp::OpenNode {
                    style: None,
                    props_start: 0,
                    props_len: 1,
                    line,
                    col,
                },
                TemplateOp::Keep(1),
                TemplateOp::CloseNode,
                TemplateOp::Keep(0),
                TemplateOp::CloseNode,
            ],
            texts: vec![],
            styles: vec![],
            props: vec![("test_id".into(), Expr::Str("inner-wrap".into()))],
        },
    )
    .unwrap();

    assert_eq!(node_by_test_id(&h.surface, "host"), Some(host_id));
    assert!(node_by_test_id(&h.surface, "inner-wrap").is_some());
    assert_eq!(visible_texts(&h.surface), ["builder-first", "b", "a"]);

    let mut batch = EventBatchBuf::new();
    batch.push_press(SurfaceId::ROOT, host_id, TimestampUs(16_000), 4.0, 4.0);
    assert!(h.surface.dispatch_events(batch.as_validated()));
    assert_eq!(presses.get(), 1);
}
