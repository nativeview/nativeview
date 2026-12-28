//! Headless state machine, rectangular selection, gap-free Bresenham drag-paint, numeric brush
//! shortcuts, bounded undo/redo, and RTL-aware keyboard navigation for [`super::CellPaintGrid`].

use nativeview_abi::ColorRgba;
use nativeview_reactive::LocalSignal;

use crate::theme::Theme;

const MAX_UNDO_STROKES: usize = 64;

/// Zero-based `(row, col)` coordinate in a [`CellPaintGridState`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub struct CellPaintCoord {
    /// Zero-based row index.
    pub row: usize,
    /// Zero-based column index.
    pub col: usize,
}

impl CellPaintCoord {
    /// Creates a coordinate at `(row, col)`.
    #[inline]
    pub const fn new(row: usize, col: usize) -> Self {
        Self { row, col }
    }
}

/// Rectangular selection bounded by an `anchor` cell and active `focus` cell.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct CellPaintRange {
    /// Selection origin cell.
    pub anchor: CellPaintCoord,
    /// Active cursor cell.
    pub focus: CellPaintCoord,
}

impl CellPaintRange {
    /// Single-cell selection at `coord`.
    #[inline]
    pub const fn single(coord: CellPaintCoord) -> Self {
        Self {
            anchor: coord,
            focus: coord,
        }
    }

    /// Returns `(top_left, bottom_right)` inclusive bounds.
    #[inline]
    pub const fn normalized(self) -> (CellPaintCoord, CellPaintCoord) {
        let min_r = if self.anchor.row <= self.focus.row {
            self.anchor.row
        } else {
            self.focus.row
        };
        let max_r = if self.anchor.row >= self.focus.row {
            self.anchor.row
        } else {
            self.focus.row
        };
        let min_c = if self.anchor.col <= self.focus.col {
            self.anchor.col
        } else {
            self.focus.col
        };
        let max_c = if self.anchor.col >= self.focus.col {
            self.anchor.col
        } else {
            self.focus.col
        };
        (
            CellPaintCoord::new(min_r, min_c),
            CellPaintCoord::new(max_r, max_c),
        )
    }

    /// Returns `true` when `(row, col)` lies inside this inclusive rectangle.
    #[inline]
    pub const fn contains(self, row: usize, col: usize) -> bool {
        let (a, b) = self.normalized();
        row >= a.row && row <= b.row && col >= a.col && col <= b.col
    }

    /// Total selected cell count.
    #[inline]
    pub const fn cell_count(self) -> usize {
        let (a, b) = self.normalized();
        (b.row - a.row + 1) * (b.col - a.col + 1)
    }
}

/// Semantic palette tone for a [`CellBrush`] resolved strictly from [`Theme`] tokens.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub enum CellPaintTone {
    /// Unpainted / empty cell surface.
    #[default]
    Empty,
    /// Primary accent tone.
    Accent,
    /// Positive / available tone.
    Success,
    /// Caution / tentative tone.
    Warning,
    /// Blocked / unavailable tone.
    Danger,
    /// Neutral muted surface.
    Muted,
}

impl CellPaintTone {
    /// Resolves `(background, border)` strictly from `theme` (zero hardcoded colors).
    #[inline]
    pub fn colors(self, theme: &Theme) -> (ColorRgba, ColorRgba) {
        match self {
            Self::Empty => (theme.surface.base, theme.border.subtle),
            Self::Accent => (theme.status.accent.subtle, theme.status.accent.border),
            Self::Success => (theme.status.success.subtle, theme.status.success.border),
            Self::Warning => (theme.status.warning.subtle, theme.status.warning.border),
            Self::Danger => (theme.status.danger.subtle, theme.status.danger.border),
            Self::Muted => (theme.surface.sunken, theme.border.strong),
        }
    }
}

/// One categorical brush entry in [`CellPaintGridState`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CellBrush {
    /// Numeric brush value stored in each cell (`0` is conventionally empty/eraser).
    pub value: u8,
    /// Human-readable label shown in toolbar and ARIA announcements.
    pub label: String,
    /// Optional numeric keyboard shortcut (`'0'..'9'`).
    pub shortcut: Option<char>,
    /// Semantic visual tone.
    pub tone: CellPaintTone,
}

