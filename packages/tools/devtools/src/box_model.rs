//! Interactive concentric Box Model diagram (`Margin` → `Border` → `Padding` → `Content W×H`).
//!
//! Clicking any margin/padding edge opens inline live editing for the corresponding `nv.layout`
//! field in [`crate::inspector_pane`].

use nativeview_abi::{FlexAlign, FlexJustify};
use nativeview_engine::devtools::{BoxEdgesWire, NodeDetailInfo};
use nativeview_style::TypedStyle;
use nativeview_tables::tables::CursorKind;
use nativeview_view::{Node, Text, View};

use crate::palette::DevToolsPalette;
use crate::state::DevToolsState;

const MONO_FONT: &str = "ui-monospace, SFMono-Regular, Menlo, Monaco, Consolas, monospace";

fn fmt_edge(v: f32) -> String {
    if !v.is_finite() || v.abs() < 0.05 {
        "-".to_owned()
    } else if (v - v.round()).abs() < 0.05 {
        format!("{}", v.round() as i32)
    } else {
        format!("{v:.1}")
    }
}

fn edge_value_cell(
    state: DevToolsState,
    pal: impl Fn() -> DevToolsPalette + Copy + 'static,
    field: &'static str,
    val: f32,
) -> impl View {
    let label = fmt_edge(val);
    let initial = if val.abs() < 0.05 {
        "0px".to_owned()
    } else {
        format!("{}px", fmt_edge(val))
    };
    Node::new()
        .test_id(format!("nv-dt-box-{field}"))
        .style(move || {
            let p = pal();
            TypedStyle::new()
                .cursor(CursorKind::Pointer)
                .padding_xy(4.0, 1.0)
                .border_radius(3.0)
                .font_family(MONO_FONT)
                .font_size(10.0)
                .text_color(p.text)
        })
        .on_press(move |_| {
            state.begin_edit("nv.layout".to_owned(), field.to_owned(), initial.clone());
        })
        .child(Text(label))
}

fn static_edge_cell(pal: impl Fn() -> DevToolsPalette + Copy + 'static, val: f32) -> impl View {
    Node::new()
        .style(move || {
            let p = pal();
            TypedStyle::new()
                .padding_xy(4.0, 1.0)
                .font_family(MONO_FONT)
                .font_size(10.0)
                .text_color(p.text)
        })
        .child(Text(fmt_edge(val)))
}

