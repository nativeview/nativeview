//! Compound 2D math box layouts: big operators, stretched delimiters, accents, and matrices.

use crate::ast::{AccentKind, LimitsMode, MathDisplayMode, MathFontStyle, MathNode, MatrixEnv};

use super::geometry::{append_delimiter, delimiter_width};
use super::{LayoutCtx, MathBox, MathDrawItem, layout_node, layout_side_scripts, layout_text};

pub(super) fn layout_big_op(
    symbol: &str,
    lower: Option<&MathNode>,
    upper: Option<&MathNode>,
    limits: LimitsMode,
    ctx: &LayoutCtx,
) -> MathBox {
    let is_word = symbol.chars().all(|c| c.is_ascii_alphabetic() || c == ' ');
    let op_scale = if is_word {
        1.0
    } else if ctx.display == MathDisplayMode::Display {
        1.55
    } else {
        1.18
    };
    let mut op_ctx = ctx.clone();
    op_ctx.font_size = ctx.font_size * op_scale;
    op_ctx.font_style = Some(MathFontStyle::Roman);
    let op_box = layout_text(symbol, false, &op_ctx);

    let stacked = match limits {
        LimitsMode::Limits => true,
        LimitsMode::NoLimits => false,
        LimitsMode::DisplayLimits => ctx.display == MathDisplayMode::Display,
    };

    let sc = ctx.script_ctx();
    let up_box = upper.map(|u| layout_node(u, &sc));
    let lo_box = lower.map(|l| layout_node(l, &sc));

    if !stacked {
        let sup_raise = op_box.ascent * 0.45;
        let sub_drop = op_box.descent + ctx.font_size * 0.22;
        return layout_side_scripts(
            op_box,
            up_box,
            lo_box,
            sup_raise,
            sub_drop,
            ctx.font_size * 0.08,
            ctx.font_size * 0.14,
            ctx.font_size * 0.14,
        );
    }

    let vgap = ctx.font_size * 0.12;
    let max_w = op_box
        .width
        .max(up_box.as_ref().map_or(0.0, |b| b.width))
        .max(lo_box.as_ref().map_or(0.0, |b| b.width));
    let pad_x = ctx.font_size * 0.12;
    let width = max_w + 2.0 * pad_x;

    let up_h = up_box.as_ref().map_or(0.0, |b| b.height() + vgap);
    let lo_h = lo_box.as_ref().map_or(0.0, |b| b.height() + vgap);
    let ascent = up_h + op_box.ascent;
    let descent = op_box.descent + lo_h;

    let mut out = MathBox {
        width,
        ascent,
        descent,
        items: Vec::new(),
    };
    if let Some(ub) = up_box {
        let ux = (width - ub.width) * 0.5;
        out.shift_and_append(ub, ux, 0.0);
    }
    let op_descent = op_box.descent;
    let ox = (width - op_box.width) * 0.5;
    out.shift_and_append(op_box, ox, up_h);
    if let Some(lb) = lo_box {
        let lx = (width - lb.width) * 0.5;
        out.shift_and_append(lb, lx, ascent + op_descent + vgap);
    }
    out
}

pub(super) fn layout_delimited(
    left: &str,
    right: &str,
    body: &MathNode,
    ctx: &LayoutCtx,
) -> MathBox {
    let body_box = layout_node(body, ctx);
    wrap_with_delimiters(body_box, left, right, ctx.font_size * 0.08, ctx)
}

fn wrap_with_delimiters(
    inner_box: MathBox,
    left: &str,
    right: &str,
    delim_pad: f32,
    ctx: &LayoutCtx,
) -> MathBox {
    let inner_h = inner_box.height();
    let total_h = inner_h.max(ctx.font_size);
    let extra_h = (total_h - inner_h).max(0.0);
    let extra_top = extra_h * 0.5;
    let extra_bot = extra_h - extra_top;
    let stroke = ctx.rule_thickness();

    let left_w = delimiter_width(left, total_h, ctx.font_size);
    let right_w = delimiter_width(right, total_h, ctx.font_size);
    let inner_x = if left_w > 0.0 {
        left_w + delim_pad
    } else {
        0.0
    };
    let right_x = inner_x + inner_box.width + if right_w > 0.0 { delim_pad } else { 0.0 };
    let width = right_x + right_w;

    let mut out = MathBox {
        width,
        ascent: inner_box.ascent + extra_top,
        descent: inner_box.descent + extra_bot,
        items: Vec::new(),
    };
    if !left.is_empty() {
        append_delimiter(&mut out.items, left, 0.0, 0.0, left_w, total_h, stroke, ctx);
    }
    out.shift_and_append(inner_box, inner_x, extra_top);
    if !right.is_empty() {
        append_delimiter(
            &mut out.items,
            right,
            right_x,
            0.0,
            right_w,
            total_h,
            stroke,
            ctx,
        );
    }
    out
}

