//! Keyset/cursor infinite and windowed list query state machine ([`InfinitePageStore`]).
//!
//! Preserves raw per-page contents, computes deduplicated visibility over the retained window,
//! retains reloadable cursor stacks (including `None`), supports sequential multi-page window
//! rebuilds on refetch and in-place external cache updates, rejects cursor cycles, and publishes
//! terminal errors for rejected current responses so reactive listeners never stall.

mod types;

use std::collections::VecDeque;

use nativeview_rpc::{RpcError, RpcStatus};

use crate::types::Shared;

pub use self::types::{
    InfinitePage, InfiniteQueryOptions, InfiniteQuerySnapshot, PageDirection, PageFetchTicket,
};

/// Sans-I/O infinite/windowed cursor page store with non-destructive window deduplication,
/// full evicted-cursor reload stacks, cycle rejection, and edge-guarded fetch tickets.
pub struct InfinitePageStore<T, C, E> {
    options: InfiniteQueryOptions<C>,
    pages: VecDeque<Shared<InfinitePage<T, C>>>,
    total_count: Option<u64>,
    error: Option<Shared<RpcError<E>>>,
    epoch: u64,
    front_edge_rev: u64,
    back_edge_rev: u64,
    next_seq: u64,
    prev_seq: u64,
    refetch_seq: u64,
    in_flight_next: Option<(u64, u64)>,
    in_flight_prev: Option<(u64, u64)>,
    in_flight_refetch: Option<u64>,
    evicted_before_cursors: Vec<Option<C>>,
    evicted_after_cursors: Vec<Option<C>>,
    item_key: Option<fn(&T) -> u64>,
}

