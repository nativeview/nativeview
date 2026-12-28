//! Rows of a menu panel: their heights, touch/desktop type & spacing metrics, real shaped
//! text/subtitle panel width, and which row a point is on.

use nativeview_backend_skia::{CosmicTextEngine, grapheme_boundaries};
use nativeview_context_menu::policy::{
    menu_corner_radius, menu_item_height, menu_max_width, menu_min_width, menu_padding_x,
    menu_padding_y, menu_separator_height, menu_touch_item_height, menu_viewport_margin,
};
use nativeview_context_menu::{MenuElementSize, MenuItemState, MenuRowKind};

/// Leading cells every full-width row of a panel reserves, so labels line up only as far in as
/// the panel needs.
#[derive(Debug, Clone, Copy, Default)]
pub(crate) struct LeadingCells {
    check: bool,
    icon: bool,
}

impl LeadingCells {
    pub(crate) fn of(rows: &[SkiaMenuRow]) -> Self {
        Self::of_kinds(rows.iter().map(|row| &row.kind))
    }

    fn of_kinds<'a>(kinds: impl Iterator<Item = &'a MenuRowKind>) -> Self {
        let mut cells = Self::default();
        for kind in kinds.filter(|kind| !kind.is_compact()) {
            match kind {
                MenuRowKind::Action { icon, state, .. } => {
                    cells.check |= *state != MenuItemState::Off;
                    cells.icon |= icon.is_some();
                }
                MenuRowKind::Submenu { icon, .. } => cells.icon |= icon.is_some(),
                _ => {}
            }
        }
        cells
    }

    /// Offset of the icon cell from the row content edge.
    pub(crate) fn icon_inset(self, metrics: PanelMetrics) -> f32 {
        if self.check { metrics.leading_cell() + metrics.leading_gap() } else { 0.0 }
    }

    /// Width of all reserved cells including their gaps.
    pub(crate) fn width(self, metrics: PanelMetrics) -> f32 {
        self.icon_inset(metrics)
            + if self.icon { metrics.leading_cell() + metrics.leading_gap() } else { 0.0 }
    }
}

/// Flattened row or compact cell laid out inside a popup panel, including cached grapheme-fitted
/// label/subtitle strings and measured sizes so steady-state painting allocates nothing.
#[derive(Debug, Clone, PartialEq)]
pub struct SkiaMenuRow {
    /// Horizontal offset in panel-local logical px.
    pub x: f32,
    /// Vertical offset in panel-local logical px.
    pub y: f32,
    /// Row or cell width in logical px.
    pub width: f32,
    /// Row or cell height in logical px.
    pub height: f32,
    /// Row payload.
    pub kind: MenuRowKind,
    /// Cached ellipsis-truncated primary label (`None` when the original string fits as-is).
    pub(crate) fitted_title: Option<String>,
    /// Cached shaped `(width, height)` of the rendered primary label.
    pub(crate) fitted_title_size: (f32, f32),
    /// Cached ellipsis-truncated subtitle (`None` when absent or fits as-is).
    pub(crate) fitted_subtitle: Option<String>,
    /// Cached shaped `(width, height)` of the rendered subtitle.
    pub(crate) fitted_subtitle_size: (f32, f32),
}

/// Rows of a laid-out panel plus the computed width and content bottom extent.
#[derive(Debug, Default)]
pub(crate) struct PanelLayout {
    pub rows: Vec<SkiaMenuRow>,
    /// Computed panel width in logical px.
    pub width: f32,
    /// Bottom of the last row (panel-local logical px, before bottom padding).
    pub bottom: f32,
}

/// What the open menu decides about the rows, typography, icon size, and spacing of all its panels.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub(crate) struct PanelMetrics {
    /// Opened by a finger: rows, padding, type, and icons scale together for touch targets.
    pub touch: bool,
    /// Compact cells run from right to left.
    pub is_rtl: bool,
}

impl PanelMetrics {
    /// Single-line row height (`32 px` desktop, `44 px` touch).
    #[inline]
    pub(crate) const fn item_height(self) -> f32 {
        if self.touch { menu_touch_item_height() } else { menu_item_height() }
    }

