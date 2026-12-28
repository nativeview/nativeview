//! Node-local vector painter handed to [`super::SvgTableSystem`] plugins.
//!
//! Coordinates passed by plugins are in node-local logical points `(0, 0, width, height)`; the
//! painter opens a single `<g transform="translate(x y)">` wrapper lazily on first draw and closes
//! all open clip groups cleanly when finished.

use crate::paint::text::{TextShapingCache, paint_plain_text};
use crate::paint::writer::write_rrect_element_open;
use nativeview_abi::ColorRgba;
use nativeview_engine::LayoutRect;
use nativeview_tables::tables::{CornerCurve, TextAlign};
use nativeview_text::CosmicTextEngine;

use crate::paint::defs::{DefKind, DefRegistry};
use crate::paint::writer::{write_fill_attrs, write_num, write_stroke_attrs};

#[inline]
fn all_finite(vals: &[f32]) -> bool {
    vals.iter().all(|v| v.is_finite())
}

/// Node-local vector drawing target for [`super::SvgTableSystem`] leaves.
pub struct SvgPainter<'a> {
    defs: &'a mut DefRegistry,
    body: &'a mut String,
    text: (&'a mut TextShapingCache, Option<&'a CosmicTextEngine>),
    world: LayoutRect,
    radius: f32,
    inherited_text_color: ColorRgba,
    is_rtl: bool,
    is_dark_color_scheme: bool,
    group_opened: bool,
    open_clips: usize,
}

impl<'a> SvgPainter<'a> {
    pub(crate) fn new(
        buffers: &'a mut crate::SvgDocumentBuffers,
        engine: Option<&'a CosmicTextEngine>,
        world: LayoutRect,
        radius: f32,
        inherited_text_color: ColorRgba,
        is_rtl: bool,
        is_dark_color_scheme: bool,
    ) -> Self {
        Self {
            defs: &mut buffers.defs,
            body: &mut buffers.body,
            text: (&mut buffers.text_cache, engine),
            world,
            radius,
            inherited_text_color,
            is_rtl,
            is_dark_color_scheme,
            group_opened: false,
            open_clips: 0,
        }
    }

    /// Whether this node has a finite, non-empty drawing area.
    pub fn has_area(&self) -> bool {
        self.world.is_finite_non_empty()
    }

    /// Writes a coordinate using the document's finite, compact number format.
    pub fn write_coordinate(out: &mut String, value: f32) {
        write_num(out, value);
    }

    /// Node logical width in points.
    #[inline]
    pub const fn width(&self) -> f32 {
        self.world.width
    }

    /// Node logical height in points.
    #[inline]
    pub const fn height(&self) -> f32 {
        self.world.height
    }

    /// Node border-box corner radius in logical points.
    #[inline]
    pub const fn radius(&self) -> f32 {
        self.radius
    }

    /// Inherited foreground text color for `currentColor` paints.
    #[inline]
    pub const fn inherited_text_color(&self) -> ColorRgba {
        self.inherited_text_color
    }

    /// `true` when the node's resolved layout direction is RTL.
    #[inline]
    pub const fn is_rtl(&self) -> bool {
        self.is_rtl
    }

    /// `true` when the node's resolved color scheme is dark.
    #[inline]
    pub const fn is_dark_color_scheme(&self) -> bool {
        self.is_dark_color_scheme
    }

    /// Sanitized document-level `<defs>` ID prefix (empty when unscoped).
    ///
    /// Plugins emitting raw `<defs>` entries should prepend this prefix so multiple exported SVGs
    /// can be inlined into one HTML document without ID collisions.
    #[inline]
    pub fn id_prefix(&self) -> &str {
        self.defs.id_prefix()
    }

    #[inline]
    fn ensure_group(&mut self) {
        if self.group_opened {
            return;
        }
        self.group_opened = true;
        if self.world.x.abs() > 1e-4 || self.world.y.abs() > 1e-4 {
            self.body.push_str("<g transform=\"translate(");
            write_num(self.body, self.world.x);
            self.body.push(' ');
            write_num(self.body, self.world.y);
            self.body.push_str(")\">");
        } else {
            self.body.push_str("<g>");
        }
    }

    /// Registers a raw `<defs>` block once per `content_key` in the document root `<defs>`.
    #[inline]
    pub fn emit_raw_def_once(&mut self, content_key: u64, write: impl FnOnce(&mut String)) {
        self.defs.emit_raw_once(content_key, write);
    }

    /// Appends raw vector markup directly inside the node-local group (after any active clips).
    #[inline]
    pub fn write_body(&mut self, write: impl FnOnce(&mut String)) {
        self.ensure_group();
        write(self.body);
    }

    /// Writes markup with access to the sanitized prefix without copying it.
    pub fn write_body_with_prefix(&mut self, write: impl FnOnce(&mut String, &str)) {
        self.ensure_group();
        write(self.body, self.defs.id_prefix());
    }

