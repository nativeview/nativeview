//! `tw!` filter utilities: Tailwind v4 scales, arbitrary values, `backdrop-*`, `filter-none`,
//! slot order independent of class order, state variants that extend the base list, and
//! `transition-filter`.

use nativeview_store::{ChangeSet, NodeId, NodeStore, Rgba};
use nativeview_style::{tw, Filter, FilterList, StyleEnv, ThemeValues, TransitionTarget, TypedStyle};
use nativeview_tables::filter::FilterListRes;
use nativeview_tables::rules::StyleRules;
use nativeview_tables::tables::{register_core_tables, Responsive, Visual};

fn resolve(spec: nativeview_style::StyleSpec) -> TypedStyle {
    spec.resolve(&ThemeValues::light(), &StyleEnv::default())
}

fn filter(spec: nativeview_style::StyleSpec) -> Vec<Filter> {
    resolve(spec).filter_value().map(|l| l.as_slice().to_vec()).unwrap_or_default()
}

fn backdrop(spec: nativeview_style::StyleSpec) -> Vec<Filter> {
    resolve(spec).backdrop_filter_value().map(|l| l.as_slice().to_vec()).unwrap_or_default()
}

#[test]
fn tailwind_v4_scales() {
    assert_eq!(filter(tw!("blur-xs")), [Filter::Blur(4.0)]);
    assert_eq!(filter(tw!("blur-sm")), [Filter::Blur(8.0)]);
    assert_eq!(filter(tw!("blur-md")), [Filter::Blur(12.0)]);
    assert_eq!(filter(tw!("blur-lg")), [Filter::Blur(16.0)]);
    assert_eq!(filter(tw!("blur-xl")), [Filter::Blur(24.0)]);
    assert_eq!(filter(tw!("blur-2xl")), [Filter::Blur(40.0)]);
    assert_eq!(filter(tw!("blur-3xl")), [Filter::Blur(64.0)]);
    assert_eq!(filter(tw!("blur-none")), [Filter::Blur(0.0)]);
    assert_eq!(filter(tw!("blur-[3px]")), [Filter::Blur(3.0)]);
    assert_eq!(filter(tw!("brightness-50")), [Filter::Brightness(0.5)]);
    assert_eq!(filter(tw!("brightness-[1.75]")), [Filter::Brightness(1.75)]);
    assert_eq!(filter(tw!("contrast-125")), [Filter::Contrast(1.25)]);
    assert_eq!(filter(tw!("contrast-[150%]")), [Filter::Contrast(1.5)]);
    assert_eq!(filter(tw!("grayscale")), [Filter::Grayscale(1.0)]);
    assert_eq!(filter(tw!("grayscale-0")), [Filter::Grayscale(0.0)]);
    assert_eq!(filter(tw!("grayscale-50")), [Filter::Grayscale(0.5)]);
    assert_eq!(filter(tw!("hue-rotate-90")), [Filter::HueRotate(90.0)]);
    assert_eq!(filter(tw!("-hue-rotate-15")), [Filter::HueRotate(-15.0)]);
    assert_eq!(filter(tw!("hue-rotate-[0.5turn]")), [Filter::HueRotate(180.0)]);
    assert_eq!(filter(tw!("invert")), [Filter::Invert(1.0)]);
    assert_eq!(filter(tw!("invert-25")), [Filter::Invert(0.25)]);
    assert_eq!(filter(tw!("saturate-150")), [Filter::Saturate(1.5)]);
    assert_eq!(filter(tw!("sepia")), [Filter::Sepia(1.0)]);
    assert_eq!(filter(tw!("sepia-[0.3]")), [Filter::Sepia(0.3)]);
    assert_eq!(
        filter(tw!("drop-shadow-lg")),
        [Filter::DropShadow { x: 0.0, y: 4.0, blur: 4.0, spread: 0.0, color: Rgba::new(0, 0, 0, 38) }]
    );
    assert_eq!(
        filter(tw!("drop-shadow-none")),
        [Filter::DropShadow { x: 0.0, y: 0.0, blur: 0.0, spread: 0.0, color: Rgba::TRANSPARENT }]
    );
    assert_eq!(resolve(tw!("filter-none")).filter_value(), Some(&FilterList::NONE));
}

#[test]
fn backdrop_utilities() {
    assert_eq!(
        backdrop(tw!("backdrop-saturate-150 backdrop-blur-md backdrop-opacity-50")),
        [Filter::Blur(12.0), Filter::Opacity(0.5), Filter::Saturate(1.5)]
    );
    assert_eq!(backdrop(tw!("backdrop-grayscale backdrop-invert backdrop-sepia-50 backdrop-hue-rotate-30 backdrop-brightness-75 backdrop-contrast-150")), [
        Filter::Brightness(0.75),
        Filter::Contrast(1.5),
        Filter::Grayscale(1.0),
        Filter::HueRotate(30.0),
        Filter::Invert(1.0),
        Filter::Sepia(0.5),
    ]);
    assert_eq!(resolve(tw!("backdrop-filter-none")).backdrop_filter_value(), Some(&FilterList::NONE));
    // `opacity-*` stays the layer opacity, never a filter.
    let s = resolve(tw!("opacity-50"));
    assert!(s.filter_value().is_none());
    assert_eq!(s.style().opacity, 0.5);
}

#[test]
fn class_order_does_not_change_the_list() {
    assert_eq!(filter(tw!("sepia blur-sm hue-rotate-90")), filter(tw!("hue-rotate-90 blur-sm sepia")));
    assert_eq!(filter(tw!("blur-sm blur-lg")), [Filter::Blur(16.0)], "the last utility of a slot wins");
}

#[test]
fn variants_extend_the_base_list_and_write_the_store() {
    register_core_tables();
    let style = resolve(tw!("blur-sm hover:grayscale transition-filter duration-300"));
    assert_eq!(style.motion_style().unwrap().target, Some(TransitionTarget::Filter));
    let mut store = NodeStore::new();
    let mut tx = store.tx();
    let n = tx.create();
    tx.set_children(NodeId::ROOT, &[n]);
    style.apply_to_tx(&mut tx, n);
    tx.commit_into(&mut ChangeSet::default());
    let base = store.resource::<FilterListRes>(store.row::<Visual>(n).filter()).unwrap().functions();
    assert_eq!(base.as_slice(), &[Filter::Blur(8.0)]);
    let rules = store.resource::<StyleRules>(store.row::<Responsive>(n).style_rules()).unwrap();
    let patch = rules.iter().next().unwrap().patch;
    let hover = store.resource::<FilterListRes>(patch.get_res_id(Visual::FILTER).unwrap()).unwrap().functions();
    assert_eq!(hover.as_slice(), &[Filter::Blur(8.0), Filter::Grayscale(1.0)]);
}