    /// Primary row label font size (`13 px` desktop, `16 px` touch — matching Web & macOS touch).
    #[inline]
    pub(crate) const fn label_font_size(self) -> f32 {
        if self.touch { 16.0 } else { 13.0 }
    }

    /// Title, section header, and subtitle font size (`12 px` desktop, `13 px` touch).
    #[inline]
    pub(crate) const fn small_font_size(self) -> f32 {
        if self.touch { 13.0 } else { 12.0 }
    }

    /// Side of the square check, icon, and chevron glyph cells (`16 px` desktop, `20 px` touch).
    #[inline]
    pub(crate) const fn leading_cell(self) -> f32 {
        if self.touch { 20.0 } else { 16.0 }
    }

    /// Gap after each leading glyph cell (`8 px` desktop, `12 px` touch).
    #[inline]
    pub(crate) const fn leading_gap(self) -> f32 {
        if self.touch { 12.0 } else { 8.0 }
    }

    /// Inset between menu surface edge and row highlight pills (`4 px` desktop, `6 px` touch).
    #[inline]
    pub(crate) const fn padding_y(self) -> f32 {
        if self.touch { 6.0 } else { menu_padding_y() }
    }

    /// Horizontal inset from menu surface edge to row content (`12 px` desktop, `16 px` touch).
    #[inline]
    pub(crate) const fn padding_x(self) -> f32 {
        if self.touch { 16.0 } else { menu_padding_x() }
    }

    /// Outer panel corner radius (`12 px` desktop, `14 px` touch).
    #[inline]
    pub(crate) const fn corner_radius(self) -> f32 {
        if self.touch { 14.0 } else { menu_corner_radius() }
    }

    /// Concentric row highlight corner radius (`corner_radius - padding_y = 8 px`).
    #[inline]
    pub(crate) const fn item_radius(self) -> f32 {
        self.corner_radius() - self.padding_y()
    }

    /// Height of a title or section header row (`26 px` desktop, `32 px` touch).
    #[inline]
    pub(crate) const fn header_height(self) -> f32 {
        if self.touch { 32.0 } else { 26.0 }
    }

    /// Extra height of an action row with a subtitle line (`14 px` desktop, `18 px` touch).
    #[inline]
    pub(crate) const fn subtitle_extra_height(self) -> f32 {
        if self.touch { 18.0 } else { 14.0 }
    }

    /// Height of a separator row (`9 px` desktop, `13 px` touch).
    #[inline]
    pub(crate) const fn separator_height(self) -> f32 {
        if self.touch { 13.0 } else { menu_separator_height() }
    }

    /// Gap between compact cells (`4 px` desktop, `6 px` touch).
    #[inline]
    pub(crate) const fn compact_grid_gap(self) -> f32 {
        if self.touch { 6.0 } else { 4.0 }
    }

    /// Height of a `MenuElementSize::Medium` compact cell (`56 px` desktop, `68 px` touch).
    #[inline]
    pub(crate) const fn compact_medium_cell_height(self) -> f32 {
        if self.touch { 68.0 } else { 56.0 }
    }

    /// Minimum width of a `Small` compact cell (`48 px` desktop, `56 px` touch).
    #[inline]
    const fn compact_small_min_cell_w(self) -> f32 {
        if self.touch { 56.0 } else { 48.0 }
    }

    /// Minimum width of a `Medium` compact cell (`96 px` desktop, `112 px` touch).
    #[inline]
    const fn compact_medium_min_cell_w(self) -> f32 {
        if self.touch { 112.0 } else { 96.0 }
    }

    /// Minimum panel width (`220 px` desktop, `248 px` touch).
    #[inline]
    pub(crate) const fn min_width(self) -> f32 {
        if self.touch { 248.0 } else { menu_min_width() }
    }

    /// Maximum panel width (`320 px` desktop, `360 px` touch).
    #[inline]
    pub(crate) const fn max_width(self) -> f32 {
        if self.touch { 360.0 } else { menu_max_width() }
    }
}