/// Renders the visual nested Margin / Border / Padding / Content box-model diagram.
pub(crate) fn box_model_view<P: Fn() -> DevToolsPalette + Copy + 'static>(
    state: DevToolsState,
    pal: P,
    detail: &NodeDetailInfo,
) -> impl View + use<P> {
    let edges = detail.box_edges.unwrap_or(BoxEdgesWire {
        margin: [0.0; 4],
        border: [0.0; 4],
        padding: [0.0; 4],
        content_w: detail.rect.map_or(0.0, |r| r.width),
        content_h: detail.rect.map_or(0.0, |r| r.height),
    });
    let content_label = format!("{} × {}", fmt_edge(edges.content_w), fmt_edge(edges.content_h));
    let pos_label = detail
        .rect
        .map(|r| format!("({:.0}, {:.0})", r.x, r.y))
        .unwrap_or_default();

    let s_mt = state.clone();
    let s_mr = state.clone();
    let s_mb = state.clone();
    let s_ml = state.clone();
    let s_pt = state.clone();
    let s_pr = state.clone();
    let s_pb = state.clone();
    let s_pl = state.clone();

    // Outer: Margin ring
    Node::new()
        .test_id("nv-dt-box-model")
        .style(move || {
            let p = pal();
            TypedStyle::new()
                .flex_col()
                .align_items(FlexAlign::Center)
                .gap(1.0)
                .padding(4.0)
                .border_radius(6.0)
                .border_width(1.0)
                .border_color(p.border)
                .bg(p.box_margin)
        })
        .child(
            Node::new()
                .style(
                    TypedStyle::new()
                        .flex_row()
                        .align_items(FlexAlign::Center)
                        .justify_content(FlexJustify::SpaceBetween)
                        .width_pct(100.0),
                )
                .child(
                    Node::new()
                        .style(move || {
                            let p = pal();
                            TypedStyle::new().font_size(9.0).text_color(p.text_muted)
                        })
                        .child(Text("margin")),
                )
                .child(edge_value_cell(s_mt, pal, "margin_top", edges.margin[0]))
                .child(
                    Node::new()
                        .style(move || {
                            let p = pal();
                            TypedStyle::new()
                                .font_family(MONO_FONT)
                                .font_size(9.0)
                                .text_color(p.text_muted)
                        })
                        .child(Text(pos_label)),
                ),
        )
        .child(
            Node::new()
                .style(
                    TypedStyle::new()
                        .flex_row()
                        .align_items(FlexAlign::Center)
                        .justify_content(FlexJustify::Center)
                        .gap(4.0)
                        .width_pct(100.0),
                )
                .child(edge_value_cell(s_ml, pal, "margin_left", edges.margin[3]))
                .child(
                    // Middle: Border ring
                    Node::new()
                        .style(move || {
                            let p = pal();
                            TypedStyle::new()
                                .flex_col()
                                .flex_grow(1.0)
                                .align_items(FlexAlign::Center)
                                .gap(1.0)
                                .padding(3.0)
                                .border_radius(5.0)
                                .border_width(1.0)
                                .border_color(p.border)
                                .bg(p.box_border)
                        })
                        .child(static_edge_cell(pal, edges.border[0]))
                        .child(
                            Node::new()
                                .style(
                                    TypedStyle::new()
                                        .flex_row()
                                        .align_items(FlexAlign::Center)
                                        .gap(4.0)
                                        .width_pct(100.0),
                                )
                                .child(static_edge_cell(pal, edges.border[3]))
                                .child(
                                    // Inner: Padding ring
                                    Node::new()
                                        .style(move || {
                                            let p = pal();
                                            TypedStyle::new()
                                                .flex_col()
                                                .flex_grow(1.0)
                                                .align_items(FlexAlign::Center)
                                                .gap(1.0)
                                                .padding(3.0)
                                                .border_radius(4.0)
                                                .border_width(1.0)
                                                .border_color(p.border)
                                                .bg(p.box_padding)
                                        })
                                        .child(edge_value_cell(
                                            s_pt,
                                            pal,
                                            "padding_top",
                                            edges.padding[0],
                                        ))
                                        .child(
                                            Node::new()
                                                .style(
                                                    TypedStyle::new()
                                                        .flex_row()
                                                        .align_items(FlexAlign::Center)
                                                        .gap(4.0)
                                                        .width_pct(100.0),
                                                )
                                                .child(edge_value_cell(
                                                    s_pl,
                                                    pal,
                                                    "padding_left",
                                                    edges.padding[3],
                                                ))
                                                .child(
                                                    // Core: Content box
                                                    Node::new()
                                                        .style(move || {
                                                            let p = pal();
                                                            TypedStyle::new()
                                                                .flex_grow(1.0)
                                                                .align_items(FlexAlign::Center)
                                                                .justify_content(FlexJustify::Center)
                                                                .padding_xy(6.0, 4.0)
                                                                .border_radius(3.0)
                                                                .border_width(1.0)
                                                                .border_color(p.border)
                                                                .bg(p.box_content)
                                                                .font_family(MONO_FONT)
                                                                .font_size(11.0)
                                                                .font_weight(600)
                                                                .text_color(p.text)
                                                        })
                                                        .child(Text(content_label)),
                                                )
                                                .child(edge_value_cell(
                                                    s_pr,
                                                    pal,
                                                    "padding_right",
                                                    edges.padding[1],
                                                )),
                                        )
                                        .child(edge_value_cell(
                                            s_pb,
                                            pal,
                                            "padding_bottom",
                                            edges.padding[2],
                                        )),
                                )
                                .child(static_edge_cell(pal, edges.border[1])),
                        )
                        .child(static_edge_cell(pal, edges.border[2])),
                )
                .child(edge_value_cell(s_mr, pal, "margin_right", edges.margin[1])),
        )
        .child(edge_value_cell(s_mb, pal, "margin_bottom", edges.margin[2]))
}
