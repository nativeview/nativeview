//! Composable canvas find-in-page primitive (`FindInPageController`) with case-insensitive and
//! case-sensitive search, `N / M` match navigation, active vs passive highlight lookup,
//! scroll-active-match-into-view, `Escape` dismiss, and zero steady-state allocations on scroll.

use nativeview_abi::Xxh64Hasher;
use nativeview_store::NodeId;

#[cfg(feature = "overlays")]
use nativeview_engine::LayoutRect;
#[cfg(feature = "overlays")]
use nativeview_layout::{LaidOutScene, StoreLayoutEngine};
#[cfg(feature = "overlays")]
use nativeview_store::NodeStore;

use super::controller::{SelectableParagraph, SelectionController, SelectionPoint};

/// One UTF-8 match span inside a [`SelectableParagraph`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct FindMatch {
    /// Zero-based index into the paragraph list.
    pub paragraph: usize,
    /// Inclusive UTF-8 start byte offset within `paragraphs[paragraph].text`.
    pub start_byte: usize,
    /// Exclusive UTF-8 end byte offset within `paragraphs[paragraph].text`.
    pub end_byte: usize,
}

/// Target descriptor returned when scrolling the active find-in-page match into view.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct FindScrollTarget {
    /// Paragraph index containing the active match.
    pub paragraph: usize,
    /// Live `NodeStore` node identifier of that paragraph, if bound.
    pub node_id: Option<NodeId>,
    /// Inclusive UTF-8 start byte offset of the match.
    pub start_byte: usize,
    /// Exclusive UTF-8 end byte offset of the match.
    pub end_byte: usize,
}

/// Stateful, allocation-reusing canvas find-in-page controller across [`SelectableParagraph`]s.
///
/// Steady-state scroll and per-paragraph highlight queries (`matches_for_paragraph`,
/// `active_match`, `current_match_display`) perform zero heap allocations.
#[derive(Debug, Clone, Default)]
pub struct FindInPageController {
    open: bool,
    query: String,
    case_sensitive: bool,
    whole_word: bool,
    include_non_selectable: bool,
    matches: Vec<FindMatch>,
    active_index: Option<usize>,
    doc_digest: u64,
    query_lower_scratch: String,
    para_lower_scratch: String,
    para_byte_map: Vec<(usize, usize)>,
}

impl FindInPageController {
    /// Creates a closed, case-insensitive [`FindInPageController`] searching all visible text.
    pub fn new() -> Self {
        Self {
            include_non_selectable: true,
            ..Self::default()
        }
    }

    /// Opens the find-in-page session.
    #[inline]
    pub fn open(&mut self) {
        self.open = true;
    }

    /// Closes/dismisses the find-in-page session (`Escape`), hiding match highlights.
    #[inline]
    pub fn dismiss(&mut self) {
        self.open = false;
    }

    /// Alias for [`Self::dismiss`].
    #[inline]
    pub fn close(&mut self) {
        self.dismiss();
    }

    /// Returns `true` when the find-in-page bar/session is open.
    #[inline]
    pub const fn is_open(&self) -> bool {
        self.open
    }

    /// Returns the current search query string.
    #[inline]
    pub fn query(&self) -> &str {
        &self.query
    }

    /// Returns whether search is case-sensitive.
    #[inline]
    pub const fn case_sensitive(&self) -> bool {
        self.case_sensitive
    }

    /// Returns whether whole-word matching is enabled.
    #[inline]
    pub const fn whole_word(&self) -> bool {
        self.whole_word
    }

    /// Configures whether `user_select: none` paragraphs are included in find-in-page results
    /// (defaults to `true`, matching browser Cmd/Ctrl+F).
    #[inline]
    pub fn set_include_non_selectable(
        &mut self,
        include: bool,
        paragraphs: &[SelectableParagraph],
    ) {
        if self.include_non_selectable != include {
            self.include_non_selectable = include;
            self.refresh(paragraphs);
        }
    }

    /// Updates the query string in-place (reusing buffer capacity) and recomputes matches whenever
    /// either the query or the paragraph content digest changed.
    pub fn set_query(&mut self, query: &str, paragraphs: &[SelectableParagraph]) {
        let digest = paragraphs_digest(paragraphs);
        if self.query.as_str() == query && self.doc_digest == digest {
            return;
        }
        self.query.clear();
        self.query.push_str(query);
        self.refresh(paragraphs);
    }

    /// Toggles case sensitivity and recomputes matches.
    pub fn set_case_sensitive(&mut self, case_sensitive: bool, paragraphs: &[SelectableParagraph]) {
        if self.case_sensitive == case_sensitive {
            return;
        }
        self.case_sensitive = case_sensitive;
        self.refresh(paragraphs);
    }

