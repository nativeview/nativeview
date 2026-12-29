//! Cell-level drawing surface ([`TuiPainter`]) handed to [`super::TuiTableSystem::paint`] plugins.
//!
//! All coordinates passed to [`TuiPainter`] methods are node-local terminal cell coordinates
//! `(0..width, 0..height)`, automatically translated to grid coordinates and clipped against the
//! active compositor clip rectangle with zero heap allocations.

use nativeview_abi::{ColorRgba, NvParamOverride};
use nativeview_store::{NodeId, NodeStore};
use nativeview_tables::tables::is_node_rtl;

use crate::cell::CellGrid;
use crate::raster::PixelPresenter;
use crate::text::str_display_width;
use crate::units::{CellMetrics, CellRect, SignedCellRect};

pub use super::draw::node_content_rect;

/// Cell-level drawing API passed to [`super::TuiTableSystem::paint`] plugins.
pub struct TuiPainter<'a> {
    pub(super) grid: &'a mut CellGrid,
    pub(super) origin_x: i32,
    pub(super) origin_y: i32,
    pub(super) width: u16,
    pub(super) height: u16,
    pub(super) clip: CellRect,
    metrics: CellMetrics,
    pub(super) mode_2027: bool,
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
}
