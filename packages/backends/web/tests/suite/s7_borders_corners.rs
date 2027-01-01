//! Web Option-5 SSR CSS tests for Style IR v2 Slice S7:
//! - Per-side borders & logical `border-inline-start/end-*` with semantic `var(--nv-*)`
//! - `BorderStyle` (`solid`, `dashed`, `dotted`, `double`, `none`) on borders & outlines
//! - Composable `corner-shape` & logical `border-{start,end}-{start,end}-radius`
//! - Decoupled focus ring via multi-layer `box-shadow` (combining with `box-shadows`, never colliding with `outline`)
//! - Parent-authored `divide-*` emitting `> :where(:not([hidden])... ~ ...)` child combinators

use nativeview_abi::{ColorRgba, SemanticColor};
use nativeview_backend_web::{WebBackend, NV_BASE_RESET_CSS};
use nativeview_engine::StoreBackend;
use nativeview_store::{
    ChangeSet, NodeId, NodeStore, Rgba, RowPatch, SemanticColorBindings, SemanticColorSlot,
    SEMANTIC_COLOR_COUNT,
};
use nativeview_tables::interaction::InteractionState;
use nativeview_tables::rules::{RulePredicate, StructuralFlags, StyleRule, StyleRules};
use nativeview_tables::StylePatchExt;
use nativeview_tables::shape::{BoxShape, BoxShapeRes, CornerKind, CornerSpec};
use nativeview_tables::tables::{
    register_core_tables, BorderStyle, BoxBorders, BoxShadow, BoxShadows, CornerShapeKind,
    Responsive, Visual, SEM_SLOT_LEFT, SEM_SLOT_RING, SEM_SLOT_RING_OFFSET, SEM_SLOT_TOP,
};

fn test_palette() -> [ColorRgba; SEMANTIC_COLOR_COUNT] {
    let mut colors = [ColorRgba::rgb(0x20, 0x20, 0x30); SEMANTIC_COLOR_COUNT];
    colors[SemanticColor::Background.index()] = ColorRgba::WHITE;
    colors[SemanticColor::Primary.index()] = ColorRgba::rgb(0x25, 0x63, 0xEB);
    colors[SemanticColor::Destructive.index()] = ColorRgba::rgb(0xEF, 0x44, 0x44);
    colors[SemanticColor::Border.index()] = ColorRgba::rgb(0xCB, 0xD5, 0xE1);
    colors[SemanticColor::Ring.index()] = ColorRgba::rgb(0x3B, 0x82, 0xF6);
    colors
}