    /// Writes a plain accessible title, filtering invalid XML characters.
    pub fn title(&mut self, label: &str) {
        if label.is_empty() {
            return;
        }
        self.write_body(|out| {
            out.push_str("<title>");
            for c in label.chars() {
                match c {
                    '&' => out.push_str("&amp;"),
                    '<' => out.push_str("&lt;"),
                    '>' => out.push_str("&gt;"),
                    '\t' | '\n' | '\r' => out.push(c),
                    '\0'..='\u{1f}' | '\u{fffe}' | '\u{ffff}' => (),
                    _ => out.push(c),
                }
            }
            out.push_str("</title>");
        });
    }

    /// Centers a label in the local viewport using the document's glyph cache.
    pub fn centered_label(&mut self, text: &str, size: f32, weight: u16) {
        self.ensure_group();
        let height = (size * 1.2).min(self.height());
        let rect = LayoutRect {
            x: 0.0,
            y: (self.height() - height) * 0.5,
            width: self.width(),
            height,
        };
        paint_plain_text(
            self.defs,
            self.body,
            self.text.0,
            self.text.1,
            rect,
            text,
            size,
            weight,
            TextAlign::Center,
            self.inherited_text_color,
        );
    }

    /// Strokes a clockwise fraction of a circle from twelve o'clock.
    pub fn stroke_ring(&mut self, radius: f32, width: f32, fraction: f32, color: ColorRgba) {
        if !all_finite(&[radius, width, fraction])
            || radius <= 0.0
            || width <= 0.0
            || fraction <= 0.0
            || color.a == 0
        {
            return;
        }
        let (cx, cy) = (self.width() * 0.5, self.height() * 0.5);
        self.write_body(|out| {
            out.push_str("<circle fill=\"none\" cx=\"");
            write_num(out, cx);
            out.push_str("\" cy=\"");
            write_num(out, cy);
            out.push_str("\" r=\"");
            write_num(out, radius);
            out.push_str("\" stroke-width=\"");
            write_num(out, width);
            out.push('"');
            write_stroke_attrs(out, color);
            if fraction < 1.0 {
                out.push_str(" stroke-linecap=\"round\" stroke-dasharray=\"");
                let circumference = core::f32::consts::TAU * radius;
                write_num(out, fraction * circumference);
                out.push(' ');
                write_num(out, circumference);
                out.push_str("\" transform=\"rotate(-90 ");
                write_num(out, cx);
                out.push(' ');
                write_num(out, cy);
                out.push_str(")\"");
            }
            out.push_str("/>");
        });
    }

    /// Pushes a node-local axis-aligned clip rectangle `(x, y, w, h)`.
    pub fn push_clip_rect(&mut self, x: f32, y: f32, w: f32, h: f32) {
        self.push_clip_rounded_rect(x, y, w, h, 0.0, CornerCurve::Circular);
    }

    /// Clips to a rounded rectangle, clamping the radius to the shorter side.
    pub fn push_clip_rounded_rect(
        &mut self,
        x: f32,
        y: f32,
        w: f32,
        h: f32,
        radius: f32,
        curve: CornerCurve,
    ) {
        self.ensure_group();
        let (cx, cy, cw, ch) = if all_finite(&[x, y, w, h]) {
            (x, y, w.max(0.0), h.max(0.0))
        } else {
            (0.0, 0.0, 0.0, 0.0)
        };
        let clip_id = self.defs.intern(DefKind::Clip, "<clipPath", |out| {
            out.push('>');
            let rect = LayoutRect {
                x: cx,
                y: cy,
                width: cw,
                height: ch,
            };
            write_rrect_element_open(out, rect, radius, curve);
            out.push_str("/></clipPath>");
        });
        self.body.push_str("<g clip-path=\"");
        clip_id.write_url(self.defs.id_prefix(), self.body);
        self.body.push_str("\">");
        self.open_clips += 1;
    }

    /// Pops the most recently pushed clip rectangle.
    #[inline]
    pub fn pop_clip(&mut self) {
        if self.open_clips > 0 {
            self.open_clips -= 1;
            self.body.push_str("</g>");
        }
    }

    /// Emits a filled axis-aligned rectangle `(x, y, w, h)` in node-local coordinates.
    pub fn fill_rect(&mut self, x: f32, y: f32, w: f32, h: f32, color: ColorRgba) {
        if color.a == 0 || !all_finite(&[x, y, w, h]) || w <= 0.0 || h <= 0.0 {
            return;
        }
        self.ensure_group();
        self.body.push_str("<rect x=\"");
        write_num(self.body, x);
        self.body.push_str("\" y=\"");
        write_num(self.body, y);
        self.body.push_str("\" width=\"");
        write_num(self.body, w);
        self.body.push_str("\" height=\"");
        write_num(self.body, h);
        self.body.push('"');
        write_fill_attrs(self.body, color);
        self.body.push_str("/>");
    }

