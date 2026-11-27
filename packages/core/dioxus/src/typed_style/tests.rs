//! `TypedStyle` text fields: declared-ness is a mask, never an alpha / size sentinel.

use nve_abi::ColorRgba;
use nve_components::tables::Typography;
use nve_store::{ChangeSet, NodeId, NodeStore, Rgba};

use super::TypedStyle;

fn node_with(style: &TypedStyle) -> (NodeStore, NodeId) {
    let mut store = NodeStore::new();
    let mut tx = store.tx();
    let node = tx.create();
    tx.set_children(NodeId::ROOT, &[node]);
    style.apply_to_tx(&mut tx, node);
    tx.commit_into(&mut ChangeSet::default());
    (store, node)
}

fn typography(store: &NodeStore, node: NodeId) -> (u32, Rgba, f32) {
    let t = store.try_row::<Typography>(node).expect("Typography row");
    (t.set(), t.color(), t.font_size())
}

#[test]
fn explicit_transparent_text_color_is_applied_not_treated_as_unset() {
    let (store, node) = node_with(&TypedStyle::new().color(ColorRgba::TRANSPARENT));
    let (set, color, _) = typography(&store, node);
    assert_eq!(set & Typography::SET_COLOR, Typography::SET_COLOR, "transparent is a declared color");
    assert_eq!(set & Typography::SET_FONT_SIZE, 0, "size stays inherited");
    assert_eq!(color, Rgba(ColorRgba::TRANSPARENT.to_u32()));
}

#[test]
fn surface_only_style_declares_no_text_fields() {
    let (store, node) = node_with(&TypedStyle::new().bg(ColorRgba::rgb(10, 20, 30)));
    assert!(store.try_row::<Typography>(node).is_none_or(|t| t.set() == 0));
}

#[test]
fn clearing_drops_exactly_the_fields_the_next_style_no_longer_declares() {
    let before = TypedStyle::new().color(ColorRgba::TRANSPARENT).font_size(13.0);
    let after = TypedStyle::new().font_size(13.0);
    let (mut store, node) = node_with(&before);
    let mut tx = store.tx();
    before.clear_diff_from(Some(&after), &mut tx, node);
    after.apply_to_tx(&mut tx, node);
    tx.commit_into(&mut ChangeSet::default());
    let (set, color, size) = typography(&store, node);
    assert_eq!(set & Typography::SET_COLOR, 0, "transparent color was declared before, so it is cleared");
    assert_eq!(set & Typography::SET_FONT_SIZE, Typography::SET_FONT_SIZE);
    assert_eq!((color, size), (Rgba::BLACK, 13.0), "cleared color restores the row default");

    // A transparent color declared in `next` keeps its bit (it is not "unset").
    let (mut store, node) = node_with(&before);
    let next = TypedStyle::new().color(ColorRgba::TRANSPARENT);
    let mut tx = store.tx();
    before.clear_diff_from(Some(&next), &mut tx, node);
    next.apply_to_tx(&mut tx, node);
    tx.commit_into(&mut ChangeSet::default());
    let (set, _, size) = typography(&store, node);
    assert_eq!(set & (Typography::SET_COLOR | Typography::SET_FONT_SIZE), Typography::SET_COLOR);
    assert_eq!(size, 16.0, "cleared size restores the row default");
}
