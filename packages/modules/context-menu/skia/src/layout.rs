//! Rows of a menu panel: their heights, the panel's width, and which one a point is on.

use nativeview_context_menu::policy::{
    menu_item_height, menu_max_width, menu_min_width, menu_padding_x, menu_padding_y, menu_separator_height,
    menu_touch_item_height,
};
use nativeview_context_menu::{MenuElementSize, MenuItemState, MenuRowKind};

/// Font size of row labels.
pub(crate) const LABEL_FONT_SIZE: f32 = 13.0;
/// Font size of titles, section headers, and subtitles.
pub(crate) const SMALL_FONT_SIZE: f32 = 12.0;
/// Side of the square check, icon, and chevron cells.
pub(crate) const LEADING_CELL: f32 = 16.0;
/// Gap after each leading cell.
pub(crate) const LEADING_GAP: f32 = 8.0;
/// Upper bound of the average label advance, for sizing a panel before its text is shaped.
const LABEL_ADVANCE: f32 = 7.2;
/// Height of a title or section header row.
const HEADER_HEIGHT: f32 = 26.0;
/// Extra height of an action row with a subtitle line.
const SUBTITLE_EXTRA_HEIGHT: f32 = 14.0;
/// Height of a `MenuElementSize::Medium` cell (icon above label).
const COMPACT_MEDIUM_CELL_HEIGHT: f32 = 56.0;
/// Gap between compact cells.
const COMPACT_GRID_GAP: f32 = 4.0;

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
    pub(crate) const fn icon_inset(self) -> f32 {
        if self.check { LEADING_CELL + LEADING_GAP } else { 0.0 }
    }

    /// Width of all reserved cells including their gaps.
    pub(crate) const fn width(self) -> f32 {
        self.icon_inset() + if self.icon { LEADING_CELL + LEADING_GAP } else { 0.0 }
    }
}

/// Flattened row or compact cell laid out inside a popup panel.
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

/// What the open menu decides about the rows of all its panels.
#[derive(Debug, Clone, Copy, Default)]
pub(crate) struct PanelMetrics {
    /// Opened by a finger: rows are touch targets.
    pub touch: bool,
    /// Compact cells run from right to left.
    pub is_rtl: bool,
}

impl PanelMetrics {
    pub(crate) fn item_height(self) -> f32 {
        if self.touch { menu_touch_item_height() } else { menu_item_height() }
    }
}

/// Stacks `kinds` downwards from the panel's top padding, laying out contiguous `Small` actions as a compact
/// horizontal strip and `Medium` actions as a 2-column grid.
pub(crate) fn layout_rows(kinds: Vec<MenuRowKind>, min_chars: usize, metrics: PanelMetrics) -> PanelLayout {
    let item_h = metrics.item_height();
    let top = menu_padding_y();
    let mut max_chars = min_chars;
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
                    count as f32 * 48.0 + count.saturating_sub(1) as f32 * COMPACT_GRID_GAP + menu_padding_y() * 2.0 + 8.0
                }
                MenuElementSize::Medium => {
                    let cols = count.min(2);
                    cols as f32 * 96.0 + cols.saturating_sub(1) as f32 * COMPACT_GRID_GAP + menu_padding_y() * 2.0 + 8.0
                }
                _ => 0.0,
            };
            compact_min_w = compact_min_w.max(needed);
        } else {
            if let Some(title) = kinds[scan].title() {
                max_chars = max_chars.max(title.chars().count());
            }
            scan += 1;
        }
    }

    let est_w = (max_chars as f32) * LABEL_ADVANCE
        + menu_padding_x() * 2.0
        + LeadingCells::of_kinds(kinds.iter()).width()
        + LEADING_GAP
        + LEADING_CELL;
    let panel_width = est_w.max(compact_min_w).clamp(menu_min_width(), menu_max_width());
    let inner_x = menu_padding_y();
    let inner_w = (panel_width - menu_padding_y() * 2.0).max(1.0);

    let mut y = top;
    let mut rows = Vec::with_capacity(kinds.len());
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
            match target_sz {
                MenuElementSize::Small => {
                    let total_gap = COMPACT_GRID_GAP * count.saturating_sub(1) as f32;
                    let cell_w = ((inner_w - total_gap) / count as f32).max(1.0);
                    for (col, item) in group.into_iter().enumerate() {
                        let cx = inner_x + col as f32 * (cell_w + COMPACT_GRID_GAP);
                        rows.push(SkiaMenuRow {
                            x: cx,
                            y,
                            width: cell_w,
                            height: item_h,
                            kind: item,
                        });
                    }
                    y += item_h;
                }
                MenuElementSize::Medium => {
                    let cols = count.min(2).max(1);
                    let total_gap = COMPACT_GRID_GAP * cols.saturating_sub(1) as f32;
                    let cell_w = ((inner_w - total_gap) / cols as f32).max(1.0);
                    let num_rows = count.div_ceil(cols);
                    for (idx, item) in group.into_iter().enumerate() {
                        let r = idx / cols;
                        let c = idx % cols;
                        let cx = inner_x + c as f32 * (cell_w + COMPACT_GRID_GAP);
                        let cy = y + r as f32 * (COMPACT_MEDIUM_CELL_HEIGHT + COMPACT_GRID_GAP);
                        rows.push(SkiaMenuRow {
                            x: cx,
                            y: cy,
                            width: cell_w,
                            height: COMPACT_MEDIUM_CELL_HEIGHT,
                            kind: item,
                        });
                    }
                    y += num_rows as f32 * COMPACT_MEDIUM_CELL_HEIGHT
                        + num_rows.saturating_sub(1) as f32 * COMPACT_GRID_GAP;
                }
                _ => unreachable!(),
            }
            continue;
        }

        let height = match &kind {
            MenuRowKind::Separator => menu_separator_height(),
            MenuRowKind::Header(_) => HEADER_HEIGHT,
            MenuRowKind::Action { subtitle: Some(_), .. } => item_h + SUBTITLE_EXTRA_HEIGHT,
            _ => item_h,
        };
        rows.push(SkiaMenuRow {
            x: 0.0,
            y,
            width: panel_width,
            height,
            kind,
        });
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

/// Index of the row or compact cell of `rows` (laid out from `(origin_x, origin_y)` in a
/// `width` x `height` panel) under surface point `(x, y)`.
pub(crate) fn hit_row(
    rows: &[SkiaMenuRow],
    (origin_x, origin_y, width, height): (f32, f32, f32, f32),
    x: f32,
    y: f32,
) -> Option<usize> {
    if x < origin_x || x > origin_x + width || y < origin_y || y > origin_y + height {
        return None;
    }
    let lx = x - origin_x;
    let ly = y - origin_y;
    rows.iter()
        .position(|r| lx >= r.x && lx <= r.x + r.width && ly >= r.y && ly < r.y + r.height)
}
