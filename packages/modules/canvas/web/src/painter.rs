//! Stack-allocated CSS color formatter, [`WebCanvas2dSink`] (`CanvasSink`), and
//! [`WebCanvas2dPainter`] (`GuardedPainter`) for HTML5 `<canvas>` 2D contexts.

#[cfg(any(target_arch = "wasm32", test))]
use nativeview_abi::ColorRgba;

/// Zero-heap-allocation stack formatter producing CSS `rgb(r,g,b)` / `rgba(r,g,b,0.xxxx)` strings.
#[cfg(any(target_arch = "wasm32", test))]
pub(crate) struct CssColorBuf {
    buf: [u8; 32],
    len: usize,
}

#[cfg(any(target_arch = "wasm32", test))]
impl CssColorBuf {
    #[inline]
    pub(crate) const fn new() -> Self {
        Self {
            buf: [0; 32],
            len: 0,
        }
    }

    #[inline]
    fn push_bytes(&mut self, bytes: &[u8]) {
        let end = self.len + bytes.len();
        if end <= self.buf.len() {
            self.buf[self.len..end].copy_from_slice(bytes);
            self.len = end;
        }
    }

    #[inline]
    fn push_byte(&mut self, b: u8) {
        if self.len < self.buf.len() {
            self.buf[self.len] = b;
            self.len += 1;
        }
    }

    #[inline]
    fn push_u8(&mut self, v: u8) {
        if v >= 100 {
            self.push_byte(b'0' + (v / 100));
            self.push_byte(b'0' + ((v / 10) % 10));
            self.push_byte(b'0' + (v % 10));
        } else if v >= 10 {
            self.push_byte(b'0' + (v / 10));
            self.push_byte(b'0' + (v % 10));
        } else {
            self.push_byte(b'0' + v);
        }
    }

    #[inline]
    pub(crate) fn format(&mut self, c: ColorRgba) -> &str {
        self.len = 0;
        if c.a == 255 {
            self.push_bytes(b"rgb(");
            self.push_u8(c.r);
            self.push_byte(b',');
            self.push_u8(c.g);
            self.push_byte(b',');
            self.push_u8(c.b);
            self.push_byte(b')');
        } else {
            self.push_bytes(b"rgba(");
            self.push_u8(c.r);
            self.push_byte(b',');
            self.push_u8(c.g);
            self.push_byte(b',');
            self.push_u8(c.b);
            self.push_bytes(b",0.");
            let scaled = (u32::from(c.a) * 10_000 + 127) / 255;
            self.push_byte(b'0' + ((scaled / 1000) % 10) as u8);
            self.push_byte(b'0' + ((scaled / 100) % 10) as u8);
            self.push_byte(b'0' + ((scaled / 10) % 10) as u8);
            self.push_byte(b'0' + (scaled % 10) as u8);
            self.push_byte(b')');
        }
        core::str::from_utf8(&self.buf[..self.len]).unwrap_or("transparent")
    }
}

/// Resolves a canvas's logical CSS pixel dimensions: prefers live positive finite
/// transform-invariant layout bounds (`clientWidth`/`clientHeight`, respecting container CSS
/// constraints such as `max-width: 100%`, flex/grid sizing, and responsive reflows), falling back
/// to explicit `Layout` points and finally the HTML `<canvas>` default `300x150` when unlaid out.
#[cfg(any(target_arch = "wasm32", test))]
#[inline]
pub(crate) fn resolve_canvas_logical_size(
    rect_w: f64,
    rect_h: f64,
    explicit_w: Option<f64>,
    explicit_h: Option<f64>,
) -> (f64, f64) {
    let pick = |rect: f64, explicit: Option<f64>, fallback: f64| {
        if rect.is_finite() && rect > 0.0 {
            rect
        } else if let Some(v) = explicit.filter(|v| v.is_finite() && *v > 0.0) {
            v
        } else {
            fallback
        }
    };
    (pick(rect_w, explicit_w, 300.0), pick(rect_h, explicit_h, 150.0))
}

