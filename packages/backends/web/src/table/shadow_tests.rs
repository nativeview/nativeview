use nativeview_store::NodeId;

use crate::aria::ALL_ACCESSIBILITY_ATTRS;
use super::{plugin_owns, AttrWrite, CoreAttr, DomShadow, TextWrite, ABSENT, UNKNOWN};

fn aria_idx(name: &str) -> usize {
    ALL_ACCESSIBILITY_ATTRS
        .iter()
        .position(|&a| a == name)
        .expect("known ARIA attribute")
}

const A: NodeId = NodeId::new(2, 0);
const A_NEXT_GEN: NodeId = NodeId::new(2, 1);
const SVG: &str = "http://www.w3.org/2000/svg";

fn shadow() -> DomShadow {
    DomShadow::new(0x5eed)
}

#[test]
fn keys_never_collide_with_sentinels_and_depend_on_the_seed() {
    let s = shadow();
    for v in ["", "a", "nv-p", "0", "-1", "true"] {
        assert!(s.key(v.as_bytes()) > UNKNOWN, "{v:?}");
    }
    assert_ne!(s.opt_key(Some("")), ABSENT);
    assert_ne!(s.key(b"same text"), DomShadow::new(1).key(b"same text"));
}

#[test]
fn tag_keys_fold_case_and_namespace() {
    let s = shadow();
    assert_eq!(s.tag_key(None, "DIV"), s.tag_key(None, "div"));
    assert_ne!(s.tag_key(None, "a"), s.tag_key(Some(SVG), "a"));
    let long = "x".repeat(80);
    assert_eq!(s.tag_key(None, &long.to_ascii_uppercase()), s.tag_key(None, &long));
}

#[test]
fn created_element_writes_only_present_values_once() {
    let mut s = shadow();
    s.created(A, s.tag_key(None, "div"));
    assert!(s.tag_is(A, s.tag_key(None, "DIV")));
    assert!(!s.tag_is(A, s.tag_key(Some(SVG), "div")));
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
    assert_eq!(s.class(A, ""), AttrWrite::Keep);
    assert_eq!(s.class(A, "a nv-p"), AttrWrite::Set);
    assert_eq!(s.class(A, "a nv-p"), AttrWrite::Keep);
    assert_eq!(s.inline_flags(A), Some((false, true)));
    assert_eq!(s.class(A, "nv-i"), AttrWrite::Set);
    assert_eq!(s.inline_flags(A), Some((true, false)));
    // No classes left: the attribute goes.
    assert_eq!(s.class(A, ""), AttrWrite::Remove);
}

#[test]
fn unknown_rows_write_everything_once() {
    let mut s = shadow();
    // Never seen: unknown.
    assert_eq!(s.attr(A, CoreAttr::Slot, None), AttrWrite::Remove);
    assert_eq!(s.attr(A, CoreAttr::Slot, None), AttrWrite::Keep);
    s.adopted(A, s.tag_key(None, "SPAN"), Some(7));
    assert!(s.tag_is(A, s.tag_key(None, "span")));
    assert_eq!(s.inline_flags(A), None);
    assert_eq!(s.ssr_inner_hash(A), Some(7));
    assert_eq!(s.class(A, ""), AttrWrite::Remove);
    // Every ARIA attribute may be there until written once.
    assert_eq!(s.aria_present(A).count_ones() as usize, super::ARIA_N);
    assert!(s.aria_attr(A, 15, Some("label")));
    assert!(!s.aria_attr(A, 15, Some("label")));
    assert!(s.aria_attr(A, 0, None));
    assert!(!s.aria_attr(A, 0, None));
    assert_eq!(s.text(A, "same"), TextWrite::Canonicalize);
    assert_eq!(s.text(A, "same"), TextWrite::Keep);
    s.claim_ssr_inner(A);
    assert_eq!(s.ssr_inner_hash(A), None);
}

#[test]
fn aria_keys_are_per_attribute_and_allocated_on_demand() {
    let mut s = shadow();
    s.created(A, s.tag_key(None, "div"));
    assert_eq!(s.aria_present(A), 0);
    assert!(!s.aria_attr(A, 3, None), "absent stays absent without a slot");
    assert!(s.aria_attr(A, 0, Some("button")));
    assert!(s.aria_attr(A, 15, Some("Save")));
    assert_eq!(s.aria_present(A), 1 | 1 << 15);
    // Changing one attribute leaves the other's key alone.
    assert!(s.aria_attr(A, 15, Some("Saved")));
    assert!(!s.aria_attr(A, 0, Some("button")));
    assert!(s.aria_attr(A, 0, None));
    assert_eq!(s.aria_present(A), 1 << 15);
    // A removed node returns its slot; the next row reuses it with absent keys.
    s.removed(A);
    let b = NodeId::new(3, 0);
    s.created(b, s.tag_key(None, "div"));
    assert!(s.aria_attr(b, 1, Some("2")));
    assert_eq!(s.aria.len(), 1);
    assert_eq!(s.aria_present(b), 1 << 1);
}

