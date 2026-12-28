//! Pure-Rust cross-paragraph [`SelectionController`] state machine supporting drag-to-select,
//! word/paragraph double/triple-click, touch handle dragging with crossing inversion, keyboard
//! selection extension (`Shift+Arrow`, `Shift+Home/End`), `user_select: none / all / text`
//! islands, and live `TextHighlight` publishing.

use nativeview_store::NodeId;
use nativeview_tables::tables::UserSelect;

#[cfg(feature = "overlays")]
use nativeview_layout::TextHighlightSpan;

use super::motion::{
    nth_grapheme_byte, snap_char_boundary, step_line_plain, step_offset_plain, word_bounds_at,
};

/// One registered selectable text paragraph inside a [`super::SelectionArea`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SelectableParagraph {
    /// Stable identifier for this paragraph (e.g. node id or logical key).
    pub id: String,
    /// UTF-8 paragraph text content.
    pub text: String,
    /// Optional live `NodeStore` node identifier for automatic highlight publishing and scroll.
    pub node_id: Option<NodeId>,
    /// Effective `user-select` mode for this paragraph (`None` creates a non-selectable island;
    /// `All` selects atomically; `Text`/`Auto` allow character-level selection).
    pub user_select: UserSelect,
}

impl SelectableParagraph {
    /// Creates a selectable paragraph with default [`UserSelect::Text`] behavior.
    #[inline]
    pub fn new(id: impl Into<String>, text: impl Into<String>) -> Self {
        Self {
            id: id.into(),
            text: text.into(),
            node_id: None,
            user_select: UserSelect::Text,
        }
    }

    /// Associates a live `NodeStore` [`NodeId`] with this paragraph.
    #[inline]
    pub fn with_node(mut self, node_id: NodeId) -> Self {
        self.node_id = Some(node_id);
        self
    }

    /// Sets the `user-select` policy (`None`, `All`, `Text`, or `Auto`) for this paragraph.
    #[inline]
    pub fn with_user_select(mut self, mode: UserSelect) -> Self {
        self.user_select = mode;
        self
    }

    /// Returns `true` when this paragraph can participate in user selection.
    #[inline]
    pub const fn is_selectable(&self) -> bool {
        !matches!(self.user_select, UserSelect::None)
    }
}

/// Caret or selection endpoint located at `(paragraph_index, byte_offset)`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Default)]
pub struct SelectionPoint {
    /// Zero-based index into the controller's ordered paragraph list.
    pub paragraph: usize,
    /// UTF-8 char-boundary byte offset within `paragraph`.
    pub byte_offset: usize,
}

impl SelectionPoint {
    /// Creates a new [`SelectionPoint`].
    #[inline]
    pub const fn new(paragraph: usize, byte_offset: usize) -> Self {
        Self {
            paragraph,
            byte_offset,
        }
    }
}

/// Ordered, non-empty or collapsed selection span (`start <= end`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub struct SelectionRange {
    /// Inclusive start point in document order.
    pub start: SelectionPoint,
    /// Exclusive end point in document order.
    pub end: SelectionPoint,
}

impl SelectionRange {
    /// Returns `true` when the selection is collapsed (empty).
    #[inline]
    pub const fn is_collapsed(&self) -> bool {
        self.start.paragraph == self.end.paragraph && self.start.byte_offset == self.end.byte_offset
    }
}

/// Selection expansion granularity during pointer drags.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub enum DragGranularity {
    /// Single-click drag: character/grapheme granularity.
    #[default]
    Character,
    /// Double-click drag: expands by whole word boundaries.
    Word,
    /// Triple-click drag: expands by whole paragraphs.
    Paragraph,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum ActiveDrag {
    None,
    Pointer {
        granularity: DragGranularity,
        origin_start: SelectionPoint,
        origin_end: SelectionPoint,
    },
    Handle {
        fixed: SelectionPoint,
    },
}

/// Pure-Rust cross-paragraph text selection controller supporting drag selection, word/paragraph
/// double/triple click, touch handle dragging, keyboard selection extension, `user_select`
/// islands, select-all, clear, and UTF-8 extraction.
#[derive(Debug, Clone, Default)]
pub struct SelectionController {
    pub(super) paragraphs: Vec<SelectableParagraph>,
    pub(super) anchor: Option<SelectionPoint>,
    pub(super) focus: Option<SelectionPoint>,
    drag: ActiveDrag,
    pub(super) show_touch_handles: bool,
    pub(super) auto_registered: bool,
    pub(super) walk_stack_scratch: Vec<NodeId>,
    #[cfg(feature = "overlays")]
    pub(super) last_highlighted_nodes: Vec<NodeId>,
    #[cfg(feature = "overlays")]
    pub(super) next_highlighted_scratch: Vec<NodeId>,
    #[cfg(feature = "overlays")]
    pub(super) spans_scratch: Vec<TextHighlightSpan>,
}