pub(super) fn layout_accent(kind: AccentKind, body: &MathNode, ctx: &LayoutCtx) -> MathBox {
    let body_box = layout_node(body, ctx);
    let stroke = ctx.rule_thickness();
    let dot_r = (stroke * 0.9).max(1.2);
    let mut w = body_box.width.max(ctx.font_size * 0.45);
    if kind == AccentKind::Dot {
        w = w.max(2.4 * dot_r);
    } else if kind == AccentKind::Ddot {
        w = w.max(6.0 * dot_r);
    }
    let gap = ctx.font_size * 0.10;

    if kind == AccentKind::Underline {
        let line_y = body_box.height() + gap;
        let mut out = MathBox {
            width: w,
            ascent: body_box.ascent,
            descent: body_box.descent + gap + stroke,
            items: Vec::new(),
        };
        let body_dx = (w - body_box.width).max(0.0) * 0.5;
        out.shift_and_append(body_box, body_dx, 0.0);
        out.items.push(MathDrawItem::Rule {
            x: 0.0,
            y: line_y,
            width: w,
            height: stroke,
            color: ctx.color.clone(),
        });
        return out;
    }

    let min_accent_h = match kind {
        AccentKind::Dot | AccentKind::Ddot => 2.2 * dot_r,
        _ => stroke * 1.8,
    };
    let accent_h = (ctx.font_size * 0.24).max(min_accent_h);
    let body_dy = accent_h + gap;
    let mut out = MathBox {
        width: w,
        ascent: body_box.ascent + body_dy,
        descent: body_box.descent,
        items: Vec::new(),
    };
    let cx = w * 0.5;
    let span = match kind {
        AccentKind::WideHat | AccentKind::Overline | AccentKind::WideTilde => w * 0.96,
        _ => w.min(ctx.font_size * 0.65),
    };
    let x0 = cx - span * 0.5;
    let x1 = cx + span * 0.5;

    match kind {
        AccentKind::Bar | AccentKind::Overline => {
            out.items.push(MathDrawItem::Rule {
                x: x0,
                y: (accent_h - stroke) * 0.5,
                width: span.max(1.0),
                height: stroke,
                color: ctx.color.clone(),
            });
        }
        AccentKind::Hat | AccentKind::WideHat => {
            let d = format!(
                "M {x0:.2} {yb:.2} L {cx:.2} {yt:.2} L {x1:.2} {yb:.2}",
                yb = accent_h,
                yt = stroke * 0.6
            );
            out.items.push(MathDrawItem::Path {
                d,
                stroke_width: stroke,
                fill: false,
                color: ctx.color.clone(),
            });
        }
        AccentKind::Vec => {
            let ym = accent_h * 0.55;
            let ah = accent_h * 0.42;
            let d = format!(
                "M {x0:.2} {ym:.2} L {x1:.2} {ym:.2} M {xa:.2} {yt:.2} L {x1:.2} {ym:.2} L {xa:.2} {yb:.2}",
                xa = (x1 - ah).max(x0),
                yt = (ym - ah * 0.7).max(0.0),
                yb = (ym + ah * 0.7).min(accent_h)
            );
            out.items.push(MathDrawItem::Path {
                d,
                stroke_width: stroke,
                fill: false,
                color: ctx.color.clone(),
            });
        }
        AccentKind::Tilde | AccentKind::WideTilde => {
            let ym = accent_h * 0.5;
            let amp = accent_h * 0.42;
            let q1 = x0 + span * 0.25;
            let q3 = x0 + span * 0.75;
            let d = format!(
                "M {x0:.2} {ym:.2} Q {q1:.2} {y_up:.2} {cx:.2} {ym:.2} Q {q3:.2} {y_dn:.2} {x1:.2} {ym:.2}",
                y_up = (ym - amp).max(0.0),
                y_dn = (ym + amp).min(accent_h)
            );
            out.items.push(MathDrawItem::Path {
                d,
                stroke_width: stroke,
                fill: false,
                color: ctx.color.clone(),
            });
        }
        AccentKind::Dot | AccentKind::Ddot => {
            let r = dot_r;
            let cy = accent_h * 0.5;
            let offsets: &[f32] = if kind == AccentKind::Dot {
                &[0.0]
            } else {
                &[-r * 1.9, r * 1.9]
            };
            for dx in offsets {
                out.items.push(MathDrawItem::Rule {
                    x: (cx + dx - r).max(0.0),
                    y: (cy - r).max(0.0),
                    width: r * 2.0,
                    height: r * 2.0,
                    color: ctx.color.clone(),
                });
            }
        }
        AccentKind::Underline => {}
    }

    let body_dx = (w - body_box.width).max(0.0) * 0.5;
    out.shift_and_append(body_box, body_dx, body_dy);
    out
}

