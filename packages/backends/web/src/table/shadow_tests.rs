use nativeview_store::NodeId;

use super::{fold_attr, tag_key, value_key, AttrWrite, CoreAttr, DomShadow, TextWrite, ABSENT, UNKNOWN};

const A: NodeId = NodeId::new(2, 0);
const A_NEXT_GEN: NodeId = NodeId::new(2, 1);

#[test]
fn keys_never_collide_with_sentinels() {
    for v in ["", "a", "nv-p", "0", "-1", "true"] {
        assert!(value_key(v) > UNKNOWN, "{v:?}");
    }
    assert_ne!(value_key(""), ABSENT);
    assert_eq!(tag_key("DIV"), tag_key("div"));
    assert_eq!(tag_key("svg"), value_key("svg"));
    let long = "x".repeat(80);
    assert_eq!(tag_key(&long.to_ascii_uppercase()), value_key(&long));
}

#[test]
fn created_element_writes_only_present_values_once() {
    let mut s = DomShadow::default();
    s.created(A, "div");
    assert!(s.tag_is(A, "DIV"));
    assert_eq!(s.attr(A, CoreAttr::Id, None), AttrWrite::Keep);
    assert_eq!(s.attr(A, CoreAttr::Id, Some("x")), AttrWrite::Set);
    assert_eq!(s.attr(A, CoreAttr::Id, Some("x")), AttrWrite::Keep);
    assert_eq!(s.attr(A, CoreAttr::Id, Some("y")), AttrWrite::Set);
    assert_eq!(s.attr(A, CoreAttr::Id, None), AttrWrite::Remove);
    // A present empty value (boolean attribute) differs from absence.
    assert_eq!(s.attr(A, CoreAttr::Disabled, Some("")), AttrWrite::Set);
    assert_eq!(s.attr(A, CoreAttr::Disabled, Some("")), AttrWrite::Keep);
    assert!(s.attr_is(A, CoreAttr::Disabled, Some("")));
    assert!(s.attr_is(A, CoreAttr::Id, None));
    assert!(!s.class(A, ""));
    assert!(s.class(A, "a nv-p"));
    assert!(!s.class(A, "a nv-p"));
    assert_eq!(s.inline_flags(A), Some((false, true)));
    assert!(s.class(A, "nv-i"));
    assert_eq!(s.inline_flags(A), Some((true, false)));
}

#[test]
fn unknown_rows_write_everything_once() {
    let mut s = DomShadow::default();
    // Never seen: unknown.
    assert_eq!(s.attr(A, CoreAttr::Slot, None), AttrWrite::Remove);
    assert_eq!(s.attr(A, CoreAttr::Slot, None), AttrWrite::Keep);
    s.adopted(A, "SPAN", Some(7));
    assert!(s.tag_is(A, "span"));
    assert_eq!(s.inline_flags(A), None);
    assert_eq!(s.ssr_inner_hash(A), Some(7));
    assert!(s.class(A, ""));
    assert_eq!(s.aria(A, 0, ABSENT), Some(u32::MAX));
    assert_eq!(s.aria(A, 0, ABSENT), None);
    assert_eq!(s.text(A, "same"), TextWrite::Canonicalize);
    assert_eq!(s.text(A, "same"), TextWrite::Keep);
    s.claim_ssr_inner(A);
    assert_eq!(s.ssr_inner_hash(A), None);
}

#[test]
fn text_transitions() {
    let mut s = DomShadow::default();
    s.created(A, "div");
    assert_eq!(s.text(A, ""), TextWrite::Keep);
    assert_eq!(s.text(A, "a"), TextWrite::Insert);
    assert_eq!(s.text(A, "a"), TextWrite::Keep);
    assert_eq!(s.text(A, "b"), TextWrite::Replace);
    assert_eq!(s.text(A, ""), TextWrite::Remove);
    assert_eq!(s.text(A, ""), TextWrite::Keep);
    s.text(A, "c");
    s.invalidate_text(A);
    assert_eq!(s.text(A, "c"), TextWrite::Canonicalize);
    // A retag moves the own text node into the fresh element; attributes start absent.
    s.attr(A, CoreAttr::TestId, Some("t"));
    s.retagged(A, "span");
    assert_eq!(s.text(A, "c"), TextWrite::Keep);
    assert!(s.attr_is(A, CoreAttr::TestId, None));
    assert!(s.tag_is(A, "span"));
}

#[test]
fn slot_reuse_and_removal_forget_state() {
    let mut s = DomShadow::default();
    s.created(A, "div");
    s.attr(A, CoreAttr::Id, Some("x"));
    // The next generation of the slot never inherits the old element's values.
    assert!(!s.attr_is(A_NEXT_GEN, CoreAttr::Id, Some("x")));
    assert!(!s.tag_is(A_NEXT_GEN, "div"));
    s.removed(A);
    assert!(!s.tag_is(A, "div"));
    assert_eq!(s.attr(A, CoreAttr::Id, Some("x")), AttrWrite::Set);
}

#[test]
fn plugin_writes_invalidate_core_values() {
    let mut s = DomShadow::default();
    s.created(A, "div");
    s.attr(A, CoreAttr::TabIndex, Some("0"));
    s.class(A, "c");
    let key = fold_attr(0, "aria-label", "x");
    assert_eq!(s.aria(A, 1 << 15, key), Some(0));
    s.invalidate_attr(A, "tabindex");
    s.invalidate_attr(A, "class");
    s.invalidate_attr(A, "aria-sort");
    assert_eq!(s.attr(A, CoreAttr::TabIndex, Some("0")), AttrWrite::Set);
    assert!(s.class(A, "c"));
    assert_eq!(s.aria(A, 1 << 15, key), None);
    s.invalidate_attr(A, "aria-busy");
    assert_eq!(s.aria(A, 1 << 15, key), Some(1 << 15 | 1 << 14));
    // Unknown nodes are ignored, never materialized.
    s.invalidate_attr(NodeId::new(9, 0), "id");
    assert!(!s.tag_is(NodeId::new(9, 0), "div"));
}

#[test]
fn aria_keys_are_order_and_pair_sensitive() {
    let ab = fold_attr(fold_attr(0, "a", "1"), "b", "2");
    let ba = fold_attr(fold_attr(0, "b", "2"), "a", "1");
    let swapped = fold_attr(fold_attr(0, "a", "2"), "b", "1");
    assert_ne!(ab, ba);
    assert_ne!(ab, swapped);
}
