//! Cell-grid plain-text golden tests for `nativeview-backend-tui`.
//!
//! Uses `nativeview_test_support::golden::assert_text_golden` (checked-in references live under
//! `packages/backends/tui/tests/golden/*.txt`, each `<= 16 KiB`; re-bless locally with
//! `NV_UPDATE_GOLDENS=1`).

use std::path::Path;

use nativeview_abi::FocusMove;
use nativeview_backend_tui::{TermColor, TuiBackend};
use nativeview_engine::StoreBackend;
use nativeview_store::{ChangeSet, Length, NodeId, NodeStore, Rgba, RowPatch};
use nativeview_tables::rules::{StyleRule, StyleRules};
use nativeview_tables::tables::{
    FlexDirection, Interaction, Layout, Overflow, Responsive, Scroll, TextContent, Typography,
    Visual,
};
use nativeview_tables::InteractionState;

fn pad_all<'a>(
    l: nativeview_tables::tables::LayoutMut<'a>,
    px: f32,
) -> nativeview_tables::tables::LayoutMut<'a> {
    l.padding_top(Length::points(px))
        .padding_right(Length::points(px))
        .padding_bottom(Length::points(px))
        .padding_left(Length::points(px))
}
use nativeview_test_support::golden::assert_text_golden;

fn golden_path(name: &str) -> std::path::PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("tests")
        .join("golden")
        .join(name)
}

#[test]
fn golden_boxes_borders_wrapping_and_cjk() {
    let mut store = NodeStore::new();
    let mut changes = ChangeSet::default();
    {
        let mut tx = store.tx();
        pad_all(
            tx.edit::<Layout>(NodeId::ROOT)
                .flex_direction(FlexDirection::Column)
                .width(Length::points(48.0 * 8.0))
                .height(Length::points(14.0 * 16.0))
                .row_gap(Length::points(16.0)),
            16.0,
        );
        tx.edit::<Visual>(NodeId::ROOT)
            .background(Rgba::rgb(15, 23, 42));
        tx.edit::<Typography>(NodeId::ROOT)
            .color(Rgba::rgb(241, 245, 249));

        let mut sharp = tx.spawn();
        pad_all(
            sharp
                .edit::<Layout>()
                .flex_direction(FlexDirection::Column)
                .width(Length::points(44.0 * 8.0))
                .height(Length::points(5.0 * 16.0)),
            16.0,
        );
        sharp
            .edit::<Visual>()
            .background(Rgba::rgb(30, 41, 59))
            .border_width(1.0)
            .border_color(Rgba::rgb(148, 163, 184));
        let sharp_id = sharp.id();

        let mut sharp_txt = tx.spawn();
        sharp_txt
            .edit::<Layout>()
            .width(Length::points(40.0 * 8.0))
            .height(Length::points(3.0 * 16.0));
        sharp_txt
            .edit::<TextContent>()
            .text("Sharp border with wrapped prose and CJK: 你好世界!");
        let sharp_txt_id = sharp_txt.id();
        tx.set_children(sharp_id, &[sharp_txt_id]);

        let mut rounded = tx.spawn();
        pad_all(
            rounded
                .edit::<Layout>()
                .flex_direction(FlexDirection::Column)
                .width(Length::points(44.0 * 8.0))
                .height(Length::points(5.0 * 16.0)),
            16.0,
        );
        rounded
            .edit::<Visual>()
            .background(Rgba::rgb(24, 33, 52))
            .border_width(1.0)
            .border_color(Rgba::rgb(96, 165, 250))
            .border_radius(8.0);
        let rounded_id = rounded.id();

        let mut rounded_txt = tx.spawn();
        rounded_txt
            .edit::<Layout>()
            .width(Length::points(40.0 * 8.0))
            .height(Length::points(2.0 * 16.0));
        rounded_txt
            .edit::<TextContent>()
            .text("Rounded box (border_radius: 8) + UTF-8: café");
        let rounded_txt_id = rounded_txt.id();
        tx.set_children(rounded_id, &[rounded_txt_id]);

        tx.set_children(NodeId::ROOT, &[sharp_id, rounded_id]);
        tx.commit_into(&mut changes);
    }

    let mut backend = TuiBackend::new(48, 14);
    backend.commit(&store, &changes).expect("commit");
    // Verify text cells carry explicit high-contrast light foreground color, never black.
    assert_eq!(
        backend.grid().get(4, 2).expect("text cell").fg,
        TermColor::Rgb(241, 245, 249)
    );
    let snap = backend.snapshot_text();
    assert_text_golden(&golden_path("boxes_borders_and_text.txt"), &snap);
}