/// Whether a resize-observer repaint (`!force_all`) should skip a canvas because it is currently
/// hidden (`0x0` layout box), avoiding spurious `300x150` fallback backing reallocations when a
/// sibling canvas resizes.
#[cfg(any(target_arch = "wasm32", test))]
#[inline]
pub(crate) fn should_skip_hidden_resize_repaint(force_all: bool, css_w: f64, css_h: f64) -> bool {
    !force_all && !(css_w.is_finite() && css_h.is_finite() && css_w > 0.0 && css_h > 0.0)
}

/// Whether raising a `<canvas>`'s backing attribute to `backing` (at `dpr > 1`) expanded its CSS
/// layout box (`after_backing_css`) past `logical`, proving the axis is CSS-unconstrained (`auto`)
/// and must lock inline CSS to `logical`px to prevent a `ResizeObserver` growth loop.
#[cfg(any(target_arch = "wasm32", test))]
#[inline]
pub(crate) fn auto_axis_needs_css_lock(logical: f64, after_backing_css: f64, backing: u32) -> bool {
    f64::from(backing) > logical + 0.5
        && after_backing_css.is_finite()
        && after_backing_css > logical + 0.5
}

/// Computes the DPR-scaled physical backing buffer size clamped to `[1, 8192]`.
#[cfg(any(target_arch = "wasm32", test))]
#[inline]
pub(crate) fn compute_canvas_backing_size(logical_w: f64, logical_h: f64, dpr: f64) -> (u32, u32) {
    (
        ((logical_w * dpr).round() as u32).clamp(1, 8192),
        ((logical_h * dpr).round() as u32).clamp(1, 8192),
    )
}

#[cfg(target_arch = "wasm32")]
mod dom {
    use nativeview_abi::ColorRgba;
    use nativeview_canvas::{
        Canvas, CanvasPaintSize, CanvasPainter, CanvasSink, DirectCanvasRegistry, DrawList,
        GuardedPainter, PolylinePoints,
    };
    use nativeview_store::{NodeId, NodeStore};
    use nativeview_tables::tables::Layout;
    use wasm_bindgen::JsCast;

    use super::{
        auto_axis_needs_css_lock, compute_canvas_backing_size, resolve_canvas_logical_size,
        CssColorBuf,
    };

