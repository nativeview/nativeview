//! Cell-level drawing surface ([`TuiPainter`]) handed to [`super::TuiTableSystem::paint`] plugins.
//!
//! All coordinates passed to [`TuiPainter`] methods are node-local terminal cell coordinates
//! `(0..width, 0..height)`, automatically translated to grid coordinates and clipped against the
//! active compositor clip rectangle with zero heap allocations.

use nativeview_abi::{ColorRgba, NvParamOverride};
use nativeview_store::{Length, NodeId, NodeStore};
use nativeview_tables::tables::{is_node_rtl, Layout, Visual};
use unicode_segmentation::UnicodeSegmentation;

use crate::cell::{CellAttrs, CellGrid};
use crate::color::{apply_opacity, blend_over, TermColor};
use crate::paint::border::{stroke_box_border_styled, BorderGlyphs};
use crate::raster::PixelPresenter;
use crate::text::{grapheme_width, str_display_width};
use crate::units::{CellMetrics, CellRect, SignedCellRect};

/// Cell-level drawing API passed to [`super::TuiTableSystem::paint`] plugins.
pub struct TuiPainter<'a> {
    pub(super) grid: &'a mut CellGrid,
    pub(super) origin_x: i32,
    pub(super) origin_y: i32,
    width: u16,
    height: u16,
    pub(super) clip: CellRect,
    metrics: CellMetrics,
    mode_2027: bool,
    pub(super) opacity: f32,
    inherited_text_color: ColorRgba,
    is_dark_color_scheme: bool,
    is_focused: bool,
    is_hovered: bool,
    is_active: bool,
    caret: Option<(u16, u16)>,
    caret_color: Option<ColorRgba>,
    pub(super) presenter: Option<&'a mut PixelPresenter>,
    param_overrides: &'a [NvParamOverride],
}

impl<'a> TuiPainter<'a> {
    /// Creates a new [`TuiPainter`] at signed grid origin `(origin_x, origin_y)` with size
    /// `(width, height)`, clipped to `clip`.
    #[allow(clippy::too_many_arguments)]
    pub fn new(
        grid: &'a mut CellGrid,
        origin_x: i32,
        origin_y: i32,
        width: u16,
        height: u16,
        clip: CellRect,
        metrics: CellMetrics,
        mode_2027: bool,
        opacity: f32,
        inherited_text_color: ColorRgba,
        is_dark_color_scheme: bool,
        is_focused: bool,
        is_hovered: bool,
        is_active: bool,
    ) -> Self {
        Self::with_presenter(
            grid,
            origin_x,
            origin_y,
            width,
            height,
            clip,
            metrics,
            mode_2027,
            opacity,
            inherited_text_color,
            is_dark_color_scheme,
            is_focused,
            is_hovered,
            is_active,
            None,
        )
    }

    /// Creates a new [`TuiPainter`] with an optional [`PixelPresenter`] for raster leaves.
    #[allow(clippy::too_many_arguments)]
    pub fn with_presenter(
        grid: &'a mut CellGrid,
        origin_x: i32,
        origin_y: i32,
        width: u16,
        height: u16,
        clip: CellRect,
        metrics: CellMetrics,
        mode_2027: bool,
        opacity: f32,
        inherited_text_color: ColorRgba,
        is_dark_color_scheme: bool,
        is_focused: bool,
        is_hovered: bool,
        is_active: bool,
        presenter: Option<&'a mut PixelPresenter>,
    ) -> Self {
        let eff_clip = SignedCellRect::new(origin_x, origin_y, width, height).intersect(clip);
        Self {
            grid,
            origin_x,
            origin_y,
            width,
            height,
            clip: eff_clip,
            metrics,
            mode_2027,
            opacity: if opacity.is_finite() {
                opacity.clamp(0.0, 1.0)
            } else {
                1.0
            },
            inherited_text_color,
            is_dark_color_scheme,
            is_focused,
            is_hovered,
            is_active,
            caret: None,
            caret_color: None,
            presenter,
            param_overrides: &[],
        }
    }

    /// Configures live sorted [`NvParamOverride`] records targeting this node.
    #[inline]
    pub fn with_param_overrides(mut self, overrides: &'a [NvParamOverride]) -> Self {
        self.param_overrides = overrides;
        self
    }