impl Default for ActiveDrag {
    fn default() -> Self {
        Self::None
    }
}

impl SelectionController {
    /// Creates an empty [`SelectionController`].
    #[inline]
    pub fn new() -> Self {
        Self::default()
    }

    /// Replaces the ordered paragraph list (preserving order for multi-paragraph extraction).
    pub fn set_paragraphs(&mut self, paragraphs: Vec<SelectableParagraph>) {
        self.paragraphs = paragraphs;
        self.clamp_endpoints();
    }

    /// Appends or updates a selectable paragraph by `id`.
    pub fn register_paragraph(&mut self, id: impl Into<String>, text: impl Into<String>) {
        self.register_paragraph_with_options(id, text, None, UserSelect::Text);
    }

    /// Appends or updates a paragraph by `id` with an optional live [`NodeId`] and [`UserSelect`].
    pub fn register_paragraph_with_options(
        &mut self,
        id: impl Into<String>,
        text: impl Into<String>,
        node_id: Option<NodeId>,
        user_select: UserSelect,
    ) {
        let id = id.into();
        let text = text.into();
        if let Some(existing) = self.paragraphs.iter_mut().find(|p| p.id == id) {
            existing.text = text;
            existing.node_id = node_id;
            existing.user_select = user_select;
        } else {
            self.paragraphs.push(SelectableParagraph {
                id,
                text,
                node_id,
                user_select,
            });
        }
        self.clamp_endpoints();
    }

    /// Returns the registered paragraphs.
    #[inline]
    pub fn paragraphs(&self) -> &[SelectableParagraph] {
        &self.paragraphs
    }

    /// Returns whether touch drag handles should be rendered for the active selection.
    #[inline]
    pub const fn show_touch_handles(&self) -> bool {
        self.show_touch_handles
    }

    /// Controls whether touch drag handles are shown for the active selection.
    #[inline]
    pub fn set_touch_handles(&mut self, show: bool) {
        self.show_touch_handles = show;
    }

    /// Returns `true` while a pointer or touch-handle drag is active.
    #[inline]
    pub const fn is_dragging(&self) -> bool {
        !matches!(self.drag, ActiveDrag::None)
    }

    /// Begins a character-granularity pointer drag selection at `point`.
    pub fn begin_drag(&mut self, point: SelectionPoint) {
        self.begin_drag_with_granularity(point, DragGranularity::Character);
    }

    /// Begins a pointer drag selection at `point` with `granularity` (single/double/triple click).
    pub fn begin_drag_with_granularity(
        &mut self,
        point: SelectionPoint,
        granularity: DragGranularity,
    ) {
        let Some(clamped) = self.clamp_selectable_point(point) else {
            self.clear();
            return;
        };
        let p = &self.paragraphs[clamped.paragraph];
        if p.user_select == UserSelect::All {
            let start = SelectionPoint::new(clamped.paragraph, 0);
            let end = SelectionPoint::new(clamped.paragraph, p.text.len());
            self.anchor = Some(start);
            self.focus = Some(end);
            self.drag = ActiveDrag::Pointer {
                granularity: DragGranularity::Paragraph,
                origin_start: start,
                origin_end: end,
            };
            return;
        }
        let (start, end) = match granularity {
            DragGranularity::Character => (clamped, clamped),
            DragGranularity::Word => {
                let (s, e) = word_bounds_at(&p.text, clamped.byte_offset);
                (
                    SelectionPoint::new(clamped.paragraph, s),
                    SelectionPoint::new(clamped.paragraph, e),
                )
            }
            DragGranularity::Paragraph => (
                SelectionPoint::new(clamped.paragraph, 0),
                SelectionPoint::new(clamped.paragraph, p.text.len()),
            ),
        };
        self.anchor = Some(start);
        self.focus = Some(end);
        self.drag = ActiveDrag::Pointer {
            granularity,
            origin_start: start,
            origin_end: end,
        };
    }

