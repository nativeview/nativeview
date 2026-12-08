//! `flex-basis` is the typed `Layout::flex_basis` (never an HTML attribute): each distinct basis
//! hashes into its own structural class emitted without any base-reset override, `auto`
//! emits nothing, and a cleared basis falls back to the `auto` class.

use nativeview_backend_web::NV_BASE_RESET_CSS;
use nativeview_tables::tables::Layout;
use nativeview_store::{Length, NodeId, NodeStore};

use crate::support::*;

fn class_of(html: &str, id: u32) -> String {
    let at = html.find(&format!("data-nv-id=\"{id}\"")).expect("node in html");
    let tag_start = html[..at].rfind('<').expect("tag start");
    let tag = &html[tag_start..at + html[at..].find('>').expect("tag end")];
    let cls = tag.split("class=\"").nth(1).expect("class attr");
    cls[..cls.find('"').expect("class end")].to_owned()
}

#[test]
fn typed_flex_basis_hashes_emits_and_resets_without_raw_attrs() {
    let mut web = web();
    let mut store = NodeStore::new();
    let bases = [
        (2, Length::points(280.0), "280px"),
        (3, Length::points(110.0), "110px"),
        // `0%` and the length `0` differ for indefinite containers: distinct rules.
        (4, Length::percent(0.0), "0%"),
        (5, Length::points(0.0), "0"),
    ];
    commit(&mut web, &mut store, |tx| {
        for &(id, basis, _) in &bases {
            let n = node(tx, id);
            tx.edit::<Layout>(n).flex_basis(basis);
        }
        let auto = node(tx, 6);
        tx.edit::<Layout>(auto).flex_basis(Length::AUTO);
        tx.set_children(NodeId::ROOT, &[nid(2), nid(3), nid(4), nid(5), auto]);
    });

    let ssr = web.render_ssr(&store);
    for (_, _, css) in bases {
        assert_eq!(
            ssr.style_css.matches(&format!("flex-basis:{css};")).count(),
            1,
            "each distinct basis needs exactly one structural rule: {}",
            ssr.style_css
        );
    }
    // The base reset never sets a basis for `.nv` nodes, so a node's longhand is never overridden.
    assert!(!NV_BASE_RESET_CSS.contains("flex-basis"));
    assert!(!ssr.style_css.contains("flex:"), "{}", ssr.style_css);
    assert_eq!(ssr.style_css.matches("flex-basis:").count(), 4, "auto emits nothing");
    assert!(!ssr.html.contains("flex-basis="), "{}", ssr.html);
    assert!(!ssr.html.contains("flexBasis="), "{}", ssr.html);

    // Clearing the basis drops it from the node's class; re-basing reuses the existing class.
    let before = web.render_ssr(&store).html;
    commit(&mut web, &mut store, |tx| {
        tx.edit::<Layout>(nid(2)).flex_basis(Length::AUTO);
        tx.edit::<Layout>(nid(3)).flex_basis(Length::points(280.0));
    });
    let after = web.render_ssr(&store);
    assert_ne!(before, after.html, "node classes change with the basis");
    assert_eq!(class_of(&after.html, 2), class_of(&after.html, 6), "cleared == auto");
    assert_eq!(class_of(&after.html, 3), class_of(&before, 2), "same basis, same class");
}

