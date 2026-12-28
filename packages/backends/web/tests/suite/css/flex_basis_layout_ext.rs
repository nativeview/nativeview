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
        NV_BASE_RESET_CSS.contains("@property --nv-rtl{syntax:\"<number>\";inherits:true;initial-value:0}"),
        "base reset must register inheriting --nv-rtl custom property"
    );
    assert!(
        NV_BASE_RESET_CSS.contains(":where(:root:dir(rtl),[dir=\"rtl\" i],[dir=\"auto\" i]:dir(rtl)){--nv-rtl:1}"),
        "base reset must set --nv-rtl:1 on explicit RTL HTML dir boundaries"
    );
    assert!(
        NV_BASE_RESET_CSS.contains(":where([dir=\"ltr\" i],[dir=\"auto\" i]:dir(ltr)){--nv-rtl:0}"),
        "base reset must reset --nv-rtl:0 on explicit LTR HTML dir boundaries"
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

    // Explicit RTL resolves directly to physical padding-left:59px;padding-right:16px; and sets --nv-rtl:1.
    css.clear();
    write_store_node_css(&store, explicit_rtl, false, &mut css);
    assert!(css.contains("direction:rtl;--nv-rtl:1;"), "got: {css}");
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

    // 1. Direction-only patches emit `--nv-rtl:1;` / `--nv-rtl:0;` / `--nv-rtl:inherit;` alongside `direction:*`.
    let rtl_dir = render_patch(RowPatch::new().set(Layout::DIRECTION, Direction::Rtl));
    assert_eq!(rtl_dir, "direction:rtl;--nv-rtl:1;");
    let ltr_dir = render_patch(RowPatch::new().set(Layout::DIRECTION, Direction::Ltr));
    assert_eq!(ltr_dir, "direction:ltr;--nv-rtl:0;");
    let inh_dir = render_patch(RowPatch::new().set(Layout::DIRECTION, Direction::Inherit));
    assert_eq!(inh_dir, "direction:inherit;--nv-rtl:inherit;");

    // 2. Standalone patch with logical padding + padding_phys_left emits composed --nv-* vars + calc().
    let mut logical_patch = RowPatch::new();
    logical_patch
        .set(Layout::PADDING_LEFT, Length::points(16.0))
        .set(Layout::PADDING_RIGHT, Length::points(4.0))
        .set(Layout::PADDING_INLINE_LOGICAL, true)
        .set(Layout::PADDING_PHYS_LEFT, 59.0);
    let logical_css = render_patch(&logical_patch);
    assert!(logical_css.contains("--nv-pl:16px;--nv-pr:4px;--nv-pil:1;--nv-pxl:59px;"), "got: {logical_css}");
    assert!(logical_css.contains("padding-left:calc("), "got: {logical_css}");
    assert!(logical_css.contains("padding-right:calc("), "got: {logical_css}");

    // 3. Explicit RTL direction + logical padding + padding_phys_left emits vars + direction:rtl;--nv-rtl:1;.
    let mut rtl_logical = RowPatch::new();
    rtl_logical
        .set(Layout::DIRECTION, Direction::Rtl)
        .set(Layout::PADDING_LEFT, Length::points(16.0))
        .set(Layout::PADDING_RIGHT, Length::points(0.0))
        .set(Layout::PADDING_INLINE_LOGICAL, true)
        .set(Layout::PADDING_PHYS_LEFT, 59.0);
    let rtl_logical_css = render_patch(&rtl_logical);
    assert!(rtl_logical_css.contains("--nv-pl:16px;--nv-pr:0px;--nv-pil:1;--nv-pxl:59px;"), "got: {rtl_logical_css}");
    assert!(rtl_logical_css.contains("direction:rtl;--nv-rtl:1;"), "got: {rtl_logical_css}");

    // 4. Physical percent + padding_phys_left in a patch preserves 10% + 59px without dropping base vars.
    let mut pct_patch = RowPatch::new();
    pct_patch
        .set(Layout::PADDING_LEFT, Length::percent(10.0))
        .set(Layout::PADDING_PHYS_LEFT, 59.0);
    let pct_css = render_patch(&pct_patch);
    assert!(pct_css.contains("--nv-pl:10%;--nv-pxl:59px;"), "got: {pct_css}");
    assert!(pct_css.contains("padding-left:calc("), "got: {pct_css}");
    assert!(!pct_css.contains("padding-right:"), "unrelated side must not be touched: {pct_css}");

    // 5. Clearing padding_phys_left to 0 only sets `--nv-pxl:0px;` and never clobbers `--nv-pl` with `padding-left:0;`.
    let mut clear_patch = RowPatch::new();
    clear_patch.set(Layout::PADDING_PHYS_LEFT, 0.0);
    let clear_css = render_patch(&clear_patch);
    assert!(clear_css.contains("--nv-pxl:0px;"), "got: {clear_css}");
    assert!(!clear_css.contains("--nv-pl:"), "must preserve base --nv-pl: {clear_css}");
    assert!(!clear_css.contains("padding-left:0;"), "must never wipe base padding-left: {clear_css}");
}

