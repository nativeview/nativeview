//! Vertical row layout of a menu panel for `nativeview-context-menu-skia`.

use nativeview_context_menu::MenuRowKind;
use nativeview_context_menu::policy::{menu_item_height, menu_separator_height};

/// Height of the popup title header row.
const TITLE_HEADER_HEIGHT: f32 = 26.0;
/// Height of an inline section header row.
const SECTION_HEADER_HEIGHT: f32 = 24.0;
/// Extra height of an action row with a subtitle line.
const SUBTITLE_EXTRA_HEIGHT: f32 = 14.0;

/// Flattened row laid out vertically inside a popup panel.
#[derive(Debug, Clone, PartialEq)]
pub struct SkiaMenuRow {
    /// Vertical offset in panel-local logical px.
    pub y: f32,
    /// Row height in logical px.
    pub height: f32,
    /// Row payload.
    pub kind: MenuRowKind,
}

/// Rows of a laid-out panel plus the content extent its width and height derive from.
#[derive(Debug, Default)]
pub(crate) struct PanelLayout {
    pub rows: Vec<SkiaMenuRow>,
    /// Bottom of the last row (panel-local logical px, before bottom padding).
    pub bottom: f32,
    /// Longest label in characters (at least the caller's minimum).
    pub max_chars: usize,
}

/// Stacks `kinds` downwards from `top`. A leading `Header` is the popup title when `titled`.
pub(crate) fn layout_rows(kinds: Vec<MenuRowKind>, top: f32, titled: bool, min_chars: usize) -> PanelLayout {
    let item_h = menu_item_height();
    let mut y = top;
    let mut max_chars = min_chars;
    let mut rows = Vec::with_capacity(kinds.len());
    for (i, kind) in kinds.into_iter().enumerate() {
        let height = match &kind {
            MenuRowKind::Separator => menu_separator_height(),
            MenuRowKind::Header(_) if titled && i == 0 => TITLE_HEADER_HEIGHT,
            MenuRowKind::Header(_) => SECTION_HEADER_HEIGHT,
            MenuRowKind::Action { subtitle: Some(_), .. } => item_h + SUBTITLE_EXTRA_HEIGHT,
            _ => item_h,
        };
        if let Some(title) = kind.title() {
            max_chars = max_chars.max(title.chars().count());
        }
        rows.push(SkiaMenuRow { y, height, kind });
        y += height;
    }
    PanelLayout { rows, bottom: y, max_chars }
}

/// Index of the row of `rows` (laid out from `(origin_x, origin_y)` in a `width` x `height`
/// panel) under surface point `(x, y)`.
pub(crate) fn hit_row(
    rows: &[SkiaMenuRow],
    (origin_x, origin_y, width, height): (f32, f32, f32, f32),
    x: f32,
    y: f32,
) -> Option<usize> {
    if x < origin_x || x > origin_x + width || y < origin_y || y > origin_y + height {
        return None;
    }
    let ly = y - origin_y;
    rows.iter().position(|r| ly >= r.y && ly < r.y + r.height)
}
