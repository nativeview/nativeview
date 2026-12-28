use super::*;
use nativeview_view_syntax::{PlanOp, TemplatePlan, parse_view_body, walk_template_block};

#[derive(Debug, PartialEq, Eq)]
enum OpTag {
    OpenNode,
    CloseNode,
    Leaf,
    Text,
    Slot(u16),
}

fn builder_op_tags(ts: TokenStream) -> (Vec<OpTag>, u16, u16) {
    let flat = FlatTokens::new(ts, false);
    let block = parse_view_body(&flat.src).expect("parse block");
    let tables = LexTables::tokenize(&flat.src).expect("lex");
    let mut builder = TemplateBuilder::new(&flat, tables.lex(&flat.src));
    for child in &block.children {
        builder.visit_node(child, None).expect("visit");
    }
    let mut static_count = 0u16;
    let ops = builder
        .ops
        .iter()
        .map(|op| {
            let s = op.to_string();
            if s.contains("StaticOp :: OpenNode") {
                static_count += 1;
                OpTag::OpenNode
            } else if s.contains("StaticOp :: CloseNode") {
                OpTag::CloseNode
            } else if s.contains("StaticOp :: Leaf") {
                static_count += 1;
                OpTag::Leaf
            } else if s.contains("StaticOp :: Text") {
                static_count += 1;
                OpTag::Text
            } else if let Some(rest) = s.split("StaticOp :: Slot (").nth(1) {
                let num = rest.split("u16").next().unwrap().trim();
                OpTag::Slot(num.parse().expect("slot idx"))
            } else {
                panic!("unexpected op: {s}");
            }
        })
        .collect();
    (ops, static_count, builder.slots.len() as u16)
}

fn plan_of(src: &str) -> TemplatePlan {
    let tables = LexTables::tokenize(src).expect("lex");
    let lex = tables.lex(src);
    let block = parse_view_body(src).expect("parse");
    walk_template_block(&block, &lex).expect("plan")
}

/// Direct 1:1 mapping of `PlanOp` to `OpTag` with ZERO slot renumbering (panics if an
/// `OpenSlotNode` appears, so tests explicitly distinguish 1:1 StaticTemplate blocks from Slice
/// 4B `OpenSlotNode` blocks).
fn strict_plan_tags(plan: &TemplatePlan) -> Vec<OpTag> {
    plan.ops
        .iter()
        .map(|op| match *op {
            PlanOp::OpenNode { .. } => OpTag::OpenNode,
            PlanOp::CloseNode => OpTag::CloseNode,
            PlanOp::Leaf { .. } => OpTag::Leaf,
            PlanOp::Text { .. } => OpTag::Text,
            PlanOp::Slot { slot_idx, .. } => OpTag::Slot(slot_idx),
            PlanOp::OpenSlotNode { .. } => {
                panic!("unexpected OpenSlotNode in strict 1:1 StaticTemplate corpus")
            }
        })
        .collect()
}

