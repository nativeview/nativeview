//! AccessKit multi-run inline attributed paragraph tests:
//! - `Role::Paragraph` for paragraphs with semantic inline children (`Role::Link` with exact
//!   `inline_node_bounds` & `Action::Click`) vs `Role::Label` for formatting-only paragraphs (zero noise
//!   `GenericContainer`s).
//! - Incremental inline `{n}` update inside a 500-node tree with 100 paragraphs builds strictly
//!   **1** AccessKit node with **0** `diff_full_tree` fallbacks, while a line-wrap box resize
//!   correctly falls back to full diff.

use std::collections::HashMap;

use accesskit::{Action, Role};
use nativeview_accessibility::{A11yGeometryProvider, AccessKitTreeBridge};
use nativeview_engine::LayoutRect;
use nativeview_store::{ChangeSet, NodeId, NodeStore};
use nativeview_tables::tables::{Accessibility, AriaRole, TextContent, Typography};

#[derive(Default)]
struct MockInlineGeo {
    rects: HashMap<NodeId, LayoutRect>,
    inline_bounds: HashMap<(NodeId, NodeId), LayoutRect>,
    owners: HashMap<NodeId, NodeId>,
}

impl A11yGeometryProvider for MockInlineGeo {
    fn layout_rect(&self, id: NodeId) -> Option<LayoutRect> {
        self.rects.get(&id).copied()
    }

    fn inline_node_bounds(&self, paragraph_id: NodeId, inline_id: NodeId) -> Option<LayoutRect> {
        self.inline_bounds.get(&(paragraph_id, inline_id)).copied()
    }

    fn owner_paragraph(&self, id: NodeId) -> Option<NodeId> {
        self.owners.get(&id).copied()
    }
}

#[test]
fn paragraph_with_inline_link_emits_role_paragraph_and_flattens_formatting_wrappers() {
    let mut store = NodeStore::new();
    let mut changes = ChangeSet::default();

    let (para_with_link, link_node, para_plain_fmt) = {
        let mut tx = store.tx();
        let p1 = tx.create();
        let pre = tx.create();
        let b_wrap = tx.create();
        let link = tx.create();
        let link_txt = tx.create();

        let p2 = tx.create();
        let p2_a = tx.create();
        let p2_b = tx.create();

        tx.set_children(NodeId::ROOT, &[p1, p2]);
        tx.set_children(p1, &[pre, b_wrap]);
        tx.set_children(b_wrap, &[link]);
        tx.set_children(link, &[link_txt]);

        tx.edit::<TextContent>(p1).text("");
        tx.edit::<TextContent>(pre).text("Read ");
        tx.edit::<Typography>(b_wrap).font_weight(700);
        tx.edit::<Accessibility>(link).role(Some(AriaRole::Link));
        tx.edit::<TextContent>(link_txt).text("the docs");

        tx.set_children(p2, &[p2_a, p2_b]);
        tx.edit::<TextContent>(p2).text("");
        tx.edit::<TextContent>(p2_a).text("Hello ");
        tx.edit::<Typography>(p2_b).font_weight(700);
        tx.edit::<TextContent>(p2_b).text("world");

        tx.commit_into(&mut changes);
        (p1, link, p2)
    };

    let link_rect = LayoutRect {
        x: 60.0,
        y: 10.0,
        width: 72.0,
        height: 20.0,
    };
    let mut geo = MockInlineGeo {
        rects: HashMap::new(),
        inline_bounds: HashMap::new(),
        owners: HashMap::new(),
    };
    geo.rects.insert(
        NodeId::ROOT,
        LayoutRect {
            x: 0.0,
            y: 0.0,
            width: 400.0,
            height: 200.0,
        },
    );
    geo.rects.insert(
        para_with_link,
        LayoutRect {
            x: 10.0,
            y: 10.0,
            width: 300.0,
            height: 20.0,
        },
    );
    geo.rects.insert(
        para_plain_fmt,
        LayoutRect {
            x: 10.0,
            y: 40.0,
            width: 300.0,
            height: 20.0,
        },
    );
    geo.inline_bounds
        .insert((para_with_link, link_node), link_rect);
    geo.owners.insert(link_node, para_with_link);

    let mut bridge = AccessKitTreeBridge::new();
    let update = bridge.build_full_tree_update(&store, &geo, "Inline A11y");

    let by_id: HashMap<_, _> = update.nodes.iter().map(|(id, n)| (*id, n)).collect();
    let ak_p1 = bridge.encode_store_node_id(para_with_link);
    let ak_link = bridge.encode_store_node_id(link_node);
    let ak_p2 = bridge.encode_store_node_id(para_plain_fmt);

    let p1_node = by_id.get(&ak_p1).expect("p1 emitted");
    assert_eq!(p1_node.role(), Role::Paragraph);
    assert_eq!(p1_node.value(), Some("Read the docs"));
    assert_eq!(
        p1_node.children(),
        &[ak_link],
        "formatting wrappers (`pre`, `b`) must fold out, leaving only semantic `Role::Link`"
    );

    let link_ak = by_id.get(&ak_link).expect("inline link emitted");
    assert_eq!(link_ak.role(), Role::Link);
    assert_eq!(link_ak.label(), Some("the docs"));
    assert!(link_ak.supports_action(Action::Click));
    let bounds = link_ak.bounds().expect("inline link bounds");
    assert_eq!((bounds.x0, bounds.y0, bounds.x1, bounds.y1), (60.0, 10.0, 132.0, 30.0));

    let p2_node = by_id.get(&ak_p2).expect("p2 emitted");
    assert_eq!(p2_node.role(), Role::Label);
    assert_eq!(p2_node.value(), Some("Hello world"));
    assert!(
        p2_node.children().is_empty(),
        "formatting-only multi-run paragraph must emit 0 GenericContainer children"
    );
}

