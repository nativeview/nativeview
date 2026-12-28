use nativeview_abi::{ColorRgba, SurfaceId};
use nativeview_tables::paint::{BackgroundFill, GradientStop};
use nativeview_tables::tables::{
    BackgroundFillRes, BoxShadows, Layout, Scroll, TextContent, Typography, Visual,
};
use nativeview_engine::{StoreBackend, Viewport};
use nativeview_store::{ChangeSet, Length, NodeId, NodeStore, Rgba};

use nativeview_tables::tables::BoxShadow;

use crate::{PaintOp, PixelBuffer, SkiaBackend};

#[test]
fn skia_commit_display_list_gradients_shadows_scroll_and_rasterize() {
    let mut store = NodeStore::new();
    let mut changes = ChangeSet::default();
    let mut backend = SkiaBackend::new();
    backend.set_viewport(
        SurfaceId::ROOT,
        Viewport {
            width: 320.0,
            height: 200.0,
            scale_factor: 1.0,
        },
    );

    let mut tx = store.tx();
    let card = tx.create();
    let label = tx.create();
    let scroller = tx.create();
    let tall = tx.create();
    tx.set_children(NodeId::ROOT, &[card, scroller]);
    tx.set_children(card, &[label]);
    tx.set_children(scroller, &[tall]);

    tx.edit::<Layout>(card)
        .width(Length::points(280.0))
        .height(Length::points(80.0))
        .margin_left(Length::points(16.0))
        .margin_top(Length::points(12.0));
    tx.edit::<Visual>(card)
        .border_radius(10.0)
        .border_width(2.0)
        .border_color(Rgba::rgb(56, 189, 248))
        .box_shadows(Some(&BoxShadows::new(vec![BoxShadow::new(
            0.0,
            4.0,
            12.0,
            Rgba::new(0, 0, 0, 102),
        )])))
        .background_fill(Some(&BackgroundFillRes(BackgroundFill::linear(
            90.0,
            vec![
                GradientStop::new(0.0, ColorRgba::rgb(37, 99, 235)),
                GradientStop::new(1.0, ColorRgba::rgb(124, 58, 237)),
            ],
        ))));
    tx.edit::<TextContent>(label).text("Hello Skia NV02");
    tx.edit::<Typography>(label)
        .color(Rgba::WHITE)
        .font_size(18.0)
        .font_weight(700);

    tx.edit::<Layout>(scroller)
        .width(Length::points(280.0))
        .height(Length::points(90.0));
    tx.edit::<Scroll>(scroller).axes(nativeview_tables::tables::ScrollAxes::Vertical);
    tx.edit::<Layout>(tall)
        .flex_shrink(0.0)
        .height(Length::points(300.0));
    tx.edit::<Visual>(tall).background(Rgba::rgb(16, 185, 129));
    tx.commit_into(&mut changes);

    backend.commit(&store, &changes).unwrap();

    let dl = backend.materialize_display_list();
    assert!(dl
        .ops
        .iter()
        .any(|op| matches!(op, PaintOp::DrawShadow { .. })));
    assert!(dl
        .ops
        .iter()
        .any(|op| matches!(op, PaintOp::FillRoundedRectGradient { .. })));

    let mut buf = PixelBuffer::new(320, 200);
    backend.rasterize_with_store(&store, &mut buf, ColorRgba::rgb(11, 17, 32));
    // Gradient card interior pixel at (40, 40) is non-background.
    assert_ne!(buf.get_rgb(40, 40), Some((11, 17, 32)));

    // Scroll clamping works on Scroll table nodes.
    let (_, sy) = backend.set_scroll_offset(&store, scroller, 0.0, 999.0);
    assert!((sy - 210.0).abs() < 1.0, "expected clamped ~210, got {sy}");
}