#[test]
fn text_transitions() {
    let mut s = shadow();
    s.created(A, s.tag_key(None, "div"));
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
    s.aria_attr(A, 15, Some("l"));
    s.retagged(A, s.tag_key(None, "span"));
    assert_eq!(s.text(A, "c"), TextWrite::Keep);
    assert!(s.attr_is(A, CoreAttr::TestId, None));
    assert_eq!(s.aria_present(A), 0);
    assert!(s.tag_is(A, s.tag_key(None, "span")));
}

#[test]
fn slot_reuse_and_removal_forget_state() {
    let mut s = shadow();
    s.created(A, s.tag_key(None, "div"));
    s.attr(A, CoreAttr::Id, Some("x"));
    // The next generation of the slot never inherits the old element's values.
    assert!(!s.attr_is(A_NEXT_GEN, CoreAttr::Id, Some("x")));
    assert!(!s.tag_is(A_NEXT_GEN, s.tag_key(None, "div")));
    s.removed(A);
    assert!(!s.tag_is(A, s.tag_key(None, "div")));
    assert_eq!(s.attr(A, CoreAttr::Id, Some("x")), AttrWrite::Set);
}

#[test]
fn plugin_writes_invalidate_and_releases_queue_a_core_resync() {
    let mut s = shadow();
    s.created(A, s.tag_key(None, "div"));
    s.attr(A, CoreAttr::TabIndex, Some("0"));
    s.class(A, "c");
    let label_idx = aria_idx("aria-label");
    let busy_idx = aria_idx("aria-busy");
    s.aria_attr(A, label_idx, Some("x"));
    // `setAttribute` lowercases HTML names: a plugin's `TabIndex` is the core's `tabindex`.
    s.invalidate_attr(A, "TabIndex");
    s.invalidate_attr(A, "class");
    s.invalidate_attr(A, "aria-sort");
    assert_eq!(s.attr(A, CoreAttr::TabIndex, Some("0")), AttrWrite::Set);
    assert_eq!(s.class(A, "c"), AttrWrite::Set);
    assert!(!s.aria_attr(A, label_idx, Some("x")));
    s.invalidate_attr(A, "ARIA-BUSY");
    assert_eq!(s.aria_present(A), (1u32 << label_idx) | (1u32 << busy_idx));
    assert!(s.take_resync().is_empty());
    s.release_attr(A, "data-slot");
    s.release_attr(A, "Data-Slot");
    s.release_attr(A, "data-plugin-only");
    assert_eq!(s.take_resync(), vec![A]);
    assert_eq!(s.attr(A, CoreAttr::Slot, None), AttrWrite::Remove);
    // Unknown nodes are ignored, never materialized.
    s.invalidate_attr(NodeId::new(9, 0), "id");
    s.release_attr(NodeId::new(9, 0), "id");
    assert!(s.take_resync().is_empty());
}

#[test]
fn plugin_ownership_is_case_insensitive() {
    let attrs = vec![("TabIndex".to_owned(), "5".to_owned()), ("slot".to_owned(), "s".to_owned())];
    assert!(plugin_owns(&attrs, "tabindex"));
    assert!(plugin_owns(&attrs, "SLOT"));
    assert!(!plugin_owns(&attrs, "id"));
}

