//! Core types and [`VirtualFindSource`] abstractions for virtualized find-in-page.

use core::ops::Range;
use std::borrow::Cow;
use std::rc::Rc;
use std::sync::Arc;

use crate::layout::ScrollAlign;

/// Default hard upper bound on recorded matches so adversarial queries on 100k+ lists never OOM.
pub const DEFAULT_MAX_FIND_MATCHES: usize = 10_000;

/// Default number of logical rows scanned per incremental chunk.
pub const DEFAULT_FIND_CHUNK_SIZE: usize = 2_048;

/// One match located inside a virtualized list item's extracted plain text.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct VirtualFindMatch {
    /// Logical item index in `0..item_count`.
    pub item_index: usize,
    /// Valid UTF-8 byte range inside the item's extracted text (`is_char_boundary` guaranteed).
    pub byte_range: Range<usize>,
    /// Zero-based occurrence index within `item_index`.
    pub occurrence_in_item: usize,
}

impl VirtualFindMatch {
    /// Starting UTF-8 byte offset inside the item's text.
    #[inline]
    pub const fn byte_start(&self) -> usize {
        self.byte_range.start
    }

    /// Exclusive ending UTF-8 byte offset inside the item's text.
    #[inline]
    pub const fn byte_end(&self) -> usize {
        self.byte_range.end
    }

    /// Byte length of the matched slice.
    #[inline]
    pub const fn len(&self) -> usize {
        self.byte_range.end.saturating_sub(self.byte_range.start)
    }

    /// Returns `true` when `byte_range` is empty.
    #[inline]
    pub const fn is_empty(&self) -> bool {
        self.byte_range.start == self.byte_range.end
    }

    /// Safely slices `text` at `self.byte_range` without panicking if text changed since indexing.
    #[inline]
    pub fn slice<'a>(&self, text: &'a str) -> Option<&'a str> {
        text.get(self.byte_range.clone())
    }
}

/// Matching, memory-cap, chunking, and scroll-alignment options for virtual find-in-page.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct VirtualFindOptions {
    /// When `true`, matching is case-sensitive; when `false`, performs ASCII/Unicode case folding.
    pub case_sensitive: bool,
    /// When `true`, matches only at Unicode word boundaries (`alphanumeric | '_'`).
    pub whole_word: bool,
    /// Hard upper bound on total recorded matches (`0` is clamped to `1`).
    pub max_matches: usize,
    /// Maximum logical items scanned per incremental chunk (`0` scans all remaining items at once).
    pub chunk_size: usize,
    /// Target scroll alignment when navigating to a match (default [`ScrollAlign::Center`]).
    pub scroll_align: ScrollAlign,
    /// Enables smooth animated scrolling when reduced motion is disabled (default `true`).
    pub smooth_scroll: bool,
}

impl Default for VirtualFindOptions {
    fn default() -> Self {
        Self {
            case_sensitive: false,
            whole_word: false,
            max_matches: DEFAULT_MAX_FIND_MATCHES,
            chunk_size: DEFAULT_FIND_CHUNK_SIZE,
            scroll_align: ScrollAlign::Center,
            smooth_scroll: true,
        }
    }
}

impl VirtualFindOptions {
    /// Sets [`Self::case_sensitive`].
    #[inline]
    pub const fn case_sensitive(mut self, enabled: bool) -> Self {
        self.case_sensitive = enabled;
        self
    }

    /// Sets [`Self::whole_word`].
    #[inline]
    pub const fn whole_word(mut self, enabled: bool) -> Self {
        self.whole_word = enabled;
        self
    }

    /// Sets [`Self::max_matches`] (clamped to at least `1` when searching).
    #[inline]
    pub const fn max_matches(mut self, cap: usize) -> Self {
        self.max_matches = cap;
        self
    }

    /// Sets [`Self::chunk_size`] (`0` = synchronous full scan).
    #[inline]
    pub const fn chunk_size(mut self, chunk_size: usize) -> Self {
        self.chunk_size = chunk_size;
        self
    }