#[test]
fn skia_hit_test_recurses_into_visible_child_under_visibility_hidden_parent() {
    use nativeview_abi::InteractionEvent;
    use nativeview_tables::tables::{Interaction, ScrollAxes, Visibility};

    let mut store = NodeStore::new();
    let mut changes = ChangeSet::default();
    let mut backend = SkiaBackend::new();
    backend.set_viewport(
        SurfaceId::ROOT,
        Viewport {
            width: 300.0,
            height: 300.0,
            scale_factor: 1.0,
        },
    );

    let (hidden_parent, inherit_child, visible_child) = {
        let mut tx = store.tx();
        let p = tx.create();
        let inh = tx.create();
        let vis = tx.create();
        tx.set_children(NodeId::ROOT, &[p]);
        tx.set_children(p, &[inh, vis]);
        tx.edit::<Layout>(p)
            .width(Length::points(200.0))
            .height(Length::points(200.0));
        tx.edit::<Visual>(p)
            .visibility(Visibility::Hidden)
            .background(Rgba::rgb(255, 0, 0));
        tx.edit::<Interaction>(p).listen(InteractionEvent::Press);
        // Ordinary `Inherit` child under Hidden parent: neither painted nor hit-testable (including scroll & interaction).
        tx.edit::<Layout>(inh)
            .width(Length::points(80.0))
            .height(Length::points(80.0));
        tx.edit::<Visual>(inh).background(Rgba::rgb(0, 0, 255));
        tx.edit::<Scroll>(inh).axes(ScrollAxes::Vertical);
        tx.edit::<Interaction>(inh).listen(InteractionEvent::Press);
        // Explicit `Visible` child under Hidden parent: painted, hit-testable, interaction & scroll eligible.
        tx.edit::<Layout>(vis)
            .width(Length::points(80.0))
            .height(Length::points(80.0));
        tx.edit::<Visual>(vis)
            .visibility(Visibility::Visible)
            .background(Rgba::rgb(0, 255, 0));
        tx.edit::<Scroll>(vis).axes(ScrollAxes::Vertical);
        tx.edit::<Interaction>(vis).listen(InteractionEvent::Press);
        tx.commit_into(&mut changes);
        (p, inh, vis)
    };
    backend.commit(&store, &changes).unwrap();

    // DisplayList must NOT paint hidden_parent (red) or inherit_child (blue), and MUST paint visible_child (green).
    let painted_colors: Vec<ColorRgba> = backend
        .materialize_display_list()
        .ops
        .iter()
        .filter_map(|op| match op {
            PaintOp::FillRoundedRect { color, .. } => Some(*color),
            _ => None,
        })
        .collect();
    assert!(!painted_colors.contains(&ColorRgba::rgb(255, 0, 0)), "hidden parent must not paint");
    assert!(!painted_colors.contains(&ColorRgba::rgb(0, 0, 255)), "inherit child under hidden parent must not paint");
    assert!(painted_colors.contains(&ColorRgba::rgb(0, 255, 0)), "explicit Visible child under hidden parent must paint");

    let inh_r = backend.layout_of(inherit_child).unwrap();
    let vis_r = backend.layout_of(visible_child).unwrap();
    assert_eq!(backend.hit_test(&store, inh_r.x + 10.0, inh_r.y + 10.0), None);
    assert_eq!(backend.hit_test_interaction(&store, inh_r.x + 10.0, inh_r.y + 10.0), None);
    assert_eq!(backend.hit_test_scroll_container(&store, inh_r.x + 10.0, inh_r.y + 10.0), None);
    assert_eq!(backend.hit_test(&store, vis_r.x + 10.0, vis_r.y + 10.0), Some(visible_child));
    assert_eq!(
        backend.hit_test_interaction(&store, vis_r.x + 10.0, vis_r.y + 10.0),
        Some(visible_child)
    );
    assert_eq!(
        backend.hit_test_scroll_container(&store, vis_r.x + 10.0, vis_r.y + 10.0),
        Some(visible_child)
    );
    assert_eq!(backend.hit_test(&store, 190.0, 190.0), None);
    let _ = hidden_parent;
}

