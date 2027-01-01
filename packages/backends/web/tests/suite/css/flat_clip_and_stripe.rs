//! Wave 12H Phase 2A Web CSS tests:
//! - Flat-clipped isolated solid borders (`BorderCornerJoin::FlatClip` default vs `FollowCurve`)
//! - 2-word layout-neutral `EdgeStripe` (`stripe-*` / `.accent_edge(...)`)
//! - Coexistence with `BackgroundFill`, translucent bg, full borders, rings, outlines, RTL, dark/hc
//! - Dynamic inline `.squircle()` border bugfix (`--nv-bs-eff-bc` / `--nv-bs-eff-clip`)
//! - `patch/layout.rs:295` `max-width:none;` / `max-height:none;` reset bugfix

use nativeview_abi::{ColorRgba, SemanticColor};
use nativeview_backend_web::css::patch::write_row_patch_view_decls;
use nativeview_backend_web::css::write_store_node_css;
use nativeview_backend_web::stylesheet::StyleSheetCache;
use nativeview_backend_web::table_system::WebTableRegistry;
use nativeview_backend_web::{WebBackend, NV_BASE_RESET_CSS};
use nativeview_engine::StoreBackend;
use nativeview_store::{
    ChangeSet, FlatResource, Length, NodeId, NodeStore, Rgba, RowPatch, RowPatchView,
    SemanticColorBindings, SemanticColorSlot, SEMANTIC_COLOR_COUNT,
};
use nativeview_tables::interaction::InteractionState;
use nativeview_tables::media::{MediaContrast, MediaQuery};
use nativeview_tables::paint::{BackgroundFill, GradientStop, LinearGradient};
use nativeview_tables::rules::{RulePredicate, StructuralFlags, StyleRule, StyleRules};
use nativeview_tables::tables::{
    register_core_tables, BackgroundFillRes, BorderCornerJoin, BorderStyle, BoxBorders,
    CornerCurve, CornerRadiusMode, CornerShapeKind, EdgeStripe, EdgeStripeSide, Layout, Overflow,
    Responsive, Visual,
};
use nativeview_tables::wide_color::{ColorSpace, WideColor};
use nativeview_tables::StylePatchExt;

fn test_palette() -> [ColorRgba; SEMANTIC_COLOR_COUNT] {
    let mut colors = [ColorRgba::rgb(0x20, 0x20, 0x30); SEMANTIC_COLOR_COUNT];
    colors[SemanticColor::Background.index()] = ColorRgba::WHITE;
    colors[SemanticColor::Card.index()] = ColorRgba::rgb(0xF8, 0xFA, 0xFC);
    colors[SemanticColor::Primary.index()] = ColorRgba::rgb(0x25, 0x63, 0xEB);
    colors[SemanticColor::Destructive.index()] = ColorRgba::rgb(0xEF, 0x44, 0x44);
    colors[SemanticColor::Border.index()] = ColorRgba::rgb(0xCB, 0xD5, 0xE1);
    colors[SemanticColor::Ring.index()] = ColorRgba::rgb(0x3B, 0x82, 0xF6);
    colors[SemanticColor::Accent.index()] = ColorRgba::rgb(0xE2, 0xE8, 0xF0);
    colors
}