#[test]
fn s7_web_ssr_emits_per_side_borders_styles_logical_corners_rings_and_dividers() {
    register_core_tables();
    let mut store = NodeStore::new();
    let mut changes = ChangeSet::default();
    let pal = test_palette();

    {
        let mut tx = store.tx();
        tx.set_root_token_palette(pal);
        let n_sides = tx.create();
        let n_ring = tx.create();
        let n_logical = tx.create();
        let n_div = tx.create();
        let d0 = tx.create();
        let d1 = tx.create();
        tx.set_children(NodeId::ROOT, &[n_sides, n_ring, n_logical, n_div]);
        tx.set_children(n_div, &[d0, d1]);

        // 1. Per-side & logical inline borders with semantic vars + styles
        let mut sides_bb = BoxBorders::EMPTY;
        sides_bb.set_side_width(0, 2.0);
        sides_bb.set_side_color_semantic(
            0,
            Rgba::from(pal[SemanticColor::Border.index()]),
            SemanticColorSlot::role(SemanticColor::Border.index() as u8),
        );
        sides_bb.set_side_width(2, 4.0);
        sides_bb.set_side_style(2, BorderStyle::Dashed);
        sides_bb.logical_inline = true;
        sides_bb.set_side_width(3, 3.0);
        sides_bb.set_side_color_semantic(
            3,
            Rgba::from(pal[SemanticColor::Primary.index()]),
            SemanticColorSlot::role(SemanticColor::Primary.index() as u8),
        );
        tx.edit::<Visual>(n_sides).box_borders(Some(&sides_bb));

        // 2. Simultaneous outline + inset ring + ring-offset-color + box-shadow
        let mut ring_bb = BoxBorders::EMPTY;
        ring_bb.set_ring_width(2.0);
        ring_bb.set_ring_color_semantic(
            Rgba::from(pal[SemanticColor::Ring.index()]),
            SemanticColorSlot::role(SemanticColor::Ring.index() as u8),
        );
        ring_bb.set_ring_offset_width(2.0);
        ring_bb.set_ring_offset_color_semantic(
            Rgba::from(pal[SemanticColor::Background.index()]),
            SemanticColorSlot::role(SemanticColor::Background.index() as u8),
        );
        ring_bb.set_ring_inset(true);
        let shadows = BoxShadows(vec![BoxShadow {
            offset_x: 0.0,
            offset_y: 1.0,
            blur_radius: 2.0,
            spread_radius: 0.0,
            color: Rgba::new(0, 0, 0, 25),
            inset: false,
        }].into());
        tx.edit::<Visual>(n_ring)
            .outline_width(2.0)
            .outline_style(BorderStyle::Dotted)
            .outline_color(Rgba::from(pal[SemanticColor::Destructive.index()]))
            .box_shadows(Some(&shadows))
            .box_borders(Some(&ring_bb));
        tx.set_semantic_colors(
            n_ring,
            SemanticColorBindings {
                outline_color: SemanticColorSlot::role(SemanticColor::Destructive.index() as u8),
                ..SemanticColorBindings::EMPTY
            },
        );

        // 3. Logical border-radius (`rounded-s-xl`) + composable `hover:corner-scoop`
        let start_shape = BoxShapeRes(BoxShape::Rect {
            corners: [
                CornerSpec::new(12.0, CornerKind::Round),
                CornerSpec::new(0.0, CornerKind::Round),
                CornerSpec::new(0.0, CornerKind::Round),
                CornerSpec::new(12.0, CornerKind::Round),
            ],
        });
        let mut hover_patch = RowPatch::new();
        hover_patch.set(Visual::CORNER_SHAPE, CornerShapeKind::Scoop);
        let hover_rules = StyleRules::new(vec![StyleRule::state(InteractionState::HOVER, hover_patch)]);
        tx.edit::<Visual>(n_logical)
            .border_shape(Some(&start_shape))
            .corners_logical(true);
        tx.edit::<Responsive>(n_logical).style_rules(Some(&hover_rules));

        // 4. Parent-authored `divide-y-2 divide-dashed divide-border`
        let mut div_bb = BoxBorders::EMPTY;
        div_bb.set_side_width(0, 2.0);
        div_bb.set_side_style(0, BorderStyle::Dashed);
        div_bb.set_side_color_semantic(
            0,
            Rgba::from(pal[SemanticColor::Border.index()]),
            SemanticColorSlot::role(SemanticColor::Border.index() as u8),
        );
        assert!(div_bb.semantic_slots[SEM_SLOT_TOP].is_some());
        assert!(sides_bb.semantic_slots[SEM_SLOT_LEFT].is_some());
        assert!(ring_bb.semantic_slots[SEM_SLOT_RING].is_some());
        assert!(ring_bb.semantic_slots[SEM_SLOT_RING_OFFSET].is_some());
        tx.with_temp_resources(|scope| {
            let div_id = scope.intern(&div_bb);
            let mut div_patch = RowPatch::new();
            div_patch.set_res_id(Visual::BOX_BORDERS, div_id);
            let mut div_pred = RulePredicate::default();
            div_pred.state.structural = StructuralFlags::CHILDREN_NOT_FIRST;
            let div_rules = StyleRules::new(vec![StyleRule::new(div_pred, div_patch)]);
            scope.tx().edit::<Responsive>(n_div).style_rules(Some(&div_rules));
        });

        tx.commit_into(&mut changes);
    }

    let css = WebBackend::new().render_ssr_document(&store, &Default::default());

    assert!(css.contains("border-top-width:2px;"), "missing border-top-width:\n{css}");
    assert!(css.contains("border-top-style:solid;"), "missing border-top-style:\n{css}");
    assert!(css.contains("border-top-color:var(--nv-border);"), "missing semantic border-top-color:\n{css}");
    assert!(css.contains("border-bottom-width:4px;"), "missing border-bottom-width:\n{css}");
    assert!(css.contains("border-bottom-style:dashed;"), "missing border-bottom-style:\n{css}");
    assert!(css.contains("border-inline-start-width:3px;"), "missing logical border-inline-start-width:\n{css}");
    assert!(css.contains("border-inline-start-color:var(--nv-primary);"), "missing logical semantic color:\n{css}");

    assert!(css.contains("outline:2px dotted var(--nv-destructive);"), "outline must preserve dotted style & coexist with ring:\n{css}");
    assert!(
        css.contains("box-shadow:inset 0 0 0 2px var(--nv-background),inset 0 0 0 4px var(--nv-ring),"),
        "ring must emit inset offset + ring box-shadow layers before shadow-sm:\n{css}"
    );

    assert!(css.contains("border-start-start-radius:12px;"), "missing logical start-start radius:\n{css}");
    assert!(css.contains("border-end-start-radius:12px;"), "missing logical end-start radius:\n{css}");
    assert!(css.contains("corner-shape:scoop;"), "missing hover:corner-scoop:\n{css}");

    assert!(
        css.contains(" > :where(:not([hidden]):not([style*=\"display:none\"],[style*=\"display: none\"]) ~ :not([hidden]):not([style*=\"display:none\"],[style*=\"display: none\"])){border-top-width:2px;border-top-style:dashed;border-top-color:var(--nv-border);}"),
        "missing divide-y child combinator CSS:\n{css}"
    );
}