#[test]
fn inline_counter_update_in_500_node_tree_builds_strictly_one_accesskit_node() {
    let mut store = NodeStore::new();
    let mut changes = ChangeSet::default();
    let mut geo = MockInlineGeo {
        rects: HashMap::new(),
        inline_bounds: HashMap::new(),
        owners: HashMap::new(),
    };
    geo.rects.insert(
        NodeId::ROOT,
        LayoutRect {
            x: 0.0,
            y: 0.0,
            width: 500.0,
            height: 4000.0,
        },
    );

    // Build a 500-node tree: 100 multi-run paragraphs (each with 3 inline children = 400 nodes)
    // + 100 plain box siblings.
    let (target_para, target_counter) = {
        let mut tx = store.tx();
        let mut root_children = Vec::with_capacity(200);
        let mut chosen_para = NodeId::NULL;
        let mut chosen_counter = NodeId::NULL;
        for i in 0..100usize {
            let p = tx.create();
            let c0 = tx.create();
            let c1 = tx.create();
            let c2 = tx.create();
            tx.set_children(p, &[c0, c1, c2]);
            tx.edit::<TextContent>(p).text("");
            tx.edit::<TextContent>(c0).text("Item ");
            tx.edit::<TextContent>(c1).text("00");
            tx.edit::<TextContent>(c2).text(" pts");

            let rect = LayoutRect {
                x: 0.0,
                y: (i as f32) * 24.0,
                width: 300.0,
                height: 20.0,
            };
            geo.rects.insert(p, rect);
            geo.owners.insert(c0, p);
            geo.owners.insert(c1, p);
            geo.owners.insert(c2, p);
            root_children.push(p);

            let spacer = tx.create();
            geo.rects.insert(
                spacer,
                LayoutRect {
                    x: 0.0,
                    y: (i as f32) * 24.0 + 20.0,
                    width: 300.0,
                    height: 4.0,
                },
            );
            root_children.push(spacer);

            if i == 42 {
                chosen_para = p;
                chosen_counter = c1;
            }
        }
        tx.set_children(NodeId::ROOT, &root_children);
        tx.commit_into(&mut changes);
        (chosen_para, chosen_counter)
    };

    let mut bridge = AccessKitTreeBridge::new();
    let _ = bridge.build_full_tree_update(&store, &geo, "500-Node Tree");
    assert_eq!(bridge.last_sync_nodes_built(), 201); // ROOT + 100 paragraphs + 100 spacers

    // Tick `{n}` inside paragraph 42 (box rect unchanged) -> strictly 1 AccessKit node built!
    {
        let mut tx = store.tx();
        tx.edit::<TextContent>(target_counter).text("43");
        tx.commit_into(&mut changes);
    }
    let update = bridge
        .sync_changes(&store, &changes, &geo, "500-Node Tree", false)
        .expect("paragraph text changed");
    assert_eq!(
        bridge.last_sync_nodes_built(),
        1,
        "updating inline `{{n}}` in a 500-node tree must build strictly 1 AccessKit node (0 diff_full_tree fallbacks)"
    );
    assert_eq!(update.nodes.len(), 1);
    assert_eq!(update.nodes[0].0, bridge.encode_store_node_id(target_para));
    assert_eq!(update.nodes[0].1.value(), Some("Item 43 pts"));

    // Now simulate a line-wrap height change on `target_para`: targeted path detects rect delta
    // and falls back cleanly to full diff so shifted siblings update accurately.
    geo.rects.insert(
        target_para,
        LayoutRect {
            x: 0.0,
            y: 42.0 * 24.0,
            width: 300.0,
            height: 40.0,
        },
    );
    {
        let mut tx = store.tx();
        tx.edit::<TextContent>(target_counter).text("wrapped long value");
        tx.commit_into(&mut changes);
    }
    let resized = bridge
        .sync_changes(&store, &changes, &geo, "500-Node Tree", false)
        .expect("resized paragraph diff");
    assert_eq!(bridge.last_sync_nodes_built(), 201);
    assert!(!resized.nodes.is_empty());
}

