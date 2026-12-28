//! Treemap and heatmap SVG emitters shared by [`super`].

use core::fmt::Write as _;

use crate::axes::{PlotRect, truncate_label};
use crate::model::ChartSpec;
use crate::geometry::{compute_heatmap_layout, compute_treemap_for_spec};
use crate::palette::ChartColorSlot;
use crate::svg::{ColorMode, MONO_FONT, SANS_FONT, WebSvgOptions, emit_axis_titles, write_xml_escaped};
use crate::treemap::treemap_pill_vertical;
use crate::ChartSelection;

fn write_web_tile_open(
    idx: (usize, usize),
    labels: (&str, &str),
    value: f32,
    anchor: (f32, f32),
    opts: WebSvgOptions,
    hovered: Option<ChartSelection>,
    out: &mut String,
) {
    let (group_idx, item_idx) = idx;
    let (label, detail) = labels;
    let (ax, ay) = anchor;
    let cur = (group_idx <= u16::MAX as usize && item_idx <= u16::MAX as usize)
        .then(|| ChartSelection::new(group_idx as u16, item_idx as u16));
    let is_selected = cur.is_some() && cur == opts.selected;
    let is_hovered = cur.is_some() && cur == hovered;
    let _ = write!(
        out,
        "<g class=\"nv-ch-tile\"{} data-nv-chart-group=\"{group_idx}\" data-nv-chart-item=\"{item_idx}\" data-nv-chart-val=\"{value:.4}\" data-nv-chart-ax=\"{ax:.1}\" data-nv-chart-ay=\"{ay:.1}\"",
        if opts.interactive { " tabindex=\"0\"" } else { "" }
    );
    if opts.interactive {
        let pressed = if is_selected { "true" } else { "false" };
        let _ = write!(out, " role=\"button\" aria-pressed=\"{pressed}\" aria-label=\"");
        write_xml_escaped(label, out);
        if !detail.is_empty() {
            out.push_str(" — ");
            write_xml_escaped(detail, out);
        }
        out.push('"');
    }
    if is_selected {
        out.push_str(" data-selected=\"true\"");
    }
    if is_hovered {
        out.push_str(" data-hovered=\"true\"");
    }
    out.push_str("><title>");
    write_xml_escaped(label, out);
    if !detail.is_empty() {
        out.push_str(" — ");
        write_xml_escaped(detail, out);
    }
    out.push_str("</title>");
}