#[test]
fn s7_web_ssr_emits_uniform_border_color_for_side_only_widths_default_ring_color_and_hidden_attr() {
    register_core_tables();
    let mut store = NodeStore::new();
    let mut changes = ChangeSet::default();
    let pal = test_palette();
    {
        let mut tx = store.tx();
        tx.set_root_token_palette(pal);
        let n_side_sem = tx.create();
        let n_default_ring = tx.create();
        let n_hidden = tx.create();
        tx.set_children(NodeId::ROOT, &[n_side_sem, n_default_ring, n_hidden]);

        // `border-b border-border` (per-side width only + semantic Visual::border_color)
        let mut side_only = BoxBorders::EMPTY;
        side_only.set_side_width(2, 1.0);
        tx.edit::<Visual>(n_side_sem)
            .border_color(Rgba::from(pal[SemanticColor::Border.index()]))
            .box_borders(Some(&side_only));
        tx.set_semantic_colors(
            n_side_sem,
            SemanticColorBindings {
                border_color: SemanticColorSlot::role(SemanticColor::Border.index() as u8),
                ..SemanticColorBindings::EMPTY
            },
        );

        // `ring-2` with no explicit `ring-<color>` -> default Tailwind v4 ring color `rgba(59,130,246,0.5)`
        let mut ring_only = BoxBorders::EMPTY;
        ring_only.set_ring_width(2.0);
        tx.edit::<Visual>(n_default_ring).box_borders(Some(&ring_only));

        // Static `Display::None` -> emits HTML `hidden` attribute so `:not([hidden])` skips it
        tx.edit::<nativeview_tables::tables::Layout>(n_hidden)
            .display(nativeview_tables::tables::Display::None);
        tx.commit_into(&mut changes);
    }
    let doc = WebBackend::new().render_ssr_document(&store, &Default::default());
    assert!(
        doc.contains("border-color:var(--nv-border);border-bottom-width:1px;border-bottom-style:solid;"),
        "per-side width + semantic border-color must emit border-color:\n{doc}"
    );
    assert!(
        doc.contains("box-shadow:0 0 0 2px rgba(59,130,246,"),
        "default ring without explicit color must emit rgba(59,130,246,0.5), not transparent:\n{doc}"
    );
    assert!(
        doc.contains(" hidden>"),
        "static Display::None must emit HTML `hidden` attribute:\n{doc}"
    );
}

#[test]
fn s7_squircle_with_per_side_box_borders_preserves_side_colors() {
    register_core_tables();
    let mut store = NodeStore::new();
    let mut changes = ChangeSet::default();
    {
        let mut tx = store.tx();
        let id = tx.create();
        tx.set_children(NodeId::ROOT, &[id]);
        let sq = CornerSpec::new(18.0, CornerKind::Squircle);
        let flat = CornerSpec::new(0.0, CornerKind::Round);
        let shape = BoxShapeRes(BoxShape::corners(sq, sq, flat, flat));
        let mut bb = BoxBorders::EMPTY;
        bb.set_side_width(0, 1.0);
        bb.set_side_color(0, Rgba::new(24, 24, 27, 18));
        bb.set_side_width(1, 1.0);
        bb.set_side_color(1, Rgba::new(24, 24, 27, 18));
        bb.set_side_width(3, 1.0);
        bb.set_side_color(3, Rgba::new(24, 24, 27, 18));
        tx.edit::<Visual>(id)
            .border_shape(Some(&shape))
            .box_borders(Some(&bb));
        tx.commit_into(&mut changes);
    }

    let css = WebBackend::new().render_ssr_document(&store, &Default::default());
    assert!(
        css.contains("border-top-color:rgba(24,24,27,0.071);")
            || css.contains("border-top-color:rgba(24,24,27,0.07);"),
        "per-side border-top-color missing:\n{css}"
    );
    assert!(
        !css.contains("border-color:var(--nv-bs-bc);") && !css.contains("--nv-bs-eff-bc:var(--nv-bs-bc);"),
        "squircle @supports upgrade must not overwrite per-side border colors with transparent --nv-bs-bc:\n{css}"
    );
    assert!(
        css.contains("--nv-bs-eff-clip:none;"),
        "squircle @supports upgrade should still clear fallback clip-path:\n{css}"
    );
}

