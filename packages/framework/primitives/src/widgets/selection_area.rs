//! Cross-platform, cross-paragraph [`SelectionArea`] primitive and [`SelectionController`]
//! state machine (`selection_area::{SelectionArea, SelectionController, SelectionPoint,
//! SelectionRange, SelectableParagraph, use_selection_controller}`).
//!
//! Enables drag/keyboard selection across multiple `Text` paragraphs, word-boundary double-click,
//! paragraph triple-click, `Cmd/Ctrl+A` select-all, `Escape` clear, and `Cmd/Ctrl+C` copy across
//! Web, Skia, Apple, Android/Compose, GTK4, Qt 6, Windows, Flutter, and Headless.

use std::cell::RefCell;
use std::rc::Rc;

use nativeview_abi::InteractionEvent;
use nativeview_reactive::{provide_context, try_use_context, untrack, Callback, LocalSignal};
use nativeview_style::{StyleSpec, TypedStyle};
use nativeview_tables::tables::{Interaction, UserSelect};
use nativeview_view::{
    component, table_effect, AnyModifier, AnyView, ModifierList, Node, OptProp, OptTextProp, Prop,
    View,
};

/// One registered selectable text paragraph inside a [`SelectionArea`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SelectableParagraph {
    /// Stable identifier for this paragraph (e.g. node id or logical key).
    pub id: String,
    /// UTF-8 paragraph text content.
    pub text: String,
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

/// Pure-Rust cross-paragraph text selection controller supporting drag selection, word/paragraph
/// double/triple click, select-all, clear, and UTF-8 extraction.
#[derive(Debug, Clone, Default)]
pub struct SelectionController {
    paragraphs: Vec<SelectableParagraph>,
    anchor: Option<SelectionPoint>,
    focus: Option<SelectionPoint>,
    dragging: bool,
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

    /// Appends or updates a paragraph by `id`.
    pub fn register_paragraph(&mut self, id: impl Into<String>, text: impl Into<String>) {
        let id = id.into();
        let text = text.into();
        if let Some(existing) = self.paragraphs.iter_mut().find(|p| p.id == id) {
            existing.text = text;
        } else {
            self.paragraphs.push(SelectableParagraph { id, text });
        }
        self.clamp_endpoints();
    }

    /// Returns the registered paragraphs.
    #[inline]
    pub fn paragraphs(&self) -> &[SelectableParagraph] {
        &self.paragraphs
    }

    /// Begins a pointer drag selection at `point`.
    pub fn begin_drag(&mut self, point: SelectionPoint) {
        let clamped = self.clamp_point(point);
        self.anchor = Some(clamped);
        self.focus = Some(clamped);
        self.dragging = true;
    }

    /// Extends an active drag selection to `point`.
    pub fn update_drag(&mut self, point: SelectionPoint) {
        if !self.dragging {
            return;
        }
        self.focus = Some(self.clamp_point(point));
    }

    /// Finishes the active drag gesture.
    #[inline]
    pub fn end_drag(&mut self) {
        self.dragging = false;
    }

    /// Selects the word surrounding `point` (double-click behavior).
    pub fn select_word_at(&mut self, point: SelectionPoint) {
        let Some(p) = self.paragraphs.get(point.paragraph) else {
            return;
        };
        let off = snap_char_boundary(&p.text, point.byte_offset);
        let (start, end) = word_bounds_at(&p.text, off);
        self.anchor = Some(SelectionPoint::new(point.paragraph, start));
        self.focus = Some(SelectionPoint::new(point.paragraph, end));
        self.dragging = false;
    }

    /// Selects the entire paragraph at `paragraph_index` (triple-click behavior).
    pub fn select_paragraph(&mut self, paragraph_index: usize) {
        let Some(p) = self.paragraphs.get(paragraph_index) else {
            return;
        };
        self.anchor = Some(SelectionPoint::new(paragraph_index, 0));
        self.focus = Some(SelectionPoint::new(paragraph_index, p.text.len()));
        self.dragging = false;
    }

    /// Selects all text across every registered paragraph (`Cmd/Ctrl+A`).
    pub fn select_all(&mut self) {
        let Some(last) = self.paragraphs.last() else {
            self.clear();
            return;
        };
        let last_idx = self.paragraphs.len() - 1;
        self.anchor = Some(SelectionPoint::new(0, 0));
        self.focus = Some(SelectionPoint::new(last_idx, last.text.len()));
        self.dragging = false;
    }