    /// Live sorted [`NvParamOverride`] records targeting this node (`&[]` when none).
    #[inline]
    pub const fn param_overrides(&self) -> &'a [NvParamOverride] {
        self.param_overrides
    }

    /// Anchors the terminal hardware cursor at node-local `(local_x, local_y)` if that cell lies
    /// inside the active clipped visible rectangle.
    #[inline]
    pub fn set_caret(&mut self, local_x: u16, local_y: u16) {
        let x = self.origin_x.saturating_add(i32::from(local_x));
        let y = self.origin_y.saturating_add(i32::from(local_y));
        if x >= i32::from(self.clip.x)
            && x < i32::from(self.clip.right())
            && y >= i32::from(self.clip.y)
            && y < i32::from(self.clip.bottom())
        {
            self.caret = Some((x as u16, y as u16));
        }
    }

    /// Returns the world-grid caret cell anchored by this painter, if any.
    #[inline]
    pub const fn caret(&self) -> Option<(u16, u16)> {
        self.caret
    }

    /// Sets an optional hardware cursor color (`OSC 12`) associated with the active caret.
    #[inline]
    pub fn set_caret_color(&mut self, color: Option<ColorRgba>) {
        self.caret_color = color;
    }

    /// Returns the optional hardware cursor color set by this painter, if any.
    #[inline]
    pub const fn caret_color(&self) -> Option<ColorRgba> {
        self.caret_color
    }

    /// Signed node origin `(origin_x, origin_y)` in grid cell coordinates (negative when scrolled
    /// past the left/top edge of the viewport).
    #[inline]
    pub const fn origin(&self) -> (i32, i32) {
        (self.origin_x, self.origin_y)
    }

    /// Node width in terminal columns.
    #[inline]
    pub const fn width(&self) -> u16 {
        self.width
    }

    /// Node height in terminal rows.
    #[inline]
    pub const fn height(&self) -> u16 {
        self.height
    }

    /// Non-negative clamped node bounds in grid cell coordinates.
    #[inline]
    pub const fn bounds(&self) -> CellRect {
        let x0 = if self.origin_x < 0 {
            0
        } else if self.origin_x > u16::MAX as i32 {
            u16::MAX as i32
        } else {
            self.origin_x
        };
        let y0 = if self.origin_y < 0 {
            0
        } else if self.origin_y > u16::MAX as i32 {
            u16::MAX as i32
        } else {
            self.origin_y
        };
        let raw_x1 = self.origin_x.saturating_add(self.width as i32);
        let raw_y1 = self.origin_y.saturating_add(self.height as i32);
        let x1 = if raw_x1 < x0 {
            x0
        } else if raw_x1 > u16::MAX as i32 {
            u16::MAX as i32
        } else {
            raw_x1
        };
        let y1 = if raw_y1 < y0 {
            y0
        } else if raw_y1 > u16::MAX as i32 {
            u16::MAX as i32
        } else {
            raw_y1
        };
        CellRect::new(x0 as u16, y0 as u16, (x1 - x0) as u16, (y1 - y0) as u16)
    }

    /// Active clip rectangle in grid cell coordinates.
    #[inline]
    pub const fn clip(&self) -> CellRect {
        self.clip
    }

    /// Active cell metrics.
    #[inline]
    pub const fn metrics(&self) -> CellMetrics {
        self.metrics
    }

    /// Whether DEC mode 2027 grapheme width rules are active.
    #[inline]
    pub const fn mode_2027(&self) -> bool {
        self.mode_2027
    }

    /// Effective compositor opacity (`0.0..=1.0`).
    #[inline]
    pub const fn opacity(&self) -> f32 {
        self.opacity
    }

    /// Inherited foreground text color for `currentColor` plugins.
    #[inline]
    pub const fn inherited_text_color(&self) -> ColorRgba {
        self.inherited_text_color
    }

    /// Returns `true` when the node's resolved color scheme is dark.
    #[inline]
    pub const fn is_dark_color_scheme(&self) -> bool {
        self.is_dark_color_scheme
    }

    /// Returns `true` when the owning node currently holds keyboard/editing focus.
    #[inline]
    pub const fn is_focused(&self) -> bool {
        self.is_focused
    }

    /// Returns `true` when the owning node is currently hovered (`:hover`).
    #[inline]
    pub const fn is_hovered(&self) -> bool {
        self.is_hovered
    }

    /// Returns `true` when the owning node is currently pressed/active (`:active`).
    #[inline]
    pub const fn is_active(&self) -> bool {
        self.is_active
    }

    /// Returns the resolved background RGBA of the cell at node-local `(local_x, local_y)`.
    #[inline]
    pub fn bg_rgba_at(&self, local_x: u16, local_y: u16) -> ColorRgba {
        let x = self.origin_x.saturating_add(i32::from(local_x));
        let y = self.origin_y.saturating_add(i32::from(local_y));
        let ux = u16::try_from(x).unwrap_or(u16::MAX);
        let uy = u16::try_from(y).unwrap_or(u16::MAX);
        self.grid.cell_bg_rgba(ux, uy)
    }
    /// Measures display width in columns of `text` using the active grapheme-width rules.
    #[inline]
    pub fn measure_text_cols(&self, text: &str) -> usize {
        str_display_width(text, self.mode_2027)
    }

    /// Returns `true` when `node` or its nearest explicit ancestor resolves `Layout::direction`
    /// to [`Direction::Rtl`].
    #[inline]
    pub fn is_rtl(&self, store: &NodeStore, node: NodeId) -> bool {
        is_node_rtl(store, node)
    }

    /// Computes the node-local content rectangle inset by `Layout` padding and any non-zero
    /// `Visual::border_width` (1 cell per side when the box is at least 3 cells wide/tall).
    #[inline]
    pub fn content_rect(&self, store: &NodeStore, node: NodeId) -> CellRect {
        node_content_rect(store, node, self.width, self.height, self.metrics)
    }

    /// Executes `f` with the clip rectangle narrowed to `local_clip` (node-local coordinates).
    pub fn with_clip<R>(&mut self, local_clip: CellRect, f: impl FnOnce(&mut Self) -> R) -> R {
        let prev = self.clip;
        let x0 = self.origin_x.saturating_add(i32::from(local_clip.x));
        let y0 = self.origin_y.saturating_add(i32::from(local_clip.y));
        self.clip =
            SignedCellRect::new(x0, y0, local_clip.width, local_clip.height).intersect(prev);
        let out = f(self);
        self.clip = prev;
        out
    }

    /// Alpha-blends `color` into the background of all cells inside node-local `local`.
    pub fn fill_rect(&mut self, local: CellRect, color: ColorRgba) {
        let eff = apply_opacity(color, self.opacity);
        if eff.a == 0 || local.is_empty() || self.clip.is_empty() {
            return;
        }
        let x0 = self.origin_x.saturating_add(i32::from(local.x));
        let y0 = self.origin_y.saturating_add(i32::from(local.y));
        let world = SignedCellRect::new(x0, y0, local.width, local.height).intersect(self.clip);
        if world.is_empty() {
            return;
        }
        if eff.a == 255 {
            let solid = TermColor::from_rgba(eff);
            for y in world.y..world.bottom() {
                for x in world.x..world.right() {
                    self.grid.fill_cell_bg(x, y, solid);
                }
            }
            return;
        }
        for y in world.y..world.bottom() {
            for x in world.x..world.right() {
                let bg = self.grid.cell_bg_rgba(x, y);
                let blended = blend_over(eff, bg);
                self.grid.fill_cell_bg(x, y, TermColor::from_rgba(blended));
            }
        }
    }

    /// Alpha-blends `color` across the entire node bounds.
    #[inline]
    pub fn fill_all(&mut self, color: ColorRgba) {
        self.fill_rect(CellRect::new(0, 0, self.width, self.height), color);
    }

    fn stroke_border_inner(
        &mut self,
        local: CellRect,
        glyphs: BorderGlyphs,
        color: ColorRgba,
        attrs: CellAttrs,
        is_outline: bool,
    ) {
        let eff = apply_opacity(color, self.opacity);
        if eff.a == 0 || local.is_empty() || self.clip.is_empty() {
            return;
        }
        let x0 = self.origin_x.saturating_add(i32::from(local.x));
        let y0 = self.origin_y.saturating_add(i32::from(local.y));
        let x1 = x0.saturating_add(i32::from(local.width));
        let y1 = y0.saturating_add(i32::from(local.height));
        let mid_y = y0 + (y1 - y0 - 1) / 2;
        stroke_box_border_styled(
            self.grid,
            x0,
            y0,
            x1,
            y1,
            self.clip,
            glyphs,
            eff,
            attrs,
            Some(mid_y),
            false,
            is_outline,
        );
    }

    /// Draws a box-drawing border along the perimeter of node-local `local` (using compact
    /// single-row edge framing for 1-row and 2-row controls).
    pub fn stroke_border(
        &mut self,
        local: CellRect,
        glyphs: BorderGlyphs,
        color: ColorRgba,
        attrs: CellAttrs,
    ) {
        self.stroke_border_inner(local, glyphs, color, attrs, false);
    }

    /// Draws a heavy bold focus border along the perimeter of node-local `local`, automatically
    /// enforcing WCAG `>= 3.0:1` focus contrast against the underlying cell background.
    #[inline]
    pub fn stroke_focus_ring(&mut self, local: CellRect, color: ColorRgba) {
        self.stroke_border_inner(local, BorderGlyphs::HEAVY, color, CellAttrs::BOLD, true);
    }

    /// Writes a single printable character `ch` at node-local `(local_x, local_y)`, respecting
    /// Unicode display width (`grapheme_width`), rejecting control / zero-width chars, and
    /// preserving the cell's existing background when `bg` is `None`.
    pub fn put_char(
        &mut self,
        local_x: u16,
        local_y: u16,
        ch: char,
        fg: ColorRgba,
        bg: Option<ColorRgba>,
        attrs: CellAttrs,
    ) {
        if ch.is_control() {
            return;
        }
        let mut buf = [0u8; 4];
        let s = ch.encode_utf8(&mut buf);
        let w = grapheme_width(s, self.mode_2027);
        if w == 0 {
            return;
        }
        self.put_grapheme(local_x, local_y, s, w, fg, bg, attrs);
    }

    /// Writes a single UTF-8 grapheme cluster `grapheme` of display width `width` at node-local
    /// `(local_x, local_y)`, preserving the cell's existing background when `bg` is `None`.
    #[allow(clippy::too_many_arguments)]
    pub fn put_grapheme(
        &mut self,
        local_x: u16,
        local_y: u16,
        grapheme: &str,
        width: u8,
        fg: ColorRgba,
        bg: Option<ColorRgba>,
        attrs: CellAttrs,
    ) {
        if width == 0 || grapheme.is_empty() || self.clip.is_empty() {
            return;
        }
        let x = self.origin_x.saturating_add(i32::from(local_x));
        let y = self.origin_y.saturating_add(i32::from(local_y));
        if y < i32::from(self.clip.y)
            || y >= i32::from(self.clip.bottom())
            || x < i32::from(self.clip.x)
            || x.saturating_add(i32::from(width)) > i32::from(self.clip.right())
        {
            return;
        }
        let ux = x as u16;
        let uy = y as u16;
        let existing_bg_term = self.grid.get(ux, uy).map_or(TermColor::Reset, |c| c.bg);
        let existing_bg_rgba = self.grid.cell_bg_rgba(ux, uy);
        let (cell_bg_term, cell_bg_rgba) = match bg {
            Some(c) => {
                let eff_bg = apply_opacity(c, self.opacity);
                if eff_bg.a > 0 {
                    let blended = blend_over(eff_bg, existing_bg_rgba);
                    (TermColor::from_rgba(blended), blended)
                } else {
                    (existing_bg_term, existing_bg_rgba)
                }
            }
            None => (existing_bg_term, existing_bg_rgba),
        };
        let eff_fg = apply_opacity(fg, self.opacity);
        let fg_blended = blend_over(eff_fg, cell_bg_rgba);
        self.grid.set_grapheme(
            ux,
            uy,
            grapheme,
            width,
            TermColor::from_rgba(fg_blended),
            cell_bg_term,
            attrs,
            0,
        );
    }

    /// Draws single-line UTF-8 `text` starting at node-local `(local_x, local_y)`, clipped to the
    /// active clip rect with zero heap allocations.
    pub fn draw_text(
        &mut self,
        local_x: u16,
        local_y: u16,
        text: &str,
        fg: ColorRgba,
        attrs: CellAttrs,
    ) {
        if text.is_empty() || self.clip.is_empty() {
            return;
        }
        let eff_fg = apply_opacity(fg, self.opacity);
        if eff_fg.a == 0 {
            return;
        }
        let y = self.origin_y.saturating_add(i32::from(local_y));
        if y < i32::from(self.clip.y) || y >= i32::from(self.clip.bottom()) {
            return;
        }
        let uy = y as u16;
        let mut cx = self.origin_x.saturating_add(i32::from(local_x));
        let clip_x0 = i32::from(self.clip.x);
        let clip_x1 = i32::from(self.clip.right());
        for g in text.graphemes(true) {
            let w = grapheme_width(g, self.mode_2027);
            if w == 0 {
                continue;
            }
            if cx >= clip_x1 {
                break;
            }
            if cx >= clip_x0 && cx + i32::from(w) <= clip_x1 {
                let ux = cx as u16;
                let existing_bg = self.grid.get(ux, uy).map_or(TermColor::Reset, |c| c.bg);
                let bg_rgba = self.grid.cell_bg_rgba(ux, uy);
                let fg_blended = blend_over(eff_fg, bg_rgba);
                self.grid.set_grapheme(
                    ux,
                    uy,
                    g,
                    w,
                    TermColor::from_rgba(fg_blended),
                    existing_bg,
                    attrs,
                    0,
                );
            }
            cx += i32::from(w);
        }
    }

    /// Draws single-line UTF-8 `text` horizontally and vertically centered inside node-local `rect`.
    pub fn draw_text_centered(
        &mut self,
        rect: CellRect,
        text: &str,
        fg: ColorRgba,
        attrs: CellAttrs,
    ) {
        if rect.is_empty() || text.is_empty() {
            return;
        }
        let cols = str_display_width(text, self.mode_2027);
        let pad_x = usize::from(rect.width).saturating_sub(cols) / 2;
        let pad_y = rect.height.saturating_sub(1) / 2;
        let tx = rect.x.saturating_add(pad_x as u16);
        let ty = rect.y.saturating_add(pad_y);
        self.with_clip(rect, |p| p.draw_text(tx, ty, text, fg, attrs));
    }
}
/// Computes the node-local content rectangle for a `width × height` cell box inset by `Layout`
/// padding and any non-zero `Visual::border_width` (1 cell per side when the box is at least
/// 3 cells wide/tall).
pub fn node_content_rect(
    store: &NodeStore,
    node: NodeId,
    width: u16,
    height: u16,
    metrics: CellMetrics,
) -> CellRect {
    if width == 0 || height == 0 {
        return CellRect::default();
    }
    let has_border = store
        .try_row::<Visual>(node)
        .is_some_and(|v| v.border_width().is_finite() && v.border_width() > 0.0);
    let cols = |len: Length| -> u16 {
        if len.is_points() && len.value().is_finite() && len.value() > 0.0 {
            (len.value() / metrics.cell_width)
                .round()
                .clamp(0.0, f32::from(u16::MAX)) as u16
        } else {
            0
        }
    };
    let rows = |len: Length| -> u16 {
        if len.is_points() && len.value().is_finite() && len.value() > 0.0 {
            (len.value() / metrics.cell_height)
                .round()
                .clamp(0.0, f32::from(u16::MAX)) as u16
        } else {
            0
        }
    };
    let (pl, pr, pt, pb) = store
        .try_row::<Layout>(node)
        .map_or((0, 0, 0, 0), |l| {
            (
                cols(l.padding_left()),
                cols(l.padding_right()),
                rows(l.padding_top()),
                rows(l.padding_bottom()),
            )
        });
    let bx: u16 = if has_border && width >= 3 { 1 } else { 0 };
    let by: u16 = if has_border && height >= 3 && width >= 3 { 1 } else { 0 };
    let avail_w = width.saturating_sub(bx * 2);
    let avail_h = height.saturating_sub(by * 2);
    let eff_pl = pl.min(avail_w.saturating_sub(1));
    let eff_pr = pr.min(avail_w.saturating_sub(eff_pl).saturating_sub(1));
    let eff_pt = pt.min(avail_h.saturating_sub(1));
    let eff_pb = pb.min(avail_h.saturating_sub(eff_pt).saturating_sub(1));
    let il = bx.saturating_add(eff_pl);
    let ir = bx.saturating_add(eff_pr);
    let it = by.saturating_add(eff_pt);
    let ib = by.saturating_add(eff_pb);
    CellRect::new(
        il,
        it,
        width.saturating_sub(il.saturating_add(ir)).max(1),
        height.saturating_sub(it.saturating_add(ib)).max(1),
    )
}