    /// Extends an active pointer or handle drag selection to `point`.
    pub fn update_drag(&mut self, point: SelectionPoint) {
        let Some(clamped) = self.clamp_selectable_point(point) else {
            return;
        };
        match self.drag {
            ActiveDrag::None => {}
            ActiveDrag::Handle { fixed } => {
                let p = &self.paragraphs[clamped.paragraph];
                let target = if p.user_select == UserSelect::All {
                    if clamped < fixed {
                        SelectionPoint::new(clamped.paragraph, 0)
                    } else {
                        SelectionPoint::new(clamped.paragraph, p.text.len())
                    }
                } else {
                    clamped
                };
                self.anchor = Some(fixed);
                self.focus = Some(target);
            }
            ActiveDrag::Pointer {
                granularity,
                origin_start,
                origin_end,
            } => {
                let p = &self.paragraphs[clamped.paragraph];
                let effective_gran = if p.user_select == UserSelect::All {
                    DragGranularity::Paragraph
                } else {
                    granularity
                };
                match effective_gran {
                    DragGranularity::Character => {
                        self.anchor = Some(origin_start);
                        self.focus = Some(clamped);
                    }
                    DragGranularity::Word => {
                        let (ws, we) = word_bounds_at(&p.text, clamped.byte_offset);
                        let w_start = SelectionPoint::new(clamped.paragraph, ws);
                        let w_end = SelectionPoint::new(clamped.paragraph, we);
                        if clamped < origin_start {
                            self.anchor = Some(origin_end);
                            self.focus = Some(w_start);
                        } else {
                            self.anchor = Some(origin_start);
                            self.focus = Some(w_end);
                        }
                    }
                    DragGranularity::Paragraph => {
                        let p_start = SelectionPoint::new(clamped.paragraph, 0);
                        let p_end = SelectionPoint::new(clamped.paragraph, p.text.len());
                        if clamped < origin_start {
                            self.anchor = Some(origin_end);
                            self.focus = Some(p_start);
                        } else {
                            self.anchor = Some(origin_start);
                            self.focus = Some(p_end);
                        }
                    }
                }
            }
        }
    }

    /// Begins dragging the start (`start_handle = true`) or end (`start_handle = false`) touch
    /// handle, keeping the opposite endpoint anchored (crossing past it swaps endpoints cleanly).
    pub fn begin_handle_drag(&mut self, start_handle: bool) -> bool {
        let Some(range) = self.range() else {
            return false;
        };
        let (fixed, moving) = if start_handle {
            (range.end, range.start)
        } else {
            (range.start, range.end)
        };
        self.anchor = Some(fixed);
        self.focus = Some(moving);
        self.drag = ActiveDrag::Handle { fixed };
        self.show_touch_handles = true;
        true
    }

    /// Finishes the active drag gesture.
    #[inline]
    pub fn end_drag(&mut self) {
        self.drag = ActiveDrag::None;
    }

    /// Selects the word surrounding `point` (double-click behavior), honoring `user_select`.
    pub fn select_word_at(&mut self, point: SelectionPoint) {
        self.begin_drag_with_granularity(point, DragGranularity::Word);
        self.end_drag();
    }

    /// Selects the entire paragraph at `paragraph_index` (triple-click behavior), honoring
    /// `user_select: none`.
    pub fn select_paragraph(&mut self, paragraph_index: usize) {
        let Some(p) = self.paragraphs.get(paragraph_index) else {
            return;
        };
        if !p.is_selectable() {
            return;
        }
        self.anchor = Some(SelectionPoint::new(paragraph_index, 0));
        self.focus = Some(SelectionPoint::new(paragraph_index, p.text.len()));
        self.drag = ActiveDrag::None;
    }

    /// Selects all text across every selectable paragraph (`Cmd/Ctrl+A`), skipping
    /// `user_select: none` islands.
    pub fn select_all(&mut self) {
        let Some(first_idx) = self
            .paragraphs
            .iter()
            .position(SelectableParagraph::is_selectable)
        else {
            self.clear();
            return;
        };
        let Some(last_idx) = self
            .paragraphs
            .iter()
            .rposition(SelectableParagraph::is_selectable)
        else {
            self.clear();
            return;
        };
        let last_len = self.paragraphs[last_idx].text.len();
        self.anchor = Some(SelectionPoint::new(first_idx, 0));
        self.focus = Some(SelectionPoint::new(last_idx, last_len));
        self.drag = ActiveDrag::None;
    }

