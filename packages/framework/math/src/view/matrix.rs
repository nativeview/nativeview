//! Matrix, cases, and aligned-equation grid renderer for [`super::MathView`].

use nativeview_abi::{FlexAlign, FlexJustify};
use nativeview_style::TypedStyle;
use nativeview_view::{AnyView, Node, Text};

use crate::ast::{MathNode, MatrixEnv};
use crate::layout::{MathLayoutConfig, layout_math};

use super::render::{ViewCtx, render_node};

pub(super) fn render_matrix(env: MatrixEnv, rows: &[Vec<MathNode>], ctx: &ViewCtx) -> AnyView {
    let ncols = rows.iter().map(Vec::len).max().unwrap_or(0);
    let measure_cfg = MathLayoutConfig {
        font_size: ctx.font_size,
        display: ctx.display,
    };
    let mut col_widths = vec![0.0f32; ncols];
    for row in rows {
        for (c, cell) in row.iter().enumerate() {
            let w = layout_math(cell, &measure_cfg).width;
            if let Some(slot) = col_widths.get_mut(c) {
                *slot = slot.max(w);
            }
        }
    }

    let cell_pad_x = ctx.font_size * if ctx.compact { 0.14 } else { 0.25 };
    let row_gap = ctx.font_size * if ctx.compact { 0.10 } else { 0.18 };
    let row_views: Vec<AnyView> = rows
        .iter()
        .map(|row| {
            let cells: Vec<AnyView> = (0..ncols)
                .map(|c| {
                    let justify = match env {
                        MatrixEnv::Cases => FlexJustify::FlexStart,
                        MatrixEnv::Aligned if c.is_multiple_of(2) => FlexJustify::FlexEnd,
                        MatrixEnv::Aligned => FlexJustify::FlexStart,
                        _ => FlexJustify::Center,
                    };
                    let mut st = TypedStyle::row()
                        .align_items(FlexAlign::Center)
                        .justify_content(justify)
                        .min_width_px(col_widths[c]);
                    if env == MatrixEnv::Aligned {
                        if c % 2 == 1 && c + 1 < ncols {
                            st = st.padding_right(
                                ctx.font_size * if ctx.compact { 0.50 } else { 0.80 },
                            );
                        }
                    } else {
                        st = st.padding_x(cell_pad_x);
                    }
                    let mut cell_node = Node::new().style(st);
                    if let Some(cell) = row.get(c) {
                        cell_node = cell_node.child(render_node(cell, ctx));
                    }
                    AnyView::new(cell_node)
                })
                .collect();
            AnyView::new(
                Node::new()
                    .style(TypedStyle::row().align_items(FlexAlign::Center))
                    .children(cells),
            )
        })
        .collect();

    let align = match env {
        MatrixEnv::Cases | MatrixEnv::Aligned => FlexAlign::FlexStart,
        _ => FlexAlign::Center,
    };
    let grid = AnyView::new(
        Node::new()
            .style(TypedStyle::col().align_items(align).gap(row_gap))
            .children(row_views),
    );
    let Some((left, right)) = env.delimiters() else {
        return grid;
    };
    let delim_size = ctx.font_size * (1.2 + 0.35 * rows.len().min(4) as f32);
    let mut wrapped = Vec::with_capacity(3);
    if !left.is_empty() {
        wrapped.push(AnyView::new(
            Text(left).style(ctx.text_style(false).font_size(delim_size)),
        ));
    }
    wrapped.push(grid);
    if !right.is_empty() {
        wrapped.push(AnyView::new(
            Text(right).style(ctx.text_style(false).font_size(delim_size)),
        ));
    }
    AnyView::new(
        Node::new()
            .style(TypedStyle::row().align_items(FlexAlign::Center))
            .children(wrapped),
    )
}
