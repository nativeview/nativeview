//! Node-local vector painter handed to [`super::SvgTableSystem`] plugins.
//!
//! Coordinates passed by plugins are in node-local logical points `(0, 0, width, height)`; the
//! painter opens a single `<g transform="translate(x y)">` wrapper lazily on first draw and closes
//! all open clip groups cleanly when finished.

use nativeview_abi::ColorRgba;
use nativeview_engine::LayoutRect;

use crate::paint::defs::{DefKind, DefRegistry};
use crate::paint::writer::{write_fill_attrs, write_num, write_stroke_attrs};

/// Node-local vector drawing target for [`super::SvgTableSystem`] leaves.
pub struct SvgPainter<'a> {
    defs: &'a mut DefRegistry,
    body: &'a mut String,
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
        defs: &'a mut DefRegistry,
        body: &'a mut String,
        world: LayoutRect,
        radius: f32,
        inherited_text_color: ColorRgba,
        is_rtl: bool,
        is_dark_color_scheme: bool,
    ) -> Self {
        Self {
            defs,
            body,
            world,
            radius,
            inherited_text_color,
            is_rtl,
            is_dark_color_scheme,
            group_opened: false,
            open_clips: 0,
        }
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

    /// Pushes a node-local axis-aligned clip rectangle `(x, y, w, h)`.
    pub fn push_clip_rect(&mut self, x: f32, y: f32, w: f32, h: f32) {
        self.ensure_group();
        let valid = x.is_finite() && y.is_finite() && w.is_finite() && h.is_finite();
        let (cx, cy, cw, ch) = if valid {
            (x, y, w.max(0.0), h.max(0.0))
        } else {
            (0.0, 0.0, 0.0, 0.0)
        };
        let clip_id = self.defs.intern(DefKind::Clip, "<clipPath", |out| {
            out.push_str("><rect x=\"");
            write_num(out, cx);
            out.push_str("\" y=\"");
            write_num(out, cy);
            out.push_str("\" width=\"");
            write_num(out, cw);
            out.push_str("\" height=\"");
            write_num(out, ch);
            out.push_str("\"/></clipPath>");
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
        if color.a == 0
            || !x.is_finite()
            || !y.is_finite()
            || !w.is_finite()
            || !h.is_finite()
            || w <= 0.0
            || h <= 0.0
        {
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
        if color.a == 0
            || !x.is_finite()
            || !y.is_finite()
            || !w.is_finite()
            || !h.is_finite()
            || w <= 0.0
            || h <= 0.0
        {
            return;
        }
        let r = if radius.is_finite() { radius.max(0.0) } else { 0.0 }
            .min(w * 0.5)
            .min(h * 0.5);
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
        if r > 0.01 {
            self.body.push_str(" rx=\"");
            write_num(self.body, r);
            self.body.push('"');
        }
        write_fill_attrs(self.body, color);
        self.body.push_str("/>");
    }

    /// Emits a filled circle `(cx, cy, radius)` in node-local coordinates.
    pub fn fill_circle(&mut self, cx: f32, cy: f32, radius: f32, color: ColorRgba) {
        if color.a == 0
            || !cx.is_finite()
            || !cy.is_finite()
            || !radius.is_finite()
            || radius <= 0.0
        {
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
        if color.a == 0
            || !x0.is_finite()
            || !y0.is_finite()
            || !x1.is_finite()
            || !y1.is_finite()
            || !width.is_finite()
            || width <= 0.0
        {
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