    /// Toggles whole-word matching and recomputes matches.
    pub fn set_whole_word(&mut self, whole_word: bool, paragraphs: &[SelectableParagraph]) {
        if self.whole_word == whole_word {
            return;
        }
        self.whole_word = whole_word;
        self.refresh(paragraphs);
    }

    /// Recomputes all match spans across `paragraphs` in-place while preserving the active match
    /// position where possible.
    pub fn refresh(&mut self, paragraphs: &[SelectableParagraph]) {
        self.doc_digest = paragraphs_digest(paragraphs);
        let prev_active = self.active_match();
        self.matches.clear();
        if self.query.is_empty() {
            self.active_index = None;
            return;
        }
        if !self.case_sensitive {
            self.query_lower_scratch.clear();
            for ch in self.query.chars() {
                for lc in ch.to_lowercase() {
                    self.query_lower_scratch.push(lc);
                }
            }
            if self.query_lower_scratch.is_empty() {
                self.active_index = None;
                return;
            }
        }
        for (p_idx, para) in paragraphs.iter().enumerate() {
            if !self.include_non_selectable && !para.is_selectable() {
                continue;
            }
            if para.text.is_empty() {
                continue;
            }
            if self.case_sensitive {
                self.scan_exact(p_idx, &para.text);
            } else {
                self.scan_case_insensitive(p_idx, &para.text);
            }
        }
        if self.matches.is_empty() {
            self.active_index = None;
        } else if let Some(prev) = prev_active
            && let Some(pos) = self.matches.iter().position(|&m| m == prev)
        {
            self.active_index = Some(pos);
        } else {
            self.active_index = Some(0);
        }
    }

    /// Returns all sorted [`FindMatch`]es across the document (0 allocations).
    #[inline]
    pub fn matches(&self) -> &[FindMatch] {
        &self.matches
    }

    /// Returns total match count `M`.
    #[inline]
    pub fn match_count(&self) -> usize {
        self.matches.len()
    }

    /// Returns the zero-based active match index (`0..M`), or `None` when no matches exist.
    #[inline]
    pub const fn active_index(&self) -> Option<usize> {
        self.active_index
    }

    /// Returns the active [`FindMatch`], if any.
    #[inline]
    pub fn active_match(&self) -> Option<FindMatch> {
        self.active_index.and_then(|i| self.matches.get(i).copied())
    }

    /// Returns human-readable 1-based `(N, M)` match counter (e.g. `Some((1, 5))` for `"1 / 5"`),
    /// or `None` when there are zero matches.
    #[inline]
    pub fn current_match_display(&self) -> Option<(usize, usize)> {
        let idx = self.active_index?;
        let total = self.matches.len();
        (total > 0 && idx < total).then_some((idx + 1, total))
    }

    /// Advances to the next match (wrapping from `M` back to `1`) and returns it.
    pub fn next_match(&mut self) -> Option<FindMatch> {
        let len = self.matches.len();
        if len == 0 {
            self.active_index = None;
            return None;
        }
        let next = match self.active_index {
            Some(i) => (i + 1) % len,
            None => 0,
        };
        self.active_index = Some(next);
        self.matches.get(next).copied()
    }

    /// Moves to the previous match (wrapping from `1` back to `M`) and returns it.
    pub fn prev_match(&mut self) -> Option<FindMatch> {
        let len = self.matches.len();
        if len == 0 {
            self.active_index = None;
            return None;
        }
        let prev = match self.active_index {
            Some(0) | None => len - 1,
            Some(i) => i - 1,
        };
        self.active_index = Some(prev);
        self.matches.get(prev).copied()
    }

    /// Returns a borrowed slice of all matches belonging to `paragraph` in O(log M) time with
    /// **zero heap allocations** (safe to call on every visible paragraph during scroll).
    #[inline]
    pub fn matches_for_paragraph(&self, paragraph: usize) -> &[FindMatch] {
        let start = self.matches.partition_point(|m| m.paragraph < paragraph);
        if start >= self.matches.len() || self.matches[start].paragraph != paragraph {
            return &[];
        }
        let end = start + self.matches[start..].partition_point(|m| m.paragraph == paragraph);
        &self.matches[start..end]
    }

    /// Returns the scroll target descriptor for the active match, if any.
    #[inline]
    pub fn active_match_scroll_target(
        &self,
        paragraphs: &[SelectableParagraph],
    ) -> Option<FindScrollTarget> {
        let m = self.active_match()?;
        let node_id = paragraphs.get(m.paragraph).and_then(|p| p.node_id);
        Some(FindScrollTarget {
            paragraph: m.paragraph,
            node_id,
            start_byte: m.start_byte,
            end_byte: m.end_byte,
        })
    }

