//! Data types and snapshots for keyset/cursor infinite and windowed queries.

use std::collections::HashSet;

use nativeview_rpc::RpcError;

use crate::types::{QueryOptions, Shared};

/// Fetch direction for an infinite/windowed query page request.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum PageDirection {
    /// Initial load or appending the next forward page (`next_cursor`).
    Next,
    /// Prepending a backward page (`previous_cursor`) or reloading an evicted leading page.
    Previous,
    /// Full refresh starting from `initial_cursor` (rebuilds the window cleanly on commit).
    Refetch,
}

/// One keyset/cursor page returned by a paginated query procedure.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct InfinitePage<T, C> {
    /// Cursor argument used to request this page (`None` for the initial page).
    pub cursor: Option<C>,
    /// Ordered raw items belonging to this page (never destructively mutated on commit).
    pub items: Vec<T>,
    /// Cursor to fetch the next page after this one (`None` when at the end).
    pub next_cursor: Option<C>,
    /// Cursor to fetch the previous page before this one (`None` when at the start).
    pub previous_cursor: Option<C>,
    /// Optional server-reported total item count across all pages.
    pub total_count: Option<u64>,
}

impl<T, C> InfinitePage<T, C> {
    /// Creates a new page with `cursor`, `items`, and optional `next_cursor`.
    pub fn new(cursor: Option<C>, items: Vec<T>, next_cursor: Option<C>) -> Self {
        Self {
            cursor,
            items,
            next_cursor,
            previous_cursor: None,
            total_count: None,
        }
    }

    /// Attaches a backward cursor for bidirectional infinite scrolling.
    pub fn with_previous_cursor(mut self, previous_cursor: Option<C>) -> Self {
        self.previous_cursor = previous_cursor;
        self
    }

    /// Attaches an optional server-reported total item count.
    pub const fn with_total_count(mut self, total_count: Option<u64>) -> Self {
        self.total_count = total_count;
        self
    }
}

/// Configuration for an infinite or windowed cursor query.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct InfiniteQueryOptions<C> {
    /// Cursor used for the initial page request (`None` by default).
    pub initial_cursor: Option<C>,
    /// Optional maximum number of pages kept in memory simultaneously (`>= 1`).
    pub max_pages: Option<usize>,
    /// Underlying freshness, retry, and GC options for individual page requests.
    pub query_options: QueryOptions,
}

impl<C> Default for InfiniteQueryOptions<C> {
    fn default() -> Self {
        Self {
            initial_cursor: None,
            max_pages: None,
            query_options: QueryOptions::default(),
        }
    }
}

impl<C> InfiniteQueryOptions<C> {
    /// Sets the starting cursor for the first page.
    pub fn initial_cursor(mut self, cursor: Option<C>) -> Self {
        self.initial_cursor = cursor;
        self
    }

    /// Enables windowed page eviction keeping at most `max_pages` live pages (`>= 1`).
    pub fn max_pages(mut self, max_pages: usize) -> Self {
        self.max_pages = Some(max_pages.max(1));
        self
    }

    /// Sets the underlying [`QueryOptions`] applied to page fetches.
    pub const fn query_options(mut self, query_options: QueryOptions) -> Self {
        self.query_options = query_options;
        self
    }

    /// Enables or disables automatic fetching for this infinite query (defaults to `true`).
    #[inline]
    pub const fn enabled(mut self, enabled: bool) -> Self {
        self.query_options.enabled = enabled;
        self
    }
}

/// Generation- and edge-stamped token returned by [`super::InfinitePageStore::begin_fetch`] to
/// reject stale out-of-order, opposite-edge-evicted, or post-cancel responses.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PageFetchTicket<C = ()> {
    /// Store reset/cancellation epoch captured when the fetch started.
    pub epoch: u64,
    /// Edge revision bumped whenever pages at the target edge change or evict.
    pub edge_rev: u64,
    /// Per-direction monotonic request sequence number.
    pub seq: u64,
    /// Direction of this page request.
    pub direction: PageDirection,
    /// Cursor requested for this page (verified on commit).
    pub expected_cursor: Option<C>,
}