#[test]
fn directional_padding_sub_millipixel_and_negative_non_point_lengths_emit_valid_css() {
    use nativeview_backend_web::css::layout_ext::write_directional_padding_css;
    use nativeview_tables::tables::Direction;

    // Sub-millipixel inset (0.0004) + percent must snap inset to 0 instead of `calc(10% + 0)`.
    let mut css = String::new();
    write_directional_padding_css(
        Direction::Inherit,
        false,
        Length::percent(10.0),
        Length::points(0.0),
        0.0004,
        0.0,
        &mut css,
    );
    assert_eq!(css, "padding-left:10%;");
    assert!(!css.contains("calc("), "got: {css}");

    // Sub-millipixel logical delta (10.0 vs 10.0004) must fold to `10px` instead of `calc(10px + 0 * ...)`.
    css.clear();
    write_directional_padding_css(
        Direction::Inherit,
        true,
        Length::points(10.0),
        Length::points(10.0004),
        0.0,
        0.0,
        &mut css,
    );
    assert_eq!(css, "padding-left:10px;padding-right:10px;");

    // Sub-millipixel start (0.0004) + percent end in Inherit logical mode must not emit `0 * (1 - ...)`.
    css.clear();
    write_directional_padding_css(
        Direction::Inherit,
        true,
        Length::points(0.0004),
        Length::percent(10.0),
        59.0,
        0.0,
        &mut css,
    );
    assert_eq!(
        css,
        "padding-left:calc(10% * var(--nv-rtl,0) + 59px);padding-right:calc(10% * (1 - var(--nv-rtl,0)));"
    );

    // Sub-millipixel start (0.0004) + 10px end must emit `calc(10px * var(--nv-rtl,0))` (never `calc(0 + ...)`).
    css.clear();
    write_directional_padding_css(
        Direction::Inherit,
        true,
        Length::points(0.0004),
        Length::points(10.0),
        0.0,
        0.0,
        &mut css,
    );
    assert_eq!(
        css,
        "padding-left:calc(10px * var(--nv-rtl,0));padding-right:calc(10px - 10px * var(--nv-rtl,0));"
    );

    // Negative non-point Length::percent(-10.0) + 59.0 safe-area inset must clamp negative padding to 0.
    css.clear();
    write_directional_padding_css(
        Direction::Inherit,
        false,
        Length::percent(-10.0),
        Length::cqi(-5.0),
        59.0,
        12.0,
        &mut css,
    );
    assert_eq!(css, "padding-left:59px;padding-right:12px;");

    // Negative percent in logical Inherit mode must fold to 0, leaving only positive side + inset.
    css.clear();
    write_directional_padding_css(
        Direction::Inherit,
        true,
        Length::percent(-10.0),
        Length::points(8.0),
        59.0,
        0.0,
        &mut css,
    );
    assert_eq!(
        css,
        "padding-left:calc(59px + 8px * var(--nv-rtl,0));padding-right:calc(8px - 8px * var(--nv-rtl,0));"
    );
}

