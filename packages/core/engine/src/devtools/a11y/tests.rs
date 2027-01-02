use super::*;
use crate::semantics::StaticSemanticOracle;
use crate::{LayoutRect, Viewport};
use nativeview_tables::tables::Visibility;

#[test]
fn audit_uses_component_role_until_explicitly_overridden() {
    #[derive(nativeview_store::NvTable)]
    #[nv_table(name = "test.graphic", priority = 1, semantic_role = AriaRole::Image)]
    struct Graphic {
        #[effect(semantics)]
        value: bool,
    }

    nativeview_tables::tables::register_core_tables();
    let mut store = NodeStore::new();
    let (implicit, explicit) = {
        let mut tx = store.tx();
        let implicit = tx.create();
        let explicit = tx.create();
        for id in [implicit, explicit] {
            tx.append_child(NodeId::ROOT, id);
            tx.edit::<Graphic>(id).value(true);
        }
        tx.edit::<Accessibility>(explicit)
            .role(Some(AriaRole::Presentation));
        tx.commit_into(&mut nativeview_store::ChangeSet::default());
        (implicit, explicit)
    };
    let audit = compute_a11y_audit(&store, &DevToolsContext::noop(Viewport::default()));
    assert!(
        audit
            .nodes
            .iter()
            .any(|node| node.node_id == implicit && node.role == "img")
    );
    assert_eq!(
        audit
            .issues
            .iter()
            .filter(|issue| issue.code == "MISSING_NAME")
            .map(|issue| issue.node_id)
            .collect::<Vec<_>>(),
        vec![implicit],
    );
    assert!(
        !audit
            .nodes
            .iter()
            .any(|node| node.node_id == explicit && node.role == "img")
    );
}

/// Screen readers read everything in a button as its name, and stop nowhere in there.
#[test]
fn a_control_in_another_one_is_out_of_reach() {
    nativeview_tables::tables::register_core_tables();
    let mut store = NodeStore::new();
    let mut tx = store.tx();
    let mut node = |parent: NodeId, role: Option<AriaRole>, hears: bool, name: &str| {
        let id = tx.create();
        tx.append_child(parent, id);
        if role.is_some() || !name.is_empty() {
            tx.edit::<Accessibility>(id).role(role).label(name);
        }
        if hears {
            tx.edit::<Interaction>(id).listen(InteractionEvent::Press);
        }
        id
    };
    // It hears of presses to stop them, and by that is a button.
    let around = node(NodeId::ROOT, None, true, "");
    let inner = node(around, None, false, "");
    let field = node(inner, Some(AriaRole::TextBox), false, "Deal");
    let more = node(around, Some(AriaRole::Checkbox), true, "Signed");
    // The same, and it says so.
    let wrapper = node(NodeId::ROOT, Some(AriaRole::Presentation), true, "");
    let open = node(wrapper, Some(AriaRole::TextBox), false, "Deal");
    // A line of a tree can be pressed and has controls.
    let line = node(NodeId::ROOT, Some(AriaRole::TreeItem), true, "Harbour");
    let check = node(line, Some(AriaRole::Checkbox), true, "Signed");
    let picture = node(check, Some(AriaRole::Image), false, "Tick");
    // Nobody ignores what can take the focus.
    let focused = node(NodeId::ROOT, Some(AriaRole::Presentation), true, "");
    let lost = node(focused, Some(AriaRole::Link), true, "Open");
    tx.edit::<Interaction>(focused).focusable(true);
    tx.commit_into(&mut nativeview_store::ChangeSet::default());

    let hidden: Vec<_> = [around, inner, field, more, wrapper, open, line, check, lost].map(|id| hidden_by(&store, id)).to_vec();
    assert_eq!(hidden, [None, Some(around), Some(around), Some(around), None, None, None, None, Some(focused)]);
    let audit = compute_a11y_audit(&store, &DevToolsContext::noop(Viewport::default()));
    let of = |code: &str| audit.issues.iter().filter(|issue| issue.code == code).map(|issue| issue.node_id).collect::<Vec<_>>();
    assert_eq!(of("HIDES_CONTROL"), [around, focused], "once each, and no picture");
    assert_eq!(hidden_by(&store, picture), Some(check));
    assert!(!of("MISSING_NAME").contains(&wrapper), "it is no control");
}

#[test]
fn wcag_contrast_black_on_white_is_21() {
    let ratio = wcag_contrast_ratio(Rgba::BLACK, Rgba::WHITE);
    assert!((ratio - 21.0).abs() < 0.05, "expected ~21.0, got {ratio}");
    let low = wcag_contrast_ratio(Rgba::new(170, 170, 170, 255), Rgba::WHITE);
    assert!(low < 4.5, "expected < 4.5, got {low}");
}