#[test]
fn golden_focus_traversal_and_scroll_clipping() {
    let mut store = NodeStore::new();
    let mut changes = ChangeSet::default();
    let scroll_id;
    let first_btn;
    let second_btn;
    {
        let mut tx = store.tx();
        pad_all(
            tx.edit::<Layout>(NodeId::ROOT)
                .flex_direction(FlexDirection::Column)
                .width(Length::points(44.0 * 8.0))
                .height(Length::points(12.0 * 16.0))
                .row_gap(Length::points(16.0)),
            16.0,
        );
        tx.edit::<Visual>(NodeId::ROOT)
            .background(Rgba::rgb(15, 23, 42));
        tx.edit::<Typography>(NodeId::ROOT)
            .color(Rgba::rgb(241, 245, 249));

        let mut bar = tx.spawn();
        bar.edit::<Layout>()
            .flex_direction(FlexDirection::Row)
            .width(Length::points(40.0 * 8.0))
            .height(Length::points(3.0 * 16.0))
            .column_gap(Length::points(16.0));
        let bar_id = bar.id();

        let mut fv_patch = RowPatch::new();
        fv_patch.set(Visual::OUTLINE_WIDTH, 2.0f32);
        fv_patch.set(Visual::OUTLINE_OFFSET, 2.0f32);
        fv_patch.set(Visual::OUTLINE_COLOR, Rgba::rgb(250, 204, 21));
        let focus_rules = StyleRules::new(vec![StyleRule::state(
            InteractionState::FOCUS_VISIBLE,
            fv_patch,
        )]);

        let mut b1 = tx.spawn();
        pad_all(
            b1.edit::<Layout>()
                .width(Length::points(14.0 * 8.0))
                .height(Length::points(3.0 * 16.0)),
            16.0,
        );
        b1.edit::<Visual>()
            .background(Rgba::rgb(37, 99, 235))
            .border_width(1.0)
            .border_color(Rgba::rgb(147, 197, 253))
            .border_radius(6.0);
        b1.edit::<Interaction>().focusable(true).tab_index(Some(0));
        first_btn = b1.id();
        tx.set_resource(first_btn, Responsive::STYLE_RULES, Some(&focus_rules));

        let mut b1_lbl = tx.spawn();
        b1_lbl
            .edit::<Layout>()
            .width(Length::points(10.0 * 8.0))
            .height(Length::points(16.0));
        b1_lbl.edit::<TextContent>().text("Alpha");
        let b1_lbl_id = b1_lbl.id();
        tx.set_children(first_btn, &[b1_lbl_id]);

        let mut b2 = tx.spawn();
        pad_all(
            b2.edit::<Layout>()
                .width(Length::points(14.0 * 8.0))
                .height(Length::points(3.0 * 16.0)),
            16.0,
        );
        b2.edit::<Visual>()
            .background(Rgba::rgb(51, 65, 85))
            .border_width(1.0)
            .border_color(Rgba::rgb(148, 163, 184))
            .border_radius(6.0);
        b2.edit::<Interaction>().focusable(true).tab_index(Some(0));
        second_btn = b2.id();
        tx.set_resource(second_btn, Responsive::STYLE_RULES, Some(&focus_rules));

        let mut b2_lbl = tx.spawn();
        b2_lbl
            .edit::<Layout>()
            .width(Length::points(10.0 * 8.0))
            .height(Length::points(16.0));
        b2_lbl.edit::<TextContent>().text("Beta");
        let b2_lbl_id = b2_lbl.id();
        tx.set_children(second_btn, &[b2_lbl_id]);

        tx.set_children(bar_id, &[first_btn, second_btn]);

        let mut scroller = tx.spawn();
        pad_all(
            scroller
                .edit::<Layout>()
                .flex_direction(FlexDirection::Column)
                .width(Length::points(40.0 * 8.0))
                .height(Length::points(6.0 * 16.0)),
            16.0,
        );
        scroller
            .edit::<Visual>()
            .background(Rgba::rgb(24, 33, 52))
            .border_width(1.0)
            .border_color(Rgba::rgb(100, 116, 139))
            .border_radius(8.0)
            .overflow_y(Overflow::Scroll);
        scroller.edit::<Scroll>();
        scroll_id = scroller.id();

        let mut row_ids = Vec::new();
        for i in 1..=10 {
            let mut r = tx.spawn();
            r.edit::<Layout>()
                .width(Length::points(34.0 * 8.0))
                .height(Length::points(16.0));
            let label = format!("Item {i:02}");
            r.edit::<TextContent>().text(&label);
            row_ids.push(r.id());
        }
        tx.set_children(scroll_id, &row_ids);

        tx.set_children(NodeId::ROOT, &[bar_id, scroll_id]);
        tx.commit_into(&mut changes);
    }

    let mut backend = TuiBackend::new(44, 12);
    backend.commit(&store, &changes).expect("commit");

    // Advance focus to the second button and scroll the list down by 3 rows.
    assert_eq!(backend.traverse_focus(&store, FocusMove::Next), Some(first_btn));
    assert_eq!(backend.traverse_focus(&store, FocusMove::Next), Some(second_btn));
    assert!(backend.scroll_by(&store, scroll_id, 0.0, 3.0 * 16.0));
    backend.paint();

    let snap = backend.snapshot_text();
    assert!(
        snap.contains('┏') && snap.contains('┛'),
        "expected heavy focus ring around focused Beta button:\n{snap}"
    );
    assert_text_golden(&golden_path("focus_and_scroll.txt"), &snap);
}