#[test]
fn skia_inherited_typography_and_explicit_default_resets() {
    use core::num::NonZeroU16;
    use nativeview_tables::tables::VerticalAlign;
    use nativeview_store::ResolvedRow;

    let mut store = NodeStore::new();
    let mut changes = ChangeSet::default();
    let mut backend = SkiaBackend::new();
    backend.set_viewport(
        SurfaceId::ROOT,
        Viewport {
            width: 300.0,
            height: 200.0,
            scale_factor: 1.0,
        },
    );

    let (parent, child_inherit, child_reset) = {
        let mut tx = store.tx();
        let p = tx.create();
        let c1 = tx.create();
        let c2 = tx.create();
        tx.set_children(NodeId::ROOT, &[p]);
        tx.set_children(p, &[c1, c2]);
        tx.edit::<Layout>(p)
            .width(Length::points(280.0))
            .height(Length::points(120.0));
        tx.edit::<Typography>(p)
            .color(Rgba::WHITE)
            .font_weight(700)
            .font_size(22.0)
            .max_lines(NonZeroU16::new(2))
            .vertical_align(VerticalAlign::Middle);

        tx.edit::<TextContent>(c1).text("inherits");
        tx.edit::<TextContent>(c2).text("resets");
        // Explicitly write table defaults BLACK + 400 + None + Baseline to override ancestor.
        tx.edit::<Typography>(c2)
            .color(Rgba::BLACK)
            .font_weight(400)
            .max_lines(None)
            .vertical_align(VerticalAlign::Baseline);
        tx.commit_into(&mut changes);
        (p, c1, c2)
    };

    backend.commit(&store, &changes).unwrap();
    let mut seen_inherits = None;
    let mut seen_resets = None;
    for op in &backend.materialize_display_list().ops {
        match op {
            PaintOp::DrawText {
                text,
                font_size,
                font_weight,
                color,
                ..
            } => {
                if text == "inherits" {
                    seen_inherits = Some((*font_size, *font_weight, *color));
                } else if text == "resets" {
                    seen_resets = Some((*font_size, *font_weight, *color));
                }
            }
            PaintOp::DrawParagraph { paragraph, .. } => {
                if let Some(run) = paragraph.runs.first() {
                    let color = ColorRgba::from_u32(run.color);
                    if paragraph.text == "inherits" {
                        assert_eq!(paragraph.span.max_lines, 2);
                        seen_inherits = Some((run.font_size, run.font_weight, color));
                    } else if paragraph.text == "resets" {
                        assert_eq!(paragraph.span.max_lines, 0);
                        seen_resets = Some((run.font_size, run.font_weight, color));
                    }
                }
            }
            _ => {}
        }
    }
    assert_eq!(
        seen_inherits,
        Some((22.0, 700, ColorRgba::from(Rgba::WHITE)))
    );
    assert_eq!(
        seen_resets,
        Some((22.0, 400, ColorRgba::from(Rgba::BLACK)))
    );

    // `max_lines` and `vertical_align` inherit onto text-run leaf children unless explicitly reset.
    let root_r = ResolvedRow::<Typography>::root(&store);
    let p_r = ResolvedRow::<Typography>::resolve(&store, parent, &root_r);
    let c1_r = ResolvedRow::<Typography>::resolve(&store, child_inherit, &p_r);
    let c2_r = ResolvedRow::<Typography>::resolve(&store, child_reset, &p_r);
    assert_eq!(p_r.get().max_lines(), NonZeroU16::new(2));
    assert_eq!(p_r.get().vertical_align(), VerticalAlign::Middle);
    assert_eq!(c1_r.get().max_lines(), NonZeroU16::new(2));
    assert_eq!(c1_r.get().vertical_align(), VerticalAlign::Middle);
    assert!(c1_r.get().is_max_lines_explicit());
    assert!(c1_r.get().is_vertical_align_explicit());
    assert_eq!(c2_r.get().max_lines(), None);
    assert_eq!(c2_r.get().vertical_align(), VerticalAlign::Baseline);
    assert!(c2_r.get().is_max_lines_explicit());
    assert!(c2_r.get().is_vertical_align_explicit());
}

