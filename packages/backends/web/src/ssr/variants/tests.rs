use nativeview_abi::ColorRgba;
use nativeview_store::{ChangeSet, Rgba};
use nativeview_abi::SemanticColor;
use nativeview_tables::tables::{Typography, Visual};

use super::*;

fn build_store(bg: Rgba, fg: Rgba, second_fg: Rgba) -> NodeStore {
    let mut store = NodeStore::new();
    {
        let mut changes = ChangeSet::default();
        let mut tx = store.tx();
        tx.edit::<Visual>(NodeId::ROOT).background(bg);
        let c1 = tx.create();
        let c2 = tx.create();
        tx.set_children(NodeId::ROOT, &[c1, c2]);
        tx.edit::<Typography>(c1).color(fg);
        tx.edit::<Typography>(c2).color(second_fg);
        tx.commit_into(&mut changes);
    }
    store
}

#[test]
fn base_style_snapshot_matches_direct_overrides_for_multiple_variants() {
    let systems = WebTableRegistry::new();
    let base = build_store(
        Rgba::rgb(10, 10, 12),
        Rgba::rgb(240, 240, 240),
        Rgba::rgb(240, 240, 240),
    );
    let light = build_store(
        Rgba::rgb(255, 255, 255),
        Rgba::rgb(20, 20, 22),
        Rgba::rgb(20, 20, 22),
    );
    let diverged = build_store(
        Rgba::rgb(250, 250, 250),
        Rgba::rgb(15, 15, 15),
        Rgba::rgb(80, 80, 90),
    );

    let snap = SsrBaseStyleSnapshot::new(&base, &systems, CssClassNaming::default());
    for variant in [&light, &diverged] {
        let direct = ssr_style_overrides_with_naming(
            &base,
            variant,
            &systems,
            CssClassNaming::default(),
        );
        let cached = snap.overrides_for(variant);
        assert_eq!(cached, direct);
    }
}

/// Mounting a part of the page anew gives it new ids; the rules still name the base's.
#[test]
fn a_remounted_subtree_is_matched_by_place_and_another_shape_is_a_mismatch() {
    let systems = WebTableRegistry::new();
    let (dark, ink, light, paper) = (
        Rgba::rgb(10, 10, 12),
        Rgba::rgb(240, 240, 240),
        Rgba::rgb(255, 255, 255),
        Rgba::rgb(20, 20, 22),
    );
    let base = build_store(dark, ink, ink);
    let fresh = build_store(light, paper, Rgba::rgb(80, 80, 90));
    let snap = SsrBaseStyleSnapshot::new(&base, &systems, CssClassNaming::default());

    let mut switched = build_store(dark, ink, ink);
    let mut changes = ChangeSet::default();
    let mut tx = switched.tx();
    tx.edit::<Visual>(NodeId::ROOT).background(light);
    let (c1, c2) = (tx.create(), tx.create());
    tx.set_children(NodeId::ROOT, &[c1, c2]);
    tx.edit::<Typography>(c1).color(paper);
    tx.edit::<Typography>(c2).color(Rgba::rgb(80, 80, 90));
    tx.commit_into(&mut changes);
    assert_ne!(switched.children(NodeId::ROOT), base.children(NodeId::ROOT));
    let rules = snap.overrides_for(&switched).expect("same shape");
    assert_eq!(Ok(&rules), snap.overrides_for(&fresh).as_ref());

    let mut tx = switched.tx();
    tx.set_children(NodeId::ROOT, &[c1]);
    tx.commit_into(&mut changes);
    assert_eq!(snap.overrides_for(&switched), Err(SsrVariantMismatch { node: NodeId::ROOT }));
}

fn palette_store(bg: ColorRgba, border: ColorRgba) -> NodeStore {
    let mut store = NodeStore::new();
    let mut colors = [ColorRgba::TRANSPARENT; nativeview_store::SEMANTIC_COLOR_COUNT];
    colors[0] = bg;
    colors[2] = border;
    let mut changes = ChangeSet::default();
    let mut tx = store.tx();
    tx.set_root_token_palette(colors);
    tx.commit_into(&mut changes);
    store
}

#[test]
fn root_palette_changes_become_scoped_root_overrides() {
    let systems = WebTableRegistry::new();
    let dark = palette_store(ColorRgba::rgb(9, 9, 11), ColorRgba::rgb(40, 40, 44));
    let light = palette_store(ColorRgba::rgb(255, 255, 255), ColorRgba::rgb(40, 40, 44));
    let snap = SsrBaseStyleSnapshot::new(&dark, &systems, CssClassNaming::default());

    assert_eq!(
        snap.overrides_for(&dark),
        Ok(Vec::new()),
        "same palette needs no override"
    );
    let rules = snap.overrides_for(&light).expect("same tree");
    assert_eq!(
        rules,
        ssr_style_overrides_with_naming(&dark, &light, &systems, CssClassNaming::default())
            .unwrap()
    );
    let [rule] = rules.as_slice() else {
        panic!("one palette rule: {rules:?}")
    };
    assert_eq!(rule.selector, ":root");
    // Only the changed role (the first, background) is overridden; the unchanged border is not.
    assert_eq!(
        rule.declarations.matches("--nv-").count(),
        1,
        "{}",
        rule.declarations
    );
    assert!(
        rule.declarations
            .starts_with(&format!("--nv-{}:", SemanticColor::NAMES[0])),
        "{}",
        rule.declarations
    );

    let mut css = String::new();
    write_scoped_overrides(&rules, "[data-nv-appearance=\"light\"]", &mut css);
    assert!(
        css.starts_with("@layer nv-base{html:where([data-nv-appearance=\"light\"]):root{--nv-"),
        "{css}"
    );
}