#[test]
fn stylesheet_composed_hpad_preserves_base_and_patches_while_keeping_simple_nodes_lean() {
    use nativeview_store::RowPatch;
    use nativeview_tables::interaction::InteractionState;
    use nativeview_tables::media::MediaQuery;
    use nativeview_tables::rules::{StyleRule, StyleRules};
    use nativeview_tables::tables::Responsive;

    let mut web = web();
    let mut store = NodeStore::new();
    commit(&mut web, &mut store, |tx| {
        // Simple node: physical padding + hover padding override (no phys inset, no logical).
        let simple = node(tx, 2);
        tx.edit::<Layout>(simple).padding_left(Length::points(12.0));
        let mut hover_pad = RowPatch::new();
        hover_pad.set(Layout::PADDING_LEFT, Length::points(20.0));
        tx.edit::<Responsive>(simple).style_rules(Some(&StyleRules::new(vec![
            StyleRule::state(InteractionState::HOVER, hover_pad),
        ])));

        // Case (a): base logical padding + @media patch setting PADDING_PHYS_LEFT only.
        let case_a = node(tx, 3);
        tx.edit::<Layout>(case_a)
            .padding_left(Length::points(16.0))
            .padding_right(Length::points(4.0))
            .padding_inline_logical(true);
        let mut patch_a = RowPatch::new();
        patch_a.set(Layout::PADDING_PHYS_LEFT, 59.0);
        tx.edit::<Responsive>(case_a).style_rules(Some(&StyleRules::new(vec![StyleRule::media(
            MediaQuery::min_width(600),
            patch_a,
        )])));

        // Case (b): base padding + base padding_phys_left + @media clearing PADDING_PHYS_LEFT = 0.0.
        let case_b = node(tx, 4);
        tx.edit::<Layout>(case_b)
            .padding_left(Length::points(16.0))
            .padding_phys_left(59.0);
        let mut patch_b = RowPatch::new();
        patch_b.set(Layout::PADDING_PHYS_LEFT, 0.0);
        tx.edit::<Responsive>(case_b).style_rules(Some(&StyleRules::new(vec![StyleRule::media(
            MediaQuery::min_width(600),
            patch_b,
        )])));

        // Case (c): base padding + base padding_phys_left + @media overriding PADDING_LEFT only.
        let case_c = node(tx, 5);
        tx.edit::<Layout>(case_c)
            .padding_left(Length::points(16.0))
            .padding_phys_left(59.0);
        let mut patch_c = RowPatch::new();
        patch_c.set(Layout::PADDING_LEFT, Length::points(24.0));
        tx.edit::<Responsive>(case_c).style_rules(Some(&StyleRules::new(vec![StyleRule::media(
            MediaQuery::min_width(600),
            patch_c,
        )])));

        // Case (d): base physical padding + @media toggling PADDING_INLINE_LOGICAL + PADDING_LEFT.
        let case_d = node(tx, 6);
        tx.edit::<Layout>(case_d)
            .padding_left(Length::points(16.0))
            .padding_right(Length::points(4.0));
        let mut patch_d = RowPatch::new();
        patch_d
            .set(Layout::PADDING_INLINE_LOGICAL, true)
            .set(Layout::PADDING_LEFT, Length::points(20.0));
        tx.edit::<Responsive>(case_d).style_rules(Some(&StyleRules::new(vec![StyleRule::media(
            MediaQuery::min_width(600),
            patch_d,
        )])));

        tx.set_children(NodeId::ROOT, &[simple, case_a, case_b, case_c, case_d]);
    });

    let ssr = web.render_ssr(&store);
    let css = &ssr.style_css;

    // Simple node stays lean: direct `padding:0 0 0 12px;` + `:hover{padding-left:20px;}` (no --nv-pl).
    assert!(css.contains("padding:0 0 0 12px;"), "simple base must stay lean: {css}");
    assert!(css.contains("{padding-left:20px;}"), "simple hover must stay lean: {css}");

    // Case (a): base emits --nv-pl:16px;--nv-pr:4px;--nv-pil:1;, patch emits ONLY --nv-pxl:59px;.
    assert!(css.contains("--nv-pl:16px;--nv-pr:4px;--nv-pil:1;padding-left:calc("), "{css}");
    assert!(css.contains("{--nv-pxl:59px;}"), "{css}");

    // Case (b): base emits --nv-pl:16px;--nv-pxl:59px;, patch emits ONLY --nv-pxl:0px;.
    assert!(css.contains("--nv-pl:16px;--nv-pxl:59px;padding-left:calc("), "{css}");
    assert!(css.contains("{--nv-pxl:0px;}"), "{css}");

    // Case (c): patch emits ONLY --nv-pl:24px; (preserves base --nv-pxl:59px;).
    assert!(css.contains("{--nv-pl:24px;}"), "{css}");

    // Case (d): base emits --nv-pl:16px;--nv-pr:4px;, patch emits --nv-pl:20px;--nv-pil:1;.
    assert!(css.contains("--nv-pl:16px;--nv-pr:4px;padding-left:calc("), "{css}");
    assert!(css.contains("{--nv-pl:20px;--nv-pil:1;}"), "{css}");
}

