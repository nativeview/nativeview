//! Pure, deterministic state machine and reactive handle for [`super::Pagination`].

use nativeview_reactive::LocalSignal;

/// One visual slot rendered inside a bounded pagination strip.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum PageSlot {
    /// A concrete 1-based page number.
    Page(u64),
    /// An elided span of intermediate pages (`…`).
    Ellipsis,
}

/// Server-backed pagination state supporting both known-total collections (`total_items = Some(n)`)
/// and cursor/unknown-total feeds (`total_items = None`), with bounded smart-ellipsis page windows.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PaginationState {
    /// Current 1-based page number (`>= 1`).
    pub current_page: u64,
    /// Items displayed per page (`>= 1` after normalization).
    pub page_size: u64,
    /// Total matching items across all pages, or `None` when total count is unknown.
    pub total_items: Option<u64>,
    /// Whether a subsequent page is available.
    pub has_next: bool,
    /// Whether a preceding page is available.
    pub has_prev: bool,
}

impl Default for PaginationState {
    fn default() -> Self {
        Self::new(1, 20, Some(0))
    }
}

impl PaginationState {
    /// Constructs a normalized [`PaginationState`] with optional `total_items`.
    pub fn new(current_page: u64, page_size: u64, total_items: Option<u64>) -> Self {
        let page_size = page_size.max(1);
        match total_items {
            Some(0) => Self {
                current_page: 1,
                page_size,
                total_items: Some(0),
                has_next: false,
                has_prev: false,
            },
            Some(total) => {
                let total_pages = total.div_ceil(page_size);
                let current = current_page.clamp(1, total_pages);
                Self {
                    current_page: current,
                    page_size,
                    total_items: Some(total),
                    has_next: current < total_pages,
                    has_prev: current > 1,
                }
            }
            None => {
                let current = current_page.max(1);
                Self {
                    current_page: current,
                    page_size,
                    total_items: None,
                    has_next: false,
                    has_prev: current > 1,
                }
            }
        }
    }

    /// Constructs a cursor/unknown-total [`PaginationState`] with explicit `has_next`.
    pub fn unbounded(current_page: u64, page_size: u64, has_next: bool) -> Self {
        let mut s = Self::new(current_page, page_size, None);
        s.has_next = has_next;
        s
    }

    /// Overrides `has_next` (useful when `total_items` is `None`).
    pub const fn with_has_next(mut self, has_next: bool) -> Self {
        self.has_next = has_next;
        self
    }

    /// Returns the total number of pages when `total_items` is known (`Some(0)` for zero items).
    #[inline]
    pub const fn total_pages(&self) -> Option<u64> {
        match self.total_items {
            Some(0) => Some(0),
            Some(total) => {
                let size = if self.page_size == 0 {
                    1
                } else {
                    self.page_size
                };
                Some(total.div_ceil(size))
            }
            None => None,
        }
    }

    /// Returns the 1-based inclusive `(start, end)` item range shown on `current_page`, or `None`
    /// when `total_items == Some(0)`. Uses saturating arithmetic so large page numbers never overflow.
    #[inline]
    pub const fn item_range(&self) -> Option<(u64, u64)> {
        let size = if self.page_size == 0 {
            1
        } else {
            self.page_size
        };
        let page = if self.current_page == 0 {
            1
        } else {
            self.current_page
        };
        match self.total_items {
            Some(0) => None,
            Some(total) => {
                let start = page
                    .saturating_sub(1)
                    .saturating_mul(size)
                    .saturating_add(1);
                if start > total {
                    return None;
                }
                let end = start.saturating_add(size.saturating_sub(1));
                let clamped_end = if end > total { total } else { end };
                Some((start, clamped_end))
            }
            None => {
                let start = page
                    .saturating_sub(1)
                    .saturating_mul(size)
                    .saturating_add(1);
                let end = start.saturating_add(size.saturating_sub(1));
                Some((start, end))
            }
        }
    }

