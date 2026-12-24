//! Self-contained truecolor SVG serializer for [`CellGrid`] headless screenshots.

use std::fmt::Write as _;

use crate::color::TermColor;

use super::grid::{CellAttrs, CellGrid};

const CELL_W: f32 = 8.4;
const CELL_H: f32 = 18.0;
const FONT_SIZE: f32 = 14.0;
const BASELINE_OFFSET: f32 = 13.8;
const PAD_X: f32 = 16.0;
const PAD_Y: f32 = 14.0;

fn push_xml_escaped(out: &mut String, s: &str) {
    for ch in s.chars() {
        match ch {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '"' => out.push_str("&quot;"),
            '\'' => out.push_str("&#39;"),
            '\u{FFFE}' | '\u{FFFF}' => out.push(' '),
            c if c.is_control() => out.push(' '),
            c => out.push(c),
        }
    }
}

fn resolve_colors(
    fg: TermColor,
    bg: TermColor,
    attrs: CellAttrs,
    def_fg: (u8, u8, u8),
    def_bg: (u8, u8, u8),
) -> ((u8, u8, u8), (u8, u8, u8)) {
    let f = fg.to_rgb().unwrap_or(def_fg);
    let b = bg.to_rgb().unwrap_or(def_bg);
    if attrs.contains(CellAttrs::REVERSE) {
        (b, f)
    } else {
        (f, b)
    }
}