/// Point-in-time snapshot of an infinite/windowed query (zero item clones via [`Shared`]).
#[derive(Debug)]
pub struct InfiniteQuerySnapshot<T, C, E> {
    /// Currently retained raw pages in display order (oldest/top to newest/bottom).
    pub pages: Vec<Shared<InfinitePage<T, C>>>,
    /// Latest server-reported total count across the feed, if provided.
    pub total_count: Option<u64>,
    /// `true` when another forward page can be fetched (including evicted tail pages).
    pub has_next_page: bool,
    /// `true` when another backward page can be fetched (including evicted head pages).
    pub has_previous_page: bool,
    /// `true` whenever any page fetch (initial, next, previous, or refetch) is in flight.
    pub is_fetching: bool,
    /// `true` while a forward `fetch_next_page` request is in flight.
    pub is_fetching_next_page: bool,
    /// `true` while a backward `fetch_previous_page` request is in flight.
    pub is_fetching_previous_page: bool,
    /// Most recent error from a page fetch, if any.
    pub error: Option<Shared<RpcError<E>>>,
    /// Number of leading pages evicted by `max_pages` windowing.
    pub evicted_before: usize,
    /// Number of trailing pages evicted by `max_pages` windowing.
    pub evicted_after: usize,
    pub(super) item_key: Option<fn(&T) -> u64>,
}

impl<T, C, E> Clone for InfiniteQuerySnapshot<T, C, E> {
    fn clone(&self) -> Self {
        Self {
            pages: self.pages.iter().map(Shared::clone).collect(),
            total_count: self.total_count,
            has_next_page: self.has_next_page,
            has_previous_page: self.has_previous_page,
            is_fetching: self.is_fetching,
            is_fetching_next_page: self.is_fetching_next_page,
            is_fetching_previous_page: self.is_fetching_previous_page,
            error: self.error.as_ref().map(Shared::clone),
            evicted_before: self.evicted_before,
            evicted_after: self.evicted_after,
            item_key: self.item_key,
        }
    }
}

impl<T, C, E> InfiniteQuerySnapshot<T, C, E> {
    /// Returns `true` before any page or error has arrived.
    #[inline]
    pub fn is_pending(&self) -> bool {
        self.pages.is_empty() && self.error.is_none()
    }

    /// Returns the total raw item count across all currently retained pages without allocating.
    #[inline]
    pub fn raw_item_count(&self) -> usize {
        self.pages.iter().map(|p| p.items.len()).sum()
    }

    /// Returns the deduplicated visible item count across the currently retained window.
    pub fn item_count(&self) -> usize {
        let Some(key_fn) = self.item_key else {
            return self.raw_item_count();
        };
        let mut seen = HashSet::with_capacity(self.raw_item_count());
        let mut count = 0usize;
        for p in &self.pages {
            for item in &p.items {
                if seen.insert(key_fn(item)) {
                    count += 1;
                }
            }
        }
        count
    }

    /// Iterates over every visible item across the retained window in display order,
    /// deduplicating by `item_key` on the fly without mutating underlying pages.
    pub fn iter_items(&self) -> impl Iterator<Item = &T> {
        let key_fn = self.item_key;
        let mut seen = key_fn.map(|_| HashSet::with_capacity(self.raw_item_count()));
        self.pages
            .iter()
            .flat_map(|p| p.items.iter())
            .filter(move |item| match (key_fn, seen.as_mut()) {
                (Some(f), Some(set)) => set.insert(f(item)),
                _ => true,
            })
    }

    /// Collects a deduplicated flattened `Vec<T>` of all visible items across retained pages.
    pub fn flattened_items(&self) -> Vec<T>
    where
        T: Clone,
    {
        self.iter_items().cloned().collect()
    }
}