#[test]
fn targeted_inline_update_refreshes_sibling_link_bounds_and_omits_aria_hidden_text() {
    let mut store = NodeStore::new();
    let mut changes = ChangeSet::default();

    let (para, prefix, hidden_span, link) = {
        let mut tx = store.tx();
        let p = tx.create();
        let pre = tx.create();
        let hid = tx.create();
        let a = tx.create();
        tx.set_children(NodeId::ROOT, &[p]);
        tx.set_children(p, &[pre, hid, a]);
        tx.edit::<TextContent>(p).text("");
        tx.edit::<TextContent>(pre).text("Hi ");
        tx.edit::<Accessibility>(hid).hidden(true);
        tx.edit::<TextContent>(hid).text("SECRET ");
        tx.edit::<Accessibility>(a).role(Some(AriaRole::Link));
        tx.edit::<TextContent>(a).text("Docs");
        tx.commit_into(&mut changes);
        (p, pre, hid, a)
    };

    struct GeoWithParaText {
        base: MockInlineGeo,
        para_text: HashMap<NodeId, String>,
    }
    impl A11yGeometryProvider for GeoWithParaText {
        fn layout_rect(&self, id: NodeId) -> Option<LayoutRect> {
            self.base.layout_rect(id)
        }
        fn inline_node_bounds(&self, p: NodeId, i: NodeId) -> Option<LayoutRect> {
            self.base.inline_node_bounds(p, i)
        }
        fn owner_paragraph(&self, id: NodeId) -> Option<NodeId> {
            self.base.owner_paragraph(id)
        }
        fn paragraph_text(&self, id: NodeId) -> Option<&str> {
            self.para_text.get(&id).map(String::as_str)
        }
    }

    let mut geo = GeoWithParaText {
        base: MockInlineGeo {
            rects: HashMap::from([
                (NodeId::ROOT, LayoutRect { x: 0.0, y: 0.0, width: 400.0, height: 100.0 }),
                (para, LayoutRect { x: 0.0, y: 0.0, width: 400.0, height: 24.0 }),
            ]),
            inline_bounds: HashMap::from([(
                (para, link),
                LayoutRect { x: 40.0, y: 0.0, width: 40.0, height: 24.0 },
            )]),
            owners: HashMap::from([(prefix, para), (hidden_span, para), (link, para)]),
        },
        para_text: HashMap::from([(para, "Hi SECRET Docs".to_owned())]),
    };

    let mut bridge = AccessKitTreeBridge::new();
    let initial = bridge.build_full_tree_update(&store, &geo, "A11y");
    let para_ak = bridge.encode_store_node_id(para);
    let link_ak = bridge.encode_store_node_id(link);
    let para_node = initial.nodes.iter().find(|(id, _)| *id == para_ak).unwrap().1.clone();
    assert_eq!(
        para_node.value(),
        Some("Hi Docs"),
        "aria-hidden inline span must never leak into paragraph accessible name"
    );

    // Mutate `prefix` while keeping `para`'s outer box rect unchanged, shifting sibling `link` right!
    geo.para_text.insert(para, "Longer prefix SECRET Docs".to_owned());
    geo.base.inline_bounds.insert(
        (para, link),
        LayoutRect { x: 140.0, y: 0.0, width: 40.0, height: 24.0 },
    );
    {
        let mut tx = store.tx();
        tx.edit::<TextContent>(prefix).text("Longer prefix ");
        tx.commit_into(&mut changes);
    }
    let update = bridge
        .sync_changes(&store, &changes, &geo, "A11y", false)
        .expect("targeted update");
    let updated_link = update
        .nodes
        .iter()
        .find(|(id, _)| *id == link_ak)
        .expect("sibling inline link must be refreshed on targeted paragraph update");
    let lb = updated_link.1.bounds().expect("updated link bounds");
    assert!((lb.x0 - 140.0).abs() < 0.5, "expected x0=140, got {lb:?}");
}

