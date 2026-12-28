//! End-to-end `tw!` tests for `scrollbar-none`, `scrollbar-auto`, and `scrollbar-always`.

use nativeview_store::{ChangeSet, NodeId, NodeStore};
use nativeview_style::{tw, StyleEnv, StyleSpec, ThemeValues};
use nativeview_tables::tables::{register_core_tables, Scroll, ScrollAxes, Scrollbars};

#[test]
fn tw_scrollbars_utilities_lower_apply_and_clear() {
    register_core_tables();
    let hide_spec = tw!("overflow-x-auto scrollbar-none");
    assert!(matches!(hide_spec, StyleSpec::Packed(_)));
    let hide = hide_spec.resolve(&ThemeValues::light(), &StyleEnv::default());
    let always = tw!("overflow-y-auto scrollbar-always")
        .resolve(&ThemeValues::light(), &StyleEnv::default());
    let auto = tw!("overflow-auto scrollbar-auto")
        .resolve(&ThemeValues::light(), &StyleEnv::default());
    let hover = tw!("overflow-x-auto hover:scrollbar-none")
        .resolve(&ThemeValues::light(), &StyleEnv::default());

    assert_eq!(hide.scrollbars_value(), Some(Scrollbars::Never));
    assert_eq!(always.scrollbars_value(), Some(Scrollbars::Always));
    assert_eq!(auto.scrollbars_value(), Some(Scrollbars::Auto));
    assert_eq!(hover.style_rules().len(), 1);

    let mut store = NodeStore::new();
    let mut changes = ChangeSet::default();
    let (h_id, a_id, d_id) = {
        let mut tx = store.tx();
        let h = tx.create();
        let a = tx.create();
        let d = tx.create();
        tx.set_children(NodeId::ROOT, &[h, a, d]);
        hide.apply_to_tx(&mut tx, h);
        always.apply_to_tx(&mut tx, a);
        auto.apply_to_tx(&mut tx, d);
        tx.commit_into(&mut changes);
        (h, a, d)
    };

    assert_eq!(store.row::<Scroll>(h_id).axes(), ScrollAxes::Horizontal);
    assert_eq!(store.row::<Scroll>(h_id).scrollbars(), Scrollbars::Never);
    assert_eq!(store.row::<Scroll>(a_id).axes(), ScrollAxes::Vertical);
    assert_eq!(store.row::<Scroll>(a_id).scrollbars(), Scrollbars::Always);
    assert_eq!(store.row::<Scroll>(d_id).axes(), ScrollAxes::Both);
    assert_eq!(store.row::<Scroll>(d_id).scrollbars(), Scrollbars::Auto);

    {
        let mut tx = store.tx();
        hide.clear_diff_from(None, &mut tx, h_id, None);
        tx.commit_into(&mut changes);
    }
    assert_eq!(store.row::<Scroll>(h_id).scrollbars(), Scrollbars::Auto);
}
