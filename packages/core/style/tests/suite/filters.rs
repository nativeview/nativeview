//! `filter` / `backdrop-filter` styles: builders, store writes, state rules relative to the base
//! list, merge, restyle clears, and the `none` list.

use nativeview_abi::ColorRgba;
use nativeview_store::{ChangeSet, FlatResource, NodeId, NodeStore, ResourceId};
use nativeview_style::{Filter, FilterList, TypedStyle};
use nativeview_tables::filter::FilterListRes;
use nativeview_tables::rules::StyleRules;
use nativeview_tables::tables::{register_core_tables, Responsive, Visual};

fn store_with(style: &TypedStyle) -> (NodeStore, NodeId) {
    register_core_tables();
    let mut store = NodeStore::new();
    let mut changes = ChangeSet::default();
    let mut tx = store.tx();
    let node = tx.create();
    tx.set_children(NodeId::ROOT, &[node]);
    style.apply_to_tx(&mut tx, node);
    tx.commit_into(&mut changes);
    (store, node)
}

fn list_of(store: &NodeStore, id: ResourceId) -> Option<FilterList> {
    store.resource::<FilterListRes>(id).map(|v| v.functions())
}

fn rule_lists(style: &TypedStyle) -> Vec<(Option<FilterList>, Option<FilterList>)> {
    let (store, node) = store_with(style);
    let rules = store.resource::<StyleRules>(store.row::<Responsive>(node).style_rules()).expect("rules");
    rules
        .iter()
        .map(|rv| {
            let p = rv.patch;
            let get = |f| p.get_res_id(f).map(|id| list_of(&store, id).unwrap_or_default());
            (get(Visual::FILTER), get(Visual::BACKDROP_FILTER))
        })
        .collect()
}

#[test]
fn builders_upsert_in_slot_order() {
    let s = TypedStyle::new().sepia(1.0).blur(4.0).drop_shadow(0.0, 2.0, 3.0, ColorRgba::BLACK).blur(6.0);
    let kinds: Vec<_> = s.filter_value().unwrap().as_slice().iter().map(Filter::kind).collect();
    use nativeview_tables::filter::FilterKind::*;
    assert_eq!(kinds, [Blur, Sepia, DropShadow]);
    assert_eq!(s.filter_value().unwrap().as_slice()[0], Filter::Blur(6.0));
    let b = TypedStyle::new().backdrop_saturate(1.8).backdrop_blur(16.0).backdrop_opacity(0.5);
    assert_eq!(
        b.backdrop_filter_value().unwrap().as_slice(),
        &[Filter::Blur(16.0), Filter::Opacity(0.5), Filter::Saturate(1.8)]
    );
    // Content opacity filter is distinct from the layer opacity.
    let o = TypedStyle::new().filter_opacity(0.3).opacity(0.9);
    assert_eq!(o.filter_value().unwrap().as_slice(), &[Filter::Opacity(0.3)]);
    assert_eq!(o.style().opacity, 0.9);
}

#[test]
fn styles_write_visual_resources_and_none_clears() {
    let style = TypedStyle::new().grayscale(1.0).hue_rotate(90.0).backdrop_blur(12.0);
    let (store, node) = store_with(&style);
    let v = store.row::<Visual>(node);
    assert_eq!(list_of(&store, v.filter()).unwrap().as_slice(), &[Filter::Grayscale(1.0), Filter::HueRotate(90.0)]);
    let backdrop = store.resource::<FilterListRes>(v.backdrop_filter()).unwrap();
    assert_eq!(backdrop.functions().as_slice(), &[Filter::Blur(12.0)]);
    assert_eq!(backdrop.stages().len(), 1);

    let (store, node) = store_with(&TypedStyle::new().filter(FilterList::NONE).opacity(0.5));
    assert!(store.row::<Visual>(node).filter().is_none());
}

#[test]
fn restyle_drops_and_replaces_lists() {
    let before = TypedStyle::new().blur(4.0).backdrop_blur(8.0);
    let after = TypedStyle::new().saturate(2.0);
    let (mut store, node) = store_with(&before);
    let mut changes = ChangeSet::default();
    let mut tx = store.tx();
    before.clear_diff_from(Some(&after), &mut tx, node, None);
    after.apply_to_tx_with_prev(Some(&before), &mut tx, node, None);
    tx.commit_into(&mut changes);
    let v = store.row::<Visual>(node);
    assert_eq!(list_of(&store, v.filter()).unwrap().as_slice(), &[Filter::Saturate(2.0)]);
    assert!(v.backdrop_filter().is_none(), "dropped backdrop list must clear");

    // Removing every filter property clears both fields.
    let none = TypedStyle::new().opacity(0.4);
    let mut tx = store.tx();
    after.clear_diff_from(Some(&none), &mut tx, node, None);
    none.apply_to_tx_with_prev(Some(&after), &mut tx, node, None);
    tx.commit_into(&mut changes);
    assert!(store.row::<Visual>(node).filter().is_none());
}

#[test]
fn merge_overlays_whole_lists() {
    let base = TypedStyle::new().blur(4.0).sepia(1.0);
    let merged = base.clone().merged(&TypedStyle::new().invert(1.0));
    assert_eq!(merged.filter_value().unwrap().as_slice(), &[Filter::Invert(1.0)]);
    let kept = base.clone().merged(&TypedStyle::new().opacity(0.5));
    assert_eq!(kept.filter_value(), base.filter_value());
}

#[test]
fn state_rules_edit_the_base_list() {
    // `blur-sm hover:grayscale`: hover keeps the base blur and adds grayscale after it.
    let style = TypedStyle::new().blur(8.0).on_hover_with(|p| p.grayscale(1.0));
    let lists = rule_lists(&style);
    assert_eq!(lists[0].0.unwrap().as_slice(), &[Filter::Blur(8.0), Filter::Grayscale(1.0)]);
    assert_eq!(lists[0].1, None, "the rule leaves the backdrop untouched");
    // The base list is a prefix of the hover list: they interpolate (padding rule).
    let base = *style.filter_value().unwrap();
    assert!(base.interpolates_with(&lists[0].0.unwrap()));

    // Builder order does not matter: a base set after the rule still applies.
    let late = TypedStyle::new().on_hover_with(|p| p.blur(2.0)).saturate(3.0);
    assert_eq!(rule_lists(&late)[0].0.unwrap().as_slice(), &[Filter::Blur(2.0), Filter::Saturate(3.0)]);

    // A whole list on a rule replaces the base list; an empty list clears it.
    let replace = TypedStyle::new().blur(8.0).on_hover_with(|p| p.filter([Filter::Invert(1.0)]));
    assert_eq!(rule_lists(&replace)[0].0.unwrap().as_slice(), &[Filter::Invert(1.0)]);
    let clear = TypedStyle::new().blur(8.0).on_hover_with(|p| p.filter(FilterList::NONE));
    assert_eq!(rule_lists(&clear)[0].0, Some(FilterList::NONE));

}

#[test]
fn filter_resource_is_validated_on_ingress() {
    let mut words = Vec::new();
    assert!(FilterListRes(FilterList::from([Filter::Blur(1.0)])).write_words(&mut words));
    assert!(FilterListRes::validate(&words));
}