#[test]
fn audit_flags_missing_name_low_contrast_small_target_and_heading_skip() {
    nativeview_tables::tables::register_core_tables();
    let mut store = NodeStore::new();
    let mut changes = nativeview_store::ChangeSet::default();
    let btn_id;
    let h3_id;
    let txt_id;
    {
        let mut tx = store.tx();
        tx.edit::<Visual>(NodeId::ROOT).background(Rgba::WHITE);

        // Unlabeled small button
        btn_id = tx.create();
        tx.append_child(NodeId::ROOT, btn_id);
        tx.edit::<Accessibility>(btn_id)
            .role(Some(AriaRole::Button));
        tx.edit::<Interaction>(btn_id).focusable(true);

        // Heading h1 -> h3 skip
        let h1 = tx.create();
        tx.append_child(NodeId::ROOT, h1);
        tx.edit::<Accessibility>(h1)
            .role(Some(AriaRole::Heading))
            .level(Some(1))
            .label("Title");

        h3_id = tx.create();
        tx.append_child(NodeId::ROOT, h3_id);
        tx.edit::<Accessibility>(h3_id)
            .role(Some(AriaRole::Heading))
            .level(Some(3))
            .label("Sub");

        // Low-contrast text (#bbb on #fff)
        txt_id = tx.create();
        tx.append_child(NodeId::ROOT, txt_id);
        tx.edit::<TextContent>(txt_id).text("Faint copy");
        tx.edit::<Typography>(txt_id)
            .color(Rgba::new(187, 187, 187, 255));
        tx.commit_into(&mut changes);
    }

    let ctx = DevToolsContext {
        layout_of: &move |id| {
            if id == btn_id {
                Some(LayoutRect {
                    x: 0.0,
                    y: 0.0,
                    width: 16.0,
                    height: 16.0,
                })
            } else {
                None
            }
        },
        ..DevToolsContext::noop(Viewport::default())
    };

    let audit = compute_a11y_audit(&store, &ctx);
    assert!(
        audit
            .issues
            .iter()
            .any(|i| i.node_id == btn_id && i.code == "MISSING_NAME")
    );
    let small = audit
        .issues
        .iter()
        .find(|i| i.node_id == btn_id && i.code == "SMALL_TOUCH_TARGET")
        .expect("16x16 button is too small");
    assert!(small.message.contains("16×16pt"), "{}", small.message);
    assert!(
        small
            .message
            .contains("`.hit_outset(4.0)` or `hit-outset-1`"),
        "{}",
        small.message
    );
    assert!(
        audit
            .issues
            .iter()
            .any(|i| i.node_id == h3_id && i.code == "HEADING_SKIP")
    );
    assert!(
        audit
            .issues
            .iter()
            .any(|i| i.node_id == txt_id && i.code == "LOW_CONTRAST")
    );
    assert!(audit.error_count >= 2);
    assert!(audit.warning_count >= 2);
    assert!(
        audit
            .nodes
            .iter()
            .any(|n| n.node_id == h3_id && n.role == "heading")
    );

    let dark_background = DevToolsContext {
        background_of: &|_, id| (id == NodeId::ROOT).then_some(Rgba::rgb(0, 0, 0)),
        ..ctx
    };
    let audit = compute_a11y_audit(&store, &dark_background);
    assert!(
        !audit
            .issues
            .iter()
            .any(|i| i.node_id == txt_id && i.code == "LOW_CONTRAST")
    );
}

#[test]
fn small_target_counts_the_hit_outset_and_suggests_one() {
    assert_eq!(small_target_message(24.0, 24.0, HitOutset::ZERO), None);
    assert_eq!(small_target_message(16.0, 16.0, HitOutset::all(4.0)), None);
    assert_eq!(
        small_target_message(16.0, 40.0, HitOutset::xy(4.0, 0.0)),
        None
    );
    let partial = small_target_message(16.0, 16.0, HitOutset::all(2.0)).expect("still small");
    assert!(
        partial.contains("16×16pt with a 20×20pt hit area"),
        "{partial}"
    );
    assert!(
        partial.contains("`.hit_outset(4.0)` or `hit-outset-1`"),
        "{partial}"
    );
    let tiny = small_target_message(10.0, 30.0, HitOutset::ZERO).expect("narrow");
    assert!(
        tiny.contains("`.hit_outset(7.0)` or `hit-outset-2`"),
        "{tiny}"
    );
    // A one-sided outset that leaves the other axis short still reports.
    assert!(small_target_message(16.0, 16.0, HitOutset::xy(4.0, 0.0)).is_some());
}

