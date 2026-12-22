//! `tw!` list marker utilities: `list-none|disc|decimal|[<style>]`, `list-inside|outside`, the
//! `marker:` variant (marker colors), responsive list patches, and the store roundtrip incl.
//! clearing fields a restyle drops.

use nativeview_abi::ColorRgba;
use nativeview_store::{ChangeSet, NodeId, NodeStore, Rgba};
use nativeview_style::{tw, StyleEnv, ThemeValues, TypedStyle};
use nativeview_tables::tables::{
    register_core_tables, ListStylePosition, ListStyleType, Typography,
};

fn resolve(spec: nativeview_style::StyleSpec) -> TypedStyle {
    spec.resolve(&ThemeValues::light(), &StyleEnv::default())
}

#[test]
fn list_utilities_set_type_position_and_marker_color() {
    let s = resolve(tw!("list-decimal list-inside marker:text-red-500"));
    let l = s.text_ext_value().expect("list style");
    assert_eq!(l.list_kind, Some(ListStyleType::Decimal));
    assert_eq!(l.list_position, Some(ListStylePosition::Inside));
    assert_eq!(l.marker_color, Some(ColorRgba::rgb(0xef, 0x44, 0x44)));
    assert_eq!(l.marker, None);

    for (spec, kind) in [
        (tw!("list-none"), ListStyleType::None),
        (tw!("list-disc"), ListStyleType::Disc),
        (tw!("list-[upper-roman]"), ListStyleType::UpperRoman),
        (tw!("list-[lower-latin]"), ListStyleType::LowerAlpha),
        (tw!("list-[decimal-leading-zero]"), ListStyleType::DecimalLeadingZero),
        (tw!("list-[circle]"), ListStyleType::Circle),
    ] {
        assert_eq!(resolve(spec).text_ext_value().and_then(|l| l.list_kind), Some(kind));
    }
    assert_eq!(
        resolve(tw!("list-outside")).text_ext_value().and_then(|l| l.list_position),
        Some(ListStylePosition::Outside)
    );
    assert!(resolve(tw!("p-2")).text_ext_value().is_none());
}

#[test]
fn list_utilities_work_in_responsive_and_state_patches() {
    let s = resolve(tw!("list-disc md:list-decimal md:list-inside hover:marker:text-blue-500"));
    assert_eq!(s.text_ext_value().and_then(|l| l.list_kind), Some(ListStyleType::Disc));
    assert_eq!(s.responsive_rules().len(), 1);
    assert_eq!(s.state_rules().len(), 1);
}

#[test]
fn list_style_round_trips_through_the_store_and_clears_dropped_fields() {
    register_core_tables();
    let mut store = NodeStore::new();
    let mut changes = ChangeSet::default();
    let full = resolve(tw!("list-[lower-roman] list-inside marker:text-emerald-600"))
        .list_marker("Step {n}: ");
    let node = {
        let mut tx = store.tx();
        let n = tx.create();
        tx.set_children(NodeId::ROOT, &[n]);
        full.apply_initial_to_tx(&mut tx, n, None);
        tx.commit_into(&mut changes);
        n
    };
    let t = store.row::<Typography>(node);
    assert_eq!(t.list_style_type(), ListStyleType::LowerRoman);
    assert_eq!(t.list_style_position(), ListStylePosition::Inside);
    assert_eq!(store.text_res(t.list_marker()), "Step {n}: ");
    assert_eq!(t.marker_color(), Some(Rgba::from(ColorRgba::rgb(0x05, 0x96, 0x69))));

    // Restyle to only `list-disc`: the other three fields clear back to inherited.
    let next = resolve(tw!("list-disc"));
    let mut tx = store.tx();
    full.clear_diff_from(Some(&next), &mut tx, node, None);
    next.apply_to_tx_with_prev(Some(&full), &mut tx, node, None);
    tx.commit_into(&mut changes);
    let t = store.row::<Typography>(node);
    assert_eq!(t.list_style_type(), ListStyleType::Disc);
    assert!(t.is_list_style_type_explicit());
    assert!(!t.is_list_style_position_explicit());
    assert!(!t.is_list_marker_explicit());
    assert!(!t.is_marker_color_explicit());
}