impl CellBrush {
    /// Creates a brush entry with `value`, `label`, optional numeric `shortcut`, and `tone`.
    pub fn new(
        value: u8,
        label: impl Into<String>,
        shortcut: Option<char>,
        tone: CellPaintTone,
    ) -> Self {
        Self {
            value,
            label: label.into(),
            shortcut,
            tone,
        }
    }
}

/// Pointer click behavior when clicking a cell that already holds `active_brush`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum CellPaintMode {
    /// Always paint `active_brush` onto target cells.
    #[default]
    Set,
    /// Toggle to brush `0` (clear) when clicking a cell that already has `active_brush`.
    Toggle,
}

/// Semantic outcome emitted by [`CellPaintGridState`] interactions.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum CellPaintAction {
    /// No state changed.
    None,
    /// Focus / rectangular selection moved.
    SelectionChanged(CellPaintRange),
    /// Active brush changed.
    BrushChanged(u8),
    /// One or more cells were painted (`(range, brush_value, changed_count)`).
    Painted {
        /// Affected rectangular region or single cell.
        range: CellPaintRange,
        /// Brush value applied.
        brush: u8,
        /// Number of cells whose value actually changed.
        changed: usize,
    },
    /// Previous stroke was undone or redone.
    HistoryRestored,
}

/// Headless 2D categorical brush-paint matrix state.
#[derive(Debug, Clone)]
pub struct CellPaintGridState {
    rows: usize,
    cols: usize,
    cells: Vec<u8>,
    /// Available categorical brushes.
    pub brushes: Vec<CellBrush>,
    /// Active brush value used for pointer painting and `Space`/`Enter` fill.
    pub active_brush: u8,
    /// Click behavior (`Set` vs `Toggle`).
    pub paint_mode: CellPaintMode,
    /// Active rectangular keyboard selection (also tracks focused cursor).
    pub selection: Option<CellPaintRange>,
    /// Optional row headers (length `<= rows`).
    pub row_labels: Vec<String>,
    /// Optional column headers (length `<= cols`).
    pub col_labels: Vec<String>,
    /// Most recent screen-reader announcement string.
    pub last_announcement: String,
    dragging_brush: Option<u8>,
    last_drag_coord: Option<CellPaintCoord>,
    pending_stroke: Vec<(usize, u8, u8)>,
    undo_stack: Vec<Vec<(usize, u8, u8)>>,
    redo_stack: Vec<Vec<(usize, u8, u8)>>,
}

impl CellPaintGridState {
    /// Creates an empty `rows × cols` matrix with default brushes (`0: Clear`, `1: Available`, `2: Busy`).
    pub fn new(rows: usize, cols: usize, brushes: Vec<CellBrush>) -> Self {
        let brushes = if brushes.is_empty() {
            vec![
                CellBrush::new(0, "Clear", Some('0'), CellPaintTone::Empty),
                CellBrush::new(1, "Available", Some('1'), CellPaintTone::Success),
                CellBrush::new(2, "Busy", Some('2'), CellPaintTone::Danger),
            ]
        } else {
            brushes
        };
        let active_brush = brushes
            .iter()
            .find(|b| b.value != 0)
            .map_or(brushes[0].value, |b| b.value);
        let selection =
            (rows > 0 && cols > 0).then_some(CellPaintRange::single(CellPaintCoord::new(0, 0)));
        Self {
            rows,
            cols,
            cells: vec![0u8; rows.saturating_mul(cols)],
            brushes,
            active_brush,
            paint_mode: CellPaintMode::Set,
            selection,
            row_labels: Vec::new(),
            col_labels: Vec::new(),
            last_announcement: String::new(),
            dragging_brush: None,
            last_drag_coord: None,
            pending_stroke: Vec::new(),
            undo_stack: Vec::new(),
            redo_stack: Vec::new(),
        }
    }

    /// Number of grid rows.
    #[inline]
    pub fn rows(&self) -> usize {
        self.rows
    }

    /// Number of grid columns.
    #[inline]
    pub fn cols(&self) -> usize {
        self.cols
    }