pub(crate) fn emit_treemap(
    spec: &ChartSpec,
    mode: ColorMode<'_>,
    plot: PlotRect,
    opts: WebSvgOptions,
    hovered: Option<ChartSelection>,
    out: &mut String,
) {
    let layout = compute_treemap_for_spec(spec, plot);
    let hash = spec.content_hash();

    let mut hatch_mask = 0u16;
    for tile in &layout.tiles {
        if tile.hatched {
            hatch_mask |= 1u16 << (tile.color_slot as u8);
        }
    }
    let has_clips = layout.groups.iter().any(|g| g.show_header)
        || layout.tiles.iter().any(|t| t.show_label || t.show_detail);
    if hatch_mask != 0 || has_clips {
        out.push_str("<defs>");
        for s in 0..ChartColorSlot::COUNT as u8 {
            if (hatch_mask & (1u16 << s)) == 0 {
                continue;
            }
            let slot = ChartColorSlot::from_u8(s);
            let _ = write!(
                out,
                "<pattern id=\"nv-ch-{hash:016x}-h{s}\" width=\"8\" height=\"8\" patternUnits=\"userSpaceOnUse\" patternTransform=\"rotate(45)\"><line x1=\"0\" y1=\"0\" x2=\"0\" y2=\"8\" stroke=\""
            );
            mode.write_color(slot, out);
            out.push_str("\" stroke-opacity=\"0.38\" stroke-width=\"2\"/></pattern>");
        }
        for (gi, g) in layout.groups.iter().enumerate() {
            if g.show_header && spec.treemap_groups.get(g.group_idx).is_some() {
                let (hx, hy, hw, hh) = g.header_rect.to_pixels(plot.x, plot.y, plot.w, plot.h);
                let (pill_y, pill_h) = treemap_pill_vertical(hy, hh);
                let clip_w = (hw - 6.0).max(1.0);
                let _ = write!(
                    out,
                    "<clipPath id=\"nv-ch-{hash:016x}-p{gi}\"><rect x=\"{:.1}\" y=\"{pill_y:.1}\" width=\"{clip_w:.1}\" height=\"{pill_h:.1}\"/></clipPath>",
                    hx + 4.0
                );
            }
        }
        for (ti, tile) in layout.tiles.iter().enumerate() {
            if tile.show_label || tile.show_detail {
                let (tx, ty, tw, th) = tile.rect.to_pixels(plot.x, plot.y, plot.w, plot.h);
                if tw >= 1.0 && th >= 1.0 {
                    let _ = write!(
                        out,
                        "<clipPath id=\"nv-ch-{hash:016x}-t{ti}\"><rect x=\"{tx:.1}\" y=\"{ty:.1}\" width=\"{tw:.1}\" height=\"{th:.1}\" rx=\"4\"/></clipPath>"
                    );
                }
            }
        }
        out.push_str("</defs>");
    }

    for (gi, g) in layout.groups.iter().enumerate() {
        let (gx, gy, gw, gh) = g.rect.to_pixels(plot.x, plot.y, plot.w, plot.h);
        let _ = write!(
            out,
            "<rect x=\"{gx:.1}\" y=\"{gy:.1}\" width=\"{gw:.1}\" height=\"{gh:.1}\" rx=\"6\" fill=\""
        );
        mode.write_color(ChartColorSlot::Surface, out);
        out.push_str("\" stroke=\"");
        mode.write_color(ChartColorSlot::Grid, out);
        out.push_str("\" stroke-width=\"1\"/>");

        if g.show_header
            && let Some(gm) = spec.treemap_groups.get(g.group_idx)
        {
            let (hx, hy, hw, hh) = g.header_rect.to_pixels(plot.x, plot.y, plot.w, plot.h);
            let max_chars = ((hw - 16.0) / 6.5).floor().max(1.0) as usize;
            let lbl = truncate_label(&gm.label, max_chars);
            let pill_w = ((lbl.chars().count() as f32 * 6.4) + 14.0).min((hw - 6.0).max(20.0));
            let (pill_y, pill_h) = treemap_pill_vertical(hy, hh);
            let _ = write!(
                out,
                "<rect x=\"{:.1}\" y=\"{pill_y:.1}\" width=\"{pill_w:.1}\" height=\"{pill_h:.1}\" rx=\"{:.1}\" fill=\"",
                hx + 4.0,
                pill_h * 0.5
            );
            mode.write_color(g.color_slot, out);
            out.push_str("\" fill-opacity=\"0.20\"/>");
            let _ = write!(
                out,
                "<text x=\"{:.1}\" y=\"{:.1}\" clip-path=\"url(#nv-ch-{hash:016x}-p{gi})\" font-family=\"{SANS_FONT}\" font-size=\"10\" font-weight=\"600\" fill=\"",
                hx + 11.0,
                pill_y + pill_h * 0.72
            );
            mode.write_color(ChartColorSlot::Text, out);
            out.push_str("\">");
            write_xml_escaped(&lbl, out);
            out.push_str("</text>");
        }
    }

    for (ti, tile) in layout.tiles.iter().enumerate() {
        let Some(item) = spec
            .treemap_groups
            .get(tile.group_idx)
            .and_then(|g| g.items.get(tile.item_idx))
        else {
            continue;
        };
        let (tx, ty, tw, th) = tile.rect.to_pixels(plot.x, plot.y, plot.w, plot.h);
        if tw < 1.0 || th < 1.0 {
            continue;
        }
        if mode.is_web() {
            write_web_tile_open(
                (tile.group_idx, tile.item_idx),
                (&item.label, &item.detail),
                item.weight,
                (tx + tw * 0.5, ty + th * 0.5),
                opts,
                hovered,
                out,
            );
        }
        let _ = write!(
            out,
            "<rect x=\"{tx:.1}\" y=\"{ty:.1}\" width=\"{tw:.1}\" height=\"{th:.1}\" rx=\"4\" fill=\""
        );
        mode.write_color(tile.color_slot, out);
        out.push_str("\" fill-opacity=\"0.22\" stroke=\"");
        mode.write_color(tile.color_slot, out);
        out.push_str("\" stroke-opacity=\"0.75\" stroke-width=\"1\"/>");

        if tile.hatched {
            let slot_id = tile.color_slot as u8;
            let _ = write!(
                out,
                "<rect x=\"{tx:.1}\" y=\"{ty:.1}\" width=\"{tw:.1}\" height=\"{th:.1}\" rx=\"4\" fill=\"url(#nv-ch-{hash:016x}-h{slot_id})\"/>"
            );
        }

        if tile.show_label {
            let compact = tw < 46.0;
            let (pad_x, font_sz, char_w, baseline_dy) = if compact {
                (4.0, "9.5", 5.4, 13.0)
            } else {
                (6.0, "11", 6.5, 15.0)
            };
            let max_c = ((tw - pad_x * 2.0) / char_w).floor().max(1.0) as usize;
            let short = truncate_label(&item.label, max_c);
            let _ = write!(
                out,
                "<text x=\"{:.1}\" y=\"{:.1}\" clip-path=\"url(#nv-ch-{hash:016x}-t{ti})\" font-family=\"{SANS_FONT}\" font-size=\"{font_sz}\" font-weight=\"600\" fill=\"",
                tx + pad_x,
                ty + baseline_dy
            );
            mode.write_color(ChartColorSlot::Text, out);
            out.push_str("\">");
            write_xml_escaped(&short, out);
            out.push_str("</text>");
        }
        if tile.show_detail {
            let max_c = ((tw - 10.0) / 6.0).floor().max(1.0) as usize;
            let short = truncate_label(&item.detail, max_c);
            let _ = write!(
                out,
                "<text x=\"{:.1}\" y=\"{:.1}\" clip-path=\"url(#nv-ch-{hash:016x}-t{ti})\" font-family=\"{MONO_FONT}\" font-size=\"10\" fill=\"",
                tx + 6.0,
                ty + 29.0
            );
            mode.write_color(ChartColorSlot::TextMuted, out);
            out.push_str("\">");
            write_xml_escaped(&short, out);
            out.push_str("</text>");
        }
        if mode.is_web() {
            out.push_str("</g>");
        }
    }
}