    /// Clears the current selection (`Escape`).
    #[inline]
    pub fn clear(&mut self) {
        self.anchor = None;
        self.focus = None;
        self.drag = ActiveDrag::None;
    }

    /// Extends the active selection via keyboard navigation (`Shift+ArrowLeft/Right/Up/Down`,
    /// `Shift+Home/End`, optional word/line modifiers), crossing selectable paragraph boundaries
    /// and skipping `user_select: none` islands. Returns `true` when handled.
    pub fn extend_by_key(
        &mut self,
        key: &str,
        shift: bool,
        word_mod: bool,
        line_mod: bool,
    ) -> bool {
        if !shift {
            return false;
        }
        let first_sel = self
            .paragraphs
            .iter()
            .position(SelectableParagraph::is_selectable);
        let Some(fallback_para) = first_sel else {
            return false;
        };
        let focus = self
            .focus
            .unwrap_or_else(|| SelectionPoint::new(fallback_para, 0));
        let anchor = self.anchor.unwrap_or(focus);
        let Some(p) = self.paragraphs.get(focus.paragraph) else {
            return false;
        };
        let next = match key {
            "ArrowLeft" => {
                if focus.byte_offset == 0 {
                    self.prev_selectable_paragraph(focus.paragraph)
                        .map(|pi| SelectionPoint::new(pi, self.paragraphs[pi].text.len()))
                } else {
                    let off = step_offset_plain(&p.text, focus.byte_offset, -1, word_mod, line_mod);
                    Some(SelectionPoint::new(focus.paragraph, off))
                }
            }
            "ArrowRight" => {
                if focus.byte_offset >= p.text.len() {
                    self.next_selectable_paragraph(focus.paragraph)
                        .map(|pi| SelectionPoint::new(pi, 0))
                } else {
                    let off = step_offset_plain(&p.text, focus.byte_offset, 1, word_mod, line_mod);
                    Some(SelectionPoint::new(focus.paragraph, off))
                }
            }
            "ArrowUp" => {
                if let Some(prev_line_off) = step_line_plain(&p.text, focus.byte_offset, -1) {
                    Some(SelectionPoint::new(focus.paragraph, prev_line_off))
                } else if let Some(pi) = self.prev_selectable_paragraph(focus.paragraph) {
                    let prev_text = &self.paragraphs[pi].text;
                    let col = p.text[..snap_char_boundary(&p.text, focus.byte_offset)]
                        .chars()
                        .count();
                    let last_line_start = prev_text.rfind('\n').map_or(0, |i| i + 1);
                    let off =
                        last_line_start + nth_grapheme_byte(&prev_text[last_line_start..], col);
                    Some(SelectionPoint::new(pi, off))
                } else {
                    Some(SelectionPoint::new(focus.paragraph, 0))
                }
            }
            "ArrowDown" => {
                if let Some(next_line_off) = step_line_plain(&p.text, focus.byte_offset, 1) {
                    Some(SelectionPoint::new(focus.paragraph, next_line_off))
                } else if let Some(pi) = self.next_selectable_paragraph(focus.paragraph) {
                    let next_text = &self.paragraphs[pi].text;
                    let line_start = p.text[..snap_char_boundary(&p.text, focus.byte_offset)]
                        .rfind('\n')
                        .map_or(0, |i| i + 1);
                    let col = p.text[line_start..snap_char_boundary(&p.text, focus.byte_offset)]
                        .chars()
                        .count();
                    let first_end = next_text.find('\n').unwrap_or(next_text.len());
                    let off = nth_grapheme_byte(&next_text[..first_end], col);
                    Some(SelectionPoint::new(pi, off))
                } else {
                    Some(SelectionPoint::new(focus.paragraph, p.text.len()))
                }
            }
            "Home" => {
                if line_mod {
                    Some(SelectionPoint::new(fallback_para, 0))
                } else {
                    let off = step_offset_plain(&p.text, focus.byte_offset, -1, false, true);
                    Some(SelectionPoint::new(focus.paragraph, off))
                }
            }
            "End" => {
                if line_mod {
                    let last = self
                        .paragraphs
                        .iter()
                        .rposition(SelectableParagraph::is_selectable)
                        .unwrap_or(focus.paragraph);
                    Some(SelectionPoint::new(last, self.paragraphs[last].text.len()))
                } else {
                    let off = step_offset_plain(&p.text, focus.byte_offset, 1, false, true);
                    Some(SelectionPoint::new(focus.paragraph, off))
                }
            }
            _ => return false,
        };
        if let Some(target) = next {
            self.anchor = Some(anchor);
            self.focus = Some(self.clamp_point(target));
            return true;
        }
        false
    }