#[test]
fn dir_attr_transitions_and_plugin_ownership_precedence() {
    let mut s = shadow();
    s.created(A, s.tag_key(None, "div"));
    // Inherit (None) -> no write; Rtl -> Set; unchanged Rtl -> Keep; Ltr -> Set; Inherit -> Remove.
    assert_eq!(s.attr(A, CoreAttr::Dir, None), AttrWrite::Keep);
    assert_eq!(s.attr(A, CoreAttr::Dir, Some("rtl")), AttrWrite::Set);
    assert_eq!(s.attr(A, CoreAttr::Dir, Some("rtl")), AttrWrite::Keep);
    assert!(s.attr_is(A, CoreAttr::Dir, Some("rtl")));
    assert_eq!(s.attr(A, CoreAttr::Dir, Some("ltr")), AttrWrite::Set);
    assert_eq!(s.attr(A, CoreAttr::Dir, None), AttrWrite::Remove);
    assert_eq!(s.attr(A, CoreAttr::Dir, None), AttrWrite::Keep);

    // Plugin-owned `dir` takes case-insensitive precedence and releasing queues a core re-sync.
    let plugin_attrs = vec![("DIR".to_owned(), "auto".to_owned())];
    assert!(plugin_owns(&plugin_attrs, CoreAttr::Dir.name()));
    assert_eq!(s.attr(A, CoreAttr::Dir, Some("rtl")), AttrWrite::Set);
    s.invalidate_attr(A, "DIR");
    assert_eq!(s.attr(A, CoreAttr::Dir, Some("rtl")), AttrWrite::Set);
    s.release_attr(A, "dir");
    assert_eq!(s.take_resync(), vec![A]);
    assert_eq!(s.attr(A, CoreAttr::Dir, None), AttrWrite::Remove);
}

#[test]
fn adopted_seeded_skips_matching_and_absent_attrs_while_removing_stale_ones() {
    let mut s = shadow();
    s.adopted_seeded(A, s.tag_key(None, "IMG"), None);
    s.seed_adopted_attr(A, "data-nv-id", "2", false);
    s.seed_adopted_attr(A, "data-nv-root", "", false);
    s.seed_adopted_attr(A, "class", "nv-a nv-b", false);
    s.seed_adopted_attr(A, "id", "hero", false);
    s.seed_adopted_attr(A, "data-testid", "stale-tid", false);
    s.seed_adopted_attr(A, "aria-label", "Hero", false);
    s.seed_adopted_attr(A, "role", "img", false);
    s.seed_adopted_attr(A, "src", "/img/hero.webp", false);
    s.seed_adopted_attr(A, "width", "800", false);
    s.seed_adopted_attr(A, "open", "", false);

    // Matching core & class attrs produce no DOM writes; absent core attrs are NOT removed.
    assert_eq!(s.class(A, "nv-a nv-b"), AttrWrite::Keep);
    assert_eq!(s.attr(A, CoreAttr::Id, Some("hero")), AttrWrite::Keep);
    assert_eq!(s.attr(A, CoreAttr::Style, None), AttrWrite::Keep);
    assert_eq!(s.attr(A, CoreAttr::Slot, None), AttrWrite::Keep);
    // Stale seeded attr is removed when store has None; changed attr is updated.
    assert_eq!(s.attr(A, CoreAttr::TestId, None), AttrWrite::Remove);
    assert_eq!(s.attr(A, CoreAttr::Id, Some("hero-2")), AttrWrite::Set);

    // Only seeded ARIA attrs are marked present; matching ones skip writes, stale ones remove.
    let label_idx = aria_idx("aria-label");
    let role_idx = aria_idx("role");
    let busy_idx = aria_idx("aria-busy");
    assert_eq!(s.aria_present(A), (1u32 << label_idx) | (1u32 << role_idx));
    assert!(!s.aria_attr(A, label_idx, Some("Hero")));
    assert!(!s.aria_attr(A, busy_idx, None));
    assert!(s.aria_attr(A, role_idx, None));

    // Plugin SSR attrs match once (one-shot), mismatch writes, and `open` is never skipped.
    assert!(s.take_matching_ssr_attr(A, "src", "/img/hero.webp"));
    assert!(!s.take_matching_ssr_attr(A, "src", "/img/hero.webp"));
    assert!(!s.take_matching_ssr_attr(A, "width", "640"));
    assert!(!s.take_matching_ssr_attr(A, "open", ""));
    assert!(!s.take_matching_ssr_attr(A, "data-nv-id", "2"));

    // Own text still canonicalizes once on adopted elements.
    assert_eq!(s.text(A, "caption"), TextWrite::Canonicalize);
    assert_eq!(s.text(A, "caption"), TextWrite::Keep);

    // `clear_ssr_attrs` drops any remaining unconsumed plugin SSR records.
    s.seed_adopted_attr(A, "alt", "Hero", false);
    s.clear_ssr_attrs();
    assert!(!s.take_matching_ssr_attr(A, "alt", "Hero"));
}

