//! Compile-time `tw!` tests for Style IR v2 Slice S8 utilities:
//! `skew-x-*`/`skew-y-*`, `bg-conic*` + `from-*`/`via-*`/`to-*`, and `decoration-{solid,double,dotted,dashed,wavy}`.

use nativeview_abi::ColorRgba;
use nativeview_store::{ChangeSet, NodeId, NodeStore, RowPatchView};
use nativeview_style::{tw, StyleEnv, StyleSpec, ThemeValues, TypedStyle};
use nativeview_tables::tables::{
    register_core_tables, BackgroundFillRes, BackgroundFillView, Responsive, StyleRules,
    TextDecorationStyle, Transform, Typography, Visual,
};
use nativeview_tables::transform::Transform2D;

fn resolve(spec: StyleSpec) -> TypedStyle {
    spec.resolve(&ThemeValues::light(), &StyleEnv::default())
}

fn apply(spec: StyleSpec) -> (NodeStore, NodeId) {
    register_core_tables();
    let style = resolve(spec);
    let mut store = NodeStore::new();
    let mut changes = ChangeSet::default();
    let n = {
        let mut tx = store.tx();
        let n = tx.create();
        style.apply_to_tx(&mut tx, n);
        tx.commit_into(&mut changes);
        n
    };
    (store, n)
}

#[test]
fn tw_skew_utilities_cover_scale_negative_and_arbitrary() {
    let s = resolve(tw!("skew-x-12 -skew-y-6"));
    let tf = s.transform_value().expect("transform");
    assert!((tf.skew_x - 12.0).abs() < 1e-4, "got {}", tf.skew_x);
    assert!((tf.skew_y - (-6.0)).abs() < 1e-4, "got {}", tf.skew_y);

    let arb = resolve(tw!("-skew-x-3 skew-y-[15deg]"));
    let tf2 = arb.transform_value().expect("transform");
    assert!((tf2.skew_x - (-3.0)).abs() < 1e-4, "got {}", tf2.skew_x);
    assert!((tf2.skew_y - 15.0).abs() < 1e-4, "got {}", tf2.skew_y);

    let arb_x = resolve(tw!("skew-x-[15deg]"));
    assert!((arb_x.transform_value().unwrap().skew_x - 15.0).abs() < 1e-4);

    // Conditional rule patch lowers skew cleanly into `Responsive::style_rules`.
    let (mut store, n) = apply(tw!("skew-x-0 hover:skew-x-12"));
    let rules_id = store.row::<Responsive>(n).style_rules();
    let rules = store.resource::<StyleRules>(rules_id).expect("hover style rules");
    let mut patch_words = Vec::new();
    let rule = rules.iter().next().expect("hover rule");
    patch_words.extend_from_slice(rule.patch.raw_words());
    let mut changes = ChangeSet::default();
    {
        let mut tx = store.tx();
        tx.apply_row_patch(n, RowPatchView::from_words(&patch_words).unwrap());
        tx.commit_into(&mut changes);
    }
    assert!((Transform2D::from_ref(store.row::<Transform>(n)).skew_x - 12.0).abs() < 1e-4);
}

#[test]
fn tw_decoration_style_utilities_lower_all_five_variants() {
    for (spec, expected) in [
        (tw!("underline decoration-solid"), TextDecorationStyle::Solid),
        (tw!("underline decoration-double"), TextDecorationStyle::Double),
        (tw!("underline decoration-dotted"), TextDecorationStyle::Dotted),
        (tw!("underline decoration-dashed"), TextDecorationStyle::Dashed),
        (tw!("underline decoration-wavy"), TextDecorationStyle::Wavy),
    ] {
        let (store, n) = apply(spec);
        assert_eq!(store.row::<Typography>(n).text_decoration_style(), expected);
    }
}