#[test]
fn toggling_aria_hidden_on_non_semantic_inline_wrapper_around_link_never_emits_dangling_child_id() {
    let mut store = NodeStore::new();
    let mut changes = ChangeSet::default();

    // Frame 1: `para(TextContent)` -> `wrapper(non-semantic inline span)` -> `link(Link)`
    let (para, wrapper, link) = {
        let mut tx = store.tx();
        let p = tx.create();
        let s = tx.create();
        let l = tx.create();
        tx.set_children(NodeId::ROOT, &[p]);
        tx.set_children(p, &[s]);
        tx.set_children(s, &[l]);
        tx.edit::<TextContent>(p).text("See ");
        tx.edit::<TextContent>(l).text("Docs");
        tx.edit::<Accessibility>(l).role(Some(AriaRole::Link));
        tx.commit_into(&mut changes);
        (p, s, l)
    };

    let mut geo = MockInlineGeo::default();
    geo.rects.insert(
        NodeId::ROOT,
        LayoutRect { x: 0.0, y: 0.0, width: 400.0, height: 100.0 },
    );
    geo.rects.insert(
        para,
        LayoutRect { x: 0.0, y: 0.0, width: 400.0, height: 24.0 },
    );
    geo.inline_bounds.insert(
        (para, link),
        LayoutRect { x: 40.0, y: 0.0, width: 48.0, height: 24.0 },
    );
    geo.owners.insert(wrapper, para);
    geo.owners.insert(link, para);

    let mut bridge = AccessKitTreeBridge::new();
    let init = bridge.build_full_tree_update(&store, &geo, "AriaHiddenToggle");
    let para_ak = bridge.encode_store_node_id(para);
    let link_ak = bridge.encode_store_node_id(link);

    // Maintain a strict client-side AccessKit node map simulating `accesskit_consumer::Tree`
    // (dropping unreachable subtrees on every update, exactly as AccessKit validates).
    let mut ak_nodes: HashMap<accesskit::NodeId, accesskit::Node> = HashMap::new();
    let apply_and_validate = |ak_nodes: &mut HashMap<accesskit::NodeId, accesskit::Node>,
                              root_id: accesskit::NodeId,
                              upd: &accesskit::TreeUpdate| {
        for (id, node) in &upd.nodes {
            ak_nodes.insert(*id, node.clone());
        }
        // Walk from root and verify EVERY referenced child exists in `ak_nodes`, then prune unreachable.
        let mut reachable = std::collections::HashSet::new();
        let mut stack = vec![root_id];
        while let Some(id) = stack.pop() {
            let node = ak_nodes
                .get(&id)
                .unwrap_or_else(|| panic!("dangling AccessKit child id {id:?} missing from TreeUpdate"));
            if reachable.insert(id) {
                for &cid in node.children() {
                    stack.push(cid);
                }
            }
        }
        ak_nodes.retain(|id, _| reachable.contains(id));
    };
    let root_ak = bridge.encode_store_node_id(NodeId::ROOT);
    apply_and_validate(&mut ak_nodes, root_ak, &init);
    assert!(ak_nodes[&para_ak].children().contains(&link_ak));

    // Frame 2: `wrapper` sets `aria-hidden: true` -> `link` must disappear from `para.children`.
    {
        let mut tx = store.tx();
        tx.edit::<Accessibility>(wrapper).hidden(true);
        tx.commit_into(&mut changes);
    }
    let upd2 = bridge
        .sync_changes(&store, &changes, &geo, "AriaHiddenToggle", false)
        .expect("Frame 2 update");
    apply_and_validate(&mut ak_nodes, root_ak, &upd2);
    assert!(
        !ak_nodes[&para_ak].children().contains(&link_ak),
        "Frame 2 must drop hidden inline link from paragraph children"
    );

    // Frame 3: `wrapper` sets `aria-hidden: false` -> `para.children` re-adds `link`, and `upd3`
    // MUST re-emit `link` in `upd3.nodes` (never leaving a dangling child id).
    {
        let mut tx = store.tx();
        tx.edit::<Accessibility>(wrapper).hidden(false);
        tx.commit_into(&mut changes);
    }
    let upd3 = bridge
        .sync_changes(&store, &changes, &geo, "AriaHiddenToggle", false)
        .expect("Frame 3 update");
    assert!(
        upd3.nodes.iter().any(|(id, _)| *id == link_ak),
        "Frame 3 must re-emit un-hidden inline link node"
    );
    apply_and_validate(&mut ak_nodes, root_ak, &upd3);
    assert!(ak_nodes[&para_ak].children().contains(&link_ak));
}