    /// Selects the active match inside `selection` so `Cmd/Ctrl+C` copies it immediately.
    pub fn select_active_match(&self, selection: &mut SelectionController) -> bool {
        let Some(m) = self.active_match() else {
            return false;
        };
        selection.begin_drag(SelectionPoint::new(m.paragraph, m.start_byte));
        selection.update_drag(SelectionPoint::new(m.paragraph, m.end_byte));
        selection.end_drag();
        selection.range().is_some()
    }

    /// Scrolls the nearest enclosing scroll container(s) in `scene` so the active match rectangle
    /// (`match_rect_local` relative to the paragraph box, or the whole paragraph box when `None`)
    /// is brought into view. Returns `true` if any scroll container offset changed.
    #[cfg(feature = "overlays")]
    pub fn scroll_active_match_into_view<L: StoreLayoutEngine>(
        &self,
        store: &NodeStore,
        scene: &mut LaidOutScene<L>,
        paragraphs: &[SelectableParagraph],
        match_rect_local: Option<LayoutRect>,
        scrolled_containers: Option<&mut Vec<NodeId>>,
    ) -> bool {
        let Some(target) = self.active_match_scroll_target(paragraphs) else {
            return false;
        };
        let Some(node_id) = target.node_id else {
            return false;
        };
        let Some(box_rect) = scene.layout_of(node_id) else {
            return false;
        };
        let target_rect = match match_rect_local {
            Some(local) => LayoutRect {
                x: box_rect.x + local.x,
                y: box_rect.y + local.y,
                width: local.width.max(1.0),
                height: local.height.max(1.0),
            },
            None => box_rect,
        };
        scene.scroll_into_view_box_with_transform(
            store,
            node_id,
            box_rect,
            target_rect,
            |_, base| base,
            |scene, sid, tx, ty| {
                let (cx, cy, _) = scene.set_scroll_offset_clamped(store, sid, tx, ty);
                (cx, cy)
            },
            scrolled_containers,
        )
    }

    fn scan_exact(&mut self, p_idx: usize, text: &str) {
        let needle = self.query.as_str();
        let mut start = 0usize;
        while start <= text.len() {
            let Some(rel) = text[start..].find(needle) else {
                break;
            };
            let s = start + rel;
            let e = s + needle.len();
            if !self.whole_word || is_whole_word_match(text, s, e) {
                self.matches.push(FindMatch {
                    paragraph: p_idx,
                    start_byte: s,
                    end_byte: e,
                });
            }
            start = e.max(s + 1);
            while start < text.len() && !text.is_char_boundary(start) {
                start += 1;
            }
        }
    }

    fn scan_case_insensitive(&mut self, p_idx: usize, text: &str) {
        self.para_lower_scratch.clear();
        self.para_byte_map.clear();
        for (orig_off, ch) in text.char_indices() {
            let orig_end = orig_off + ch.len_utf8();
            for lc in ch.to_lowercase() {
                let len = lc.len_utf8();
                for _ in 0..len {
                    self.para_byte_map.push((orig_off, orig_end));
                }
                self.para_lower_scratch.push(lc);
            }
        }

        let needle = self.query_lower_scratch.as_str();
        let hay = self.para_lower_scratch.as_str();
        let mut start = 0usize;
        while start <= hay.len() {
            let Some(rel) = hay[start..].find(needle) else {
                break;
            };
            let ls = start + rel;
            let le = ls + needle.len();
            if le > ls
                && let (Some(&(orig_s, _)), Some(&(_, orig_e))) =
                    (self.para_byte_map.get(ls), self.para_byte_map.get(le - 1))
                && orig_s < orig_e
                && text.is_char_boundary(orig_s)
                && text.is_char_boundary(orig_e)
                && (!self.whole_word || is_whole_word_match(text, orig_s, orig_e))
            {
                self.matches.push(FindMatch {
                    paragraph: p_idx,
                    start_byte: orig_s,
                    end_byte: orig_e,
                });
            }
            start = le.max(ls + 1);
            while start < hay.len() && !hay.is_char_boundary(start) {
                start += 1;
            }
        }
    }
}

fn paragraphs_digest(paragraphs: &[SelectableParagraph]) -> u64 {
    let mut h = Xxh64Hasher::new(0x4649_4E44);
    h.update_u32(paragraphs.len() as u32);
    for p in paragraphs {
        h.update_u32(p.text.len() as u32);
        h.update(p.text.as_bytes());
        h.update(&[p.user_select as u8]);
    }
    h.digest()
}

fn is_whole_word_match(text: &str, start: usize, end: usize) -> bool {
    let before_word = text[..start]
        .chars()
        .next_back()
        .is_some_and(|c| c.is_alphanumeric() || c == '_');
    let after_word = text[end..]
        .chars()
        .next()
        .is_some_and(|c| c.is_alphanumeric() || c == '_');
    !before_word && !after_word
}