fn matrix_col_gap(env: MatrixEnv, col_idx: usize, font_size: f32) -> f32 {
    match env {
        MatrixEnv::Aligned => {
            if col_idx.is_multiple_of(2) {
                0.0
            } else {
                font_size * 1.2
            }
        }
        _ => font_size * 0.75,
    }
}

pub(super) fn layout_matrix(env: MatrixEnv, rows: &[Vec<MathNode>], ctx: &LayoutCtx) -> MathBox {
    if rows.is_empty() {
        return MathBox::empty(ctx.font_size);
    }
    let ncols = rows.iter().map(Vec::len).max().unwrap_or(0);
    let mut cell_boxes: Vec<Vec<MathBox>> = Vec::with_capacity(rows.len());
    let mut col_widths = vec![0.0f32; ncols];
    let mut row_ascents = vec![ctx.font_size * 0.72; rows.len()];
    let mut row_descents = vec![ctx.font_size * 0.24; rows.len()];

    for (r, row) in rows.iter().enumerate() {
        let mut laid_row = Vec::with_capacity(row.len());
        for (c, cell) in row.iter().enumerate() {
            let cb = layout_node(cell, ctx);
            if let Some(w) = col_widths.get_mut(c) {
                *w = w.max(cb.width);
            }
            row_ascents[r] = row_ascents[r].max(cb.ascent);
            row_descents[r] = row_descents[r].max(cb.descent);
            laid_row.push(cb);
        }
        cell_boxes.push(laid_row);
    }

    let row_gap = ctx.font_size * 0.32;
    let total_col_gaps: f32 = (0..ncols.saturating_sub(1))
        .map(|c| matrix_col_gap(env, c, ctx.font_size))
        .sum();
    let grid_w: f32 = col_widths.iter().sum::<f32>() + total_col_gaps;
    let grid_h: f32 = (0..rows.len())
        .map(|r| row_ascents[r] + row_descents[r])
        .sum::<f32>()
        + if rows.len() > 1 {
            row_gap * (rows.len() - 1) as f32
        } else {
            0.0
        };

    let axis = ctx.axis_height();
    let grid_ascent = grid_h * 0.5 + axis;
    let grid_descent = (grid_h - grid_ascent).max(0.0);

    let mut grid = MathBox {
        width: grid_w,
        ascent: grid_ascent,
        descent: grid_descent,
        items: Vec::new(),
    };

    let mut y = 0.0f32;
    for (r, row) in cell_boxes.into_iter().enumerate() {
        let mut x = 0.0f32;
        for (c, cb) in row.into_iter().enumerate() {
            let cw = col_widths.get(c).copied().unwrap_or(cb.width);
            let dx = match env {
                MatrixEnv::Cases => x,
                MatrixEnv::Aligned if c.is_multiple_of(2) => x + (cw - cb.width),
                MatrixEnv::Aligned => x,
                _ => x + (cw - cb.width) * 0.5,
            };
            let dy = y + (row_ascents[r] - cb.ascent);
            grid.shift_and_append(cb, dx, dy);
            x += cw + matrix_col_gap(env, c, ctx.font_size);
        }
        y += row_ascents[r] + row_descents[r] + row_gap;
    }

    if let Some((left, right)) = env.delimiters() {
        return wrap_with_delimiters(grid, left, right, ctx.font_size * 0.14, ctx);
    }
    grid
}