#[test]
fn per_node_classify_and_static_template_lowering_exact_1to1_parity() {
    let corpus: &[(&str, TokenStream)] = &[
        ("bare_node", quote! { Node {} }),
        (
            "styled_static_tree",
            quote! {
                Node(class: "flex-col p-4") {
                    "Hello"
                    Text("World", class: "text-sm")
                    Text()
                    LeafNode(class: "h-1")
                    Node {}
                }
            },
        ),
        (
            "dynamic_mix",
            quote! {
                Node(class: "gap-2") {
                    Text("Count: {count}")
                    MyCard(title: "Plans") { Text("Inner") }
                    if visible { Text("On") } else { Text("Off") }
                    match state { 0 => Text("Zero"), _ => Text("Other") }
                    for item in items { Text("Row") }
                    { custom_view }
                }
            },
        ),
        (
            "childless_configured_and_qualified_and_nested_cfg",
            quote! {
                Text("First")
                Node(gap: 8.0)
                Node { #[cfg(test)] Text("Guarded") }
                LeafNode(test_id: "cfg-leaf")
                ::Node { Text("Qualified") }
            },
        ),
    ];

    for (name, ts) in corpus {
        let flat = FlatTokens::new(ts.clone(), false);
        let block = parse_view_body(&flat.src).expect("parse");
        let lowered = try_lower_block_template(&block, &flat, None)
            .expect("lower")
            .expect("lowered via template path");
        assert!(
            lowered.to_string().contains("StaticTemplate"),
            "corpus `{name}` must exercise StaticTemplate lowering"
        );

        let (macro_ops, macro_statics, macro_slots) = builder_op_tags(ts.clone());
        let plan = plan_of(&flat.src);
        assert_eq!(
            macro_ops,
            strict_plan_tags(&plan),
            "exact 1:1 op/slot parity on `{name}`"
        );
        assert_eq!(
            (macro_statics, macro_slots),
            (plan.static_count, plan.slot_count)
        );

        if *name == "styled_static_tree" {
            let pretty = r##"
                // Comment ignored by proc-macro FlatTokens
                Node(class: r#"flex-col p-4"#) {
                    "Hello"
                    Text(r#"World"#, class: "text-sm")
                    Text()
                    LeafNode(class: "h-1")
                    Node {}
                }
            "##;
            assert_eq!(
                plan.built_hash,
                plan_of(pretty).built_hash,
                "built_hash must match between FlatTokens and raw .rs source"
            );
        }
    }
}

#[test]
fn configured_open_slot_node_and_bypassed_blocks_contract_for_slice_4b() {
    let ts = quote! {
        Node(class: "p-2") {
            Node(gap: 8.0, class: "flex-row") {
                Text("Child A")
                LeafNode()
                Button(label: "Save")
            }
            Text("After")
        }
    };
    let flat = FlatTokens::new(ts.clone(), false);
    let plan = plan_of(&flat.src);
    assert_eq!((plan.static_count, plan.slot_count), (4, 2));
    assert!(matches!(
        plan.ops[0],
        PlanOp::OpenNode { static_idx: 0, .. }
    ));
    assert!(matches!(
        plan.ops[1],
        PlanOp::OpenSlotNode {
            slot_idx: 0,
            class_span: Some(_),
            ..
        }
    ));
    assert!(matches!(plan.ops[2], PlanOp::Text { static_idx: 1, .. }));
    assert!(matches!(plan.ops[3], PlanOp::Leaf { static_idx: 2, .. }));
    assert!(matches!(plan.ops[4], PlanOp::Slot { slot_idx: 1, .. }));
    assert!(matches!(plan.ops[5], PlanOp::CloseNode));
    assert!(matches!(plan.ops[6], PlanOp::Text { static_idx: 3, .. }));
    assert!(matches!(plan.ops[7], PlanOp::CloseNode));

    let (outer_ops, outer_statics, outer_slots) = builder_op_tags(ts);
    assert_eq!(
        outer_ops,
        vec![
            OpTag::OpenNode,
            OpTag::Slot(0),
            OpTag::Text,
            OpTag::CloseNode
        ]
    );
    assert_eq!((outer_statics, outer_slots), (2, 1));

    let inner_ts = quote! { Text("Child A") LeafNode() Button(label: "Save") };
    let inner_flat = FlatTokens::new(inner_ts.clone(), false);
    let (inner_ops, inner_statics, inner_slots) = builder_op_tags(inner_ts);
    let inner_plan = plan_of(&inner_flat.src);
    assert_eq!(inner_ops, strict_plan_tags(&inner_plan));
    assert_eq!(
        (inner_statics, inner_slots),
        (inner_plan.static_count, inner_plan.slot_count)
    );

    let cfg_ts = quote! { Text("First") #[cfg(test)] LeafNode() };
    let cfg_flat = FlatTokens::new(cfg_ts, false);
    let cfg_block = parse_view_body(&cfg_flat.src).expect("parse");
    assert!(
        try_lower_block_template(&cfg_block, &cfg_flat, None)
            .expect("lower")
            .is_none()
    );
    let cfg_plan = plan_of(&cfg_flat.src);
    assert_eq!(
        strict_plan_tags(&cfg_plan),
        vec![OpTag::Text, OpTag::Slot(0)]
    );

    let dyn_ts = quote! { Button(label: "A") Button(label: "B") };
    let dyn_flat = FlatTokens::new(dyn_ts, false);
    let dyn_block = parse_view_body(&dyn_flat.src).expect("parse");
    let dyn_lowered = try_lower_block_template(&dyn_block, &dyn_flat, None)
        .expect("lower")
        .expect("direct ViewFn");
    assert!(!dyn_lowered.to_string().contains("StaticTemplate"));
    let dyn_plan = plan_of(&dyn_flat.src);
    assert_eq!(
        strict_plan_tags(&dyn_plan),
        vec![OpTag::Slot(0), OpTag::Slot(1)]
    );
}

#[test]
fn view_syntax_xxh64_matches_nativeview_hash_across_lengths_and_seeds() {
    let data: Vec<u8> = (0..100usize).map(|i| (i * 37 + 11) as u8).collect();
    for &len in &[0usize, 1, 4, 15, 16, 31, 32, 33, 64, 100] {
        for &seed in &[0u64, 0x9E37_79B1, 0x9E37_79B1_85EB_CA87] {
            assert_eq!(
                nativeview_view_syntax::xxh64_oneshot(&data[..len], seed),
                nativeview_hash::xxh64(&data[..len], seed),
                "xxh64 mismatch at len={len}, seed={seed:#x}"
            );
        }
    }
}

#[test]
fn origins_mode_emits_unified_live_template_matching_walk_template_block_1to1() {
    let cases: &[(&str, TokenStream)] = &[
        (
            "open_slot_and_static_mix",
            quote! {
                Node(class: "p-2") {
                    Node(gap: 8.0, class: "flex-row") {
                        Text("Child A")
                        LeafNode()
                        Button(label: "Save")
                    }
                    Text("After")
                }
            },
        ),
        (
            "dynamic_only_block",
            quote! {
                Button(label: "A")
                Button(label: "B")
            },
        ),
        (
            "cfg_attributed_block",
            quote! {
                Text("First")
                #[cfg(test)]
                LeafNode()
            },
        ),
        (
            "nested_control_flow_and_component_children",
            quote! {
                Node(class: "gap-2") {
                    if show { Text("On") } else { Text("Off") }
                    Card(title: "Plans") {
                        Text("Inner")
                        Button(label: "Go")
                    }
                }
            },
        ),
    ];

    for (name, ts) in cases {
        let dev_flat = FlatTokens::new(ts.clone(), true);
        let dev_block = parse_view_body(&dev_flat.src).expect("parse dev");
        let plan = plan_of(&dev_flat.src);
        let dev_out = super::super::lower_block(&dev_block, &dev_flat, None)
            .expect("lower dev")
            .to_string();

        assert!(
            dev_out.contains("BuiltTemplate"),
            "dev `{name}` must emit BuiltTemplate: {dev_out}"
        );
        assert!(
            dev_out.contains("mount_live_template"),
            "dev `{name}` must call mount_live_template: {dev_out}"
        );
        assert!(
            dev_out.contains("place_here"),
            "dev `{name}` must anchor via origins::place_here(): {dev_out}"
        );
        let expected_hash = format!("built_hash : {}u64", plan.built_hash);
        let expected_statics = format!("static_count : {}u16", plan.static_count);
        let expected_slots = format!("slot_count : {}u16", plan.slot_count);
        assert!(
            dev_out.contains(&expected_hash),
            "dev `{name}` missing `{expected_hash}` in: {dev_out}"
        );
        assert!(
            dev_out.contains(&expected_statics),
            "dev `{name}` missing `{expected_statics}` in: {dev_out}"
        );
        assert!(
            dev_out.contains(&expected_slots),
            "dev `{name}` missing `{expected_slots}` in: {dev_out}"
        );

        if *name == "open_slot_and_static_mix" {
            assert!(
                dev_out.contains("BuiltOp :: OpenSlotNode"),
                "dev `{name}` must emit BuiltOp::OpenSlotNode: {dev_out}"
            );
            assert!(
                dev_out.contains("Node :: mount_open"),
                "dev `{name}` must invoke Node::mount_open: {dev_out}"
            );
        }

        // Release (`records == false`) MUST emit ZERO live-template / origin code!
        let rel_flat = FlatTokens::new(ts.clone(), false);
        let rel_block = parse_view_body(&rel_flat.src).expect("parse release");
        let rel_out = super::super::lower_block(&rel_block, &rel_flat, None)
            .expect("lower release")
            .to_string();
        for forbidden in [
            "BuiltTemplate",
            "BuiltOp",
            "mount_live_template",
            "place_here",
            "mount_open",
        ] {
            assert!(
                !rel_out.contains(forbidden),
                "release `{name}` must not emit `{forbidden}`: {rel_out}"
            );
        }
    }

    // Single unattributed `{expr}` must preserve its exact concrete type even under `records == true`.
    let expr_out = super::super::expand_view(quote! { { my_leaf } }, true).to_string();
    assert!(!expr_out.contains("BuiltTemplate") && expr_out.contains("my_leaf"));
}
