use super::*;
use crate::{LayoutRect, Viewport};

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