#[test]
fn draw_text_insets_rect_by_padding_and_border_matching_oracle() {
    let mut store = NodeStore::new();
    let mut changes = ChangeSet::default();
    let mut backend = SkiaBackend::new();
    backend.set_viewport(
        SurfaceId::ROOT,
        Viewport {
            width: 240.0,
            height: 120.0,
            scale_factor: 1.0,
        },
    );

    let mut tx = store.tx();
    let padded = tx.create();
    let plain = tx.create();
    tx.set_children(NodeId::ROOT, &[padded, plain]);

    tx.edit::<Layout>(padded)
        .width(Length::points(120.0))
        .height(Length::points(40.0))
        .padding_left(Length::points(10.0))
        .padding_right(Length::points(14.0))
        .padding_top(Length::points(6.0))
        .padding_bottom(Length::points(8.0));
    tx.edit::<Visual>(padded)
        .border_width(2.0)
        .border_color(Rgba::WHITE);
    tx.edit::<TextContent>(padded).text("Badge");
    tx.edit::<Typography>(padded)
        .color(Rgba::WHITE)
        .font_size(14.0);

    tx.edit::<Layout>(plain)
        .width(Length::points(100.0))
        .height(Length::points(24.0));
    tx.edit::<TextContent>(plain).text("Plain");
    tx.edit::<Typography>(plain)
        .color(Rgba::WHITE)
        .font_size(14.0);
    tx.commit_into(&mut changes);

    backend.commit(&store, &changes).unwrap();

    let padded_box = backend.layout_of(padded).expect("padded layout rect");
    let plain_box = backend.layout_of(plain).expect("plain layout rect");

    let dl = backend.materialize_display_list().clone();
    let oracle = backend.rebuild_display_list(&store).clone();
    assert_eq!(
        dl.ops, oracle.ops,
        "retained DrawText must match oracle DisplayList exactly"
    );

    let mut padded_text_rect = None;
    let mut plain_text_rect = None;
    for op in &dl.ops {
        if let PaintOp::DrawText { rect, text, .. } = op {
            if text == "Badge" {
                padded_text_rect = Some(*rect);
            } else if text == "Plain" {
                plain_text_rect = Some(*rect);
            }
        }
    }

    let pr = padded_text_rect.expect("Badge DrawText op");
    assert!((pr.x - (padded_box.x + 12.0)).abs() < 0.01, "left inset = pad 10 + border 2: {pr:?}");
    assert!((pr.y - (padded_box.y + 8.0)).abs() < 0.01, "top inset = pad 6 + border 2: {pr:?}");
    assert!(
        (pr.width - (padded_box.width - 28.0)).abs() < 0.01,
        "width = box - (10+2) - (14+2): {pr:?}"
    );
    assert!(
        (pr.height - (padded_box.height - 18.0)).abs() < 0.01,
        "height = box - (6+2) - (8+2): {pr:?}"
    );

    let zr = plain_text_rect.expect("Plain DrawText op");
    assert!((zr.x - plain_box.x).abs() < 0.01);
    assert!((zr.y - plain_box.y).abs() < 0.01);
    assert!((zr.width - plain_box.width).abs() < 0.01);
    assert!((zr.height - plain_box.height).abs() < 0.01);
}