#[test]
fn tw_conic_gradient_utilities_compose_stops_and_arbitrary_syntax() {
    let (store, n) = apply(tw!("bg-conic from-[#ff0000] via-[#00ff00] to-[#0000ff]"));
    let fill_id = store.row::<Visual>(n).background_fill();
    match store.resource::<BackgroundFillRes>(fill_id).expect("conic fill") {
        BackgroundFillView::Conic { center_x, center_y, start_angle_rad, stops } => {
            assert!((center_x - 0.5).abs() < 1e-5);
            assert!((center_y - 0.5).abs() < 1e-5);
            assert!((start_angle_rad.to_degrees() - 0.0).abs() < 1e-4);
            assert_eq!(stops.len(), 3);
            assert_eq!(stops.get(0).unwrap().color, ColorRgba::rgb(255, 0, 0));
            assert_eq!(stops.get(1).unwrap().color, ColorRgba::rgb(0, 255, 0));
            assert_eq!(stops.get(2).unwrap().color, ColorRgba::rgb(0, 0, 255));
        }
        other => panic!("expected Conic, got {other:?}"),
    }

    let (store2, n2) = apply(tw!("bg-conic-90 from-[#ff0000] to-[#0000ff]"));
    match store2.resource::<BackgroundFillRes>(store2.row::<Visual>(n2).background_fill()).unwrap() {
        BackgroundFillView::Conic { start_angle_rad, stops, .. } => {
            assert!((start_angle_rad.to_degrees() - 90.0).abs() < 1e-3);
            assert_eq!(stops.len(), 2);
        }
        other => panic!("expected Conic, got {other:?}"),
    }

    let (store3, n3) = apply(tw!("-bg-conic-45 from-[#ff0000] to-[#0000ff]"));
    match store3.resource::<BackgroundFillRes>(store3.row::<Visual>(n3).background_fill()).unwrap() {
        BackgroundFillView::Conic { start_angle_rad, .. } => {
            assert!((start_angle_rad.to_degrees() - (-45.0)).abs() < 1e-3);
        }
        other => panic!("expected Conic, got {other:?}"),
    }

    let (store4, n4) = apply(tw!("bg-conic-[from_90deg_at_25%_75%,#ff0000_0%,#0000ff_100%]"));
    match store4.resource::<BackgroundFillRes>(store4.row::<Visual>(n4).background_fill()).unwrap() {
        BackgroundFillView::Conic { center_x, center_y, start_angle_rad, stops } => {
            assert!((start_angle_rad.to_degrees() - 90.0).abs() < 1e-3);
            assert!((center_x - 0.25).abs() < 1e-5);
            assert!((center_y - 0.75).abs() < 1e-5);
            assert_eq!(stops.len(), 2);
            assert_eq!(stops.get(0).unwrap().color, ColorRgba::rgb(255, 0, 0));
            assert_eq!(stops.get(1).unwrap().color, ColorRgba::rgb(0, 0, 255));
        }
        other => panic!("expected Conic, got {other:?}"),
    }

    let (store5, n5) = apply(tw!("bg-conic-[at_top_left,#ff0000_0%,#0000ff_100%]"));
    match store5.resource::<BackgroundFillRes>(store5.row::<Visual>(n5).background_fill()).unwrap() {
        BackgroundFillView::Conic { center_x, center_y, .. } => {
            assert!((center_x - 0.0).abs() < 1e-5);
            assert!((center_y - 0.0).abs() < 1e-5);
        }
        other => panic!("expected Conic, got {other:?}"),
    }

    let (store6, n6) = apply(tw!("bg-conic-[at_-25%_125%,#ff0000_0%,#0000ff_100%]"));
    match store6.resource::<BackgroundFillRes>(store6.row::<Visual>(n6).background_fill()).unwrap() {
        BackgroundFillView::Conic { center_x, center_y, .. } => {
            assert!((center_x - (-0.25)).abs() < 1e-5);
            assert!((center_y - 1.25).abs() < 1e-5);
        }
        other => panic!("expected Conic, got {other:?}"),
    }
}