#[test]
fn directional_padding_insets_emit_dir_calc_for_inherited_and_physical_for_explicit() {
    use nativeview_backend_web::write_store_node_css;
    use nativeview_tables::tables::Direction;

    assert!(
        NV_BASE_RESET_CSS.contains("@property --nv-rtl{syntax:\"<number>\";inherits:false;initial-value:0}"),
        "base reset must register non-inheriting --nv-rtl custom property"
    );
    assert!(
        NV_BASE_RESET_CSS.contains(":where(.nv:dir(rtl)){--nv-rtl:1}"),
        "base reset must flip --nv-rtl to 1 inside :dir(rtl) subtrees"
    );

    let mut store = NodeStore::new();
    let mut tx = store.tx();
    let inh_left = tx.create();
    tx.edit::<Layout>(inh_left)
        .padding_left(Length::points(16.0))
        .padding_right(Length::points(0.0))
        .padding_inline_logical(true)
        .padding_phys_left(59.0)
        .padding_phys_right(0.0);

    let inh_both = tx.create();
    tx.edit::<Layout>(inh_both)
        .padding_left(Length::points(16.0))
        .padding_right(Length::points(4.0))
        .padding_inline_logical(true)
        .padding_phys_left(59.0)
        .padding_phys_right(0.0);

    let explicit_rtl = tx.create();
    tx.edit::<Layout>(explicit_rtl)
        .direction(Direction::Rtl)
        .padding_left(Length::points(16.0))
        .padding_right(Length::points(0.0))
        .padding_inline_logical(true)
        .padding_phys_left(59.0)
        .padding_phys_right(0.0);

    tx.set_children(NodeId::ROOT, &[inh_left, inh_both, explicit_rtl]);
    tx.commit_into(&mut nativeview_store::ChangeSet::default());

    // Inherited direction: start=16, end=0, extra_left=59, extra_right=0:
    // LTR=(75, 0), RTL=(59, 16) => calc(75px - 16px * var(--nv-rtl,0)) and calc(16px * var(--nv-rtl,0)).
    let mut css = String::new();
    write_store_node_css(&store, inh_left, false, &mut css);
    assert!(css.contains("padding-left:calc(75px - 16px * var(--nv-rtl,0));"), "got: {css}");
    assert!(css.contains("padding-right:calc(16px * var(--nv-rtl,0));"), "got: {css}");

    // Inherited direction: start=16, end=4, extra_left=59, extra_right=0:
    // LTR=(75, 4), RTL=(63, 16).
    css.clear();
    write_store_node_css(&store, inh_both, false, &mut css);
    assert!(css.contains("padding-left:calc(75px - 12px * var(--nv-rtl,0));"), "got: {css}");
    assert!(css.contains("padding-right:calc(4px + 12px * var(--nv-rtl,0));"), "got: {css}");

    // Explicit RTL resolves directly to physical padding-left:59px;padding-right:16px;.
    css.clear();
    write_store_node_css(&store, explicit_rtl, false, &mut css);
    assert!(css.contains("padding-left:59px;"), "got: {css}");
    assert!(css.contains("padding-right:16px;"), "got: {css}");
}

#[test]
fn directional_padding_preserves_non_point_lengths_with_physical_insets() {
    use nativeview_backend_web::write_store_node_css;
    use nativeview_tables::tables::Direction;

    let mut store = NodeStore::new();
    let mut tx = store.tx();

    // Physical percentage + additive left inset -> calc(10% + 59px), right stays 4px.
    let phys_pct = tx.create();
    tx.edit::<Layout>(phys_pct)
        .padding_left(Length::percent(10.0))
        .padding_right(Length::points(4.0))
        .padding_phys_left(59.0);

    // Physical container unit + additive right inset -> left stays 5cqi, right gets calc(5cqi + 24px).
    let phys_cqi = tx.create();
    tx.edit::<Layout>(phys_cqi)
        .padding_left(Length::cqi(5.0))
        .padding_right(Length::cqi(5.0))
        .padding_phys_right(24.0);

    // Logical percentage with inherited direction + left notch -> direction-aware calc().
    let inh_pct = tx.create();
    tx.edit::<Layout>(inh_pct)
        .padding_left(Length::percent(10.0))
        .padding_right(Length::points(4.0))
        .padding_inline_logical(true)
        .padding_phys_left(59.0);

    // Logical percentage with explicit RTL + left notch -> left=63px, right=10%.
    let rtl_pct = tx.create();
    tx.edit::<Layout>(rtl_pct)
        .direction(Direction::Rtl)
        .padding_left(Length::percent(10.0))
        .padding_right(Length::points(4.0))
        .padding_inline_logical(true)
        .padding_phys_left(59.0);

    tx.set_children(NodeId::ROOT, &[phys_pct, phys_cqi, inh_pct, rtl_pct]);
    tx.commit_into(&mut nativeview_store::ChangeSet::default());

    let mut css = String::new();
    write_store_node_css(&store, phys_pct, false, &mut css);
    assert!(css.contains("padding-left:calc(10% + 59px);"), "got: {css}");
    assert!(css.contains("padding-right:4px;"), "got: {css}");

    css.clear();
    write_store_node_css(&store, phys_cqi, false, &mut css);
    assert!(css.contains("padding-left:5cqi;"), "got: {css}");
    assert!(css.contains("padding-right:calc(5cqi + 24px);"), "got: {css}");

    css.clear();
    write_store_node_css(&store, inh_pct, false, &mut css);
    assert!(
        css.contains("padding-left:calc(10% * (1 - var(--nv-rtl,0)) + 4px * var(--nv-rtl,0) + 59px);"),
        "got: {css}"
    );
    assert!(
        css.contains("padding-right:calc(4px * (1 - var(--nv-rtl,0)) + 10% * var(--nv-rtl,0));"),
        "got: {css}"
    );

    css.clear();
    write_store_node_css(&store, rtl_pct, false, &mut css);
    assert!(css.contains("padding-left:63px;"), "got: {css}");
    assert!(css.contains("padding-right:10%;"), "got: {css}");
}