#[test]
fn tui_emits_sgr_4x_underline_styles_svg_decorations_and_conic_fallback() {
    use nativeview_abi::ColorRgba;
    use nativeview_tables::paint::{BackgroundFill, GradientStop};
    use nativeview_tables::tables::{BackgroundFillRes, TextDecoration, TextDecorationStyle};

    let mut store = NodeStore::new();
    let mut changes = ChangeSet::default();
    {
        let mut tx = store.tx();
        tx.edit::<Layout>(NodeId::ROOT)
            .flex_direction(FlexDirection::Column)
            .width(Length::points(30.0 * 8.0))
            .height(Length::points(6.0 * 16.0));
        let conic = BackgroundFillRes(BackgroundFill::conic_deg(
            0.5,
            0.5,
            0.0,
            vec![
                GradientStop::new(0.0, ColorRgba::rgb(20, 40, 80)),
                GradientStop::new(1.0, ColorRgba::rgb(200, 100, 50)),
            ],
        ));
        tx.edit::<Visual>(NodeId::ROOT).background_fill(Some(&conic));

        let mut rows = Vec::new();
        for (style, label) in [
            (TextDecorationStyle::Solid, "solid"),
            (TextDecorationStyle::Double, "double"),
            (TextDecorationStyle::Wavy, "wavy"),
            (TextDecorationStyle::Dotted, "dotted"),
            (TextDecorationStyle::Dashed, "dashed"),
        ] {
            let mut n = tx.spawn();
            n.edit::<Layout>()
                .width(Length::points(20.0 * 8.0))
                .height(Length::points(16.0));
            n.edit::<Typography>()
                .color(Rgba::WHITE)
                .text_decoration(TextDecoration::UNDERLINE)
                .text_decoration_style(style);
            n.edit::<TextContent>().text(label);
            rows.push(n.id());
        }
        tx.set_children(NodeId::ROOT, &rows);
        tx.commit_into(&mut changes);
    }

    let mut backend = TuiBackend::new(30, 6);
    backend.commit(&store, &changes).expect("commit");
    assert_eq!(backend.grid().get(0, 0).unwrap().bg, TermColor::Rgb(20, 40, 80));

    let svg = backend.grid().to_svg(true);
    assert!(svg.contains("text-decoration-style=\"double\""));
    assert!(svg.contains("text-decoration-style=\"wavy\""));
    assert!(svg.contains("text-decoration-style=\"dotted\""));
    assert!(svg.contains("text-decoration-style=\"dashed\""));

    let mut ansi = Vec::new();
    backend.flush(None, &mut ansi);
    let ansi_str = String::from_utf8_lossy(&ansi);
    assert!(ansi_str.contains("4:2"), "expected SGR 4:2 double underline: {ansi_str:?}");
    assert!(ansi_str.contains("4:3"), "expected SGR 4:3 curly/wavy underline: {ansi_str:?}");
    assert!(ansi_str.contains("4:4"), "expected SGR 4:4 dotted underline: {ansi_str:?}");
    assert!(ansi_str.contains("4:5"), "expected SGR 4:5 dashed underline: {ansi_str:?}");
}