fn measure_line(text: &str, font_size: f32, font_weight: u16) -> (f32, f32) {
    if text.is_empty() {
        return (0.0, 0.0);
    }
    CosmicTextEngine::shared().measure_text_with_weight(text, font_size, font_weight, None)
}

fn measure_line_width(text: &str, font_size: f32, font_weight: u16) -> f32 {
    measure_line(text, font_size, font_weight).0
}

/// Truncates `label` on UAX #29 extended grapheme cluster boundaries with a trailing `"…"` when
/// its shaped width exceeds `max_w`, returning `(None, (w, h))` when it fits without allocation.
pub(crate) fn fit_label_grapheme(
    label: &str,
    font_size: f32,
    font_weight: u16,
    max_w: f32,
    scratch: &mut String,
) -> (Option<String>, (f32, f32)) {
    let measured = measure_line(label, font_size, font_weight);
    if measured.0 <= max_w + 0.5 || max_w <= 0.0 {
        return (None, measured);
    }
    const ELLIPSIS: &str = "\u{2026}";
    let ew_h = measure_line(ELLIPSIS, font_size, font_weight);
    if ew_h.0 >= max_w {
        return (Some(ELLIPSIS.to_owned()), ew_h);
    }
    let stops = grapheme_boundaries(label);
    if stops.len() <= 1 {
        return (Some(ELLIPSIS.to_owned()), ew_h);
    }
    // Binary search longest grapheme prefix whose width with trailing ellipsis fits in `max_w`.
    let (mut lo, mut hi) = (0usize, stops.len() - 1);
    let mut best_idx = 0usize;
    let mut best_sz = ew_h;
    while lo < hi {
        let mid = lo + (hi - lo).div_ceil(2);
        let byte_end = stops[mid];
        scratch.clear();
        scratch.push_str(&label[..byte_end]);
        scratch.push_str(ELLIPSIS);
        let sz = measure_line(scratch, font_size, font_weight);
        if sz.0 <= max_w {
            best_idx = mid;
            best_sz = (sz.0, measured.1.max(sz.1));
            lo = mid;
        } else {
            hi = mid - 1;
        }
    }
    if best_idx == 0 {
        (Some(ELLIPSIS.to_owned()), ew_h)
    } else {
        let byte_end = stops[best_idx];
        let mut out = String::with_capacity(byte_end + ELLIPSIS.len());
        out.push_str(&label[..byte_end]);
        out.push_str(ELLIPSIS);
        (Some(out), best_sz)
    }
}

#[allow(clippy::too_many_arguments)]
fn build_row(
    x: f32,
    y: f32,
    width: f32,
    height: f32,
    kind: MenuRowKind,
    panel_width: f32,
    leading_w: f32,
    metrics: PanelMetrics,
    scratch: &mut String,
) -> SkiaMenuRow {
    let inset = metrics.padding_x();
    let pad = metrics.padding_y();
    let label_sz = metrics.label_font_size();
    let small_sz = metrics.small_font_size();
    let glyph = metrics.leading_cell();
    let gap = metrics.leading_gap();

    let ((fitted_title, fitted_title_size), (fitted_subtitle, fitted_subtitle_size)) = match &kind {
        MenuRowKind::Header(title) => (
            fit_label_grapheme(title, small_sz, 500, (panel_width - inset * 2.0).max(0.0), scratch),
            (None, (0.0, 0.0)),
        ),
        MenuRowKind::Back { title } => (
            fit_label_grapheme(title, label_sz, 500, (panel_width - inset * 2.0 - glyph - gap).max(0.0), scratch),
            (None, (0.0, 0.0)),
        ),
        MenuRowKind::Action { title, icon, element_size, .. } if kind.is_compact() => {
            let icon_only = icon.as_deref().and_then(nativeview_context_menu::icons::menu_icon).is_some()
                && *element_size == MenuElementSize::Small;
            let fitted = if icon_only {
                (None, (0.0, 0.0))
            } else {
                fit_label_grapheme(title, label_sz, 400, (width - 8.0).max(0.0), scratch)
            };
            (fitted, (None, (0.0, 0.0)))
        }
        MenuRowKind::Action { title, subtitle, .. } => {
            let avail = (panel_width - inset * 2.0 - leading_w).max(0.0);
            let t = fit_label_grapheme(title, label_sz, 400, avail, scratch);
            let s = subtitle.as_deref().map_or((None, (0.0, 0.0)), |sub| {
                fit_label_grapheme(sub, small_sz, 400, avail, scratch)
            });
            (t, s)
        }
        MenuRowKind::Submenu { title, .. } => {
            let chev_pad = (inset - 4.0).max(pad) + glyph + gap;
            let avail = (panel_width - inset - leading_w - chev_pad).max(0.0);
            (fit_label_grapheme(title, label_sz, 400, avail, scratch), (None, (0.0, 0.0)))
        }
        MenuRowKind::Deferred { .. } => {
            let sz = measure_line("\u{2026}", label_sz, 400);
            ((None, sz), (None, (0.0, 0.0)))
        }
        MenuRowKind::Separator => ((None, (0.0, 0.0)), (None, (0.0, 0.0))),
    };
    SkiaMenuRow {
        x, y, width, height, kind,
        fitted_title, fitted_title_size, fitted_subtitle, fitted_subtitle_size,
    }
}