#[test]
fn patch_decls_emit_padding_phys_and_nv_rtl_direction_overrides() {
    use nativeview_backend_web::css::patch::write_row_patch_view_decls;
    use nativeview_store::{FlatResource, RowPatch, RowPatchView};
    use nativeview_tables::tables::Direction;

    let render_patch = |patch: &RowPatch| -> String {
        let mut words = Vec::new();
        assert!(patch.write_words(&mut words));
        let view = RowPatchView::from_words(&words).expect("valid patch");
        let mut out = String::new();
        write_row_patch_view_decls(view, None, &mut out);
        out
    };

    // 1. Direction-only patches emit `--nv-rtl:1;` / `--nv-rtl:0;` alongside `direction:*`.
    let rtl_dir = render_patch(RowPatch::new().set(Layout::DIRECTION, Direction::Rtl));
    assert_eq!(rtl_dir, "direction:rtl;--nv-rtl:1;");
    let ltr_dir = render_patch(RowPatch::new().set(Layout::DIRECTION, Direction::Ltr));
    assert_eq!(ltr_dir, "direction:ltr;--nv-rtl:0;");

    // 2. Logical padding + padding_phys_left in a conditional patch (inherited direction).
    let mut logical_patch = RowPatch::new();
    logical_patch
        .set(Layout::PADDING_LEFT, Length::points(16.0))
        .set(Layout::PADDING_RIGHT, Length::points(4.0))
        .set(Layout::PADDING_INLINE_LOGICAL, true)
        .set(Layout::PADDING_PHYS_LEFT, 59.0);
    let logical_css = render_patch(&logical_patch);
    assert!(
        logical_css.contains("padding-left:calc(75px - 12px * var(--nv-rtl,0));"),
        "got: {logical_css}"
    );
    assert!(
        logical_css.contains("padding-right:calc(4px + 12px * var(--nv-rtl,0));"),
        "got: {logical_css}"
    );

    // 3. Explicit RTL direction + logical padding + padding_phys_left resolves physically & emits `--nv-rtl:1;`.
    let mut rtl_logical = RowPatch::new();
    rtl_logical
        .set(Layout::DIRECTION, Direction::Rtl)
        .set(Layout::PADDING_LEFT, Length::points(16.0))
        .set(Layout::PADDING_RIGHT, Length::points(0.0))
        .set(Layout::PADDING_INLINE_LOGICAL, true)
        .set(Layout::PADDING_PHYS_LEFT, 59.0);
    let rtl_logical_css = render_patch(&rtl_logical);
    assert!(rtl_logical_css.contains("padding-left:59px;"), "got: {rtl_logical_css}");
    assert!(rtl_logical_css.contains("padding-right:16px;"), "got: {rtl_logical_css}");
    assert!(rtl_logical_css.contains("direction:rtl;--nv-rtl:1;"), "got: {rtl_logical_css}");

    // 4. Physical percent + padding_phys_left in a patch preserves `calc(10% + 59px)`.
    let mut pct_patch = RowPatch::new();
    pct_patch
        .set(Layout::PADDING_LEFT, Length::percent(10.0))
        .set(Layout::PADDING_PHYS_LEFT, 59.0);
    let pct_css = render_patch(&pct_patch);
    assert_eq!(pct_css, "padding-left:calc(10% + 59px);");

    // 5. Clearing padding_phys_left to 0 emits explicit `padding-left:0;` so overrides take effect.
    let mut clear_patch = RowPatch::new();
    clear_patch.set(Layout::PADDING_PHYS_LEFT, 0.0);
    assert_eq!(render_patch(&clear_patch), "padding-left:0;");
}