#[test]
fn skia_rtl_logical_and_phys_padding_insets_match_taffy_and_oracle() {
    use nativeview_tables::tables::Direction;

    let mut store = NodeStore::new();
    let mut changes = ChangeSet::default();
    let mut backend = SkiaBackend::new();
    backend.layout_engine_mut().set_capture_box_edges(true);
    backend.set_viewport(
        SurfaceId::ROOT,
        Viewport {
            width: 320.0,
            height: 240.0,
            scale_factor: 1.0,
        },
    );

    let (direct_rtl, inherited_rtl, inherited_phys_rtl, ltr_ctrl) = {
        let mut tx = store.tx();
        let direct = tx.create();
        let ancestor = tx.create();
        let inherited = tx.create();
        let inherited_phys = tx.create();
        let ltr = tx.create();
        tx.set_children(NodeId::ROOT, &[direct, ancestor, ltr]);
        tx.set_children(ancestor, &[inherited, inherited_phys]);

        // Direct `.rtl()` TextContent with logical inline-start=20, inline-end=4, border=2.
        tx.edit::<Layout>(direct)
            .width(Length::points(180.0))
            .height(Length::points(40.0))
            .direction(Direction::Rtl)
            .padding_inline_logical(true)
            .padding_left(Length::points(20.0))
            .padding_right(Length::points(4.0));
        tx.edit::<Visual>(direct)
            .border_width(2.0)
            .border_color(Rgba::WHITE);
        tx.edit::<TextContent>(direct).text("DirectRTL");
        tx.edit::<Typography>(direct).color(Rgba::WHITE).font_size(14.0);

        // Inherited ancestor `.rtl()` TextContent with logical inline-start=20, inline-end=4, border=2.
        tx.edit::<Layout>(ancestor)
            .width(Length::points(220.0))
            .height(Length::points(120.0))
            .direction(Direction::Rtl);
        tx.edit::<Layout>(inherited)
            .width(Length::points(180.0))
            .height(Length::points(40.0))
            .padding_inline_logical(true)
            .padding_left(Length::points(20.0))
            .padding_right(Length::points(4.0));
        tx.edit::<Visual>(inherited)
            .border_width(2.0)
            .border_color(Rgba::WHITE);
        tx.edit::<TextContent>(inherited).text("InheritedRTL");
        tx.edit::<Typography>(inherited).color(Rgba::WHITE).font_size(14.0);

        // Inherited ancestor `.rtl()` + asymmetric logical (20/4) + asymmetric physical (11/7), border=2.
        tx.edit::<Layout>(inherited_phys)
            .width(Length::points(180.0))
            .height(Length::points(40.0))
            .padding_inline_logical(true)
            .padding_left(Length::points(20.0))
            .padding_right(Length::points(4.0))
            .padding_phys_left(11.0)
            .padding_phys_right(7.0);
        tx.edit::<Visual>(inherited_phys)
            .border_width(2.0)
            .border_color(Rgba::WHITE);
        tx.edit::<TextContent>(inherited_phys).text("InheritedPhysRTL");
        tx.edit::<Typography>(inherited_phys)
            .color(Rgba::WHITE)
            .font_size(14.0);

        // LTR control (exercises `DrawText` path) with logical inline-start=20, inline-end=4, border=2.
        tx.edit::<Layout>(ltr)
            .width(Length::points(180.0))
            .height(Length::points(40.0))
            .padding_inline_logical(true)
            .padding_left(Length::points(20.0))
            .padding_right(Length::points(4.0));
        tx.edit::<Visual>(ltr)
            .border_width(2.0)
            .border_color(Rgba::WHITE);
        tx.edit::<TextContent>(ltr).text("LtrLogical");
        tx.edit::<Typography>(ltr).color(Rgba::WHITE).font_size(14.0);

        tx.commit_into(&mut changes);
        (direct, inherited, inherited_phys, ltr)
    };

    backend.commit(&store, &changes).unwrap();

    let dl = backend.materialize_display_list().clone();
    let oracle = backend.rebuild_display_list(&store).clone();
    assert_eq!(
        dl.ops, oracle.ops,
        "retained text/paragraph ops must match oracle DisplayList exactly in RTL & LTR"
    );

    let find_text_rect = |label: &str| {
        dl.ops
            .iter()
            .find_map(|op| match op {
                PaintOp::DrawText { rect, text, .. } if text == label => Some(*rect),
                PaintOp::DrawParagraph { rect, paragraph } if paragraph.text == label => Some(*rect),
                _ => None,
            })
            .unwrap_or_else(|| panic!("missing DrawText/DrawParagraph op for `{label}`"))
    };

    for (id, label, exp_l, exp_r) in [
        (direct_rtl, "DirectRTL", 6.0f32, 22.0f32),
        (inherited_rtl, "InheritedRTL", 6.0f32, 22.0f32),
        (inherited_phys_rtl, "InheritedPhysRTL", 17.0f32, 29.0f32),
        (ltr_ctrl, "LtrLogical", 22.0f32, 6.0f32),
    ] {
        let b = backend.layout_of(id).expect("layout rect");
        let (cl, ct, cr, cb) = backend
            .layout_tree()
            .scene()
            .paragraph_content_insets(&store, id, b.width);
        assert!((cl - exp_l).abs() < 0.01, "{label}: cl={cl} != {exp_l}");
        assert!((cr - exp_r).abs() < 0.01, "{label}: cr={cr} != {exp_r}");
        assert!((ct - 2.0).abs() < 0.01, "{label}: ct={ct} != 2");
        assert!((cb - 2.0).abs() < 0.01, "{label}: cb={cb} != 2");

        let edges = backend.layout_engine().box_edges_of(id).expect("taffy box_edges");
        assert!(
            ((edges.padding[3] + edges.border[3]) - exp_l).abs() < 0.01,
            "{label}: Taffy left edge mismatch: {edges:?}"
        );
        assert!(
            ((edges.padding[1] + edges.border[1]) - exp_r).abs() < 0.01,
            "{label}: Taffy right edge mismatch: {edges:?}"
        );

        let tr = find_text_rect(label);
        assert!(
            (tr.x - (b.x + exp_l)).abs() < 0.01,
            "{label}: text content_rect x={} != box.x {} + {exp_l}",
            tr.x,
            b.x
        );
        assert!(
            (tr.width - (b.width - exp_l - exp_r)).abs() < 0.01,
            "{label}: text content_rect width={} != box.width {} - ({exp_l} + {exp_r})",
            tr.width,
            b.width
        );
    }
}