impl CellGrid {
    /// Renders the painted cell grid as a self-contained truecolor SVG with exact cell
    /// backgrounds, 24-bit RGB foregrounds, and SGR styles (bold, italic, underline, dim, reverse).
    pub fn to_svg(&self, dark_mode: bool) -> String {
        let def_bg = if dark_mode {
            (13, 17, 23)
        } else {
            (248, 250, 252)
        };
        let def_fg = if dark_mode {
            (230, 237, 243)
        } else {
            (15, 23, 42)
        };

        let cols = usize::from(self.width());
        let rows = usize::from(self.height());
        let width_px = (cols as f32 * CELL_W + PAD_X * 2.0).ceil();
        let height_px = (rows as f32 * CELL_H + PAD_Y * 2.0).ceil();

        let mut out = String::with_capacity(cols * rows * 12 + 512);
        let _ = write!(
            out,
            "<svg xmlns=\"http://www.w3.org/2000/svg\" width=\"{width_px:.0}\" height=\"{height_px:.0}\" viewBox=\"0 0 {width_px:.0} {height_px:.0}\">\n\
             <style>text{{font-family:'SF Mono','JetBrains Mono','Menlo','DejaVu Sans Mono','Liberation Mono',ui-monospace,monospace;font-size:{FONT_SIZE}px;white-space:pre;}}</style>\n\
             <rect width=\"100%\" height=\"100%\" fill=\"#{:02x}{:02x}{:02x}\"/>\n",
            def_bg.0, def_bg.1, def_bg.2
        );

        // Pass 1: horizontal runs of non-default cell background colors.
        for y in 0..self.height() {
            let py = PAD_Y + f32::from(y) * CELL_H;
            let mut x = 0u16;
            while x < self.width() {
                let Some(cell) = self.get(x, y) else {
                    x += 1;
                    continue;
                };
                let (_, bg) = resolve_colors(cell.fg, cell.bg, cell.attrs, def_fg, def_bg);
                if bg == def_bg {
                    x += 1;
                    continue;
                }
                let start = x;
                x += 1;
                while x < self.width() {
                    let Some(next) = self.get(x, y) else { break };
                    let (_, next_bg) =
                        resolve_colors(next.fg, next.bg, next.attrs, def_fg, def_bg);
                    if next_bg != bg {
                        break;
                    }
                    x += 1;
                }
                let rx = PAD_X + f32::from(start) * CELL_W;
                let rw = f32::from(x - start) * CELL_W + 0.3;
                let _ = writeln!(
                    out,
                    "<rect x=\"{rx:.2}\" y=\"{py:.2}\" width=\"{rw:.2}\" height=\"{:.2}\" fill=\"#{:02x}{:02x}{:02x}\"/>",
                    CELL_H + 0.3,
                    bg.0,
                    bg.1,
                    bg.2
                );
            }
        }

        // Pass 2: styled text runs per row.
        for y in 0..self.height() {
            let baseline = PAD_Y + f32::from(y) * CELL_H + BASELINE_OFFSET;
            let mut x = 0u16;
            while x < self.width() {
                let Some(cell) = self.get(x, y) else {
                    x += 1;
                    continue;
                };
                if cell.is_continuation() || cell.attrs.contains(CellAttrs::HIDDEN) {
                    x += 1;
                    continue;
                }
                let glyph = self.glyph_str(x, y);
                let (fg, _) = resolve_colors(cell.fg, cell.bg, cell.attrs, def_fg, def_bg);
                let attrs = cell.attrs;
                if glyph == " " && !attrs.contains(CellAttrs::UNDERLINE) && !attrs.contains(CellAttrs::STRIKE) {
                    x += 1;
                    continue;
                }

                let start_x = x;
                let mut run = String::new();
                while x < self.width() {
                    let Some(cur) = self.get(x, y) else { break };
                    if cur.is_continuation() {
                        x += 1;
                        continue;
                    }
                    if cur.attrs != attrs || cur.attrs.contains(CellAttrs::HIDDEN) {
                        break;
                    }
                    let (cur_fg, _) = resolve_colors(cur.fg, cur.bg, cur.attrs, def_fg, def_bg);
                    if cur_fg != fg {
                        break;
                    }
                    let g = self.glyph_str(x, y);
                    if g == " " && !attrs.contains(CellAttrs::UNDERLINE) && !attrs.contains(CellAttrs::STRIKE) {
                        // Allow single space inside a run if followed by same-styled text; stop at trailing blanks.
                        let next_matches = (x + 1 < self.width())
                            .then(|| self.get(x + 1, y))
                            .flatten()
                            .is_some_and(|nc| {
                                !nc.is_continuation()
                                    && nc.attrs == attrs
                                    && self.glyph_str(x + 1, y) != " "
                                    && resolve_colors(nc.fg, nc.bg, nc.attrs, def_fg, def_bg).0
                                        == fg
                            });
                        if !next_matches {
                            break;
                        }
                    }
                    run.push_str(g);
                    x += 1;
                }

                if run.is_empty() {
                    x = start_x + 1;
                    continue;
                }

                let tx = PAD_X + f32::from(start_x) * CELL_W;
                let _ = write!(
                    out,
                    "<text x=\"{tx:.2}\" y=\"{baseline:.2}\" xml:space=\"preserve\" fill=\"#{:02x}{:02x}{:02x}\"",
                    fg.0, fg.1, fg.2
                );
                if attrs.contains(CellAttrs::BOLD) {
                    out.push_str(" font-weight=\"700\"");
                }
                if attrs.contains(CellAttrs::ITALIC) {
                    out.push_str(" font-style=\"italic\"");
                }
                if attrs.contains(CellAttrs::DIM) {
                    out.push_str(" opacity=\"0.6\"");
                }
                match (
                    attrs.contains(CellAttrs::UNDERLINE),
                    attrs.contains(CellAttrs::STRIKE),
                ) {
                    (true, true) => out.push_str(" text-decoration=\"underline line-through\""),
                    (true, false) => out.push_str(" text-decoration=\"underline\""),
                    (false, true) => out.push_str(" text-decoration=\"line-through\""),
                    (false, false) => {}
                }
                if attrs.contains(CellAttrs::UNDERLINE) {
                    match attrs.underline_style_raw() {
                        1 => out.push_str(" text-decoration-style=\"double\""),
                        2 => out.push_str(" text-decoration-style=\"dotted\""),
                        3 => out.push_str(" text-decoration-style=\"dashed\""),
                        4 => out.push_str(" text-decoration-style=\"wavy\""),
                        _ => {}
                    }
                }
                out.push('>');
                push_xml_escaped(&mut out, &run);
                out.push_str("</text>\n");
            }
        }

        out.push_str("</svg>\n");
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn to_svg_renders_truecolor_runs_and_escapes_xml() {
        let mut grid = CellGrid::new(12, 2);
        let accent = TermColor::Rgb(56, 189, 248);
        let bg = TermColor::Rgb(30, 41, 59);
        for (i, ch) in "<NV&TUI>".chars().enumerate() {
            grid.set_char(i as u16, 0, ch, accent, bg, CellAttrs::BOLD);
        }
        let svg = grid.to_svg(true);
        assert!(svg.starts_with("<svg "));
        assert!(svg.contains("fill=\"#1e293b\""));
        assert!(svg.contains("fill=\"#38bdf8\""));
        assert!(svg.contains("font-weight=\"700\""));
        assert!(svg.contains("&lt;NV&amp;TUI&gt;"));

        let light_svg = grid.to_svg(false);
        assert!(light_svg.contains("fill=\"#f8fafc\""));
    }

    #[test]
    fn to_svg_strips_xml_1_0_controls_and_noncharacters() {
        let mut escaped = String::new();
        push_xml_escaped(&mut escaped, "A\u{FFFE}\u{FFFF}\x07\x0bZ");
        assert_eq!(escaped, "A    Z");

        let mut grid = CellGrid::new(5, 1);
        let fg = TermColor::Rgb(255, 255, 255);
        let bg = TermColor::default();
        grid.set_char(0, 0, 'A', fg, bg, CellAttrs::default());
        grid.set_char(1, 0, '\u{FFFE}', fg, bg, CellAttrs::default());
        grid.set_char(2, 0, '\u{FFFF}', fg, bg, CellAttrs::default());
        grid.set_char(3, 0, '\x07', fg, bg, CellAttrs::default());
        grid.set_char(4, 0, 'Z', fg, bg, CellAttrs::default());
        let svg = grid.to_svg(true);
        assert!(!svg.contains('\u{FFFE}'));
        assert!(!svg.contains('\u{FFFF}'));
        assert!(!svg.contains('\x07'));
        assert!(svg.contains(">A   Z</text>"));
    }
}