#[test]
fn style_patch_ext_single_side_padding_stays_lean_for_physical_and_composes_for_logical() {
    use nativeview_tables::media::MediaQuery;
    use nativeview_tables::rules::{StyleRule, StyleRules};
    use nativeview_tables::tables::{AlignSelf, Responsive};
    use nativeview_tables::{RowPatch, StylePatchExt};

    let mut web = web();
    let mut store = NodeStore::new();
    commit(&mut web, &mut store, |tx| {
        // Physical base + single-side padding_bottom / padding_x / padding_left / align_self.
        let phys = node(tx, 2);
        tx.edit::<Layout>(phys)
            .padding_top(Length::points(32.0))
            .padding_left(Length::points(40.0))
            .padding_right(Length::points(40.0));
        tx.edit::<Responsive>(phys).style_rules(Some(&StyleRules::new(vec![
            StyleRule::media(
                MediaQuery::max_width(959),
                RowPatch::new().padding_bottom(24.0).padding_x(20.0).align_self(AlignSelf::Center),
            ),
            StyleRule::media(
                MediaQuery::max_width(599),
                RowPatch::new().padding_left(12.0),
            ),
        ])));

        // Logical base + physical padding_x override: must switch to composed hpad with --nv-pil:0;.
        let logical = node(tx, 3);
        tx.edit::<Layout>(logical)
            .padding_left(Length::points(24.0))
            .padding_inline_logical(true);
        tx.edit::<Responsive>(logical).style_rules(Some(&StyleRules::new(vec![
            StyleRule::media(MediaQuery::max_width(959), RowPatch::new().padding_x(12.0)),
        ])));

        tx.set_children(NodeId::ROOT, &[phys, logical]);
    });

    let ssr = web.render_ssr(&store);
    let css = &ssr.style_css;

    // Physical node stays lean (no --nv-pl/--nv-pil overhead).
    assert!(css.contains("padding:32px 40px 0;"), "physical base should stay lean: {css}");
    assert!(
        css.contains("align-self:center;padding-right:20px;padding-bottom:24px;padding-left:20px;"),
        "single-side physical patch should emit direct padding properties: {css}"
    );
    assert!(css.contains("{padding-left:12px;}"), "padding_left patch should stay lean: {css}");

    // Logical base overridden by physical padding_x composes and clears --nv-pil to 0.
    assert!(css.contains("--nv-pl:24px;--nv-pil:1;padding-left:calc("), "{css}");
    assert!(css.contains("{--nv-pl:12px;--nv-pr:12px;--nv-pil:0;}"), "{css}");
}

#[test]
fn layout_order_and_typography_text_wrap_emit_base_and_patch_css() {
    use nativeview_backend_web::css::patch::write_row_patch_view_decls;
    use nativeview_backend_web::write_store_node_css;
    use nativeview_store::{FlatResource, RowPatch, RowPatchView};
    use nativeview_tables::tables::{TextWrap, Typography};

    let mut store = NodeStore::new();
    let mut tx = store.tx();
    let n1 = tx.create();
    tx.edit::<Layout>(n1).order(-2);
    tx.edit::<Typography>(n1).text_wrap(TextWrap::Balance);
    let n2 = tx.create();
    tx.edit::<Layout>(n2).order(0);
    tx.edit::<Typography>(n2).text_wrap(TextWrap::Pretty);
    tx.set_children(NodeId::ROOT, &[n1, n2]);
    tx.commit_into(&mut nativeview_store::ChangeSet::default());

    let mut css = String::new();
    write_store_node_css(&store, n1, false, &mut css);
    assert!(css.contains("order:-2;"), "got: {css}");
    assert!(css.contains("text-wrap:balance;"), "got: {css}");

    css.clear();
    write_store_node_css(&store, n2, false, &mut css);
    assert!(!css.contains("order:"), "default order:0 emits nothing: {css}");
    assert!(css.contains("text-wrap:pretty;"), "got: {css}");

    let mut patch = RowPatch::new();
    patch.set(Layout::ORDER, 5).set(Typography::TEXT_WRAP, TextWrap::NoWrap);
    let mut words = Vec::new();
    assert!(patch.write_words(&mut words));
    css.clear();
    write_row_patch_view_decls(RowPatchView::from_words(&words).unwrap(), None, &mut css);
    assert!(css.contains("order:5;"), "patch order: {css}");
    assert!(css.contains("text-wrap:nowrap;"), "patch text-wrap: {css}");
}