    /// Immutable slice of flat row-major cell brush values (`len == rows * cols`).
    #[inline]
    pub fn cells(&self) -> &[u8] {
        &self.cells
    }

    /// Reads the brush value at `(row, col)`, or `None` if out of bounds.
    #[inline]
    pub fn get(&self, row: usize, col: usize) -> Option<u8> {
        (row < self.rows && col < self.cols).then(|| self.cells[row * self.cols + col])
    }

    /// Resolves brush metadata for `value`.
    pub fn brush(&self, value: u8) -> Option<&CellBrush> {
        self.brushes.iter().find(|b| b.value == value)
    }

    /// Switches `active_brush` if `value` exists in `self.brushes`.
    pub fn set_active_brush(&mut self, value: u8) -> CellPaintAction {
        if let Some(b) = self.brushes.iter().find(|b| b.value == value) {
            self.active_brush = value;
            self.last_announcement = format!("Active brush: {}", b.label);
            CellPaintAction::BrushChanged(value)
        } else {
            CellPaintAction::None
        }
    }

    fn write_cell(&mut self, row: usize, col: usize, value: u8) -> bool {
        if row >= self.rows || col >= self.cols {
            return false;
        }
        let idx = row * self.cols + col;
        let prev = self.cells[idx];
        if prev == value {
            return false;
        }
        self.cells[idx] = value;
        self.pending_stroke.push((idx, prev, value));
        true
    }

    fn flush_stroke(&mut self) {
        if self.pending_stroke.is_empty() {
            return;
        }
        let stroke = std::mem::take(&mut self.pending_stroke);
        if self.undo_stack.len() >= MAX_UNDO_STROKES {
            self.undo_stack.remove(0);
        }
        self.undo_stack.push(stroke);
        self.redo_stack.clear();
    }

    /// Begins a pointer click/drag-paint stroke at `(row, col)`.
    pub fn begin_paint(&mut self, row: usize, col: usize) -> CellPaintAction {
        if row >= self.rows || col >= self.cols {
            return CellPaintAction::None;
        }
        let coord = CellPaintCoord::new(row, col);
        let cur = self.cells[row * self.cols + col];
        let stroke_brush = if self.paint_mode == CellPaintMode::Toggle && cur == self.active_brush {
            0
        } else {
            self.active_brush
        };
        self.dragging_brush = Some(stroke_brush);
        self.last_drag_coord = Some(coord);
        self.selection = Some(CellPaintRange::single(coord));
        let changed = usize::from(self.write_cell(row, col, stroke_brush));
        let label = self
            .brush(stroke_brush)
            .map_or("Brush", |b| b.label.as_str())
            .to_owned();
        self.last_announcement = format!("Row {}, Column {}, painted {label}", row + 1, col + 1);
        CellPaintAction::Painted {
            range: CellPaintRange::single(coord),
            brush: stroke_brush,
            changed,
        }
    }

    /// Continues a pointer drag-paint stroke to `(row, col)` using integer Bresenham interpolation
    /// so fast pointer sweeps never skip intermediate cells.
    pub fn drag_paint_to(&mut self, row: usize, col: usize) -> CellPaintAction {
        let Some(brush) = self.dragging_brush else {
            return CellPaintAction::None;
        };
        if row >= self.rows || col >= self.cols {
            return CellPaintAction::None;
        }
        let from = self
            .last_drag_coord
            .unwrap_or(CellPaintCoord::new(row, col));
        let to = CellPaintCoord::new(row, col);
        let mut changed = 0usize;

        // Bresenham raster walk between `from` and `to`.
        let mut r0 = from.row as isize;
        let mut c0 = from.col as isize;
        let r1 = to.row as isize;
        let c1 = to.col as isize;
        let dr = (r1 - r0).abs();
        let dc = -(c1 - c0).abs();
        let sr: isize = if r0 < r1 { 1 } else { -1 };
        let sc: isize = if c0 < c1 { 1 } else { -1 };
        let mut err = dr + dc;
        loop {
            if r0 >= 0 && c0 >= 0 && self.write_cell(r0 as usize, c0 as usize, brush) {
                changed += 1;
            }
            if r0 == r1 && c0 == c1 {
                break;
            }
            let e2 = 2 * err;
            if e2 >= dc {
                err += dc;
                r0 += sr;
            }
            if e2 <= dr {
                err += dr;
                c0 += sc;
            }
        }

        self.last_drag_coord = Some(to);
        self.selection = Some(CellPaintRange::single(to));
        CellPaintAction::Painted {
            range: CellPaintRange {
                anchor: from,
                focus: to,
            },
            brush,
            changed,
        }
    }