fn ssr_css_with_palette(
    setup: impl FnOnce(&mut nativeview_store::Transaction<'_>, &[ColorRgba; SEMANTIC_COLOR_COUNT]) -> Vec<NodeId>,
) -> String {
    register_core_tables();
    let pal = test_palette();
    let mut store = NodeStore::new();
    let mut changes = ChangeSet::default();
    let mut tx = store.tx();
    tx.set_root_token_palette(pal);
    let nodes = setup(&mut tx, &pal);
    tx.set_children(NodeId::ROOT, &nodes);
    tx.commit_into(&mut changes);
    let mut web = WebBackend::new();
    web.commit(&store, &changes).expect("commit");
    web.render_ssr(&store).style_css
}

fn node_css(store: &NodeStore, id: NodeId) -> String {
    let mut out = String::new();
    write_store_node_css(store, id, false, &mut out);
    out
}

fn sem_side_bb(side: usize, width: f32, role: SemanticColor, pal: &[ColorRgba; SEMANTIC_COLOR_COUNT], logical: bool) -> BoxBorders {
    let mut bb = BoxBorders::EMPTY;
    bb.logical_inline = logical;
    if width >= 0.0 { bb.set_side_width(side, width); }
    bb.set_side_color_semantic(side, Rgba::from(pal[role.index()]), SemanticColorSlot::role(role.index() as u8));
    bb
}

#[test]
fn flat_clip_activates_for_isolated_solid_rounded_and_logical_rtl_sides_only() {
    register_core_tables();
    let pal = test_palette();
    let mut store = NodeStore::new();
    let mut changes = ChangeSet::default();
    let (sharp, square, logical_s, logical_e, phys_top, phys_right, opp_tb, adjacent, spinner, follow_curve, concentric) = {
        let mut tx = store.tx();
        tx.set_root_token_palette(pal);
        let [sharp, square, logical_s, logical_e, phys_top, phys_right, opp_tb, adjacent, spinner, follow_curve, concentric] =
            core::array::from_fn(|_| tx.create());
        let bb_s = sem_side_bb(3, 4.0, SemanticColor::Primary, &pal, true);

        tx.edit::<Visual>(sharp).box_borders(Some(&bb_s));
        tx.edit::<Visual>(square).border_radius(12.0).corner_shape(CornerShapeKind::Square).box_borders(Some(&bb_s));
        tx.edit::<Visual>(logical_s).background(Rgba::new(255, 255, 255, 128)).border_radius(12.0).box_borders(Some(&bb_s));

        let mut bb_e = BoxBorders::EMPTY;
        bb_e.logical_inline = true; bb_e.set_side_width(1, 3.0); bb_e.set_side_color(1, Rgba::rgb(16, 185, 129));
        tx.edit::<Visual>(logical_e).border_radius(12.0).box_borders(Some(&bb_e));

        let mut bb_t = BoxBorders::EMPTY;
        bb_t.set_side_width(0, 4.0); bb_t.set_side_color(0, Rgba::rgb(239, 68, 68));
        tx.edit::<Visual>(phys_top).border_radius(10.0).box_borders(Some(&bb_t));

        let mut bb_r = BoxBorders::EMPTY;
        bb_r.set_side_width(1, 2.0); bb_r.set_side_color(1, Rgba::rgb(59, 130, 246));
        tx.edit::<Visual>(phys_right).border_radius(10.0).box_borders(Some(&bb_r));

        let mut bb_tb = BoxBorders::EMPTY;
        bb_tb.set_side_width(0, 4.0); bb_tb.set_side_color(0, Rgba::rgb(37, 99, 235));
        bb_tb.set_side_width(2, 2.0); bb_tb.set_side_color(2, Rgba::rgb(239, 68, 68));
        tx.edit::<Visual>(opp_tb).border_radius(12.0).box_borders(Some(&bb_tb));

        let mut bb_adj = BoxBorders::EMPTY;
        bb_adj.set_side_width(0, 4.0); bb_adj.set_side_color(0, Rgba::rgb(37, 99, 235));
        bb_adj.set_side_width(3, 4.0); bb_adj.set_side_color(3, Rgba::rgb(37, 99, 235));
        tx.edit::<Visual>(adjacent).border_radius(12.0).box_borders(Some(&bb_adj));

        let mut bb_spin = BoxBorders::EMPTY;
        bb_spin.set_side_color_semantic(0, Rgba::from(pal[SemanticColor::Primary.index()]), SemanticColorSlot::role(SemanticColor::Primary.index() as u8));
        tx.edit::<Visual>(spinner).border_width(2.0).border_color(Rgba::TRANSPARENT).border_radius(9999.0).box_borders(Some(&bb_spin));
        tx.edit::<Visual>(follow_curve).border_radius(12.0).border_corner_join(BorderCornerJoin::FollowCurve).box_borders(Some(&bb_s));
        tx.edit::<Visual>(concentric).corner_radius_mode(CornerRadiusMode::Concentric).box_borders(Some(&bb_s));

        tx.set_children(NodeId::ROOT, &[sharp, square, logical_s, logical_e, phys_top, phys_right, opp_tb, adjacent, spinner, follow_curve, concentric]);
        tx.commit_into(&mut changes);
        (sharp, square, logical_s, logical_e, phys_top, phys_right, opp_tb, adjacent, spinner, follow_curve, concentric)
    };

    for (label, id) in [("sharp", sharp), ("square", square), ("adjacent", adjacent), ("spinner", spinner), ("follow_curve", follow_curve)] {
        let css = node_css(&store, id);
        assert!(!css.contains("--nv-fb-"), "{label} must NOT activate flat-clip: {css}");
    }
    let spin_css = node_css(&store, spinner);
    assert!(spin_css.contains("border:2px solid transparent;border-top-color:var(--nv-primary);"), "{spin_css}");

    let s_css = node_css(&store, logical_s);
    assert!(!s_css.contains("background:"), "flat-clipped node must never emit background: shorthand: {s_css}");
    assert!(s_css.contains("background-color:rgba(255,255,255,"), "{s_css}");
    assert!(s_css.contains("border-inline-start:4px solid transparent;"), "{s_css}");
    assert!(s_css.contains("--nv-fb-w3:4px;--nv-fb-c3:var(--nv-primary);"), "{s_css}");
    assert!(
        s_css.contains("--nv-fb-img:linear-gradient(calc(90deg + 180deg * var(--nv-rtl,0)),var(--nv-fb-c3) var(--nv-fb-w3),transparent var(--nv-fb-w3));"),
        "{s_css}"
    );
    assert!(s_css.contains("background-image:var(--nv-fb-img),var(--nv-bg-img,none);background-origin:border-box;background-clip:border-box;"), "{s_css}");

    let e_css = node_css(&store, logical_e);
    assert!(e_css.contains("border-inline-end:3px solid transparent;"), "{e_css}");
    assert!(e_css.contains("linear-gradient(calc(270deg - 180deg * var(--nv-rtl,0)),var(--nv-fb-c1) var(--nv-fb-w1),transparent var(--nv-fb-w1))"), "{e_css}");

    let t_css = node_css(&store, phys_top);
    assert!(t_css.contains("linear-gradient(180deg,var(--nv-fb-c0) var(--nv-fb-w0),transparent var(--nv-fb-w0))"), "{t_css}");
    let r_css = node_css(&store, phys_right);
    assert!(r_css.contains("linear-gradient(270deg,var(--nv-fb-c1) var(--nv-fb-w1),transparent var(--nv-fb-w1))"), "{r_css}");

    let tb_css = node_css(&store, opp_tb);
    assert!(tb_css.contains("border-top:4px solid transparent;") && tb_css.contains("border-bottom:2px solid transparent;"), "{tb_css}");
    assert!(
        tb_css.contains("--nv-fb-img:linear-gradient(180deg,var(--nv-fb-c0) var(--nv-fb-w0),transparent var(--nv-fb-w0)),linear-gradient(0deg,var(--nv-fb-c2) var(--nv-fb-w2),transparent var(--nv-fb-w2));"),
        "{tb_css}"
    );

    let conc_css = node_css(&store, concentric);
    assert!(conc_css.contains("border-inline-start:4px solid transparent;") && conc_css.contains("--nv-fb-img:"), "{conc_css}");
}

#[test]
fn flat_clip_layers_above_background_fill_and_handles_all_state_patches() {
    let grad = BackgroundFillRes(BackgroundFill::Linear(LinearGradient::new(
        90.0,
        vec![
            GradientStop::new(0.0, ColorRgba::rgb(14, 165, 233)),
            GradientStop::new(1.0, ColorRgba::rgb(99, 102, 241)),
        ],
    )));
    let hover_grad = BackgroundFillRes(BackgroundFill::Linear(LinearGradient::new(
        180.0,
        vec![
            GradientStop::new(0.0, ColorRgba::rgb(236, 72, 153)),
            GradientStop::new(1.0, ColorRgba::rgb(168, 85, 247)),
        ],
    )));
    let wide_solid = BackgroundFillRes(BackgroundFill::WideSolid(WideColor::new(
        0.2, 0.4, 0.9, 1.0, ColorSpace::DisplayP3,
    )));

    let css = ssr_css_with_palette(|tx, pal| {
        let card = tx.create();
        let mut bb = BoxBorders::EMPTY;
        bb.logical_inline = true;
        bb.set_side_width(3, 4.0);
        bb.set_side_color_semantic(
            3,
            Rgba::from(pal[SemanticColor::Primary.index()]),
            SemanticColorSlot::role(SemanticColor::Primary.index() as u8),
        );
        tx.edit::<Visual>(card)
            .border_radius(12.0)
            .background_fill(Some(&grad))
            .box_borders(Some(&bb));

        // State patches on the flat-clipped card:
        // 1. hover:border-s-destructive + hover:border-s-8 + hover:bg-linear-*
        // 2. focus:border-follow-curve
        // 3. active:bg-accent (solid semantic bg -> clears --nv-bg-img, never background-image:none!)
        // 4. dark:border-s-destructive + hc:border-s-primary
        let mut bb_hover = BoxBorders::EMPTY;
        bb_hover.logical_inline = true;
        bb_hover.set_side_width(3, 8.0);
        bb_hover.set_side_color_semantic(
            3,
            Rgba::from(pal[SemanticColor::Destructive.index()]),
            SemanticColorSlot::role(SemanticColor::Destructive.index() as u8),
        );
        let mut bb_hc = BoxBorders::EMPTY;
        bb_hc.logical_inline = true;
        bb_hc.set_side_color(3, Rgba::rgb(255, 255, 0));

        tx.with_temp_resources(|scope| {
            let bb_h_id = scope.intern(&bb_hover);
            let h_grad_id = scope.intern(&hover_grad);
            let solid_id = scope.intern(&wide_solid);
            let bb_hc_id = scope.intern(&bb_hc);

            let mut p_hover = RowPatch::new().box_borders_id(bb_h_id);
            p_hover.set_res_id(Visual::BACKGROUND_FILL, h_grad_id);

            let mut p_focus = RowPatch::new();
            p_focus.set(Visual::BORDER_CORNER_JOIN, BorderCornerJoin::FollowCurve);

            let mut p_active = RowPatch::new();
            p_active.set_res_id(Visual::BACKGROUND_FILL, solid_id);

            let p_dark = RowPatch::new().box_borders_id(bb_h_id);
            let p_hc = RowPatch::new().box_borders_id(bb_hc_id);

            scope.tx().edit::<Responsive>(card).style_rules(Some(&StyleRules::new(vec![
                StyleRule::state(InteractionState::HOVER, p_hover),
                StyleRule::state(InteractionState::FOCUS, p_focus),
                StyleRule::state(InteractionState::ACTIVE, p_active),
                StyleRule::media(MediaQuery::dark(), p_dark),
                StyleRule::media(MediaQuery::EMPTY.and_contrast(MediaContrast::More), p_hc),
            ])));
        });

        // Rounded parent with `divide-y` (`CHILDREN_NOT_FIRST`) must NOT emit flat-clip onto children!
        let div_parent = tx.create();
        let c0 = tx.create();
        let c1 = tx.create();
        tx.set_children(div_parent, &[c0, c1]);
        tx.edit::<Visual>(div_parent).border_radius(16.0);
        let mut div_bb = BoxBorders::EMPTY;
        div_bb.set_side_width(0, 1.0);
        div_bb.set_side_color(0, Rgba::rgb(203, 213, 225));
        tx.with_temp_resources(|scope| {
            let rid = scope.intern(&div_bb);
            let patch = RowPatch::new().box_borders_id(rid);
            let mut pred = RulePredicate::default();
            pred.state.structural = StructuralFlags::CHILDREN_NOT_FIRST;
            scope.tx().edit::<Responsive>(div_parent).style_rules(Some(&StyleRules::new(vec![
                StyleRule::new(pred, patch),
            ])));
        });

        vec![card, div_parent]
    });

    // Base layers gradient via --nv-bg-img below --nv-fb-img, never `background:` shorthand.
    assert!(css.contains("--nv-bg-img:linear-gradient(90deg,#0ea5e9 0%,#6366f1 100%);"), "{css}");
    assert!(css.contains("background-image:var(--nv-fb-img),var(--nv-bg-img,none);"), "{css}");
    assert!(!css.contains("background:linear-gradient(90deg"), "{css}");

    // Hover updates width, color var, and --nv-bg-img without concrete border-inline-start-color or wiping background-image.
    assert!(css.contains("--nv-bg-img:linear-gradient(180deg,#ec4899 0%,#a855f7 100%);"), "{css}");
    assert!(css.contains("border-inline-start-width:8px;--nv-fb-w3:8px;--nv-fb-c3:var(--nv-destructive);"), "{css}");
    assert!(!css.contains("border-inline-start-color:var(--nv-destructive)"), "{css}");

    // Focus switches to FollowCurve: clears --nv-fb-img and restores concrete border-inline-start-color:var(--nv-fb-c3).
    assert!(css.contains("--nv-fb-img:none;border-inline-start-color:var(--nv-fb-c3);"), "{css}");

    // Active solid BackgroundFill clears --nv-bg-img:none instead of background-image:none.
    assert!(css.contains("--nv-bg-img:none;background-color:color(display-p3 "), "{css}");
    assert!(!css.contains("background-image:none;"), "{css}");

    // Dark & high-contrast media rules update --nv-fb-c3 cleanly.
    assert!(css.contains("(prefers-color-scheme:dark)") && css.contains("(prefers-contrast:more)"), "{css}");
    assert!(css.contains("--nv-fb-c3:#ffff00;"), "{css}");

    // Parent `rounded-xl divide-y` emits plain `border-top-width:1px;border-top-style:solid;border-top-color:#cbd5e1;`.
    assert!(css.contains("){border-top-width:1px;border-top-style:solid;border-top-color:#cbd5e1;}"), "{css}");
}

#[test]
fn squircle_with_flat_clip_omits_supports_border_color_restore() {
    let css = ssr_css_with_palette(|tx, pal| {
        let sq = tx.create();
        let mut bb = BoxBorders::EMPTY;
        bb.logical_inline = true;
        bb.set_side_width(3, 4.0);
        bb.set_side_color_semantic(
            3,
            Rgba::from(pal[SemanticColor::Primary.index()]),
            SemanticColorSlot::role(SemanticColor::Primary.index() as u8),
        );
        tx.edit::<Visual>(sq)
            .border_radius(18.0)
            .corner_curve(CornerCurve::Continuous)
            .box_borders(Some(&bb));
        vec![sq]
    });
    assert!(css.contains("border-inline-start:4px solid transparent;"), "{css}");
    assert!(css.contains("--nv-fb-w3:4px;--nv-fb-c3:var(--nv-primary);"), "{css}");
    assert!(css.contains("@supports (corner-shape:scoop){") && css.contains("{--nv-bs-eff-clip:none;}"), "{css}");
    assert!(
        !css.contains("--nv-bs-eff-bc:var(--nv-bs-bc);") && !css.contains("border-color:var(--nv-bs-bc);"),
        "flat-clipped squircle must NOT emit native border color restore inside @supports:\n{css}"
    );
}

#[test]
fn edge_stripe_paints_in_padding_box_coexists_with_border_fill_ring_outline_and_flat_clip() {
    let grad = BackgroundFillRes(BackgroundFill::Linear(LinearGradient::new(
        135.0,
        vec![
            GradientStop::new(0.0, ColorRgba::rgb(30, 41, 59)),
            GradientStop::new(1.0, ColorRgba::rgb(15, 23, 42)),
        ],
    )));
    let css = ssr_css_with_palette(|tx, pal| {
        // 1. Card with full 1px border + BackgroundFill + focus-visible ring + outline + logical Start EdgeStripe
        let card = tx.create();
        let mut bb = BoxBorders::EMPTY;
        bb.set_stripe(EdgeStripe::semantic(
            EdgeStripeSide::Start,
            4.0,
            Rgba::from(pal[SemanticColor::Primary.index()]),
            SemanticColor::Primary,
        ));
        bb.set_ring_width(2.0);
        bb.set_ring_color_semantic(
            Rgba::from(pal[SemanticColor::Ring.index()]),
            SemanticColorSlot::role(SemanticColor::Ring.index() as u8),
        );
        tx.edit::<Visual>(card)
            .border_width(1.0)
            .border_color(Rgba::from(pal[SemanticColor::Border.index()]))
            .border_radius(12.0)
            .outline_width(2.0)
            .outline_color(Rgba::rgb(100, 116, 139))
            .background_fill(Some(&grad))
            .box_borders(Some(&bb));
        tx.set_semantic_colors(
            card,
            SemanticColorBindings {
                border_color: SemanticColorSlot::role(SemanticColor::Border.index() as u8),
                ..SemanticColorBindings::EMPTY
            },
        );

        // State patches on striped card:
        // - hover:stripe-destructive (color-only, preserves width)
        // - md:stripe-s-8 (width-only, preserves color)
        // - focus:stripe-none (clears stripe cleanly)
        // - active:stripe-e-3 (side swap -> re-emits --nv-es-img)
        let mut bb_dest = BoxBorders::EMPTY;
        bb_dest.set_stripe(EdgeStripe::semantic(
            EdgeStripeSide::Start,
            4.0,
            Rgba::from(pal[SemanticColor::Destructive.index()]),
            SemanticColor::Destructive,
        ));
        let mut bb_wide = BoxBorders::EMPTY;
        bb_wide.set_stripe(EdgeStripe::semantic(
            EdgeStripeSide::Start,
            8.0,
            Rgba::from(pal[SemanticColor::Primary.index()]),
            SemanticColor::Primary,
        ));
        let mut bb_none = BoxBorders::EMPTY;
        bb_none.set_stripe(EdgeStripe::new(EdgeStripeSide::Top, 0.01, Rgba::TRANSPARENT));
        let mut bb_end = BoxBorders::EMPTY;
        bb_end.set_stripe(EdgeStripe::new(EdgeStripeSide::End, 3.0, Rgba::rgb(16, 185, 129)));
        tx.with_temp_resources(|scope| {
            let (d_id, w_id, n_id, e_id) = (
                scope.intern(&bb_dest),
                scope.intern(&bb_wide),
                scope.intern(&bb_none),
                scope.intern(&bb_end),
            );
            scope.tx().edit::<Responsive>(card).style_rules(Some(&StyleRules::new(vec![
                StyleRule::state(InteractionState::HOVER, RowPatch::new().box_borders_id(d_id)),
                StyleRule::media(MediaQuery::min_width(768), RowPatch::new().box_borders_id(w_id)),
                StyleRule::state(InteractionState::FOCUS, RowPatch::new().box_borders_id(n_id)),
                StyleRule::state(InteractionState::ACTIVE, RowPatch::new().box_borders_id(e_id)),
            ])));
        });

        // 2. Simultaneous 2 opposite flat-clipped borders (`border-t-4 border-b-4`) AND `EdgeStripe` (`stripe-s-3`)!
        let combo = tx.create();
        let mut bb_combo = BoxBorders::EMPTY;
        bb_combo.set_side_width(0, 4.0);
        bb_combo.set_side_color(0, Rgba::rgb(37, 99, 235));
        bb_combo.set_side_width(2, 4.0);
        bb_combo.set_side_color(2, Rgba::rgb(239, 68, 68));
        bb_combo.set_stripe(EdgeStripe::new(EdgeStripeSide::Left, 3.0, Rgba::rgb(245, 158, 11)));
        tx.edit::<Visual>(combo).border_radius(12.0).box_borders(Some(&bb_combo));

        // 3. Base without stripe, adding stripe on SELECTED + gradient on HOVER (overlapping composition!).
        let added = tx.create();
        tx.edit::<Visual>(added).background(Rgba::WHITE).border_radius(10.0);
        tx.with_temp_resources(|scope| {
            let s_id = scope.intern(&bb_end);
            let g_id = scope.intern(&grad);
            let mut p_hover = RowPatch::new();
            p_hover.set_res_id(Visual::BACKGROUND_FILL, g_id);
            scope.tx().edit::<Responsive>(added).style_rules(Some(&StyleRules::new(vec![
                StyleRule::state(InteractionState::SELECTED, RowPatch::new().box_borders_id(s_id)),
                StyleRule::state(InteractionState::HOVER, p_hover),
            ])));
        });

        vec![card, combo, added]
    });

    // Card 1: padding-box EdgeStripe layered above --nv-bg-img alongside 1px border, ring, and outline.
    assert!(css.contains("border:1px solid var(--nv-border);"), "{css}");
    assert!(css.contains("outline:2px solid #64748b;"), "{css}");
    assert!(css.contains("box-shadow:0 0 0 2px var(--nv-ring);"), "{css}");
    assert!(css.contains("--nv-es-w:4px;--nv-es-c:var(--nv-primary);"), "{css}");
    assert!(
        css.contains("--nv-es-img:linear-gradient(calc(90deg + 180deg * var(--nv-rtl,0)),var(--nv-es-c) var(--nv-es-w),transparent var(--nv-es-w));"),
        "{css}"
    );
    assert!(css.contains("background-image:var(--nv-es-img),var(--nv-bg-img,none);background-origin:padding-box,border-box;background-clip:padding-box,border-box;"), "only the stripe layer starts at and clips to the padding box; the card's own background stays under a translucent border:\n{css}");
    assert!(!css.contains("::before") && !css.contains("::after") && !css.contains("overflow:hidden"), "{css}");

    // Composable state patches on Card 1:
    assert!(css.contains(":where(:hover){--nv-es-c:var(--nv-destructive);}"), "hover color-only must not reset width:\n{css}");
    assert!(css.contains("{--nv-es-w:8px;}"), "md width-only must not reset color:\n{css}");
    assert!(css.contains(":where(:focus){--nv-es-w:0px;--nv-es-c:transparent;}"), "stripe-none must zero width & color:\n{css}");
    assert!(css.contains("linear-gradient(calc(270deg - 180deg * var(--nv-rtl,0)),var(--nv-es-c) var(--nv-es-w),transparent var(--nv-es-w));"), "{css}");

    // Card 2: 2 opposite flat-clipped sides + padding-box stripe -> 4-layer per-layer origin/clip!
    assert!(
        css.contains("background-image:var(--nv-fb-img),var(--nv-es-img),var(--nv-bg-img,none);background-origin:border-box,border-box,padding-box,border-box;background-clip:border-box,border-box,padding-box,border-box;"),
        "2 flat-clipped sides + stripe + bg must emit exact 4-layer origin/clip:\n{css}"
    );

    // Card 3: overlapping aria-selected:stripe + hover:bg-linear compose via --nv-bg-img.
    assert!(css.contains("background-color:#ffffff;--nv-bg-img:none;background-image:var(--nv-bg-img,none);background-origin:border-box;"), "{css}");
    assert!(css.contains("[aria-selected=\"true\"]") && css.contains("background-image:var(--nv-es-img),var(--nv-bg-img,none);"), "{css}");
}

#[test]
fn dynamic_churning_inline_squircle_preserves_supports_border_and_clip_via_non_inheriting_vars() {
    register_core_tables();
    assert!(
        NV_BASE_RESET_CSS.contains("@property --nv-bs-eff-bc{syntax:\"*\";inherits:false}")
            && NV_BASE_RESET_CSS.contains("@property --nv-bs-eff-clip{syntax:\"*\";inherits:false}")
            && NV_BASE_RESET_CSS.contains("@property --nv-bg-img{syntax:\"*\";inherits:false}"),
        "base reset must register non-inheriting @property descriptors"
    );

    let mut store = NodeStore::new();
    let mut changes = ChangeSet::default();
    let card = {
        let mut tx = store.tx();
        let n = tx.create();
        tx.edit::<Layout>(n).width(Length::points(240.0)).height(Length::points(120.0));
        tx.edit::<Visual>(n)
            .background(Rgba::rgb(15, 23, 42))
            .overflow_x(Overflow::Hidden)
            .overflow_y(Overflow::Hidden)
            .border_width(2.0)
            .border_color(Rgba::rgb(0xd7, 0xd7, 0xdb))
            .border_radius(16.0)
            .corner_curve(CornerCurve::Continuous);
        tx.set_children(NodeId::ROOT, &[n]);
        tx.commit_into(&mut changes);
        n
    };

    let mut sheet = StyleSheetCache::live();
    let systems = WebTableRegistry::default();
    // Mutate background 3 times (crossing DYNAMIC_STYLE_CHURN_THRESHOLD = 2) so style moves to inline_fallback!
    let bgs = [Rgba::rgb(15, 23, 42), Rgba::rgb(30, 41, 59), Rgba::rgb(51, 65, 85), Rgba::rgb(71, 85, 105)];
    let mut last_applied = sheet.resolve_node(&store, card, &systems);
    for bg in &bgs[1..] {
        let mut tx = store.tx();
        tx.edit::<Visual>(card).background(*bg);
        tx.commit_into(&mut changes);
        last_applied = sheet.resolve_node(&store, card, &systems);
    }

    assert!(
        !last_applied.inline_fallback.is_empty(),
        "churning node must route to inline_fallback after 3 mutations"
    );
    assert!(
        last_applied.inline_fallback.contains("border:2px solid var(--nv-bs-eff-bc,transparent);")
            && last_applied.inline_fallback.contains("--nv-bs-bc:#d7d7db;")
            && last_applied.inline_fallback.contains("clip-path:var(--nv-bs-eff-clip,shape("),
        "inline_fallback must NEVER emit `border:2px solid transparent;` that masks @supports:\n{}",
        last_applied.inline_fallback
    );
    let (sheet_css, _) = sheet.serialize_css();
    assert!(
        sheet_css.contains("@supports (corner-shape:scoop){")
            && sheet_css.contains("{--nv-bs-eff-bc:var(--nv-bs-bc);--nv-bs-eff-clip:none;}"),
        "stylesheet must contain @supports upgrade setting --nv-bs-eff-bc and --nv-bs-eff-clip:\n{sheet_css}"
    );
    assert!(
        last_applied.classes.split_whitespace().any(|c| c.starts_with("nv-bs-")),
        "churning node must keep its @supports class token: {}",
        last_applied.classes
    );
}

#[test]
fn layout_patch_emits_max_width_none_and_max_height_none_for_length_auto() {
    let mut patch = RowPatch::new();
    patch.set(Layout::MAX_WIDTH, Length::AUTO);
    patch.set(Layout::MAX_HEIGHT, Length::AUTO);
    patch.set(Layout::MIN_WIDTH, Length::AUTO);
    patch.set(Layout::WIDTH, Length::AUTO);
    let mut words = Vec::new();
    assert!(patch.write_words(&mut words));
    let mut css = String::new();
    write_row_patch_view_decls(RowPatchView::from_words(&words).expect("valid patch"), None, &mut css);
    assert!(css.contains("max-width:none;"), "max-w-none must emit max-width:none: {css}");
    assert!(css.contains("max-height:none;"), "max-h-none must emit max-height:none: {css}");
    assert!(!css.contains("max-width:auto;") && !css.contains("max-height:auto;"), "{css}");
    assert!(css.contains("min-width:auto;") && css.contains("width:auto;"), "{css}");
}

#[test]
fn flat_clip_covers_scalar_isolation_all_exit_enter_transitions_and_3layer_stripe_combo() {
    let css = ssr_css_with_palette(|tx, pal| {
        // 1. Scalar `border-2 border-t-0 border-r-0 border-b-0 border-primary rounded-xl`:
        //    only left (side 3) survives -> activates flat-clip on side 3!
        let scalar_iso = tx.create();
        let mut bb_zero3 = BoxBorders::EMPTY;
        bb_zero3.set_side_width(0, 0.0);
        bb_zero3.set_side_width(1, 0.0);
        bb_zero3.set_side_width(2, 0.0);
        tx.edit::<Visual>(scalar_iso)
            .border_width(2.0)
            .border_color(Rgba::from(pal[SemanticColor::Primary.index()]))
            .border_radius(12.0)
            .box_borders(Some(&bb_zero3));
        tx.set_semantic_colors(
            scalar_iso,
            SemanticColorBindings {
                border_color: SemanticColorSlot::role(SemanticColor::Primary.index() as u8),
                ..SemanticColorBindings::EMPTY
            },
        );
        // Uniform scalar `hover:border-destructive` on flat-clipped node -> updates `--nv-fb-c3` only!
        let mut p_unif_c = RowPatch::new();
        p_unif_c.set(Visual::BORDER_COLOR, Rgba::from(pal[SemanticColor::Destructive.index()]));
        tx.edit::<Responsive>(scalar_iso)
            .style_rules(Some(&StyleRules::new(vec![StyleRule::state(InteractionState::HOVER, p_unif_c)])));

        // 2. Flat-clipped start + exit transitions: `hover:border-s-0`, `focus:border-t-2`, `active:border-s-dashed`.
        let exits = tx.create();
        let mut bb_s = BoxBorders::EMPTY;
        bb_s.logical_inline = true;
        bb_s.set_side_width(3, 4.0);
        bb_s.set_side_color(3, Rgba::rgb(37, 99, 235));
        tx.edit::<Visual>(exits).border_radius(12.0).box_borders(Some(&bb_s));
        let mut bb_s0 = BoxBorders::EMPTY;
        bb_s0.logical_inline = true;
        bb_s0.set_side_width(3, 0.0);
        let mut bb_t2 = BoxBorders::EMPTY;
        bb_t2.set_side_width(0, 2.0);
        bb_t2.set_side_color(0, Rgba::rgb(16, 185, 129));
        let mut bb_dash = BoxBorders::EMPTY;
        bb_dash.logical_inline = true;
        bb_dash.set_side_style(3, BorderStyle::Dashed);
        tx.with_temp_resources(|scope| {
            let (id_s0, id_t2, id_dash) = (scope.intern(&bb_s0), scope.intern(&bb_t2), scope.intern(&bb_dash));
            scope.tx().edit::<Responsive>(exits).style_rules(Some(&StyleRules::new(vec![
                StyleRule::state(InteractionState::HOVER, RowPatch::new().box_borders_id(id_s0)),
                StyleRule::state(InteractionState::FOCUS, RowPatch::new().box_borders_id(id_t2)),
                StyleRule::state(InteractionState::ACTIVE, RowPatch::new().box_borders_id(id_dash)),
            ])));
        });

        // 3. `FollowCurve` base + `hover:border-flat-clip` enters flat-clip cleanly!
        let enter_fc = tx.create();
        tx.edit::<Visual>(enter_fc)
            .border_radius(12.0)
            .border_corner_join(BorderCornerJoin::FollowCurve)
            .box_borders(Some(&bb_s));
        let mut p_flat = RowPatch::new();
        p_flat.set(Visual::BORDER_CORNER_JOIN, BorderCornerJoin::FlatClip);
        tx.edit::<Responsive>(enter_fc)
            .style_rules(Some(&StyleRules::new(vec![StyleRule::state(InteractionState::HOVER, p_flat)])));

        // 4. 1 flat-clipped side + 1 EdgeStripe -> exact 3-layer origin/clip;
        //    and 2 opposite flat sides + `hover:border-follow-curve` -> `--nv-fb-img:none,none;`.
        let one_plus_stripe = tx.create();
        let mut bb_1s = BoxBorders::EMPTY;
        bb_1s.set_side_width(0, 4.0);
        bb_1s.set_side_color(0, Rgba::rgb(37, 99, 235));
        bb_1s.set_stripe(EdgeStripe::new(EdgeStripeSide::Start, 3.0, Rgba::rgb(239, 68, 68)));
        tx.edit::<Visual>(one_plus_stripe).border_radius(12.0).box_borders(Some(&bb_1s));

        let two_opp = tx.create();
        let mut bb_2 = BoxBorders::EMPTY;
        bb_2.set_side_width(0, 4.0);
        bb_2.set_side_color(0, Rgba::rgb(37, 99, 235));
        bb_2.set_side_width(2, 4.0);
        bb_2.set_side_color(2, Rgba::rgb(239, 68, 68));
        tx.edit::<Visual>(two_opp).border_radius(12.0).box_borders(Some(&bb_2));
        let mut p_fc = RowPatch::new();
        p_fc.set(Visual::BORDER_CORNER_JOIN, BorderCornerJoin::FollowCurve);
        tx.edit::<Responsive>(two_opp)
            .style_rules(Some(&StyleRules::new(vec![StyleRule::state(InteractionState::HOVER, p_fc)])));

        vec![scalar_iso, exits, enter_fc, one_plus_stripe, two_opp]
    });

    // 1. Scalar isolated side + uniform border_color hover patch -> --nv-fb-c3 without border-color:
    assert!(css.contains("border:2px solid transparent;border-top-width:0;border-right-width:0;border-bottom-width:0;border-left:2px solid transparent;--nv-fb-w3:2px;--nv-fb-c3:var(--nv-primary);"), "{css}");
    assert!(css.contains(":where(:hover){--nv-fb-c3:#ef4444;}"), "{css}");
    // 2. Exit transitions: border-s-0 does NOT restore color; border-t-2 & border-s-dashed DO restore var(--nv-fb-c3)!
    assert!(css.contains(":where(:hover){--nv-fb-img:none;border-inline-start-width:0;}"), "{css}");
    assert!(css.contains(":where(:focus){--nv-fb-img:none;border-top-width:2px;border-top-style:solid;border-top-color:#10b981;border-inline-start-color:var(--nv-fb-c3);}"), "{css}");
    assert!(css.contains("border-inline-start-style:dashed;border-inline-start-color:var(--nv-fb-c3);"), "{css}");
    // 3. FollowCurve -> hover:border-flat-clip enters flat-clip cleanly!
    assert!(css.contains(":where(:hover){border-inline-start:4px solid transparent;--nv-fb-w3:4px;--nv-fb-c3:#2563eb;--nv-fb-img:"), "{css}");
    // 4a. 1 flat side + 1 stripe -> 3-layer origin/clip.
    assert!(css.contains("background-origin:border-box,padding-box,border-box;background-clip:border-box,padding-box,border-box;"), "{css}");
    // 4b. 2 opposite flat sides -> FollowCurve emits `--nv-fb-img:none,none;` + restores both sides.
    assert!(css.contains("--nv-fb-img:none,none;border-top-color:var(--nv-fb-c0);border-bottom-color:var(--nv-fb-c2);"), "{css}");
}
