//! Tier-1 template patch semantics on the web backend, mirroring the native `DioxusSurface`
//! consumer.

use nve_components::tables::{DebugId, Layout, TextContent, Typography};
use nve_engine::{HotPatchMsg, StoreBackend};
use nve_store::{ChangeSet, Length, NodeId, NodeStore, Rgba};

use crate::WebBackend;

/// Text and attribute updates stay inside the `target_test_id` subtree, and attributes land in
/// the store through `nve_components::css` (no raw CSS appended to the element).
#[test]
fn template_patch_is_scoped_to_target_test_id_like_native() {
    let mut store = NodeStore::new();
    let mut changes = ChangeSet::default();
    let mut tx = store.tx();
    let (a, a_text, b, b_text) = (tx.create(), tx.create(), tx.create(), tx.create());
    tx.set_children(NodeId::ROOT, &[a, b]);
    tx.set_children(a, &[a_text]);
    tx.set_children(b, &[b_text]);
    tx.edit::<DebugId>(a).test_id("a");
    tx.edit::<DebugId>(b).test_id("b");
    tx.edit::<TextContent>(a_text).text("Same");
    tx.edit::<TextContent>(b_text).text("Same");
    tx.commit_into(&mut changes);
    let mut web = WebBackend::new();
    web.commit(&store, &changes).unwrap();

    web.apply_template_patch(
        &mut store,
        &HotPatchMsg::TemplatePatch {
            generation: 2,
            template_id: "ui.rs".into(),
            attr_updates: vec![
                ("padding-horizontal".into(), "6px".into()),
                ("color".into(), "red".into()),
            ],
            text_updates: vec![],
            target_test_id: Some("a".into()),
            node_path: vec![0],
            text_replacements: vec![("Same".into(), "Changed".into())],
        },
    );
    let text = |id| {
        store
            .try_row::<TextContent>(id)
            .map(|t| t.text().to_owned())
    };
    assert_eq!(text(a_text).as_deref(), Some("Changed"));
    assert_eq!(text(b_text).as_deref(), Some("Same"));
    let layout = store.try_row::<Layout>(a).unwrap();
    assert_eq!(
        (layout.padding_left(), layout.padding_right()),
        (Length::points(6.0), Length::points(6.0))
    );
    // NVE's palette `red` (not the browser's), exactly as a fresh native build stores it.
    assert_eq!(
        store.try_row::<Typography>(a).map(|t| t.color()),
        Some(Rgba(
            nve_components::css::parse_color("red").unwrap().to_u32()
        ))
    );
    assert!(
        store
            .try_row::<Layout>(b)
            .is_none_or(|l| l.padding_left() == Length::ZERO)
    );
    assert!(!web.render_html(&store).contains("padding-horizontal"));
}

/// An untargeted patch never applies attributes (no spraying over every node).
#[test]
fn untargeted_attribute_updates_are_ignored() {
    let mut store = NodeStore::new();
    let mut changes = ChangeSet::default();
    let mut tx = store.tx();
    let a = tx.create();
    tx.set_children(NodeId::ROOT, &[a]);
    tx.commit_into(&mut changes);
    let mut web = WebBackend::new();
    web.commit(&store, &changes).unwrap();
    let patched = web.apply_template_patch(
        &mut store,
        &HotPatchMsg::TemplatePatch {
            generation: 2,
            template_id: "ui.rs".into(),
            attr_updates: vec![("padding".into(), "9px".into())],
            text_updates: vec![],
            target_test_id: None,
            node_path: vec![],
            text_replacements: vec![],
        },
    );
    assert_eq!(patched, 0);
    assert!(
        store
            .try_row::<Layout>(a)
            .is_none_or(|l| l.padding_top() == Length::ZERO)
    );
}