    /// Sets [`Self::scroll_align`].
    #[inline]
    pub const fn scroll_align(mut self, align: ScrollAlign) -> Self {
        self.scroll_align = align;
        self
    }

    /// Sets [`Self::smooth_scroll`].
    #[inline]
    pub const fn smooth_scroll(mut self, smooth: bool) -> Self {
        self.smooth_scroll = smooth;
        self
    }

    #[inline]
    pub(crate) const fn effective_max_matches(self) -> usize {
        if self.max_matches == 0 {
            1
        } else {
            self.max_matches
        }
    }
}

/// Complete find-in-page query specification combining needle text and [`VirtualFindOptions`].
#[derive(Clone, Debug, Default, PartialEq, Eq, Hash)]
pub struct VirtualFindQuery {
    /// Search pattern string (empty yields zero matches).
    pub text: String,
    /// Matching, cap, chunking, and scroll alignment options.
    pub options: VirtualFindOptions,
}

impl VirtualFindQuery {
    /// Creates a query for `text` using default [`VirtualFindOptions`].
    pub fn new(text: impl Into<String>) -> Self {
        Self {
            text: text.into(),
            options: VirtualFindOptions::default(),
        }
    }

    /// Creates a query with explicit `options`.
    pub fn with_options(text: impl Into<String>, options: VirtualFindOptions) -> Self {
        Self {
            text: text.into(),
            options,
        }
    }

    /// Returns `true` when `self.text` is empty.
    #[inline]
    pub fn is_empty(&self) -> bool {
        self.text.is_empty()
    }
}

/// Live incremental scan progress and truncation state.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub struct VirtualFindStatus {
    /// Number of logical rows scanned so far in the active search pass.
    pub scanned_items: usize,
    /// Total logical rows targeted by the active search pass.
    pub total_items: usize,
    /// `true` while incremental chunks remain to be scanned.
    pub is_searching: bool,
    /// `true` when scanning stopped early because [`VirtualFindOptions::max_matches`] was reached.
    pub truncated: bool,
}

/// Cheaply cloneable (`Arc`-backed) immutable snapshot of sorted [`VirtualFindMatch`] results
/// supporting `O(log M)` zero-allocation per-item slice lookups.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct VirtualFindMatches {
    inner: Arc<[VirtualFindMatch]>,
}

impl VirtualFindMatches {
    /// Creates an empty match snapshot.
    pub fn empty() -> Self {
        Self {
            inner: Arc::from([]),
        }
    }

    /// Creates a snapshot from an already sorted match slice.
    pub fn from_slice(matches: &[VirtualFindMatch]) -> Self {
        Self {
            inner: Arc::from(matches),
        }
    }

    /// Returns the full sorted slice of all recorded matches.
    #[inline]
    pub fn as_slice(&self) -> &[VirtualFindMatch] {
        &self.inner
    }

    /// Total number of recorded matches.
    #[inline]
    pub fn len(&self) -> usize {
        self.inner.len()
    }

    /// Returns `true` when zero matches are recorded.
    #[inline]
    pub fn is_empty(&self) -> bool {
        self.inner.is_empty()
    }

    /// Returns the match at global index `index`, if in bounds.
    #[inline]
    pub fn get(&self, index: usize) -> Option<&VirtualFindMatch> {
        self.inner.get(index)
    }

    /// Iterates over all matches in ascending `(item_index, byte_range.start)` order.
    #[inline]
    pub fn iter(&self) -> core::slice::Iter<'_, VirtualFindMatch> {
        self.inner.iter()
    }

    /// Returns the contiguous global match index range belonging to `item_index` in `O(log M)`.
    #[inline]
    pub fn item_match_range(&self, item_index: usize) -> Range<usize> {
        item_match_range_in_slice(&self.inner, item_index)
    }

    /// Returns a zero-allocation borrowed slice of every match inside `item_index` in `O(log M)`.
    #[inline]
    pub fn matches_for_item(&self, item_index: usize) -> &[VirtualFindMatch] {
        let range = self.item_match_range(item_index);
        &self.inner[range]
    }

    /// Builds [`ItemFindHighlights`] for `item_index` given the globally active match index.
    pub fn highlights_for_item(
        &self,
        item_index: usize,
        active_index: Option<usize>,
    ) -> ItemFindHighlights {
        highlights_for_item_in_slice(&self.inner, item_index, active_index)
    }
}