impl<T, C, E> InfinitePageStore<T, C, E>
where
    C: Clone + PartialEq,
{
    /// Creates an empty infinite page store with `options`.
    pub fn new(options: InfiniteQueryOptions<C>) -> Self {
        Self {
            options,
            pages: VecDeque::new(),
            total_count: None,
            error: None,
            epoch: 1,
            front_edge_rev: 1,
            back_edge_rev: 1,
            next_seq: 0,
            prev_seq: 0,
            refetch_seq: 0,
            in_flight_next: None,
            in_flight_prev: None,
            in_flight_refetch: None,
            evicted_before_cursors: Vec::new(),
            evicted_after_cursors: Vec::new(),
            item_key: None,
        }
    }

    /// Registers a stable item key extractor for non-destructive window deduplication.
    pub fn with_item_key(mut self, key_fn: fn(&T) -> u64) -> Self {
        self.item_key = Some(key_fn);
        self
    }

    /// Returns the configured [`InfiniteQueryOptions`].
    #[inline]
    pub fn options(&self) -> &InfiniteQueryOptions<C> {
        &self.options
    }

    /// Borrows the retained pages without cloning the backing collection (zero allocations).
    #[inline]
    pub fn retained_pages(&self) -> &VecDeque<Shared<InfinitePage<T, C>>> {
        &self.pages
    }

    /// Returns the number of currently retained pages (zero allocations).
    #[inline]
    pub fn page_count(&self) -> usize {
        self.pages.len()
    }

    /// Returns the latest server-reported total count (zero allocations).
    #[inline]
    pub const fn total_count(&self) -> Option<u64> {
        self.total_count
    }

    /// Returns `true` when any page fetch is currently in flight (zero allocations).
    #[inline]
    pub const fn is_fetching(&self) -> bool {
        self.in_flight_next.is_some()
            || self.in_flight_prev.is_some()
            || self.in_flight_refetch.is_some()
    }

    /// Returns `true` while a forward `Next` page fetch is in flight (zero allocations).
    #[inline]
    pub const fn is_fetching_next_page(&self) -> bool {
        self.in_flight_next.is_some()
    }

    /// Returns `true` while a backward `Previous` page fetch is in flight (zero allocations).
    #[inline]
    pub const fn is_fetching_previous_page(&self) -> bool {
        self.in_flight_prev.is_some()
    }

    /// Returns the most recent error without allocating.
    #[inline]
    pub fn error_ref(&self) -> Option<&Shared<RpcError<E>>> {
        self.error.as_ref()
    }

    /// Returns `Some(cursor)` when a forward page can be fetched (rejecting cycles).
    pub fn next_page_cursor(&self) -> Option<Option<C>> {
        if self.pages.is_empty() {
            return Some(self.options.initial_cursor.clone());
        }
        if let Some(evicted) = self.evicted_after_cursors.last() {
            return Some(evicted.clone());
        }
        let next = self.pages.back()?.next_cursor.as_ref()?;
        if self.is_cursor_retained(Some(next)) {
            return None;
        }
        Some(Some(next.clone()))
    }

    /// Returns `true` when another forward page can be fetched (zero allocations).
    pub fn has_next_page(&self) -> bool {
        if self.pages.is_empty() {
            return false;
        }
        if !self.evicted_after_cursors.is_empty() {
            return true;
        }
        self.pages
            .back()
            .and_then(|p| p.next_cursor.as_ref())
            .is_some_and(|c| !self.is_cursor_retained(Some(c)))
    }

    /// Returns `Some(cursor)` (including `Some(None)` for an evicted initial page) when a
    /// previous page can be fetched.
    pub fn previous_page_cursor(&self) -> Option<Option<C>> {
        if let Some(evicted) = self.evicted_before_cursors.last() {
            return Some(evicted.clone());
        }
        let prev = self.pages.front()?.previous_cursor.as_ref()?;
        if self.is_cursor_retained(Some(prev)) {
            return None;
        }
        Some(Some(prev.clone()))
    }

    /// Returns `true` when another backward page can be fetched (zero allocations).
    pub fn has_previous_page(&self) -> bool {
        if !self.evicted_before_cursors.is_empty() {
            return true;
        }
        self.pages
            .front()
            .and_then(|p| p.previous_cursor.as_ref())
            .is_some_and(|c| !self.is_cursor_retained(Some(c)))
    }

    fn is_cursor_retained(&self, cursor: Option<&C>) -> bool {
        self.pages.iter().any(|p| p.cursor.as_ref() == cursor)
    }

    /// Begins a fetch in `direction`, returning `(PageFetchTicket<C>, Option<C>)`.
    pub fn begin_fetch(
        &mut self,
        direction: PageDirection,
    ) -> Option<(PageFetchTicket<C>, Option<C>)> {
        match direction {
            PageDirection::Next => {
                if self.in_flight_next.is_some() || self.in_flight_refetch.is_some() {
                    return None;
                }
                let cursor = self.next_page_cursor()?;
                self.next_seq = self.next_seq.wrapping_add(1).max(1);
                let seq = self.next_seq;
                let edge_rev = self.back_edge_rev;
                self.in_flight_next = Some((seq, edge_rev));
                Some((
                    PageFetchTicket {
                        epoch: self.epoch,
                        edge_rev,
                        seq,
                        direction,
                        expected_cursor: cursor.clone(),
                    },
                    cursor,
                ))
            }
            PageDirection::Previous => {
                if self.in_flight_prev.is_some() || self.in_flight_refetch.is_some() {
                    return None;
                }
                let cursor = self.previous_page_cursor()?;
                self.prev_seq = self.prev_seq.wrapping_add(1).max(1);
                let seq = self.prev_seq;
                let edge_rev = self.front_edge_rev;
                self.in_flight_prev = Some((seq, edge_rev));
                Some((
                    PageFetchTicket {
                        epoch: self.epoch,
                        edge_rev,
                        seq,
                        direction,
                        expected_cursor: cursor.clone(),
                    },
                    cursor,
                ))
            }
            PageDirection::Refetch => {
                self.refetch_seq = self.refetch_seq.wrapping_add(1).max(1);
                let seq = self.refetch_seq;
                self.in_flight_next = None;
                self.in_flight_prev = None;
                self.in_flight_refetch = Some(seq);
                let cursor = self.options.initial_cursor.clone();
                Some((
                    PageFetchTicket {
                        epoch: self.epoch,
                        edge_rev: 0,
                        seq,
                        direction,
                        expected_cursor: cursor.clone(),
                    },
                    cursor,
                ))
            }
        }
    }

    /// Returns `true` when `ticket` is still the active in-flight fetch for its direction.
    pub fn is_ticket_current(&self, ticket: &PageFetchTicket<C>) -> bool {
        if ticket.epoch != self.epoch {
            return false;
        }
        match ticket.direction {
            PageDirection::Next => {
                self.in_flight_next == Some((ticket.seq, ticket.edge_rev))
                    && ticket.edge_rev == self.back_edge_rev
            }
            PageDirection::Previous => {
                self.in_flight_prev == Some((ticket.seq, ticket.edge_rev))
                    && ticket.edge_rev == self.front_edge_rev
            }
            PageDirection::Refetch => self.in_flight_refetch == Some(ticket.seq),
        }
    }

    fn clear_in_flight(&mut self, direction: PageDirection) {
        match direction {
            PageDirection::Next => self.in_flight_next = None,
            PageDirection::Previous => self.in_flight_prev = None,
            PageDirection::Refetch => self.in_flight_refetch = None,
        }
    }

    fn sanitize_page_cycles(mut page: InfinitePage<T, C>) -> InfinitePage<T, C> {
        if page.next_cursor.is_some() && page.next_cursor == page.cursor {
            page.next_cursor = None;
        }
        if page.previous_cursor.is_some() && page.previous_cursor == page.cursor {
            page.previous_cursor = None;
        }
        page
    }

    /// Updates an already-retained page in place when an external cache update or background
    /// invalidation refresh delivers fresh data for `cursor`.
    ///
    /// Validates `page.cursor == *cursor`; if replacing a boundary page changes its outward cursor
    /// (`previous_cursor` on the first page or `next_cursor` on the last page), clears obsolete
    /// eviction history on that edge and invalidates dependent in-flight edge tickets.
    pub fn replace_page_in_place(
        &mut self,
        cursor: &Option<C>,
        page: InfinitePage<T, C>,
    ) -> bool {
        if page.cursor != *cursor {
            return false;
        }
        let Some(idx) = self.pages.iter().position(|p| p.cursor == *cursor) else {
            return false;
        };
        let page = Self::sanitize_page_cycles(page);
        let prev_front_cursor = (idx == 0).then(|| self.pages[idx].previous_cursor.clone());
        let prev_back_cursor =
            (idx + 1 == self.pages.len()).then(|| self.pages[idx].next_cursor.clone());
        if let Some(total) = page.total_count {
            self.total_count = Some(total);
        }
        let new_front_cursor = page.previous_cursor.clone();
        let new_back_cursor = page.next_cursor.clone();
        self.pages[idx] = Shared::new(page);
        if prev_front_cursor.is_some_and(|old| old != new_front_cursor) {
            self.evicted_before_cursors.clear();
            self.front_edge_rev = self.front_edge_rev.wrapping_add(1).max(1);
            self.in_flight_prev = None;
        }
        if prev_back_cursor.is_some_and(|old| old != new_back_cursor) {
            self.evicted_after_cursors.clear();
            self.back_edge_rev = self.back_edge_rev.wrapping_add(1).max(1);
            self.in_flight_next = None;
        }
        true
    }

    /// Atomically commits a sequentially rebuilt window of pages for a `PageDirection::Refetch`
    /// ticket after validating the entire cursor chain (preserving existing retained pages intact
    /// if any page mismatches, cycles, or trails a terminal `next_cursor: None`!).
    ///
    /// Returns `(state_changed, evicted_cursors)`.
    pub fn commit_refetch_window(
        &mut self,
        ticket: &PageFetchTicket<C>,
        pages: Vec<InfinitePage<T, C>>,
    ) -> (bool, Vec<Option<C>>) {
        if ticket.direction != PageDirection::Refetch || !self.is_ticket_current(ticket) {
            return (false, Vec::new());
        }
        self.clear_in_flight(PageDirection::Refetch);
        if pages.is_empty() {
            self.error = Some(Shared::new(RpcError::Protocol {
                status: RpcStatus::Internal,
                message: "refetch window returned zero pages".into(),
            }));
            return (true, Vec::new());
        }
        // Validate the entire cursor chain BEFORE mutating retained pages!
        let submitted_len = pages.len();
        let mut sanitized: Vec<InfinitePage<T, C>> = Vec::with_capacity(submitted_len);
        let mut expected_cur = ticket.expected_cursor.clone();
        for (i, raw_page) in pages.into_iter().enumerate() {
            if raw_page.cursor != expected_cur {
                self.error = Some(Shared::new(RpcError::Protocol {
                    status: RpcStatus::InvalidArgument,
                    message: format!("refetch page {i} cursor did not match expected chain cursor"),
                }));
                return (true, Vec::new());
            }
            let page = Self::sanitize_page_cycles(raw_page);
            if sanitized.iter().any(|p| p.cursor == page.cursor) {
                self.error = Some(Shared::new(RpcError::Protocol {
                    status: RpcStatus::InvalidArgument,
                    message: "refetch window contained duplicate cursor cycle".into(),
                }));
                return (true, Vec::new());
            }
            expected_cur = page.next_cursor.clone();
            sanitized.push(page);
            if expected_cur.is_none() && i + 1 < submitted_len {
                self.error = Some(Shared::new(RpcError::Protocol {
                    status: RpcStatus::InvalidArgument,
                    message: "refetch window contained extra pages after terminal cursor".into(),
                }));
                return (true, Vec::new());
            }
        }
        let mut evicted_cursors: Vec<Option<C>> =
            self.pages.drain(..).map(|p| p.cursor.clone()).collect();
        self.evicted_before_cursors.clear();
        self.evicted_after_cursors.clear();
        self.error = None;
        self.total_count = None;

        for page in sanitized {
            if let Some(total) = page.total_count {
                self.total_count = Some(total);
            }
            self.pages.push_back(Shared::new(page));
        }
        self.enforce_window_after_append(&mut evicted_cursors);
        self.front_edge_rev = self.front_edge_rev.wrapping_add(1).max(1);
        self.back_edge_rev = self.back_edge_rev.wrapping_add(1).max(1);
        (true, evicted_cursors)
    }

    /// Commits a fetched page for `ticket` without destructively stripping items.
    ///
    /// If `ticket` is current but `page.cursor != ticket.expected_cursor`, clears in-flight,
    /// publishes a terminal `RpcError::Protocol`, and returns `(true, Vec::new())` so reactive
    /// subscribers observe the state transition rather than hanging in a stale loading state.
    pub fn commit_page_tracking_evictions(
        &mut self,
        ticket: &PageFetchTicket<C>,
        page: InfinitePage<T, C>,
    ) -> (bool, Vec<Option<C>>) {
        if !self.is_ticket_current(ticket) {
            return (false, Vec::new());
        }
        if ticket.direction == PageDirection::Refetch {
            return self.commit_refetch_window(ticket, vec![page]);
        }
        self.clear_in_flight(ticket.direction);

        if page.cursor != ticket.expected_cursor {
            self.error = Some(Shared::new(RpcError::Protocol {
                status: RpcStatus::InvalidArgument,
                message: "page response cursor did not match requested cursor".into(),
            }));
            return (true, Vec::new());
        }
        let page = Self::sanitize_page_cycles(page);
        self.error = None;
        let mut evicted_cursors = Vec::new();

        if let Some(total) = page.total_count {
            self.total_count = Some(total);
        }
        match ticket.direction {
            PageDirection::Next => {
                if let Some(idx) = self.pages.iter().position(|p| p.cursor == page.cursor) {
                    self.pages[idx] = Shared::new(page);
                } else {
                    if self.evicted_after_cursors.last() == Some(&page.cursor) {
                        self.evicted_after_cursors.pop();
                    }
                    self.pages.push_back(Shared::new(page));
                    self.back_edge_rev = self.back_edge_rev.wrapping_add(1).max(1);
                    self.enforce_window_after_append(&mut evicted_cursors);
                }
            }
            PageDirection::Previous => {
                if let Some(idx) = self.pages.iter().position(|p| p.cursor == page.cursor) {
                    self.pages[idx] = Shared::new(page);
                } else {
                    if self.evicted_before_cursors.last() == Some(&page.cursor) {
                        self.evicted_before_cursors.pop();
                    }
                    self.pages.push_front(Shared::new(page));
                    self.front_edge_rev = self.front_edge_rev.wrapping_add(1).max(1);
                    self.enforce_window_after_prepend(&mut evicted_cursors);
                }
            }
            PageDirection::Refetch => unreachable!("handled above"),
        }
        (true, evicted_cursors)
    }

    /// Convenience wrapper over [`Self::commit_page_tracking_evictions`].
    pub fn commit_page(&mut self, ticket: PageFetchTicket<C>, page: InfinitePage<T, C>) -> bool {
        self.commit_page_tracking_evictions(&ticket, page).0
    }

    /// Seeds a prefetched initial page synchronously (e.g. during `QueryMode::Ssr` render).
    pub fn seed_initial_page(&mut self, page: InfinitePage<T, C>) {
        if !self.pages.is_empty() {
            return;
        }
        let page = Self::sanitize_page_cycles(page);
        self.total_count = page.total_count;
        self.pages.push_back(Shared::new(page));
    }

    /// Records a failed page fetch for `ticket`. Returns `false` if `ticket` is stale/cancelled.
    pub fn commit_error(&mut self, ticket: &PageFetchTicket<C>, err: Shared<RpcError<E>>) -> bool {
        if !self.is_ticket_current(ticket) {
            return false;
        }
        self.clear_in_flight(ticket.direction);
        self.error = Some(err);
        true
    }

    /// Cancels all in-flight fetches without clearing retained pages.
    pub fn cancel_in_flight(&mut self) {
        self.epoch = self.epoch.wrapping_add(1).max(1);
        self.in_flight_next = None;
        self.in_flight_prev = None;
        self.in_flight_refetch = None;
    }

    /// Cancels all in-flight fetches and resets accumulated pages, cursors, errors, and counts.
    pub fn reset(&mut self) -> Vec<Option<C>> {
        self.cancel_in_flight();
        let evicted = self.pages.drain(..).map(|p| p.cursor.clone()).collect();
        self.total_count = None;
        self.error = None;
        self.evicted_before_cursors.clear();
        self.evicted_after_cursors.clear();
        self.front_edge_rev = self.front_edge_rev.wrapping_add(1).max(1);
        self.back_edge_rev = self.back_edge_rev.wrapping_add(1).max(1);
        evicted
    }

    /// Produces a point-in-time [`InfiniteQuerySnapshot`] sharing page buffers via [`Shared`].
    pub fn snapshot(&self) -> InfiniteQuerySnapshot<T, C, E> {
        InfiniteQuerySnapshot {
            pages: self.pages.iter().map(Shared::clone).collect(),
            total_count: self.total_count,
            has_next_page: self.has_next_page(),
            has_previous_page: self.has_previous_page(),
            is_fetching: self.is_fetching(),
            is_fetching_next_page: self.is_fetching_next_page(),
            is_fetching_previous_page: self.is_fetching_previous_page(),
            error: self.error.as_ref().map(Shared::clone),
            evicted_before: self.evicted_before_cursors.len(),
            evicted_after: self.evicted_after_cursors.len(),
            item_key: self.item_key,
        }
    }

    fn enforce_window_after_append(&mut self, evicted_out: &mut Vec<Option<C>>) {
        let Some(max_pages) = self.options.max_pages else {
            return;
        };
        let mut evicted_any = false;
        while self.pages.len() > max_pages {
            if let Some(evicted) = self.pages.pop_front() {
                self.evicted_before_cursors.push(evicted.cursor.clone());
                evicted_out.push(evicted.cursor.clone());
                evicted_any = true;
            }
        }
        if evicted_any {
            self.front_edge_rev = self.front_edge_rev.wrapping_add(1).max(1);
            self.in_flight_prev = None;
        }
    }

    fn enforce_window_after_prepend(&mut self, evicted_out: &mut Vec<Option<C>>) {
        let Some(max_pages) = self.options.max_pages else {
            return;
        };
        let mut evicted_any = false;
        while self.pages.len() > max_pages {
            if let Some(evicted) = self.pages.pop_back() {
                self.evicted_after_cursors.push(evicted.cursor.clone());
                evicted_out.push(evicted.cursor.clone());
                evicted_any = true;
            }
        }
        if evicted_any {
            self.back_edge_rev = self.back_edge_rev.wrapping_add(1).max(1);
            self.in_flight_next = None;
        }
    }
}