pub(crate) fn emit_heatmap(
    spec: &ChartSpec,
    mode: ColorMode<'_>,
    plot: PlotRect,
    opts: WebSvgOptions,
    hovered: Option<ChartSelection>,
    out: &mut String,
) {
    let layout = compute_heatmap_layout(spec, plot);
    if layout.rows == 0 || layout.cols == 0 {
        return;
    }
    let (cell_w, cell_h, gap) = (layout.cell_w, layout.cell_h, layout.gap);

    for (ri, lbl) in spec.y_labels.iter().take(layout.rows).enumerate() {
        let cy = plot.y + ri as f32 * (cell_h + gap) + cell_h * 0.5 + 3.5;
        let _ = write!(
            out,
            "<text x=\"{:.1}\" y=\"{cy:.1}\" text-anchor=\"end\" font-family=\"{SANS_FONT}\" font-size=\"10\" fill=\"",
            plot.x - 8.0
        );
        mode.write_color(ChartColorSlot::TextMuted, out);
        out.push_str("\">");
        write_xml_escaped(&truncate_label(lbl, 10), out);
        out.push_str("</text>");
    }
    for (ci, lbl) in spec.x_labels.iter().take(layout.cols).enumerate() {
        let cx = plot.x + ci as f32 * (cell_w + gap) + cell_w * 0.5;
        let _ = write!(
            out,
            "<text x=\"{cx:.1}\" y=\"{:.1}\" text-anchor=\"middle\" font-family=\"{MONO_FONT}\" font-size=\"10\" fill=\"",
            plot.bottom() + 14.0
        );
        mode.write_color(ChartColorSlot::TextMuted, out);
        out.push_str("\">");
        write_xml_escaped(&truncate_label(lbl, 8), out);
        out.push_str("</text>");
    }

    for cell in &layout.cells {
        let Some(data) = spec.heatmap_cells.get(cell.cell_idx) else { continue };
        if mode.is_web() {
            let mut val_buf = String::new();
            let val_text = if !data.label.is_empty() {
                data.label.as_str()
            } else {
                let _ = write!(val_buf, "{:.1}", data.value);
                val_buf.as_str()
            };
            let row_lbl = spec.y_labels.get(cell.row).map(String::as_str).unwrap_or("");
            let col_lbl = spec.x_labels.get(cell.col).map(String::as_str).unwrap_or("");
            let mut ctx_buf = String::new();
            let (title_label, detail_label) = match (row_lbl.is_empty(), col_lbl.is_empty()) {
                (false, false) => {
                    let _ = write!(ctx_buf, "{row_lbl} · {col_lbl}");
                    (ctx_buf.as_str(), val_text)
                }
                (false, true) => (row_lbl, val_text),
                (true, false) => (col_lbl, val_text),
                (true, true) => (val_text, ""),
            };
            write_web_tile_open(
                (cell.row, cell.col),
                (title_label, detail_label),
                data.value,
                (cell.x + cell.w * 0.5, cell.y + cell.h * 0.5),
                opts,
                hovered,
                out,
            );
        }
        let _ = write!(
            out,
            "<rect x=\"{:.1}\" y=\"{:.1}\" width=\"{:.1}\" height=\"{:.1}\" rx=\"4\" fill=\"",
            cell.x, cell.y, cell.w, cell.h
        );
        mode.write_color(cell.color_slot, out);
        out.push_str("\" fill-opacity=\"0.28\" stroke=\"");
        mode.write_color(cell.color_slot, out);
        out.push_str("\" stroke-opacity=\"0.8\" stroke-width=\"1\"/>");

        if !data.label.is_empty() && cell.w >= 26.0 && cell.h >= 18.0 {
            let max_c = ((cell.w - 6.0) / 6.0).floor().max(1.0) as usize;
            let _ = write!(
                out,
                "<text x=\"{:.1}\" y=\"{:.1}\" text-anchor=\"middle\" dominant-baseline=\"central\" font-family=\"{MONO_FONT}\" font-size=\"10\" font-weight=\"600\" fill=\"",
                cell.x + cell.w * 0.5,
                cell.y + cell.h * 0.5
            );
            mode.write_color(ChartColorSlot::Text, out);
            out.push_str("\">");
            write_xml_escaped(&truncate_label(&data.label, max_c), out);
            out.push_str("</text>");
        }
        if mode.is_web() {
            out.push_str("</g>");
        }
    }
    emit_axis_titles(spec, mode, plot, out);
}