/// The CSS of a node that draws `ring` in `state`, on top of an own outline of `outline` pixels.
fn css_with_ring(state: InteractionState, ring: f32, outline: f32, patched_outline: Option<f32>) -> String {
    register_core_tables();
    let mut store = NodeStore::new();
    let mut changes = ChangeSet::default();
    let mut tx = store.tx();
    let id = tx.create();
    tx.set_children(NodeId::ROOT, &[id]);
    if outline > 0.0 {
        tx.edit::<Visual>(id).outline_width(outline).outline_style(BorderStyle::Solid).outline_color(Rgba::new(1, 2, 3, 255));
    }
    let mut borders = BoxBorders::EMPTY;
    borders.set_ring_width(ring);
    tx.with_temp_resources(|scope| {
        let borders = scope.intern(&borders);
        let mut patch = RowPatch::new().box_borders_id(borders);
        if let Some(width) = patched_outline {
            patch.set(Visual::OUTLINE_WIDTH, width);
        }
        let rules = StyleRules::new(vec![StyleRule::state(state, patch)]);
        scope.tx().edit::<Responsive>(id).style_rules(Some(&rules));
    });
    tx.commit_into(&mut changes);
    let mut web = WebBackend::new();
    web.commit(&store, &changes).expect("commit");
    web.render_ssr(&store).style_css
}

#[test]
fn a_focus_ring_replaces_the_outline_of_the_browser() {
    let gone = |css: &str| css.contains("0 0 0 2px") && css.contains(";outline:none;}");
    for state in [InteractionState::FOCUS_VISIBLE, InteractionState::FOCUS] {
        let css = css_with_ring(state, 2.0, 0.0, None);
        assert!(gone(&css), "{css}");
    }
    let hover = css_with_ring(InteractionState::HOVER, 2.0, 0.0, None);
    assert!(!gone(&hover), "a ring on hover says nothing about focus: {hover}");
    let removed = css_with_ring(InteractionState::FOCUS_VISIBLE, 0.0, 0.0, None);
    assert!(!removed.contains(";outline:none;}"), "without a ring the browser's stays: {removed}");
    let own = css_with_ring(InteractionState::FOCUS_VISIBLE, 2.0, 1.0, None);
    assert!(!gone(&own), "an outline of the node itself stays: {own}");
    let both = css_with_ring(InteractionState::FOCUS_VISIBLE, 2.0, 0.0, Some(3.0));
    assert!(!gone(&both), "an outline in the same state stays: {both}");
}

/// A border nobody gave a color draws nothing on any host. CSS would take the color of the text,
/// so the reset sets the color for every node, and no later reset rule may take it back (the
/// `border` shorthand does).
#[test]
fn a_border_without_a_color_is_invisible_not_text_colored() {
    let (_, base) = NV_BASE_RESET_CSS.split_once("@layer nv-base{").expect("base layer");
    assert!(base.contains(":where(.nv:not(input,select,hr)){border-color:transparent;border-style:solid;border-width:0}"), "{base}");
    for rule in base.split('}') {
        let Some((selector, decls)) = rule.split_once('{') else { continue };
        assert!(!decls.split(';').any(|d| d.starts_with("border:")), "{selector} resets the border color: {decls}");
    }
}

/// The CSS of a node of border color `color` whose border only `state` widens.
fn css_with_border_in(state: InteractionState, color: Option<Rgba>, uniform: bool) -> String {
    register_core_tables();
    let mut store = NodeStore::new();
    let mut changes = ChangeSet::default();
    let mut tx = store.tx();
    let id = tx.create();
    tx.set_children(NodeId::ROOT, &[id]);
    if let Some(color) = color {
        tx.edit::<Visual>(id).border_color(color);
    }
    let mut bottom = BoxBorders::EMPTY;
    bottom.set_side_width(2, 3.0);
    tx.with_temp_resources(|scope| {
        let mut patch = RowPatch::new();
        if uniform {
            patch.set(Visual::BORDER_WIDTH, 3.0);
            patch.set(Visual::BORDER_STYLE, BorderStyle::Solid);
        } else {
            patch = patch.box_borders_id(scope.intern(&bottom));
        }
        let rules = StyleRules::new(vec![StyleRule::state(state, patch)]);
        scope.tx().edit::<Responsive>(id).style_rules(Some(&rules));
    });
    tx.commit_into(&mut changes);
    let mut web = WebBackend::new();
    web.commit(&store, &changes).expect("commit");
    web.render_ssr(&store).style_css
}

#[test]
fn a_border_that_only_a_state_widens_has_the_color_of_the_node() {
    for uniform in [false, true] {
        let css = css_with_border_in(InteractionState::HOVER, Some(Rgba::new(1, 2, 3, 255)), uniform);
        assert!(css.contains("border-color:#010203;"), "uniform {uniform}: {css}");
        assert!(css.contains("width:3px;"), "uniform {uniform}: {css}");
        let plain = css_with_border_in(InteractionState::HOVER, None, uniform);
        assert!(!plain.contains("border-color:"), "the reset already says transparent: {plain}");
    }
}