    /// Completes the active pointer drag-paint stroke and pushes it onto the undo stack.
    pub fn end_paint(&mut self) {
        self.dragging_brush = None;
        self.last_drag_coord = None;
        self.flush_stroke();
    }

    /// Paints every cell in `range` with `brush` as a single undoable stroke.
    pub fn paint_range(&mut self, range: CellPaintRange, brush: u8) -> CellPaintAction {
        if self.rows == 0 || self.cols == 0 {
            return CellPaintAction::None;
        }
        let (a, b) = range.normalized();
        let r_end = b.row.min(self.rows - 1);
        let c_end = b.col.min(self.cols - 1);
        let mut changed = 0usize;
        for r in a.row..=r_end {
            for c in a.col..=c_end {
                if self.write_cell(r, c, brush) {
                    changed += 1;
                }
            }
        }
        self.flush_stroke();
        let label = self
            .brush(brush)
            .map_or("Brush", |x| x.label.as_str())
            .to_owned();
        self.last_announcement = format!("Painted {} cells with {label}", range.cell_count());
        CellPaintAction::Painted {
            range,
            brush,
            changed,
        }
    }

    /// Undoes the most recent paint stroke.
    pub fn undo(&mut self) -> CellPaintAction {
        self.flush_stroke();
        let Some(stroke) = self.undo_stack.pop() else {
            return CellPaintAction::None;
        };
        for &(idx, prev, _) in stroke.iter().rev() {
            if let Some(cell) = self.cells.get_mut(idx) {
                *cell = prev;
            }
        }
        self.redo_stack.push(stroke);
        self.last_announcement = "Undid paint stroke".to_owned();
        CellPaintAction::HistoryRestored
    }

    /// Redoes the most recently undone paint stroke.
    pub fn redo(&mut self) -> CellPaintAction {
        let Some(stroke) = self.redo_stack.pop() else {
            return CellPaintAction::None;
        };
        for &(idx, _, next) in &stroke {
            if let Some(cell) = self.cells.get_mut(idx) {
                *cell = next;
            }
        }
        self.undo_stack.push(stroke);
        self.last_announcement = "Redid paint stroke".to_owned();
        CellPaintAction::HistoryRestored
    }