/// A rule (`@media`, `@container`, a state) can hide or show a node that its own row does not.
#[test]
fn the_audit_judges_what_the_cascade_shows() {
    struct Rules {
        gone: NodeId,
        clear: NodeId,
        unseen: NodeId,
        shown: NodeId,
    }
    impl SemanticStyleOracle for Rules {
        fn is_display_none(&self, store: &NodeStore, id: NodeId) -> bool {
            id == self.gone || (id != self.shown && StaticSemanticOracle.is_display_none(store, id))
        }
        fn opacity(&self, store: &NodeStore, id: NodeId) -> f32 {
            if id == self.clear { 0.0 } else { StaticSemanticOracle.opacity(store, id) }
        }
        fn visibility(&self, store: &NodeStore, id: NodeId) -> Visibility {
            if id == self.unseen { Visibility::Hidden } else { StaticSemanticOracle.visibility(store, id) }
        }
    }
    nativeview_tables::tables::register_core_tables();
    let mut store = NodeStore::new();
    let mut tx = store.tx();
    let [gone, clear, unseen, shown, plain] = std::array::from_fn(|_| {
        let id = tx.create();
        tx.append_child(NodeId::ROOT, id);
        tx.edit::<Accessibility>(id).role(Some(AriaRole::Button));
        id
    });
    tx.edit::<nativeview_tables::tables::Layout>(shown).display(nativeview_tables::tables::Display::None);
    tx.commit_into(&mut nativeview_store::ChangeSet::default());
    let unnamed = |styles: &dyn SemanticStyleOracle| {
        let ctx = DevToolsContext { styles, ..DevToolsContext::noop(Viewport::default()) };
        let mut nodes: Vec<NodeId> = compute_a11y_audit(&store, &ctx)
            .issues
            .iter()
            .filter(|issue| issue.code == "MISSING_NAME")
            .map(|issue| issue.node_id)
            .collect();
        nodes.sort_unstable();
        nodes
    };
    assert_eq!(unnamed(&StaticSemanticOracle), [gone, clear, unseen, plain]);
    assert_eq!(unnamed(&Rules { gone, clear, unseen, shown }), [shown, plain]);
}

#[test]
fn small_inline_link_is_not_exempt_when_sibling_prose_is_hidden_by_rule() {
    use nativeview_tables::tables::{Display, Layout};

    struct SiblingRule {
        hidden_display: Option<NodeId>,
        hidden_vis: Option<NodeId>,
        visible_vis: Option<NodeId>,
        zero_opacity: Option<NodeId>,
        revealed_display: Option<NodeId>,
    }
    impl SemanticStyleOracle for SiblingRule {
        fn is_display_none(&self, store: &NodeStore, id: NodeId) -> bool {
            if Some(id) == self.hidden_display {
                return true;
            }
            if Some(id) == self.revealed_display {
                return false;
            }
            StaticSemanticOracle.is_display_none(store, id)
        }
        fn visibility(&self, store: &NodeStore, id: NodeId) -> Visibility {
            if Some(id) == self.hidden_vis {
                Visibility::Hidden
            } else if Some(id) == self.visible_vis {
                Visibility::Visible
            } else {
                StaticSemanticOracle.visibility(store, id)
            }
        }
        fn opacity(&self, store: &NodeStore, id: NodeId) -> f32 {
            if Some(id) == self.zero_opacity {
                0.0
            } else {
                StaticSemanticOracle.opacity(store, id)
            }
        }
    }

    nativeview_tables::tables::register_core_tables();
    let mut store = NodeStore::new();
    let (parent, prose, link) = {
        let mut tx = store.tx();
        let parent = tx.create();
        let prose = tx.create();
        let link = tx.create();
        tx.append_child(NodeId::ROOT, parent);
        tx.append_child(parent, prose);
        tx.append_child(parent, link);
        tx.edit::<TextContent>(prose).text("Read more in ");
        tx.edit::<Layout>(link).display(Display::Inline);
        tx.edit::<Accessibility>(link)
            .role(Some(AriaRole::Link))
            .label("docs");
        tx.edit::<Interaction>(link).focusable(true);
        tx.commit_into(&mut nativeview_store::ChangeSet::default());
        (parent, prose, link)
    };

    let has_small_warning = |store: &NodeStore, styles: &dyn SemanticStyleOracle| {
        let ctx = DevToolsContext {
            styles,
            layout_of: &move |id| {
                (id == link).then_some(LayoutRect {
                    x: 0.0,
                    y: 0.0,
                    width: 16.0,
                    height: 16.0,
                })
            },
            ..DevToolsContext::noop(Viewport::default())
        };
        compute_a11y_audit(store, &ctx)
            .issues
            .iter()
            .any(|i| i.node_id == link && i.code == "SMALL_TOUCH_TARGET")
    };

    // Visible sibling prose exempts the inline link.
    assert!(is_inline_prose_link(&store, &StaticSemanticOracle, link, Some(AriaRole::Link)));
    assert!(!has_small_warning(&store, &StaticSemanticOracle));

    // Sibling prose hidden via display: none, visibility: hidden, inherited visibility: hidden, or
    // opacity: 0.0 leaves the link standing alone and must trigger SMALL_TOUCH_TARGET.
    let cases = [
        SiblingRule { hidden_display: Some(prose), hidden_vis: None, visible_vis: None, zero_opacity: None, revealed_display: None },
        SiblingRule { hidden_display: None, hidden_vis: Some(prose), visible_vis: None, zero_opacity: None, revealed_display: None },
        SiblingRule { hidden_display: None, hidden_vis: Some(parent), visible_vis: Some(link), zero_opacity: None, revealed_display: None },
        SiblingRule { hidden_display: None, hidden_vis: None, visible_vis: None, zero_opacity: Some(prose), revealed_display: None },
    ];
    for rule in &cases {
        assert!(!is_inline_prose_link(&store, rule, link, Some(AriaRole::Link)));
        assert!(has_small_warning(&store, rule));
    }

    // Base display: none on prose revealed by an active rule counts as shown again.
    {
        let mut tx = store.tx();
        tx.edit::<Layout>(prose).display(Display::None);
        tx.commit_into(&mut nativeview_store::ChangeSet::default());
    }
    assert!(!is_inline_prose_link(&store, &StaticSemanticOracle, link, Some(AriaRole::Link)));
    assert!(has_small_warning(&store, &StaticSemanticOracle));
    let revealed = SiblingRule {
        hidden_display: None,
        hidden_vis: None,
        visible_vis: None,
        zero_opacity: None,
        revealed_display: Some(prose),
    };
    assert!(is_inline_prose_link(&store, &revealed, link, Some(AriaRole::Link)));
    assert!(!has_small_warning(&store, &revealed));
}

