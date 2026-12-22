//! End-to-end Style IR v2 S5 authoring tests: `tw!`, viewport/intrinsic units, `calc()`/`clamp()`,
//! `PendingStylePatch` `CalcTable` merging by `field_id`, dynamic `GridTracks`, and `grid-auto-*`.

use nativeview_store::{ChangeSet, Length, NodeId, NodeStore};
use nativeview_style::{tw, StyleEnv, ThemeValues, TypedStyle};
use nativeview_tables::layout_ext::{GridSingleTrack, GridTrackUnit, RepeatCount};
use nativeview_tables::tables::{
    calc_field, CalcEvalEnv, CalcTable, GridAutoFlow, GridLayout, GridTrackView, GridTracks,
    Layout, Responsive, ResponsiveRules, register_core_tables,
};

fn resolve_tw(spec: nativeview_style::StyleSpec) -> TypedStyle {
    let theme = ThemeValues::default();
    let env = StyleEnv::default();
    spec.resolve(&theme, &env)
}

#[test]
fn tw_screen_viewport_intrinsic_and_calc_lower_to_true_ir() {
    register_core_tables();
    let style = resolve_tw(tw!(
        "w-screen h-screen min-h-dvh max-h-lvh w-fit min-w-min max-w-max \
         top-[calc(100%-24px)] pt-[clamp(12px,4vw,32px)]"
    ));

    let mut store = NodeStore::new();
    let mut changes = ChangeSet::default();
    let node = {
        let mut tx = store.tx();
        let n = tx.create();
        style.apply_to_tx(&mut tx, n);
        tx.commit_into(&mut changes);
        n
    };

    let l = store.row::<Layout>(node);
    // `w-screen` -> 100vw, `h-screen` -> 100vh (never parent-relative 100%!)
    assert_eq!(l.width(), Length::FIT_CONTENT);
    assert_eq!(l.height(), Length::vh(100.0));
    assert_eq!(l.min_height(), Length::dvh(100.0));
    assert_eq!(l.max_height(), Length::lvh(100.0));
    assert_eq!(l.min_width(), Length::MIN_CONTENT);
    assert_eq!(l.max_width(), Length::MAX_CONTENT);
    assert_eq!(l.inset_top(), Length::calc(calc_field::INSET_TOP));
    assert_eq!(l.padding_top(), Length::calc(calc_field::PADDING_TOP));

    let ct = store
        .resource::<CalcTable>(l.calc_exprs())
        .expect("CalcTable must be interned on Layout");
    let env = CalcEvalEnv { vw: 500.0, ..CalcEvalEnv::default() };
    assert_eq!(ct.get(calc_field::INSET_TOP).unwrap().eval(400.0, &env), 376.0);
    // 4vw of 500 = 20px, clamped to [12, 32] -> 20px
    assert_eq!(ct.get(calc_field::PADDING_TOP).unwrap().eval(0.0, &env), 20.0);

    // Separate `w-screen` check without trailing `w-fit` override.
    let screen_w = resolve_tw(tw!("w-screen size-screen"));
    let n2 = {
        let mut tx = store.tx();
        let n = tx.create();
        screen_w.apply_to_tx(&mut tx, n);
        tx.commit_into(&mut changes);
        n
    };
    let l2 = store.row::<Layout>(n2);
    assert_eq!(l2.width(), Length::vw(100.0));
    assert_eq!(l2.height(), Length::vh(100.0));
}

#[test]
fn tw_responsive_calc_merges_by_field_id_without_clobbering_base_slots() {
    register_core_tables();
    // Base sets `height: calc(100vh - 64px)`; `md:` patches `width: calc(50% - 16px)`.
    let style = resolve_tw(tw!("h-[calc(100vh-64px)] md:w-[calc(50%-16px)]"));

    let mut store = NodeStore::new();
    let mut changes = ChangeSet::default();
    let node = {
        let mut tx = store.tx();
        let n = tx.create();
        style.apply_to_tx(&mut tx, n);
        tx.commit_into(&mut changes);
        n
    };

    let resp = store.row::<Responsive>(node);
    let rules = store
        .resource::<ResponsiveRules>(resp.rules())
        .expect("md: rule interned");
    let (_, patch) = rules.iter().next().expect("one media rule");
    let calc_id = patch
        .get_res_id(Layout::CALC_EXPRS)
        .expect("merged CalcTable on patch");
    let merged = store.resource::<CalcTable>(calc_id).expect("CalcTable view");
    let env = CalcEvalEnv { vh: 800.0, ..CalcEvalEnv::default() };
    assert_eq!(
        merged.get(calc_field::HEIGHT).expect("base height calc preserved").eval(0.0, &env),
        736.0
    );
    assert_eq!(
        merged.get(calc_field::WIDTH).expect("md width calc added").eval(1000.0, &env),
        484.0
    );
}

#[test]
fn tw_dynamic_grid_auto_fill_subgrid_and_grid_auto_properties() {
    register_core_tables();
    let style = resolve_tw(tw!(
        "grid grid-cols-[repeat(auto-fill,minmax(min(240px,100%),1fr))] \
         grid-rows-subgrid auto-rows-[minmax(60px,auto)] auto-cols-fr grid-flow-row-dense"
    ));

    let mut store = NodeStore::new();
    let mut changes = ChangeSet::default();
    let node = {
        let mut tx = store.tx();
        let n = tx.create();
        style.apply_to_tx(&mut tx, n);
        tx.commit_into(&mut changes);
        n
    };

    let gl = store.row::<GridLayout>(node);
    assert_eq!(gl.auto_flow(), GridAutoFlow::RowDense);

    let cols = store.resource::<GridTracks>(gl.template_columns()).unwrap();
    let mut it = cols.iter();
    match it.next().unwrap() {
        GridTrackView::Repeat(r) => {
            assert_eq!(r.count(), RepeatCount::AutoFill);
            let tracks: Vec<_> = r.iter().collect();
            assert_eq!(
                tracks,
                vec![GridSingleTrack::MinMax(
                    GridTrackUnit::Min(Length::points(240.0), Length::percent(100.0)),
                    GridTrackUnit::Fr(1.0),
                )]
            );
        }
        other => panic!("expected Repeat(AutoFill), got {other:?}"),
    }

    let rows = store.resource::<GridTracks>(gl.template_rows()).unwrap();
    assert!(rows.is_subgrid(), "grid-rows-subgrid must emit subgrid sentinel");

    let auto_rows = store.resource::<GridTracks>(gl.auto_rows()).unwrap();
    assert_eq!(
        auto_rows.iter().collect::<Vec<_>>(),
        vec![GridTrackView::Single(GridSingleTrack::MinMax(
            GridTrackUnit::Px(60.0),
            GridTrackUnit::Auto,
        ))]
    );

    let auto_cols = store.resource::<GridTracks>(gl.auto_columns()).unwrap();
    assert_eq!(
        auto_cols.iter().collect::<Vec<_>>(),
        vec![GridTrackView::Single(GridSingleTrack::minmax_zero_fr(1.0))]
    );
}