    /// Returns the normalized `(start <= end)` [`SelectionRange`], or `None` if nothing is
    /// selected or the selection is collapsed.
    #[inline]
    pub fn range(&self) -> Option<SelectionRange> {
        let (a, f) = (self.anchor?, self.focus?);
        let (start, end) = if a <= f { (a, f) } else { (f, a) };
        let range = SelectionRange { start, end };
        (!range.is_collapsed()).then_some(range)
    }

    /// Returns the selected UTF-8 byte range `(start..end)` within `paragraph_index`, honoring
    /// `user_select: none` islands (`None` when unselected or non-selectable).
    pub fn paragraph_byte_range(&self, paragraph_index: usize) -> Option<(usize, usize)> {
        let range = self.range()?;
        let p = self.paragraphs.get(paragraph_index)?;
        if !p.is_selectable()
            || paragraph_index < range.start.paragraph
            || paragraph_index > range.end.paragraph
        {
            return None;
        }
        let s = if paragraph_index == range.start.paragraph {
            snap_char_boundary(&p.text, range.start.byte_offset)
        } else {
            0
        };
        let e = if paragraph_index == range.end.paragraph {
            snap_char_boundary(&p.text, range.end.byte_offset)
        } else {
            p.text.len()
        };
        (s < e).then_some((s, e))
    }

    /// Extracts the selected UTF-8 text across one or more selectable paragraphs, joining
    /// paragraphs with `\n` and omitting any `user_select: none` islands.
    pub fn selected_text(&self) -> String {
        let Some(range) = self.range() else {
            return String::new();
        };
        let mut out = String::new();
        let mut wrote_any = false;
        for idx in range.start.paragraph..=range.end.paragraph {
            let Some(p) = self.paragraphs.get(idx) else {
                break;
            };
            if !p.is_selectable() {
                continue;
            }
            let slice = if range.start.paragraph == range.end.paragraph {
                let s = snap_char_boundary(&p.text, range.start.byte_offset);
                let e = snap_char_boundary(&p.text, range.end.byte_offset);
                p.text.get(s..e).unwrap_or_default()
            } else if idx == range.start.paragraph {
                let s = snap_char_boundary(&p.text, range.start.byte_offset);
                p.text.get(s..).unwrap_or_default()
            } else if idx == range.end.paragraph {
                let e = snap_char_boundary(&p.text, range.end.byte_offset);
                p.text.get(..e).unwrap_or_default()
            } else {
                p.text.as_str()
            };
            if wrote_any {
                out.push('\n');
            }
            out.push_str(slice);
            wrote_any = true;
        }
        out
    }

    fn prev_selectable_paragraph(&self, from: usize) -> Option<usize> {
        (0..from).rev().find(|&i| {
            self.paragraphs
                .get(i)
                .is_some_and(SelectableParagraph::is_selectable)
        })
    }

    fn next_selectable_paragraph(&self, from: usize) -> Option<usize> {
        (from + 1..self.paragraphs.len()).find(|&i| {
            self.paragraphs
                .get(i)
                .is_some_and(SelectableParagraph::is_selectable)
        })
    }

    fn clamp_selectable_point(&self, pt: SelectionPoint) -> Option<SelectionPoint> {
        if self.paragraphs.is_empty() {
            return None;
        }
        let clamped = self.clamp_point(pt);
        self.paragraphs[clamped.paragraph]
            .is_selectable()
            .then_some(clamped)
    }

    pub(super) fn clamp_point(&self, mut pt: SelectionPoint) -> SelectionPoint {
        if self.paragraphs.is_empty() {
            return SelectionPoint::new(0, 0);
        }
        pt.paragraph = pt.paragraph.min(self.paragraphs.len() - 1);
        let text = &self.paragraphs[pt.paragraph].text;
        pt.byte_offset = snap_char_boundary(text, pt.byte_offset);
        pt
    }

    fn clamp_endpoints(&mut self) {
        if self.paragraphs.is_empty() {
            self.clear();
            return;
        }
        if let Some(a) = self.anchor {
            self.anchor = Some(self.clamp_point(a));
        }
        if let Some(f) = self.focus {
            self.focus = Some(self.clamp_point(f));
        }
    }
}