#[test]
fn missing_name_ignores_descendant_text_hidden_by_rule() {
    use nativeview_tables::tables::{Display, Layout};

    struct NameRule {
        hidden_display: Option<NodeId>,
        hidden_vis: Option<NodeId>,
        visible_vis: Option<NodeId>,
        revealed_display: Option<NodeId>,
    }
    impl SemanticStyleOracle for NameRule {
        fn is_display_none(&self, store: &NodeStore, id: NodeId) -> bool {
            if Some(id) == self.hidden_display {
                return true;
            }
            if Some(id) == self.revealed_display {
                return false;
            }
            StaticSemanticOracle.is_display_none(store, id)
        }
        fn visibility(&self, store: &NodeStore, id: NodeId) -> Visibility {
            if Some(id) == self.hidden_vis {
                Visibility::Hidden
            } else if Some(id) == self.visible_vis {
                Visibility::Visible
            } else {
                StaticSemanticOracle.visibility(store, id)
            }
        }
    }

    nativeview_tables::tables::register_core_tables();
    let mut store = NodeStore::new();
    let (btn, wrap, text) = {
        let mut tx = store.tx();
        let btn = tx.create();
        let wrap = tx.create();
        let text = tx.create();
        tx.append_child(NodeId::ROOT, btn);
        tx.append_child(btn, wrap);
        tx.append_child(wrap, text);
        tx.edit::<Accessibility>(btn).role(Some(AriaRole::Button));
        tx.edit::<TextContent>(text).text("Save");
        tx.commit_into(&mut nativeview_store::ChangeSet::default());
        (btn, wrap, text)
    };

    let missing_name = |store: &NodeStore, styles: &dyn SemanticStyleOracle| {
        let ctx = DevToolsContext { styles, ..DevToolsContext::noop(Viewport::default()) };
        compute_a11y_audit(store, &ctx)
            .issues
            .iter()
            .any(|i| i.node_id == btn && i.code == "MISSING_NAME")
    };

    assert!(!missing_name(&store, &StaticSemanticOracle));
    assert!(missing_name(&store, &NameRule { hidden_display: Some(text), hidden_vis: None, visible_vis: None, revealed_display: None }));
    assert!(missing_name(&store, &NameRule { hidden_display: Some(wrap), hidden_vis: None, visible_vis: None, revealed_display: None }));
    assert!(missing_name(&store, &NameRule { hidden_display: None, hidden_vis: Some(wrap), visible_vis: None, revealed_display: None }));
    assert!(!missing_name(&store, &NameRule { hidden_display: None, hidden_vis: Some(wrap), visible_vis: Some(text), revealed_display: None }));

    {
        let mut tx = store.tx();
        tx.edit::<Layout>(wrap).display(Display::None);
        tx.commit_into(&mut nativeview_store::ChangeSet::default());
    }
    assert!(missing_name(&store, &StaticSemanticOracle));
    assert!(!missing_name(&store, &NameRule { hidden_display: None, hidden_vis: None, visible_vis: None, revealed_display: Some(wrap) }));
}