    /// Clears the current selection (`Escape`).
    #[inline]
    pub fn clear(&mut self) {
        self.anchor = None;
        self.focus = None;
        self.dragging = false;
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

    /// Extracts the selected UTF-8 text across one or more paragraphs, joining paragraphs with
    /// `\n`. Returns an empty string when no non-collapsed selection exists.
    pub fn selected_text(&self) -> String {
        let Some(range) = self.range() else {
            return String::new();
        };
        if range.start.paragraph == range.end.paragraph {
            let Some(p) = self.paragraphs.get(range.start.paragraph) else {
                return String::new();
            };
            let s = snap_char_boundary(&p.text, range.start.byte_offset);
            let e = snap_char_boundary(&p.text, range.end.byte_offset);
            return p.text.get(s..e).unwrap_or_default().to_owned();
        }

        let mut out = String::new();
        for idx in range.start.paragraph..=range.end.paragraph {
            let Some(p) = self.paragraphs.get(idx) else {
                break;
            };
            if idx > range.start.paragraph {
                out.push('\n');
            }
            if idx == range.start.paragraph {
                let s = snap_char_boundary(&p.text, range.start.byte_offset);
                out.push_str(p.text.get(s..).unwrap_or_default());
            } else if idx == range.end.paragraph {
                let e = snap_char_boundary(&p.text, range.end.byte_offset);
                out.push_str(p.text.get(..e).unwrap_or_default());
            } else {
                out.push_str(&p.text);
            }
        }
        out
    }

    fn clamp_point(&self, mut pt: SelectionPoint) -> SelectionPoint {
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

fn snap_char_boundary(s: &str, mut byte_offset: usize) -> usize {
    byte_offset = byte_offset.min(s.len());
    while byte_offset > 0 && !s.is_char_boundary(byte_offset) {
        byte_offset -= 1;
    }
    byte_offset
}

fn is_word_char(c: char) -> bool {
    c.is_alphanumeric() || c == '_'
}

fn word_bounds_at(s: &str, byte_offset: usize) -> (usize, usize) {
    if s.is_empty() {
        return (0, 0);
    }
    let idx = if byte_offset >= s.len() {
        s.char_indices().next_back().map_or(0, |(i, _)| i)
    } else {
        snap_char_boundary(s, byte_offset)
    };
    let target_is_word = s[idx..].chars().next().is_some_and(is_word_char);

    let mut start = idx;
    for (i, ch) in s[..idx].char_indices().rev() {
        if is_word_char(ch) == target_is_word {
            start = i;
        } else {
            break;
        }
    }
    let mut end = idx;
    for (i, ch) in s[idx..].char_indices() {
        if is_word_char(ch) == target_is_word {
            end = idx + i + ch.len_utf8();
        } else {
            break;
        }
    }
    (start, end)
}

/// Shared reactive handle to the enclosing [`SelectionArea`]'s [`SelectionController`].
#[derive(Clone)]
pub struct SelectionHandle {
    inner: Rc<RefCell<SelectionController>>,
    revision: LocalSignal<u32>,
}

impl SelectionHandle {
    /// Creates a new [`SelectionHandle`].
    pub fn new() -> Self {
        Self {
            inner: Rc::new(RefCell::new(SelectionController::new())),
            revision: LocalSignal::new(0),
        }
    }

    /// Reads the controller while subscribing to selection changes.
    pub fn with<R>(&self, f: impl FnOnce(&SelectionController) -> R) -> R {
        let _ = self.revision.get();
        f(&self.inner.borrow())
    }

    /// Mutates the controller and notifies reactive subscribers.
    pub fn with_mut<R>(&self, f: impl FnOnce(&mut SelectionController) -> R) -> R {
        let res = f(&mut self.inner.borrow_mut());
        let next = untrack(|| self.revision.get()).wrapping_add(1);
        self.revision.set(next);
        res
    }

    /// Extracts the currently selected text across paragraphs.
    pub fn selected_text(&self) -> String {
        self.with(SelectionController::selected_text)
    }
}

impl Default for SelectionHandle {
    fn default() -> Self {
        Self::new()
    }
}

/// Returns the [`SelectionHandle`] of the nearest enclosing [`SelectionArea`], if mounted.
#[inline]
pub fn use_selection_controller() -> Option<SelectionHandle> {
    try_use_context::<SelectionHandle>()
}

/// Cross-paragraph selectable text container.
///
/// Sets inherited `Typography::user_select(UserSelect::Text)` (or `UserSelect::None` when
/// `disabled: true`), provides a [`SelectionHandle`] via context, and routes `Cmd/Ctrl+A`,
/// `Escape`, and `Cmd/Ctrl+C` (invoking `on_copy` with the selected text).
#[component]
pub fn SelectionArea(
    #[prop(default = false)] disabled: Prop<bool>,
    #[prop(optional, strip_option, into)] on_copy: Option<Callback<String>>,
    #[prop(default)] test_id: OptTextProp,
    #[prop(default)] class: Prop<StyleSpec>,
    #[prop(default)] nv_style: OptProp<TypedStyle>,
    #[prop(default)] with: ModifierList,
    children: AnyView,
) -> impl View {
    let handle = SelectionHandle::new();
    provide_context(handle.clone());

    let dis_copy = disabled.into_copy();
    let nv_copy = nv_style.into_copy();

    let mut mods = ModifierList::new();
    let dis_prop = Prop::Derived(Box::new(move || dis_copy.get()));
    mods.push(AnyModifier::new(table_effect(
        dis_prop,
        move |tx, node, d: &bool| {
            tx.edit::<Interaction>(node).focusable(!*d);
        },
    )));
    mods.extend_list(with);

    let key_handle = handle.clone();
    Node::new()
        .test_id(test_id)
        .data_slot("selection-area")
        .class(class)
        .style(move || {
            let mode = if dis_copy.get() {
                UserSelect::None
            } else {
                UserSelect::Text
            };
            TypedStyle::new()
                .user_select(mode)
                .merge_opt(nv_copy.get().as_ref())
        })
        .with(mods)
        .on_key(InteractionEvent::KeyDown, move |cx| {
            if untrack(|| dis_copy.get()) {
                return;
            }
            let ev = cx.event();
            let primary = ev.meta() || ev.ctrl();
            match ev.key() {
                "a" | "A" if primary => {
                    cx.stop_propagation();
                    key_handle.with_mut(SelectionController::select_all);
                }
                "c" | "C" if primary => {
                    let selected = key_handle.selected_text();
                    if !selected.is_empty()
                        && let Some(cb) = on_copy
                    {
                        cx.stop_propagation();
                        let _ = cb.try_call(selected);
                    }
                }
                "Escape" => {
                    key_handle.with_mut(SelectionController::clear);
                }
                _ => {}
            }
        })
        .child(children)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cross_paragraph_drag_word_triple_click_and_select_all() {
        let mut ctrl = SelectionController::new();
        ctrl.register_paragraph("p0", "Hello world");
        ctrl.register_paragraph("p1", "NativeView engine");
        ctrl.register_paragraph("p2", "Cross platform");

        // Forward drag across 3 paragraphs.
        ctrl.begin_drag(SelectionPoint::new(0, 6));
        ctrl.update_drag(SelectionPoint::new(2, 5));
        ctrl.end_drag();
        assert_eq!(ctrl.selected_text(), "world\nNativeView engine\nCross");

        // Backward drag normalizes start <= end.
        ctrl.begin_drag(SelectionPoint::new(1, 10));
        ctrl.update_drag(SelectionPoint::new(0, 6));
        ctrl.end_drag();
        assert_eq!(ctrl.selected_text(), "world\nNativeView");

        // Double-click word selection.
        ctrl.select_word_at(SelectionPoint::new(1, 4));
        assert_eq!(ctrl.selected_text(), "NativeView");

        // Triple-click paragraph selection.
        ctrl.select_paragraph(2);
        assert_eq!(ctrl.selected_text(), "Cross platform");

        // Select all & clear.
        ctrl.select_all();
        assert_eq!(
            ctrl.selected_text(),
            "Hello world\nNativeView engine\nCross platform"
        );
        ctrl.clear();
        assert!(ctrl.range().is_none());
        assert_eq!(ctrl.selected_text(), "");
    }
}
