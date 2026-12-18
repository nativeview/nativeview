//! `tw!` OpenType feature and vertical-align utilities: `font-variant-numeric` keywords,
//! `font-features-[…]`, `align-*`, their state patches, and the store roundtrip incl. clearing.

use nativeview_store::{ChangeSet, NodeId, NodeStore};
use nativeview_style::{tw, StyleEnv, ThemeValues, TypedStyle};
use nativeview_tables::font_settings::{FontFeature, FontFeatures, FontTag};
use nativeview_tables::tables::{register_core_tables, Typography, VerticalAlign};

fn resolve(spec: nativeview_style::StyleSpec) -> TypedStyle {
    spec.resolve(&ThemeValues::light(), &StyleEnv::default())
}

fn features(spec: nativeview_style::StyleSpec) -> FontFeatures {
    resolve(spec).text_ext_value().and_then(|e| e.font_features.clone()).expect("font features")
}

fn tags(f: &FontFeatures) -> Vec<(String, u32)> {
    f.as_slice().iter().map(|s| (s.tag.as_str().to_owned(), s.value)).collect()
}

#[test]
fn numeric_keywords_compose_and_opposites_replace() {
    let f = features(tw!("tabular-nums slashed-zero oldstyle-nums"));
    assert_eq!(tags(&f), [("onum".into(), 1), ("tnum".into(), 1), ("zero".into(), 1)]);
    let f = features(tw!("tabular-nums proportional-nums lining-nums oldstyle-nums"));
    assert_eq!(tags(&f), [("onum".into(), 1), ("pnum".into(), 1)]);
    let f = features(tw!("diagonal-fractions ordinal stacked-fractions normal-nums"));
    assert!(f.is_empty(), "normal-nums drops every numeric feature: {f:?}");
    let f = features(tw!("font-features-['ss01','cv02'_3] tabular-nums"));
    assert_eq!(tags(&f), [("cv02".into(), 3), ("ss01".into(), 1), ("tnum".into(), 1)]);
    // The builder API spells the same list.
    let built = TypedStyle::new().stylistic_set(1).character_variant(2, 3).tabular_nums();
    assert_eq!(built.text_ext_value().unwrap().font_features.as_ref(), Some(&f));
    // Out-of-range numbered features are ignored, not wrapped.
    let none = TypedStyle::new().stylistic_set(21).character_variant(0, 1);
    assert!(none.text_ext_value().and_then(|e| e.font_features.as_ref()).is_none());
    let caps = TypedStyle::new().all_small_caps();
    assert_eq!(
        caps.text_ext_value().unwrap().font_features.as_ref().unwrap().as_slice(),
        &[FontFeature::on(FontTag::C2SC), FontFeature::on(FontTag::SMCP)]
    );
}

#[test]
fn vertical_align_utilities_and_patches() {
    let s = resolve(tw!("align-super"));
    assert_eq!(s.text_ext_value().unwrap().vertical_align, Some(VerticalAlign::Super));
    assert_eq!(resolve(tw!("align-sub")).text_ext_value().unwrap().vertical_align, Some(VerticalAlign::Sub));
    let s = resolve(tw!("hover:align-super hover:tabular-nums md:align-sub"));
    assert_eq!(s.state_rules().len(), 1);
    assert_eq!(s.responsive_rules().len(), 1);
}

#[test]
fn features_and_alignment_round_trip_through_the_store_and_clear_when_dropped() {
    register_core_tables();
    let mut store = NodeStore::new();
    let mut changes = ChangeSet::default();
    let full = resolve(tw!("tabular-nums font-features-['ss02'] align-super"));
    let node = {
        let mut tx = store.tx();
        let n = tx.create();
        tx.set_children(NodeId::ROOT, &[n]);
        full.apply_initial_to_tx(&mut tx, n, None);
        tx.commit_into(&mut changes);
        n
    };
    let t = store.row::<Typography>(node);
    assert_eq!(t.vertical_align(), VerticalAlign::Super);
    assert!(t.is_font_features_explicit());
    let id = t.font_features();
    let view = store.resource::<FontFeatures>(id).expect("interned features");
    assert_eq!(
        view.iter().collect::<Vec<_>>(),
        [FontFeature::on(FontTag::stylistic_set(2).unwrap()), FontFeature::on(FontTag::TNUM)]
    );

    // `normal-nums` alone is an explicit empty list: it stops inheritance with no resource.
    let next = resolve(tw!("normal-nums"));
    let mut tx = store.tx();
    full.clear_diff_from(Some(&next), &mut tx, node, None);
    next.apply_to_tx_with_prev(Some(&full), &mut tx, node, None);
    tx.commit_into(&mut changes);
    let t = store.row::<Typography>(node);
    assert!(t.is_font_features_explicit());
    assert!(t.font_features().is_none());
    assert!(!t.is_vertical_align_explicit());

    // Dropping every feature utility clears the explicit bit (inherit again).
    let bare = resolve(tw!("italic"));
    let mut tx = store.tx();
    next.clear_diff_from(Some(&bare), &mut tx, node, None);
    bare.apply_to_tx_with_prev(Some(&next), &mut tx, node, None);
    tx.commit_into(&mut changes);
    assert!(!store.row::<Typography>(node).is_font_features_explicit());
}
