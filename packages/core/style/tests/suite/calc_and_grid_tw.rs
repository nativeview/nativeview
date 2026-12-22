//! End-to-end Style IR v2 S5 authoring tests: `tw!`, viewport/intrinsic units, `calc()`/`clamp()`,
//! `PendingStylePatch` `CalcTable` merging by `field_id`, dynamic `GridTracks`, and `grid-auto-*`.

use nativeview_store::{ChangeSet, Length, NodeStore};
use nativeview_style::{tw, StyleEnv, ThemeValues, TypedStyle};
use nativeview_tables::layout_ext::{GridSingleTrack, GridTrackUnit, RepeatCount};
use nativeview_tables::rules::StyleRules;
use nativeview_tables::tables::{
    calc_field, CalcEvalEnv, CalcTable, GridAutoFlow, GridLayout, GridTrackView, GridTracks,
    Layout, Responsive, register_core_tables,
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
fn tw_responsive_calc_stores_only_patch_slots_for_multi_layer_cascade() {
    register_core_tables();
    // Base sets `width = A`; `sm:` overrides `width = B`; `md:` sets `height = C`.
    // Each responsive patch must store ONLY its own `CalcTable` entries so `md:` NEVER carries
    // `base.width = A` and shadows `sm:.width = B`!
    let style = resolve_tw(tw!(
        "w-[calc(100%-10px)] sm:w-[calc(100%-20px)] md:h-[calc(100vh-64px)]"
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

    let base_ct = store
        .resource::<CalcTable>(store.row::<Layout>(node).calc_exprs())
        .expect("base CalcTable");
    let env = CalcEvalEnv { vh: 800.0, ..CalcEvalEnv::default() };
    assert_eq!(base_ct.get(calc_field::WIDTH).unwrap().eval(500.0, &env), 490.0);

    let resp = store.row::<Responsive>(node);
    let rules = store
        .resource::<StyleRules>(resp.style_rules())
        .expect("sm: and md: rules interned");
    let patches: Vec<_> = rules.iter().collect();
    assert_eq!(patches.len(), 2);

    let sm_ct = store
        .resource::<CalcTable>(patches[0].patch.get_res_id(Layout::CALC_EXPRS).unwrap())
        .unwrap();
    assert_eq!(sm_ct.get(calc_field::WIDTH).unwrap().eval(500.0, &env), 480.0);
    assert!(sm_ct.get(calc_field::HEIGHT).is_none());

    let md_ct = store
        .resource::<CalcTable>(patches[1].patch.get_res_id(Layout::CALC_EXPRS).unwrap())
        .unwrap();
    assert!(
        md_ct.get(calc_field::WIDTH).is_none(),
        "md: patch must NOT embed base width=A and shadow sm: width=B!"
    );
    assert_eq!(md_ct.get(calc_field::HEIGHT).unwrap().eval(0.0, &env), 736.0);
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

#[test]
fn typed_style_calc_scalar_override_and_diff_clear_roundtrip() {
    use nativeview_tables::tables::{CalcExpr, CalcOp};
    register_core_tables();

    let expr_a = CalcExpr::new([CalcOp::Pct(10.0), CalcOp::Px(4.0), CalcOp::Add]);
    let expr_b = CalcExpr::new([CalcOp::Vw(5.0), CalcOp::Px(8.0), CalcOp::Add]);

    // 1. Scalar -> calc on row_gap & column_gap: calc must win (not clobbered by E_ROW_GAP!).
    let s_calc = TypedStyle::new()
        .row_gap(4.0)
        .column_gap(6.0)
        .row_gap_calc(expr_a.clone())
        .column_gap_calc(expr_b.clone());

    let mut store = NodeStore::new();
    let mut changes = ChangeSet::default();
    let node = {
        let mut tx = store.tx();
        let n = tx.create();
        s_calc.apply_to_tx(&mut tx, n);
        tx.commit_into(&mut changes);
        n
    };
    {
        let l = store.row::<Layout>(node);
        assert_eq!(l.row_gap(), Length::calc(calc_field::ROW_GAP));
        assert_eq!(l.column_gap(), Length::calc(calc_field::COLUMN_GAP));
        assert!(!l.calc_exprs().is_none());
    }

    // 2. Diff-clearing calc gap to empty TypedStyle must reset row_gap & column_gap to AUTO
    //    (Layout default, so subgrids resume inheriting parent gaps while explicit 0px overrides).
    {
        let mut tx = store.tx();
        s_calc.clear_diff_from(Some(&TypedStyle::new()), &mut tx, node, None);
        TypedStyle::new().apply_to_tx(&mut tx, node);
        tx.commit_into(&mut changes);
    }
    {
        let l = store.row::<Layout>(node);
        assert_eq!(l.row_gap(), Length::AUTO, "dropped row_gap_calc must reset to AUTO");
        assert_eq!(l.column_gap(), Length::AUTO, "dropped column_gap_calc must reset to AUTO");
        assert!(l.calc_exprs().is_none(), "dropped calc_exprs must clear resource");
    }

    // 3. Calc -> scalar override via builders AND via TypedStyle::merge must let scalar win!
    let s_scalar_builder = TypedStyle::new()
        .padding_top_calc(expr_a.clone())
        .margin_left_calc(expr_a.clone())
        .gap_calc(expr_a.clone())
        .padding_top(14.0)
        .margin_left(18.0)
        .gap(12.0);
    let mut s_merged = TypedStyle::new()
        .padding_top_calc(expr_a.clone())
        .margin_left_calc(expr_a.clone())
        .row_gap_calc(expr_a.clone())
        .column_gap_calc(expr_b.clone());
    s_merged.merge(&TypedStyle::new().padding_top(22.0).margin_left(26.0).row_gap(9.0).column_gap(11.0));

    for (label, st, exp_pt, exp_ml, exp_rg, exp_cg) in [
        ("builder", &s_scalar_builder, 14.0, 18.0, 12.0, 12.0),
        ("merge", &s_merged, 22.0, 26.0, 9.0, 11.0),
    ] {
        let n = {
            let mut tx = store.tx();
            let n = tx.create();
            st.apply_to_tx(&mut tx, n);
            tx.commit_into(&mut changes);
            n
        };
        let l = store.row::<Layout>(n);
        assert_eq!(l.padding_top(), Length::points(exp_pt), "{label} padding_top");
        assert_eq!(l.margin_left(), Length::points(exp_ml), "{label} margin_left");
        assert_eq!(l.row_gap(), Length::points(exp_rg), "{label} row_gap");
        assert_eq!(l.column_gap(), Length::points(exp_cg), "{label} column_gap");
    }
}

#[test]
fn tw_negative_inset_calc_and_rtl_logical_spacing_calc() {
    register_core_tables();
    let theme = ThemeValues::default();
    let ltr = StyleEnv { is_rtl: false, ..StyleEnv::default() };
    let rtl = StyleEnv { is_rtl: true, ..StyleEnv::default() };

    let spec = tw!(
        "-top-[calc(100%-16px)] ps-[calc(10%+4px)] pe-[calc(20%+8px)] \
         ms-[calc(5%+2px)] me-[calc(15%+6px)]"
    );
    let s_ltr = spec.resolve(&theme, &ltr);
    let s_rtl = spec.resolve(&theme, &rtl);

    let mut store = NodeStore::new();
    let mut changes = ChangeSet::default();
    let (n_ltr, n_rtl) = {
        let mut tx = store.tx();
        let a = tx.create();
        let b = tx.create();
        s_ltr.apply_to_tx(&mut tx, a);
        s_rtl.apply_to_tx(&mut tx, b);
        tx.commit_into(&mut changes);
        (a, b)
    };

    let env = CalcEvalEnv::default();
    // Negative inset calc: -(100% - 16px) at basis 400 -> -384.0!
    let l_ltr = store.row::<Layout>(n_ltr);
    let ct_ltr = store.resource::<CalcTable>(l_ltr.calc_exprs()).unwrap();
    assert_eq!(l_ltr.inset_top(), Length::calc(calc_field::INSET_TOP));
    assert_eq!(ct_ltr.get(calc_field::INSET_TOP).unwrap().eval(400.0, &env), -384.0);

    // LTR: ps -> left (10% + 4 = 24 at 200), pe -> right (20% + 8 = 48 at 200).
    assert_eq!(ct_ltr.get(calc_field::PADDING_LEFT).unwrap().eval(200.0, &env), 24.0);
    assert_eq!(ct_ltr.get(calc_field::PADDING_RIGHT).unwrap().eval(200.0, &env), 48.0);
    assert_eq!(ct_ltr.get(calc_field::MARGIN_LEFT).unwrap().eval(200.0, &env), 12.0);
    assert_eq!(ct_ltr.get(calc_field::MARGIN_RIGHT).unwrap().eval(200.0, &env), 36.0);

    // RTL: ps -> right (24), pe -> left (48), ms -> right (12), me -> left (36).
    let l_rtl = store.row::<Layout>(n_rtl);
    let ct_rtl = store.resource::<CalcTable>(l_rtl.calc_exprs()).unwrap();
    assert_eq!(ct_rtl.get(calc_field::PADDING_RIGHT).unwrap().eval(200.0, &env), 24.0);
    assert_eq!(ct_rtl.get(calc_field::PADDING_LEFT).unwrap().eval(200.0, &env), 48.0);
    assert_eq!(ct_rtl.get(calc_field::MARGIN_RIGHT).unwrap().eval(200.0, &env), 12.0);
    assert_eq!(ct_rtl.get(calc_field::MARGIN_LEFT).unwrap().eval(200.0, &env), 36.0);
}