    /// Keyboard handler supporting Arrow navigation (RTL-aware), `Shift+Arrow` rectangular
    /// selection, `Home`/`End`, `Ctrl/Cmd+A` select all, `Space`/`Enter` paint selection,
    /// numeric brush shortcuts (`'0'..='9'`), and `Ctrl/Cmd+Z` undo/redo.
    pub fn handle_key(
        &mut self,
        key: &str,
        shift: bool,
        ctrl_or_meta: bool,
        is_rtl: bool,
    ) -> CellPaintAction {
        if self.rows == 0 || self.cols == 0 {
            return CellPaintAction::None;
        }
        if ctrl_or_meta {
            match key {
                "a" | "A" => {
                    let range = CellPaintRange {
                        anchor: CellPaintCoord::new(0, 0),
                        focus: CellPaintCoord::new(self.rows - 1, self.cols - 1),
                    };
                    self.selection = Some(range);
                    self.last_announcement = format!("Selected all {} cells", range.cell_count());
                    return CellPaintAction::SelectionChanged(range);
                }
                "z" | "Z" => {
                    return if shift { self.redo() } else { self.undo() };
                }
                _ => {}
            }
        }

        // Single-char numeric brush shortcuts (`'0'..='9'`): switch brush and paint active selection.
        if !ctrl_or_meta && key.len() == 1 {
            let ch = key.chars().next().unwrap_or('\0');
            if let Some(b_val) = self
                .brushes
                .iter()
                .find(|b| b.shortcut == Some(ch))
                .map(|b| b.value)
            {
                self.active_brush = b_val;
                if let Some(range) = self.selection {
                    return self.paint_range(range, b_val);
                }
                return self.set_active_brush(b_val);
            }
        }

        let cur = self
            .selection
            .unwrap_or_else(|| CellPaintRange::single(CellPaintCoord::new(0, 0)));

        let next_focus = match key {
            "ArrowUp" => Some(CellPaintCoord::new(
                cur.focus.row.saturating_sub(1),
                cur.focus.col,
            )),
            "ArrowDown" => Some(CellPaintCoord::new(
                (cur.focus.row + 1).min(self.rows - 1),
                cur.focus.col,
            )),
            "ArrowLeft" => {
                let col = if is_rtl {
                    (cur.focus.col + 1).min(self.cols - 1)
                } else {
                    cur.focus.col.saturating_sub(1)
                };
                Some(CellPaintCoord::new(cur.focus.row, col))
            }
            "ArrowRight" => {
                let col = if is_rtl {
                    cur.focus.col.saturating_sub(1)
                } else {
                    (cur.focus.col + 1).min(self.cols - 1)
                };
                Some(CellPaintCoord::new(cur.focus.row, col))
            }
            "Home" => Some(CellPaintCoord::new(
                if ctrl_or_meta { 0 } else { cur.focus.row },
                0,
            )),
            "End" => Some(CellPaintCoord::new(
                if ctrl_or_meta {
                    self.rows - 1
                } else {
                    cur.focus.row
                },
                self.cols - 1,
            )),
            " " | "Enter" => return self.paint_range(cur, self.active_brush),
            "Backspace" | "Delete" => return self.paint_range(cur, 0),
            _ => None,
        };

        if let Some(focus) = next_focus {
            let range = if shift {
                CellPaintRange {
                    anchor: cur.anchor,
                    focus,
                }
            } else {
                CellPaintRange::single(focus)
            };
            self.selection = Some(range);
            self.last_announcement = format!(
                "Row {}, Column {}, {} selected",
                focus.row + 1,
                focus.col + 1,
                range.cell_count()
            );
            CellPaintAction::SelectionChanged(range)
        } else {
            CellPaintAction::None
        }
    }
}

/// Reactive handle returned by [`use_cell_paint_grid`].
#[derive(Clone, Copy)]
pub struct CellPaintGridHandle {
    state: LocalSignal<CellPaintGridState>,
}

impl CellPaintGridHandle {
    /// Reads a projection of the grid state reactively.
    pub fn with_state<R>(&self, f: impl FnOnce(&CellPaintGridState) -> R) -> R {
        self.state.with(f)
    }

    /// Mutates the grid state in place and returns its result.
    pub fn update<R>(&self, f: impl FnOnce(&mut CellPaintGridState) -> R) -> R {
        self.state.with_mut(f)
    }

    /// Returns a copy of the flat row-major cell array.
    pub fn cells(&self) -> Vec<u8> {
        self.state.with(|s| s.cells.clone())
    }

    /// Returns the active brush value.
    pub fn active_brush(&self) -> u8 {
        self.state.with(|s| s.active_brush)
    }

    /// Sets the active brush value.
    pub fn set_active_brush(&self, value: u8) -> CellPaintAction {
        self.update(|s| s.set_active_brush(value))
    }

    /// Handles a keyboard event with RTL awareness.
    pub fn handle_key(
        &self,
        key: &str,
        shift: bool,
        ctrl_or_meta: bool,
        is_rtl: bool,
    ) -> CellPaintAction {
        self.update(|s| s.handle_key(key, shift, ctrl_or_meta, is_rtl))
    }
}

/// Creates a reactive [`CellPaintGridHandle`].
pub fn use_cell_paint_grid(
    rows: usize,
    cols: usize,
    brushes: Vec<CellBrush>,
) -> CellPaintGridHandle {
    CellPaintGridHandle {
        state: LocalSignal::new(CellPaintGridState::new(rows, cols, brushes)),
    }
}