#[test]
fn borrowed_paragraph_text_inert_until_found_inline_and_button_accname() {
    use nativeview_tables::tables::Interaction;

    struct ParagraphTextGeo {
        rects: HashMap<NodeId, LayoutRect>,
        texts: HashMap<NodeId, String>,
    }

    impl A11yGeometryProvider for ParagraphTextGeo {
        fn layout_rect(&self, id: NodeId) -> Option<LayoutRect> {
            self.rects.get(&id).copied()
        }

        fn paragraph_text(&self, id: NodeId) -> Option<&str> {
            self.texts.get(&id).map(String::as_str)
        }
    }

    let mut store = NodeStore::new();
    let mut changes = ChangeSet::default();
    let (plain_para, inert_para, until_found_para, child_text_btn) = {
        let mut tx = store.tx();
        // 1. Plain inline paragraph served via borrowed `geo.paragraph_text()`.
        let p_plain = tx.create();
        let p_plain_span = tx.create();
        tx.edit::<TextContent>(p_plain).text("");
        tx.edit::<TextContent>(p_plain_span).text("Compiled paragraph");
        tx.set_children(p_plain, &[p_plain_span]);

        // 2. Paragraph with an `inert` inline span: must NOT use compiled `geo.paragraph_text()`.
        let p_inert = tx.create();
        let vis_a = tx.create();
        let inert_span = tx.create();
        tx.edit::<TextContent>(p_inert).text("");
        tx.edit::<TextContent>(vis_a).text("Keep ");
        tx.edit::<Interaction>(inert_span).inert(true);
        tx.edit::<TextContent>(inert_span).text("InertSecret");
        tx.set_children(p_inert, &[vis_a, inert_span]);

        // 3. Paragraph with an `until_found` inline span: must NOT use compiled `geo.paragraph_text()`.
        let p_uf = tx.create();
        let vis_b = tx.create();
        let uf_span = tx.create();
        tx.edit::<TextContent>(p_uf).text("");
        tx.edit::<TextContent>(vis_b).text("Visible ");
        tx.edit::<Accessibility>(uf_span).until_found(true);
        tx.edit::<TextContent>(uf_span).text("Collapsed");
        tx.set_children(p_uf, &[vis_b, uf_span]);

        // 4. Button with no explicit `aria-label` deriving its name from child `Text`.
        let btn = tx.create();
        let btn_lbl = tx.create();
        tx.edit::<Accessibility>(btn).role(Some(AriaRole::Button));
        tx.edit::<TextContent>(btn_lbl).text("Save changes");
        tx.set_children(btn, &[btn_lbl]);

        tx.set_children(NodeId::ROOT, &[p_plain, p_inert, p_uf, btn]);
        tx.commit_into(&mut changes);
        (p_plain, p_inert, p_uf, btn)
    };

    let mut geo = ParagraphTextGeo {
        rects: HashMap::new(),
        texts: HashMap::new(),
    };
    for (idx, nid) in [NodeId::ROOT, plain_para, inert_para, until_found_para, child_text_btn]
        .into_iter()
        .enumerate()
    {
        geo.rects.insert(
            nid,
            LayoutRect {
                x: 0.0,
                y: (idx as f32) * 30.0,
                width: 300.0,
                height: 24.0,
            },
        );
    }
    geo.texts
        .insert(plain_para, "Compiled paragraph".to_owned());
    geo.texts
        .insert(inert_para, "Keep InertSecret".to_owned());
    geo.texts
        .insert(until_found_para, "Visible Collapsed".to_owned());

    let mut bridge = AccessKitTreeBridge::new();
    let update = bridge.build_full_tree_update(&store, &geo, "AccNameRegression");
    let find = |id: NodeId| {
        let ak = bridge.encode_store_node_id(id);
        update.nodes.iter().find(|(n, _)| *n == ak).map(|(_, node)| node)
    };

    assert_eq!(
        find(plain_para).and_then(|n| n.value()),
        Some("Compiled paragraph"),
        "borrowed geo.paragraph_text() must be preserved, never discarded"
    );
    assert_eq!(
        find(inert_para).and_then(|n| n.value()),
        Some("Keep "),
        "inert inline descendant must bypass compiled paragraph fast path"
    );
    assert_eq!(
        find(until_found_para).and_then(|n| n.value()),
        Some("Visible "),
        "until_found inline descendant must bypass compiled paragraph fast path"
    );
    assert_eq!(
        find(child_text_btn).and_then(|n| n.label()),
        Some("Save changes"),
        "button labelled by child Text must expose computed accessible name"
    );
}
