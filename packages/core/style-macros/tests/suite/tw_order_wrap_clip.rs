//! Integration tests for `tw!` utilities: `order-*`, `-order-*`, `text-wrap` / `text-nowrap` /
//! `text-balance` / `text-pretty`, `inline` / `inline-block`, and `clip-[path('...')]`.

use nativeview_store::{ChangeSet, NodeId, NodeStore};
use nativeview_style::{tw, StyleEnv, StyleSpec, ThemeValues};
use nativeview_tables::tables::{
    register_core_tables, Display, Layout, TextWrap, Typography, Visual,
};
use nativeview_tables::{BoxShape, BoxShapeRes};

fn apply(spec: StyleSpec) -> (NodeStore, NodeId) {
    register_core_tables();
    let mut store = NodeStore::new();
    let mut tx = store.tx();
    let n = tx.create();
    let style = spec.resolve(&ThemeValues::light(), &StyleEnv::default());
    style.apply_initial_to_tx(&mut tx, n, None);
    tx.set_children(NodeId::ROOT, &[n]);
    tx.commit_into(&mut ChangeSet::default());
    (store, n)
}

#[test]
fn tw_order_utilities_compile_and_pack() {
    let (store, n) = apply(tw!("order-2"));
    assert_eq!(store.row::<Layout>(n).order(), 2);

    let (store, n) = apply(tw!("-order-3"));
    assert_eq!(store.row::<Layout>(n).order(), -3);

    let (store, n) = apply(tw!("order-first"));
    assert_eq!(store.row::<Layout>(n).order(), -9999);

    let (store, n) = apply(tw!("order-last"));
    assert_eq!(store.row::<Layout>(n).order(), 9999);

    let (store, n) = apply(tw!("order-2 order-none"));
    assert_eq!(store.row::<Layout>(n).order(), 0);

    let (store, n) = apply(tw!("order-[-42]"));
    assert_eq!(store.row::<Layout>(n).order(), -42);
}

#[test]
fn tw_text_wrap_and_inline_display_utilities_compile() {
    let (store, n) = apply(tw!("text-balance"));
    assert_eq!(store.row::<Typography>(n).text_wrap(), TextWrap::Balance);
    assert!(store.row::<Typography>(n).is_text_wrap_explicit());

    let (store, n) = apply(tw!("text-pretty"));
    assert_eq!(store.row::<Typography>(n).text_wrap(), TextWrap::Pretty);

    let (store, n) = apply(tw!("text-nowrap"));
    assert_eq!(store.row::<Typography>(n).text_wrap(), TextWrap::NoWrap);

    let (store, n) = apply(tw!("text-balance text-wrap"));
    assert_eq!(store.row::<Typography>(n).text_wrap(), TextWrap::Wrap);

    let (store, n) = apply(tw!("inline-block"));
    assert_eq!(store.row::<Layout>(n).display(), Display::InlineBlock);

    let (store, n) = apply(tw!("inline"));
    assert_eq!(store.row::<Layout>(n).display(), Display::Inline);
}

#[test]
fn tw_clip_path_svg_arbitrary_utility_parses_path() {
    use nativeview_tables::ShapeFillRule;
    let (store, n) = apply(tw!("clip-[path('M0_0_L80_0_L40_60_Z')]"));
    let v = store.row::<Visual>(n);
    assert!(!v.clip_path().is_none(), "clip_path resource must be attached");
    let shape = store
        .resource::<BoxShapeRes>(v.clip_path())
        .expect("BoxShapeRes");
    assert!(matches!(shape.to_owned(), BoxShape::Path(p) if p.cmds.len() == 4 && p.fill_rule == ShapeFillRule::NonZero));

    let (store_eo, n_eo) = apply(tw!("clip-[path(evenodd,'M0_0_L80_0_L40_60_Z')]"));
    let v_eo = store_eo.row::<Visual>(n_eo);
    let shape_eo = store_eo
        .resource::<BoxShapeRes>(v_eo.clip_path())
        .expect("BoxShapeRes");
    assert!(matches!(shape_eo.to_owned(), BoxShape::Path(p) if p.cmds.len() == 4 && p.fill_rule == ShapeFillRule::EvenOdd));

    // Underscore-spaced fill rule prefix & Tailwind `[clip-path:path(...)]` arbitrary syntax.
    let (store_sp, n_sp) = apply(tw!("[clip-path:path(evenodd,_'M0_0_L80_0_h20_v40_Q100_80_60_80_C40_80_20_60_20_40_A20_20_0_0_1_0_20_Z')]"));
    let v_sp = store_sp.row::<Visual>(n_sp);
    let shape_sp = store_sp.resource::<BoxShapeRes>(v_sp.clip_path()).expect("BoxShapeRes");
    assert!(matches!(shape_sp.to_owned(), BoxShape::Path(p) if p.fill_rule == ShapeFillRule::EvenOdd && p.cmds.len() >= 8));

    // `clip-none` clears a previous clip-path cleanly, including in state-rule cascade (`hover:clip-none`).
    let (store_none, n_none) = apply(tw!("clip-[path('M0_0_L80_0_L40_60_Z')] clip-none"));
    let v_none = store_none.row::<Visual>(n_none);
    let cleared = store_none
        .resource::<BoxShapeRes>(v_none.clip_path())
        .map(|s| s.to_owned());
    assert!(matches!(cleared, None | Some(BoxShape::None)));

    let hover_spec = tw!("clip-[path('M0_0_L80_0_L40_60_Z')] hover:clip-none");
    let hover_style = hover_spec.resolve(&ThemeValues::light(), &StyleEnv::default());
    let mut store_h = NodeStore::new();
    let mut tx_h = store_h.tx();
    let nh = tx_h.create();
    hover_style.apply_initial_to_tx(&mut tx_h, nh, None);
    tx_h.set_children(NodeId::ROOT, &[nh]);
    tx_h.commit_into(&mut ChangeSet::default());
    assert!(matches!(
        store_h.resource::<BoxShapeRes>(store_h.row::<Visual>(nh).clip_path()).map(|s| s.to_owned()),
        Some(BoxShape::Path(_))
    ));
    let rules = hover_style.style_rules_arc().expect("hover:clip-none state rule");
    assert_eq!(rules.len(), 1);
    assert_eq!(rules[0].predicate.state.self_mask, nativeview_tables::InteractionState::HOVER);
    assert!(matches!(rules[0].patch.clip_path, Some(BoxShape::None)));

    // Owned `String` works with `TypedStyle::clip_path_svg` and `clip_path_none`.
    let owned = String::from("M 0 0 L 60 0 L 30 50 Z");
    let mut store_str = NodeStore::new();
    let mut tx_str = store_str.tx();
    let n_str = tx_str.create();
    nativeview_style::TypedStyle::new()
        .clip_path_svg(owned)
        .apply_initial_to_tx(&mut tx_str, n_str, None);
    tx_str.set_children(NodeId::ROOT, &[n_str]);
    tx_str.commit_into(&mut ChangeSet::default());
    let shape_str = store_str
        .resource::<BoxShapeRes>(store_str.row::<Visual>(n_str).clip_path())
        .expect("BoxShapeRes");
    assert!(matches!(shape_str.to_owned(), BoxShape::Path(p) if p.fill_rule == ShapeFillRule::NonZero));
}