/// Stacks `kinds` downwards from the panel's top padding, sizing the panel from real shaped text
/// and subtitle widths (clamped to `view_w` minus viewport margins) and laying out contiguous
/// `Small` actions as a horizontal strip and `Medium` actions as a 2-column grid.
pub(crate) fn layout_rows(
    kinds: Vec<MenuRowKind>,
    view_w: f32,
    metrics: PanelMetrics,
) -> PanelLayout {
    let item_h = metrics.item_height();
    let pad_y = metrics.padding_y();
    let pad_x = metrics.padding_x();
    let grid_gap = metrics.compact_grid_gap();
    let med_h = metrics.compact_medium_cell_height();
    let leading_w = LeadingCells::of_kinds(kinds.iter()).width(metrics);
    let label_sz = metrics.label_font_size();
    let small_sz = metrics.small_font_size();
    let glyph = metrics.leading_cell();
    let gap = metrics.leading_gap();

    let mut content_w = 0.0f32;
    let mut compact_min_w = 0.0f32;
    let mut scan = 0usize;
    while scan < kinds.len() {
        if let MenuRowKind::Action {
            element_size: sz @ (MenuElementSize::Small | MenuElementSize::Medium),
            ..
        } = &kinds[scan]
        {
            let target_sz = *sz;
            let start = scan;
            while scan < kinds.len()
                && matches!(&kinds[scan], MenuRowKind::Action { element_size, .. } if *element_size == target_sz)
            {
                scan += 1;
            }
            let count = scan - start;
            let needed = match target_sz {
                MenuElementSize::Small => {
                    count as f32 * metrics.compact_small_min_cell_w()
                        + count.saturating_sub(1) as f32 * grid_gap
                        + pad_y * 2.0
                        + 8.0
                }
                MenuElementSize::Medium => {
                    let cols = count.min(2);
                    cols as f32 * metrics.compact_medium_min_cell_w()
                        + cols.saturating_sub(1) as f32 * grid_gap
                        + pad_y * 2.0
                        + 8.0
                }
                _ => 0.0,
            };
            compact_min_w = compact_min_w.max(needed);
        } else {
            let row_w = match &kinds[scan] {
                MenuRowKind::Header(title) => {
                    pad_x * 2.0 + measure_line_width(title, small_sz, 500)
                }
                MenuRowKind::Back { title } => {
                    pad_x * 2.0 + glyph + gap + measure_line_width(title, label_sz, 500)
                }
                MenuRowKind::Action { title, subtitle, .. } => {
                    let title_w = measure_line_width(title, label_sz, 400);
                    let sub_w = subtitle
                        .as_deref()
                        .map_or(0.0, |s| measure_line_width(s, small_sz, 400));
                    pad_x * 2.0 + leading_w + title_w.max(sub_w)
                }
                MenuRowKind::Submenu { title, .. } => {
                    let chev_pad = (pad_x - 4.0).max(pad_y) + glyph + gap;
                    pad_x + leading_w + measure_line_width(title, label_sz, 400) + chev_pad
                }
                MenuRowKind::Separator | MenuRowKind::Deferred { .. } => 0.0,
            };
            content_w = content_w.max(row_w.ceil());
            scan += 1;
        }
    }

    let vp_cap = if view_w.is_finite() && view_w > 0.0 {
        (view_w - 2.0 * menu_viewport_margin()).max(1.0)
    } else {
        metrics.max_width()
    };
    let max_w = metrics.max_width().min(vp_cap);
    let min_w = metrics.min_width().min(max_w);
    let panel_width = content_w.max(compact_min_w).clamp(min_w, max_w);
    let inner_x = pad_y;
    let inner_w = (panel_width - pad_y * 2.0).max(1.0);

    let mut y = pad_y;
    let mut rows = Vec::with_capacity(kinds.len());
    let mut fit_scratch = String::new();
    let mut iter = kinds.into_iter().peekable();
    while let Some(kind) = iter.next() {
        if let MenuRowKind::Action {
            element_size: sz @ (MenuElementSize::Small | MenuElementSize::Medium),
            ..
        } = &kind
        {
            let target_sz = *sz;
            let mut group = vec![kind];
            while let Some(next_kind) = iter.peek() {
                if matches!(next_kind, MenuRowKind::Action { element_size, .. } if *element_size == target_sz) {
                    if let Some(k) = iter.next() {
                        group.push(k);
                    }
                } else {
                    break;
                }
            }
            let count = group.len();
            if target_sz == MenuElementSize::Small {
                let total_gap = grid_gap * count.saturating_sub(1) as f32;
                let cell_w = ((inner_w - total_gap) / count as f32).max(1.0);
                for (col, item) in group.into_iter().enumerate() {
                    let cx = inner_x + col as f32 * (cell_w + grid_gap);
                    rows.push(build_row(cx, y, cell_w, item_h, item, panel_width, leading_w, metrics, &mut fit_scratch));
                }
                y += item_h;
            } else {
                let cols = count.clamp(1, 2);
                let total_gap = grid_gap * cols.saturating_sub(1) as f32;
                let cell_w = ((inner_w - total_gap) / cols as f32).max(1.0);
                let num_rows = count.div_ceil(cols);
                for (idx, item) in group.into_iter().enumerate() {
                    let r = idx / cols;
                    let c = idx % cols;
                    let cx = inner_x + c as f32 * (cell_w + grid_gap);
                    let cy = y + r as f32 * (med_h + grid_gap);
                    rows.push(build_row(cx, cy, cell_w, med_h, item, panel_width, leading_w, metrics, &mut fit_scratch));
                }
                y += num_rows as f32 * med_h + num_rows.saturating_sub(1) as f32 * grid_gap;
            }
            continue;
        }

        let height = match &kind {
            MenuRowKind::Separator => metrics.separator_height(),
            MenuRowKind::Header(_) => metrics.header_height(),
            MenuRowKind::Action { subtitle: Some(_), .. } => item_h + metrics.subtitle_extra_height(),
            _ => item_h,
        };
        rows.push(build_row(0.0, y, panel_width, height, kind, panel_width, leading_w, metrics, &mut fit_scratch));
        y += height;
    }
    if metrics.is_rtl {
        for row in &mut rows {
            row.x = panel_width - row.x - row.width;
        }
    }
    PanelLayout {
        rows,
        width: panel_width,
        bottom: y,
    }
}

/// Index of the row or compact cell of `rows` laid out inside `bounds` under surface point `(x, y)`.
pub(crate) fn hit_row(
    rows: &[SkiaMenuRow],
    bounds: nativeview_layout::overlay::Rect,
    x: f32,
    y: f32,
) -> Option<usize> {
    if x < bounds.x || x > bounds.x + bounds.width || y < bounds.y || y > bounds.y + bounds.height {
        return None;
    }
    let lx = x - bounds.x;
    let ly = y - bounds.y;
    rows.iter()
        .position(|r| lx >= r.x && lx <= r.x + r.width && ly >= r.y && ly < r.y + r.height)
}