    /// Emits a filled rounded rectangle `(x, y, w, h, radius)` in node-local coordinates.
    pub fn fill_rounded_rect(
        &mut self,
        x: f32,
        y: f32,
        w: f32,
        h: f32,
        radius: f32,
        color: ColorRgba,
    ) {
        if color.a == 0 || !all_finite(&[x, y, w, h]) || w <= 0.0 || h <= 0.0 {
            return;
        }
        self.ensure_group();
        let rect = LayoutRect {
            x,
            y,
            width: w,
            height: h,
        };
        write_rrect_element_open(self.body, rect, radius, CornerCurve::Circular);
        write_fill_attrs(self.body, color);
        self.body.push_str("/>");
    }

    /// Emits a filled circle `(cx, cy, radius)` in node-local coordinates.
    pub fn fill_circle(&mut self, cx: f32, cy: f32, radius: f32, color: ColorRgba) {
        if color.a == 0 || !all_finite(&[cx, cy, radius]) || radius <= 0.0 {
            return;
        }
        self.ensure_group();
        self.body.push_str("<circle cx=\"");
        write_num(self.body, cx);
        self.body.push_str("\" cy=\"");
        write_num(self.body, cy);
        self.body.push_str("\" r=\"");
        write_num(self.body, radius);
        self.body.push('"');
        write_fill_attrs(self.body, color);
        self.body.push_str("/>");
    }

    /// Emits a round-capped line segment from `(x0, y0)` to `(x1, y1)`.
    pub fn stroke_line(
        &mut self,
        x0: f32,
        y0: f32,
        x1: f32,
        y1: f32,
        width: f32,
        color: ColorRgba,
    ) {
        if color.a == 0 || !all_finite(&[x0, y0, x1, y1, width]) || width <= 0.0 {
            return;
        }
        self.ensure_group();
        self.body.push_str("<line x1=\"");
        write_num(self.body, x0);
        self.body.push_str("\" y1=\"");
        write_num(self.body, y0);
        self.body.push_str("\" x2=\"");
        write_num(self.body, x1);
        self.body.push_str("\" y2=\"");
        write_num(self.body, y1);
        self.body.push('"');
        write_stroke_attrs(self.body, color);
        self.body.push_str(" stroke-width=\"");
        write_num(self.body, width);
        self.body.push_str("\" stroke-linecap=\"round\"/>");
    }

    /// Emits a round-capped, round-joined polyline path from an iterator of `(x, y)` points.
    pub fn stroke_polyline(
        &mut self,
        points: impl IntoIterator<Item = (f32, f32)>,
        width: f32,
        color: ColorRgba,
    ) {
        if color.a == 0 || !width.is_finite() || width <= 0.0 {
            return;
        }
        let mut iter = points
            .into_iter()
            .filter(|&(x, y)| x.is_finite() && y.is_finite());
        let Some((x0, y0)) = iter.next() else {
            return;
        };
        let Some((x1, y1)) = iter.next() else {
            self.fill_circle(x0, y0, (width * 0.5).max(0.5), color);
            return;
        };
        self.ensure_group();
        self.body.push_str("<path d=\"M");
        write_num(self.body, x0);
        self.body.push(' ');
        write_num(self.body, y0);
        self.body.push_str(" L");
        write_num(self.body, x1);
        self.body.push(' ');
        write_num(self.body, y1);
        for (px, py) in iter {
            self.body.push_str(" L");
            write_num(self.body, px);
            self.body.push(' ');
            write_num(self.body, py);
        }
        self.body.push_str("\" fill=\"none\"");
        write_stroke_attrs(self.body, color);
        self.body.push_str(" stroke-width=\"");
        write_num(self.body, width);
        self.body
            .push_str("\" stroke-linecap=\"round\" stroke-linejoin=\"round\"/>");
    }

    pub(crate) fn finish(mut self) {
        while self.open_clips > 0 {
            self.pop_clip();
        }
        if self.group_opened {
            self.body.push_str("</g>");
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn rejects_empty_infinite_and_nan_viewports() {
        let mut buffers = crate::SvgDocumentBuffers::default();
        for edge in [0.0, -1.0, f32::NAN, f32::INFINITY, f32::NEG_INFINITY] {
            for (width, height) in [(edge, 10.0), (10.0, edge)] {
                let rect = LayoutRect {
                    x: 0.0,
                    y: 0.0,
                    width,
                    height,
                };
                let p = SvgPainter::new(
                    &mut buffers,
                    None,
                    rect,
                    0.0,
                    ColorRgba::rgb(0, 0, 0),
                    false,
                    false,
                );
                assert!(!p.has_area());
            }
        }
    }
}