#[inline]
pub(crate) fn item_match_range_in_slice(
    matches: &[VirtualFindMatch],
    item_index: usize,
) -> Range<usize> {
    let start = matches.partition_point(|m| m.item_index < item_index);
    if start >= matches.len() || matches[start].item_index != item_index {
        return start..start;
    }
    let end = start + matches[start..].partition_point(|m| m.item_index == item_index);
    start..end
}

pub(crate) fn highlights_for_item_in_slice(
    matches: &[VirtualFindMatch],
    item_index: usize,
    active_index: Option<usize>,
) -> ItemFindHighlights {
    let range = item_match_range_in_slice(matches, item_index);
    if range.is_empty() {
        return ItemFindHighlights::default();
    }
    let active_local_index = active_index
        .filter(|&g| g >= range.start && g < range.end)
        .map(|g| g - range.start);
    ItemFindHighlights {
        matches: matches[range.clone()].to_vec(),
        active_local_index,
        first_global_index: Some(range.start),
    }
}

/// Per-item highlight snapshot returned by reactive find hooks (safe across recycled slots).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ItemFindHighlights {
    /// All matches within this item, ordered by `byte_range.start`.
    pub matches: Vec<VirtualFindMatch>,
    /// Index into [`Self::matches`] identifying the globally active match, if it is in this item.
    pub active_local_index: Option<usize>,
    /// Global match index (in `0..match_count`) of `self.matches[0]`, when non-empty.
    pub first_global_index: Option<usize>,
}

impl ItemFindHighlights {
    /// Returns `true` when this item has zero find matches.
    #[inline]
    pub fn is_empty(&self) -> bool {
        self.matches.is_empty()
    }

    /// Returns `true` when the currently active match lies inside this item.
    #[inline]
    pub fn has_active(&self) -> bool {
        self.active_local_index.is_some()
    }

    /// Returns the active [`VirtualFindMatch`] within this item, if any.
    #[inline]
    pub fn active_match(&self) -> Option<&VirtualFindMatch> {
        self.active_local_index.and_then(|i| self.matches.get(i))
    }
}

/// Domain-neutral text source allowing virtual find to scan offscreen rows without mounting views.
pub trait VirtualFindSource {
    /// Total number of logical rows in the dataset.
    fn item_count(&self) -> usize;

    /// Returns searchable plain text for `item_index`, or `None` if out of bounds or non-searchable.
    fn item_text(&self, item_index: usize) -> Option<Cow<'_, str>>;

    /// Zero-copy visitor hook allowing sources backed by interior-mutable containers (such as
    /// reactive signals) to expose `&str` without cloning. Returns `true` when text was visited.
    fn with_item_text(&self, item_index: usize, visit: &mut dyn FnMut(&str)) -> bool {
        match self.item_text(item_index) {
            Some(text) => {
                visit(text.as_ref());
                true
            }
            None => false,
        }
    }
}

impl VirtualFindSource for [String] {
    #[inline]
    fn item_count(&self) -> usize {
        self.len()
    }

    #[inline]
    fn item_text(&self, item_index: usize) -> Option<Cow<'_, str>> {
        self.get(item_index).map(|s| Cow::Borrowed(s.as_str()))
    }
}

impl VirtualFindSource for Vec<String> {
    #[inline]
    fn item_count(&self) -> usize {
        self.len()
    }

    #[inline]
    fn item_text(&self, item_index: usize) -> Option<Cow<'_, str>> {
        self.get(item_index).map(|s| Cow::Borrowed(s.as_str()))
    }
}