    /// Writes bounded smart-ellipsis [`PageSlot`]s into caller-provided `out` with **zero heap
    /// allocations**, returning the number of slots written.
    ///
    /// For any `sibling_count` (clamped to `<= 4`), the output length is strictly bounded by
    /// `2 * sibling_count + 5` (e.g. at most 7 slots for `sibling_count = 1`, even at 100k+ or
    /// `u64::MAX` pages). Never replaces a single page with an ellipsis.
    pub fn write_page_slots(&self, sibling_count: u8, out: &mut [PageSlot]) -> usize {
        let sib = u64::from(sibling_count.min(4));
        let mut len = 0usize;
        let mut push = |slot: PageSlot| {
            if len < out.len() {
                out[len] = slot;
                len += 1;
            }
        };

        let Some(total) = self.total_pages() else {
            let cur = self.current_page.max(1);
            if cur == 1 {
                push(PageSlot::Page(1));
            } else if cur == 2 {
                push(PageSlot::Page(1));
                push(PageSlot::Page(2));
            } else if cur == 3 {
                push(PageSlot::Page(1));
                push(PageSlot::Page(2));
                push(PageSlot::Page(3));
            } else {
                push(PageSlot::Page(1));
                push(PageSlot::Ellipsis);
                push(PageSlot::Page(cur));
            }
            return len;
        };

        if total == 0 {
            return 0;
        }
        let cur = self.current_page.clamp(1, total);
        let max_full = sib * 2 + 5;
        if total <= max_full {
            for p in 1..=total {
                push(PageSlot::Page(p));
            }
            return len;
        }

        let left_sibling = cur.saturating_sub(sib).max(1);
        let right_sibling = cur.saturating_add(sib).min(total);
        let show_left_dots = left_sibling > 3;
        let show_right_dots = right_sibling.saturating_add(2) < total;

        match (show_left_dots, show_right_dots) {
            (false, true) => {
                let left_count = (sib * 2 + 3).min(total.saturating_sub(1));
                for p in 1..=left_count {
                    push(PageSlot::Page(p));
                }
                push(PageSlot::Ellipsis);
                push(PageSlot::Page(total));
            }
            (true, false) => {
                let right_start = total.saturating_sub(sib * 2 + 2).max(2);
                push(PageSlot::Page(1));
                push(PageSlot::Ellipsis);
                for p in right_start..=total {
                    push(PageSlot::Page(p));
                }
            }
            (true, true) => {
                push(PageSlot::Page(1));
                push(PageSlot::Ellipsis);
                for p in left_sibling..=right_sibling {
                    push(PageSlot::Page(p));
                }
                push(PageSlot::Ellipsis);
                push(PageSlot::Page(total));
            }
            (false, false) => {
                for p in 1..=total {
                    push(PageSlot::Page(p));
                }
            }
        }
        len
    }

    /// Computes the bounded smart-ellipsis [`PageSlot`] vector.
    pub fn page_slots(&self, sibling_count: u8) -> Vec<PageSlot> {
        let mut buf = [PageSlot::Ellipsis; 16];
        let n = self.write_page_slots(sibling_count, &mut buf);
        buf[..n].to_vec()
    }

    /// Formats a compact summary string suitable for mobile viewports (`"Page X of Y"`, `"Page X"`,
    /// or `"No results"`).
    pub fn summary_text(&self) -> String {
        match self.total_pages() {
            Some(0) => "No results".to_owned(),
            Some(total) => format!("Page {} of {total}", self.current_page.clamp(1, total)),
            None => format!("Page {}", self.current_page.max(1)),
        }
    }

    /// Navigates to `page` (clamped within bounds when total pages is known), returning `true` if
    /// `current_page` changed.
    pub fn go_to(&mut self, page: u64) -> bool {
        let next = match self.total_pages() {
            Some(0) => return false,
            Some(total) => page.clamp(1, total),
            None => page.max(1),
        };
        if next == self.current_page {
            return false;
        }
        self.current_page = next;
        self.sync_edges();
        true
    }

    /// Advances to the next page when `has_next` is `true`.
    pub fn next_page(&mut self) -> bool {
        self.has_next && self.go_to(self.current_page.saturating_add(1))
    }

    /// Steps back to the previous page when `has_prev` is `true`.
    pub fn prev_page(&mut self) -> bool {
        self.has_prev && self.go_to(self.current_page.saturating_sub(1).max(1))
    }

    /// Jumps to page 1.
    pub fn first_page(&mut self) -> bool {
        self.go_to(1)
    }

    /// Jumps to the last page when `total_items` is known and non-zero.
    pub fn last_page(&mut self) -> bool {
        match self.total_pages() {
            Some(total) if total > 0 => self.go_to(total),
            _ => false,
        }
    }

    fn sync_edges(&mut self) {
        match self.total_pages() {
            Some(0) => {
                self.has_prev = false;
                self.has_next = false;
            }
            Some(total) => {
                self.has_prev = self.current_page > 1;
                self.has_next = self.current_page < total;
            }
            None => {
                self.has_prev = self.current_page > 1;
            }
        }
    }
}

/// Copyable reactive handle owning a [`PaginationState`].
#[derive(Clone, Copy)]
pub struct PaginationHandle {
    state: LocalSignal<PaginationState>,
}

/// Allocates a scope-owned [`PaginationHandle`] initialized with `initial`.
pub fn use_pagination(initial: PaginationState) -> PaginationHandle {
    PaginationHandle {
        state: LocalSignal::new(initial),
    }
}

impl PaginationHandle {
    /// Returns the current [`PaginationState`] snapshot.
    #[inline]
    pub fn state(&self) -> PaginationState {
        self.state.get()
    }

    /// Replaces the underlying [`PaginationState`].
    pub fn set_state(&self, next: PaginationState) {
        if self.state.peek() != next {
            self.state.set(next);
        }
    }

    /// Navigates to `page`, returning `true` if `current_page` changed.
    pub fn go_to(&self, page: u64) -> bool {
        let mut s = self.state.peek();
        if s.go_to(page) {
            self.state.set(s);
            true
        } else {
            false
        }
    }

    /// Steps to the next page when available.
    pub fn next_page(&self) -> bool {
        let mut s = self.state.peek();
        if s.next_page() {
            self.state.set(s);
            true
        } else {
            false
        }
    }

    /// Steps to the previous page when available.
    pub fn prev_page(&self) -> bool {
        let mut s = self.state.peek();
        if s.prev_page() {
            self.state.set(s);
            true
        } else {
            false
        }
    }
}