#[test]
fn sync_data_attrs_sets_updates_and_removes_stale_custom_data_attributes() {
    let mut s = shadow();
    s.created(A, s.tag_key(None, "div"));

    // Initial write sets both keys.
    let mut sets = Vec::new();
    let mut removes = Vec::new();
    s.sync_data_attrs(
        A,
        [("state", "open"), ("tone", "brand")].into_iter(),
        |k, v| sets.push((k.to_owned(), v.to_owned())),
        |k| removes.push(k.to_owned()),
    );
    assert_eq!(
        sets,
        vec![
            ("data-state".to_owned(), "open".to_owned()),
            ("data-tone".to_owned(), "brand".to_owned()),
        ]
    );
    assert!(removes.is_empty());

    // Unchanged commit performs zero DOM writes and zero removals.
    sets.clear();
    s.sync_data_attrs(
        A,
        [("state", "open"), ("tone", "brand")].into_iter(),
        |k, v| sets.push((k.to_owned(), v.to_owned())),
        |k| removes.push(k.to_owned()),
    );
    assert!(sets.is_empty());
    assert!(removes.is_empty());

    // Updating `state` and dropping `tone` writes only `data-state` and removes `data-tone`.
    s.sync_data_attrs(
        A,
        [("state", "closed")].into_iter(),
        |k, v| sets.push((k.to_owned(), v.to_owned())),
        |k| removes.push(k.to_owned()),
    );
    assert_eq!(sets, vec![("data-state".to_owned(), "closed".to_owned())]);
    assert_eq!(removes, vec!["data-tone".to_owned()]);

    // Clearing `Responsive::selector_meta` (empty iterator) removes all remaining keys.
    sets.clear();
    removes.clear();
    s.sync_data_attrs(
        A,
        std::iter::empty(),
        |k, v| sets.push((k.to_owned(), v.to_owned())),
        |k| removes.push(k.to_owned()),
    );
    assert!(sets.is_empty());
    assert_eq!(removes, vec!["data-state".to_owned()]);

    // Adopted SSR custom data-* attributes are also cleaned up when detached.
    s.adopted_seeded(A, s.tag_key(None, "div"), None);
    s.seed_adopted_attr(A, "data-state", "open", false);
    removes.clear();
    s.sync_data_attrs(
        A,
        std::iter::empty(),
        |_, _| {},
        |k| removes.push(k.to_owned()),
    );
    assert_eq!(removes, vec!["data-state".to_owned()]);
}

#[test]
fn thirty_second_aria_attribute_mask_does_not_overflow_or_panic() {
    assert_eq!(ALL_ACCESSIBILITY_ATTRS.len(), 32);
    // `AriaKeys::filled(UNKNOWN)` must produce a full 32-bit mask without shifting u32 overflow.
    let filled = super::AriaKeys::filled(UNKNOWN);
    assert_eq!(filled.present, u32::MAX);
    let empty = super::AriaKeys::filled(ABSENT);
    assert_eq!(empty.present, 0);

    let mut s = shadow();
    s.created(A, s.tag_key(None, "button"));
    let rev_idx = aria_idx("reversed");
    assert_eq!(rev_idx, 31, "reversed occupies the 32nd bit (index 31)");
    assert!(s.aria_attr(A, rev_idx, Some("")));
    assert_eq!(s.aria_present(A), 1u32 << 31);
    assert!(!s.aria_attr(A, rev_idx, Some("")));
    assert!(s.aria_attr(A, rev_idx, None));
    assert_eq!(s.aria_present(A), 0);

    let ks_idx = aria_idx("aria-keyshortcuts");
    assert_eq!(ks_idx, 22, "aria-keyshortcuts occupies index 22");
    assert!(s.aria_attr(A, ks_idx, Some("Control+K")));
    assert_eq!(s.aria_present(A), 1u32 << 22);
    assert!(!s.aria_attr(A, ks_idx, Some("Control+K")));
    assert!(s.aria_attr(A, ks_idx, None));
    assert_eq!(s.aria_present(A), 0);
}

#[test]
fn hydration_identity_survives_plugin_attribute_and_inner_claim_until_commit_end() {
    let mut s = shadow();
    s.adopted_seeded(A, s.tag_key(None, "DIV"), Some(0x1234));
    assert!(s.is_hydrating(A));
    assert!(!s.is_hydrating(A_NEXT_GEN));
    s.seed_adopted_attr(A, "title", "sample", false);
    assert!(s.take_matching_ssr_attr(A, "title", "sample"));
    assert!(s.is_hydrating(A));
    // Claiming SSR inner HTML clears `ssr_attrs`/`ssr_inner` but MUST preserve `is_hydrating(A)`
    // so subsequent plugins in the same hydration commit still skip entry animations.
    s.claim_ssr_inner(A);
    assert!(s.is_hydrating(A));
    s.clear_ssr_attrs();
    assert!(!s.is_hydrating(A));
}