impl VirtualFindSource for [&str] {
    #[inline]
    fn item_count(&self) -> usize {
        self.len()
    }

    #[inline]
    fn item_text(&self, item_index: usize) -> Option<Cow<'_, str>> {
        self.get(item_index).copied().map(Cow::Borrowed)
    }
}

impl VirtualFindSource for Vec<&'static str> {
    #[inline]
    fn item_count(&self) -> usize {
        self.len()
    }

    #[inline]
    fn item_text(&self, item_index: usize) -> Option<Cow<'_, str>> {
        self.get(item_index).copied().map(Cow::Borrowed)
    }
}

impl VirtualFindSource for Arc<[String]> {
    #[inline]
    fn item_count(&self) -> usize {
        self.len()
    }

    #[inline]
    fn item_text(&self, item_index: usize) -> Option<Cow<'_, str>> {
        self.get(item_index).map(|s| Cow::Borrowed(s.as_str()))
    }
}

impl VirtualFindSource for Arc<[&'static str]> {
    #[inline]
    fn item_count(&self) -> usize {
        self.len()
    }

    #[inline]
    fn item_text(&self, item_index: usize) -> Option<Cow<'_, str>> {
        self.get(item_index).copied().map(Cow::Borrowed)
    }
}

impl VirtualFindSource for Rc<Vec<String>> {
    #[inline]
    fn item_count(&self) -> usize {
        self.len()
    }

    #[inline]
    fn item_text(&self, item_index: usize) -> Option<Cow<'_, str>> {
        self.get(item_index).map(|s| Cow::Borrowed(s.as_str()))
    }
}

/// Closure-backed [`VirtualFindSource`] pairing a count provider with a `Fn(usize) -> Option<Cow<'static, str>>`.
pub struct FnFindSource<C, F> {
    count: C,
    extract: F,
}

impl<C, F> FnFindSource<C, F>
where
    C: Fn() -> usize,
    F: Fn(usize) -> Option<Cow<'static, str>>,
{
    /// Creates a closure-backed [`VirtualFindSource`].
    #[inline]
    pub const fn new(count: C, extract: F) -> Self {
        Self { count, extract }
    }
}

impl<C, F> VirtualFindSource for FnFindSource<C, F>
where
    C: Fn() -> usize,
    F: Fn(usize) -> Option<Cow<'static, str>>,
{
    #[inline]
    fn item_count(&self) -> usize {
        (self.count)()
    }

    #[inline]
    fn item_text(&self, item_index: usize) -> Option<Cow<'_, str>> {
        (self.extract)(item_index)
    }
}

/// Zero-copy visitor-backed [`VirtualFindSource`] ideal for `LocalSignal<Vec<...>>` or `RefCell` stores.
pub struct VisitorFindSource<C, F> {
    count: C,
    visit: F,
}

impl<C, F> VisitorFindSource<C, F>
where
    C: Fn() -> usize,
    F: Fn(usize, &mut dyn FnMut(&str)) -> bool,
{
    /// Creates a visitor-backed [`VirtualFindSource`].
    #[inline]
    pub const fn new(count: C, visit: F) -> Self {
        Self { count, visit }
    }
}

impl<C, F> VirtualFindSource for VisitorFindSource<C, F>
where
    C: Fn() -> usize,
    F: Fn(usize, &mut dyn FnMut(&str)) -> bool,
{
    #[inline]
    fn item_count(&self) -> usize {
        (self.count)()
    }

    fn item_text(&self, item_index: usize) -> Option<Cow<'_, str>> {
        let mut owned: Option<String> = None;
        let ok = (self.visit)(item_index, &mut |s| {
            owned = Some(s.to_owned());
        });
        if ok {
            owned.map(Cow::Owned)
        } else {
            None
        }
    }

    #[inline]
    fn with_item_text(&self, item_index: usize, visit: &mut dyn FnMut(&str)) -> bool {
        (self.visit)(item_index, visit)
    }
}