#[test]
fn inline_block_widgets_paint_and_hit_test_in_ltr_and_rtl_paragraphs() {
    use nativeview_abi::InteractionEvent;
    use nativeview_tables::tables::{Direction, Display, Interaction};

    let mut store = NodeStore::new();
    let mut changes = ChangeSet::default();
    let mut backend = SkiaBackend::new();
    backend.set_viewport(
        SurfaceId::ROOT,
        Viewport {
            width: 320.0,
            height: 320.0,
            scale_factor: 1.0,
        },
    );
    let (para, t1, kbd, t2, badge, t3) = {
        let mut tx = store.tx();
        let para = tx.create();
        tx.edit::<Layout>(para).width(Length::points(220.0));
        tx.edit::<Typography>(para).font_size(16.0);
        tx.edit::<TextContent>(para).text("");
        let t1 = tx.create();
        tx.edit::<Layout>(t1).display(Display::Inline);
        tx.edit::<TextContent>(t1).text("Press ");
        let kbd = tx.create();
        tx.edit::<Layout>(kbd)
            .display(Display::InlineBlock)
            .width(Length::points(56.0))
            .height(Length::points(22.0));
        tx.edit::<Visual>(kbd).background(Rgba::new(30, 40, 50, 255));
        tx.edit::<Interaction>(kbd).listen(InteractionEvent::Press);
        let t2 = tx.create();
        tx.edit::<Layout>(t2).display(Display::Inline);
        tx.edit::<TextContent>(t2).text(" to open command search with ");
        let badge = tx.create();
        tx.edit::<Layout>(badge)
            .display(Display::InlineFlex)
            .width(Length::points(48.0))
            .height(Length::points(20.0));
        tx.edit::<Visual>(badge).background(Rgba::new(10, 120, 220, 255));
        tx.edit::<Interaction>(badge).listen(InteractionEvent::Press);
        let t3 = tx.create();
        tx.edit::<Layout>(t3).display(Display::Inline);
        tx.edit::<TextContent>(t3).text(" live results.");
        tx.set_children(para, &[t1, kbd, t2, badge, t3]);
        tx.set_children(NodeId::ROOT, &[para]);
        tx.commit_into(&mut changes);
        (para, t1, kbd, t2, badge, t3)
    };
    backend.commit(&store, &changes).expect("commit ltr");
    let painted: Vec<ColorRgba> = backend
        .materialize_display_list()
        .ops
        .iter()
        .filter_map(|op| match op {
            PaintOp::FillRoundedRect { color, .. } => Some(*color),
            _ => None,
        })
        .collect();
    assert!(painted.contains(&ColorRgba::rgb(30, 40, 50)), "kbd inline box must paint");
    assert!(painted.contains(&ColorRgba::rgb(10, 120, 220)), "badge inline box must paint");

    let rk = backend.layout_of(kbd).expect("kbd rect");
    let rb = backend.layout_of(badge).expect("badge rect");
    assert!(rb.y > rk.y, "badge must wrap onto lower line: rk={rk:?} rb={rb:?}");
    assert_eq!(backend.hit_test(&store, rk.x + rk.width * 0.5, rk.y + rk.height * 0.5), Some(kbd));
    assert_eq!(backend.hit_test(&store, rb.x + rb.width * 0.5, rb.y + rb.height * 0.5), Some(badge));

    let mut tx = store.tx();
    tx.edit::<Layout>(para).width(Length::points(300.0)).direction(Direction::Rtl);
    tx.edit::<TextContent>(t1).text("اضغط ");
    tx.edit::<TextContent>(t2).text(" للبحث ");
    tx.edit::<TextContent>(t3).text(" الآن");
    tx.commit_into(&mut changes);
    backend.commit(&store, &changes).expect("commit rtl");
    let rk_rtl = backend.layout_of(kbd).expect("kbd rtl rect");
    let rb_rtl = backend.layout_of(badge).expect("badge rtl rect");
    assert!(rk_rtl.x > 120.0, "RTL must place first inline widget toward right edge: {rk_rtl:?}");
    assert!(rk_rtl.x > rb_rtl.x, "RTL BiDi must place first inline widget right of second: rk={rk_rtl:?} rb={rb_rtl:?}");
    assert_eq!(backend.hit_test(&store, rk_rtl.x + rk_rtl.width * 0.5, rk_rtl.y + rk_rtl.height * 0.5), Some(kbd));
    assert_eq!(backend.hit_test(&store, rb_rtl.x + rb_rtl.width * 0.5, rb_rtl.y + rb_rtl.height * 0.5), Some(badge));
}