    /// Post-sanitization HTML5 Canvas2D [`CanvasSink`] with zero heap allocations per draw op.
    pub struct WebCanvas2dSink<'a> {
        ctx2d: &'a web_sys::CanvasRenderingContext2d,
        logical_w: f64,
        logical_h: f64,
    }

    impl<'a> WebCanvas2dSink<'a> {
        #[inline]
        pub const fn new(
            ctx2d: &'a web_sys::CanvasRenderingContext2d,
            logical_w: f64,
            logical_h: f64,
        ) -> Self {
            Self {
                ctx2d,
                logical_w,
                logical_h,
            }
        }
    }

    impl CanvasSink for WebCanvas2dSink<'_> {
        fn clear(&mut self, color: ColorRgba) {
            self.ctx2d
                .clear_rect(0.0, 0.0, self.logical_w, self.logical_h);
            if color.a > 0 {
                let mut css = CssColorBuf::new();
                self.ctx2d.set_fill_style_str(css.format(color));
                self.ctx2d
                    .fill_rect(0.0, 0.0, self.logical_w, self.logical_h);
            }
        }

        fn fill_rect(&mut self, x: f32, y: f32, w: f32, h: f32, color: ColorRgba) {
            if color.a == 0 {
                return;
            }
            let mut css = CssColorBuf::new();
            self.ctx2d.set_fill_style_str(css.format(color));
            self.ctx2d
                .fill_rect(f64::from(x), f64::from(y), f64::from(w), f64::from(h));
        }

        fn fill_rounded_rect(
            &mut self,
            x: f32,
            y: f32,
            w: f32,
            h: f32,
            radius: f32,
            color: ColorRgba,
        ) {
            if color.a == 0 {
                return;
            }
            // Native `roundRect()`: circular corners, radii scaled down to fit (CSS rule). It only
            // throws for negative radii, which the validated draw list never carries.
            self.ctx2d.begin_path();
            if self
                .ctx2d
                .round_rect_with_f64(
                    f64::from(x),
                    f64::from(y),
                    f64::from(w),
                    f64::from(h),
                    f64::from(radius),
                )
                .is_err()
            {
                return;
            }
            let mut css = CssColorBuf::new();
            self.ctx2d.set_fill_style_str(css.format(color));
            self.ctx2d.fill();
        }

        fn fill_circle(&mut self, cx: f32, cy: f32, radius: f32, color: ColorRgba) {
            if color.a == 0 {
                return;
            }
            self.ctx2d.begin_path();
            let _ = self.ctx2d.arc(
                f64::from(cx),
                f64::from(cy),
                f64::from(radius),
                0.0,
                core::f64::consts::TAU,
            );
            let mut css = CssColorBuf::new();
            self.ctx2d.set_fill_style_str(css.format(color));
            self.ctx2d.fill();
        }

        fn stroke_line(
            &mut self,
            x0: f32,
            y0: f32,
            x1: f32,
            y1: f32,
            width: f32,
            color: ColorRgba,
        ) {
            if color.a == 0 {
                return;
            }
            let mut css = CssColorBuf::new();
            self.ctx2d.begin_path();
            self.ctx2d.move_to(f64::from(x0), f64::from(y0));
            self.ctx2d.line_to(f64::from(x1), f64::from(y1));
            self.ctx2d.set_stroke_style_str(css.format(color));
            self.ctx2d.set_line_width(f64::from(width));
            self.ctx2d.stroke();
        }

        fn stroke_polyline(&mut self, points: PolylinePoints<'_>, width: f32, color: ColorRgba) {
            if color.a == 0 {
                return;
            }
            if points.len() == 1 {
                // 1-point polyline dot parity with `nativeview-canvas-skia`.
                if let Some((px, py)) = points.get(0) {
                    let radius = (f64::from(width) * 0.5).max(0.5);
                    let mut css = CssColorBuf::new();
                    self.ctx2d.begin_path();
                    let _ = self.ctx2d.arc(
                        f64::from(px),
                        f64::from(py),
                        radius,
                        0.0,
                        core::f64::consts::TAU,
                    );
                    self.ctx2d.set_fill_style_str(css.format(color));
                    self.ctx2d.fill();
                }
                return;
            }
            let mut iter = points.iter();
            if let Some((x0, y0)) = iter.next() {
                let mut css = CssColorBuf::new();
                self.ctx2d.begin_path();
                self.ctx2d.move_to(f64::from(x0), f64::from(y0));
                for (px, py) in iter {
                    self.ctx2d.line_to(f64::from(px), f64::from(py));
                }
                self.ctx2d.set_stroke_style_str(css.format(color));
                self.ctx2d.set_line_width(f64::from(width));
                self.ctx2d.stroke();
            }
        }

        fn push_clip_rect(&mut self, x: f32, y: f32, w: f32, h: f32) {
            self.ctx2d.save();
            self.ctx2d.begin_path();
            self.ctx2d
                .rect(f64::from(x), f64::from(y), f64::from(w), f64::from(h));
            self.ctx2d.clip();
        }

        fn pop_clip(&mut self) {
            self.ctx2d.restore();
        }
    }

    /// Guarded [`CanvasPainter`] targeting an HTML5 [`web_sys::CanvasRenderingContext2d`].
    pub struct WebCanvas2dPainter<'a> {
        inner: GuardedPainter<WebCanvas2dSink<'a>>,
    }

    impl<'a> WebCanvas2dPainter<'a> {
        #[inline]
        pub const fn new(
            ctx2d: &'a web_sys::CanvasRenderingContext2d,
            logical_w: f64,
            logical_h: f64,
        ) -> Self {
            Self {
                inner: GuardedPainter::new(WebCanvas2dSink::new(ctx2d, logical_w, logical_h)),
            }
        }
    }

    impl CanvasPainter for WebCanvas2dPainter<'_> {
        #[inline]
        fn clear(&mut self, color: ColorRgba) {
            self.inner.clear(color);
        }

        #[inline]
        fn fill_rect(&mut self, x: f32, y: f32, w: f32, h: f32, color: ColorRgba) {
            self.inner.fill_rect(x, y, w, h, color);
        }

        #[inline]
        fn fill_rounded_rect(
            &mut self,
            x: f32,
            y: f32,
            w: f32,
            h: f32,
            radius: f32,
            color: ColorRgba,
        ) {
            self.inner.fill_rounded_rect(x, y, w, h, radius, color);
        }

        #[inline]
        fn fill_circle(&mut self, cx: f32, cy: f32, radius: f32, color: ColorRgba) {
            self.inner.fill_circle(cx, cy, radius, color);
        }

        #[inline]
        fn stroke_line(
            &mut self,
            x0: f32,
            y0: f32,
            x1: f32,
            y1: f32,
            width: f32,
            color: ColorRgba,
        ) {
            self.inner.stroke_line(x0, y0, x1, y1, width, color);
        }

        #[inline]
        fn stroke_polyline_points(
            &mut self,
            points: PolylinePoints<'_>,
            width: f32,
            color: ColorRgba,
        ) {
            self.inner.stroke_polyline_points(points, width, color);
        }

        #[inline]
        fn clip_rect(&mut self, x: f32, y: f32, w: f32, h: f32) {
            self.inner.clip_rect(x, y, w, h);
        }

        #[inline]
        fn restore_clip(&mut self) {
            self.inner.restore_clip();
        }
    }

    #[derive(Debug, Clone, Copy, Default)]
    pub(crate) struct MountedCanvasGeometry {
        pub(crate) explicit_w: Option<f64>,
        pub(crate) explicit_h: Option<f64>,
    }

    #[inline]
    pub(crate) fn current_clamped_dpr() -> f64 {
        web_sys::window()
            .map(|win| win.device_pixel_ratio())
            .filter(|d| d.is_finite() && *d > 0.0)
            .unwrap_or(1.0)
            .clamp(1.0, 4.0)
    }

    /// Transform-invariant CSS layout box dimensions (`clientWidth`/`clientHeight`).
    #[inline]
    pub(crate) fn measure_canvas_css_box(canvas: &web_sys::HtmlCanvasElement) -> (f64, f64) {
        (f64::from(canvas.client_width()), f64::from(canvas.client_height()))
    }

    #[allow(clippy::too_many_arguments)]
    pub(crate) fn paint_canvas_element_with_size(
        system_id: u64,
        canvas: &web_sys::HtmlCanvasElement,
        logical_w: f64,
        logical_h: f64,
        dpr: f64,
        node: NodeId,
        direct: Option<&DirectCanvasRegistry>,
        draw_list: Option<&DrawList>,
    ) {
        let (backing_w, backing_h) = compute_canvas_backing_size(logical_w, logical_h, dpr);
        if canvas.width() != backing_w {
            canvas.set_width(backing_w);
            if auto_axis_needs_css_lock(logical_w, f64::from(canvas.client_width()), backing_w) {
                let _ = canvas.style().set_property("width", &format!("{logical_w}px"));
                crate::lock::update(system_id, node, |l| l.w = Some(logical_w));
            }
        }
        if canvas.height() != backing_h {
            canvas.set_height(backing_h);
            if auto_axis_needs_css_lock(logical_h, f64::from(canvas.client_height()), backing_h) {
                let _ = canvas.style().set_property("height", &format!("{logical_h}px"));
                crate::lock::update(system_id, node, |l| l.h = Some(logical_h));
            }
        }

        let Ok(Some(ctx_obj)) = canvas.get_context("2d") else {
            return;
        };
        let Ok(ctx2d) = ctx_obj.dyn_into::<web_sys::CanvasRenderingContext2d>() else {
            return;
        };

        // Derive transform from actual clamped backing size so `8192px` clamping scales smoothly
        // instead of cropping the right/bottom edges.
        let scale_x = f64::from(backing_w) / logical_w;
        let scale_y = f64::from(backing_h) / logical_h;
        let _ = ctx2d.set_transform(scale_x, 0.0, 0.0, scale_y, 0.0, 0.0);
        ctx2d.clear_rect(0.0, 0.0, logical_w, logical_h);
        ctx2d.set_line_cap("round");
        ctx2d.set_line_join("round");

        let size = CanvasPaintSize::new(logical_w as f32, logical_h as f32);
        let mut painter = WebCanvas2dPainter::new(&ctx2d, logical_w, logical_h);
        if let Some(reg) = direct
            && reg.paint(node, &mut painter, size)
        {
            return;
        }
        if let Some(dl) = draw_list {
            dl.replay(&mut painter);
        }
    }

    pub(crate) fn paint_canvas_dom(
        system_id: u64,
        el: &web_sys::Element,
        store: &NodeStore,
        node: NodeId,
        direct: Option<&DirectCanvasRegistry>,
    ) {
        let Some(row) = store.try_row::<Canvas>(node) else {
            return;
        };
        let Some(canvas) = el.dyn_ref::<web_sys::HtmlCanvasElement>() else {
            return;
        };
        let mut geometry = MountedCanvasGeometry::default();
        if let Some(l) = store.try_row::<Layout>(node) {
            if l.width().is_points() && l.width().value().is_finite() && l.width().value() > 0.0 {
                geometry.explicit_w = Some(f64::from(l.width().value()));
            }
            if l.height().is_points() && l.height().value().is_finite() && l.height().value() > 0.0
            {
                geometry.explicit_h = Some(f64::from(l.height().value()));
            }
            // Release any auto-axis inline CSS lock once `Layout` supplies an explicit CSS size.
            let lock = crate::lock::get(system_id, node);
            if !l.width().is_auto() && lock.w.is_some() {
                let _ = canvas.style().remove_property("width");
                crate::lock::update(system_id, node, |l| l.w = None);
            }
            if !l.height().is_auto() && lock.h.is_some() {
                let _ = canvas.style().remove_property("height");
                crate::lock::update(system_id, node, |l| l.h = None);
            }
        }
        let has_direct = direct.is_some_and(|reg| reg.contains(node));
        let draw_list = if has_direct {
            None
        } else {
            store
                .resource::<DrawList>(row.draw_list())
                .and_then(|view| DrawList::try_from_words(view.words()))
        };
        let dpr = current_clamped_dpr();
        let (css_w, css_h) = measure_canvas_css_box(canvas);
        if !(css_w > 0.0 && css_h > 0.0)
            && geometry.explicit_w.is_none()
            && geometry.explicit_h.is_none()
        {
            // Hidden auto-sized canvas: arm ResizeObserver without allocating fallback 300x150*dpr
            // backing store (which would double its CSS auto size once revealed).
            crate::dpr_watcher::wasm::track_canvas(
                system_id,
                direct,
                node,
                canvas.clone(),
                geometry,
                draw_list,
                None,
            );
            return;
        }
        let (logical_w, logical_h) = resolve_canvas_logical_size(
            css_w,
            css_h,
            geometry.explicit_w,
            geometry.explicit_h,
        );
        crate::dpr_watcher::wasm::track_canvas(
            system_id,
            direct,
            node,
            canvas.clone(),
            geometry,
            draw_list.clone(),
            Some((logical_w, logical_h, dpr)),
        );
        paint_canvas_element_with_size(
            system_id,
            canvas,
            logical_w,
            logical_h,
            dpr,
            node,
            direct,
            draw_list.as_ref(),
        );
    }
}

#[cfg(target_arch = "wasm32")]
pub use dom::{WebCanvas2dPainter, WebCanvas2dSink};
#[cfg(target_arch = "wasm32")]
pub(crate) use dom::{
    current_clamped_dpr, measure_canvas_css_box, paint_canvas_dom, paint_canvas_element_with_size,
    MountedCanvasGeometry,
};
