//! Pure sans-IO incremental search engine ([`VirtualFindEngine`]) for virtualized lists.

use super::matcher::{CompiledNeedle, MatchScratch};
use super::types::{
    ItemFindHighlights, VirtualFindMatch, VirtualFindQuery, VirtualFindSource, VirtualFindStatus,
    highlights_for_item_in_slice, item_match_range_in_slice,
};

/// Pure sans-IO virtual find-in-page state machine.
///
/// Scans offscreen rows in bounded chunks with a hard match cap, maintains sorted match ranges,
/// supports wrap-around next/previous navigation, and provides `O(log M)` zero-allocation
/// per-item slice lookups.
#[derive(Default)]
pub struct VirtualFindEngine {
    query: VirtualFindQuery,
    compiled: Option<CompiledNeedle>,
    matches: Vec<VirtualFindMatch>,
    active_index: Option<usize>,
    status: VirtualFindStatus,
    scratch: MatchScratch,
}

impl VirtualFindEngine {
    /// Creates an idle [`VirtualFindEngine`] with an empty query.
    pub fn new() -> Self {
        Self::default()
    }

    /// Current query specification.
    #[inline]
    pub fn query(&self) -> &VirtualFindQuery {
        &self.query
    }

    /// All matches found so far, sorted by `(item_index, byte_range.start)`.
    #[inline]
    pub fn matches(&self) -> &[VirtualFindMatch] {
        &self.matches
    }

    /// Number of matches recorded so far.
    #[inline]
    pub fn match_count(&self) -> usize {
        self.matches.len()
    }

    /// Active global match index (`0..self.match_count()`), if any.
    #[inline]
    pub const fn active_index(&self) -> Option<usize> {
        self.active_index
    }

    /// Currently active [`VirtualFindMatch`], if any.
    #[inline]
    pub fn active_match(&self) -> Option<&VirtualFindMatch> {
        self.active_index.and_then(|idx| self.matches.get(idx))
    }

    /// Incremental scan progress and truncation flags.
    #[inline]
    pub const fn status(&self) -> VirtualFindStatus {
        self.status
    }

    /// Zero-allocation slice of all matches belonging to `item_index` (`O(log M)`).
    #[inline]
    pub fn matches_for_item(&self, item_index: usize) -> &[VirtualFindMatch] {
        let range = item_match_range_in_slice(&self.matches, item_index);
        &self.matches[range]
    }

    /// Builds [`ItemFindHighlights`] for `item_index`, marking the active occurrence if present.
    #[inline]
    pub fn highlights_for_item(&self, item_index: usize) -> ItemFindHighlights {
        highlights_for_item_in_slice(&self.matches, item_index, self.active_index)
    }

    /// Clears matches, resets active index, and prepares an incremental search pass over
    /// `total_items` rows for `query`.
    pub fn start(&mut self, query: VirtualFindQuery, total_items: usize) {
        self.compiled = CompiledNeedle::compile(&query.text, query.options);
        self.query = query;
        self.matches.clear();
        self.active_index = None;
        let is_searching = self.compiled.is_some() && total_items > 0;
        self.status = VirtualFindStatus {
            scanned_items: 0,
            total_items,
            is_searching,
            truncated: false,
        };
    }

    /// Clears the active query and all recorded matches.
    pub fn clear(&mut self) {
        self.query.text.clear();
        self.compiled = None;
        self.matches.clear();
        self.active_index = None;
        self.status = VirtualFindStatus::default();
    }

    /// Stops any in-flight incremental scan while preserving already-found matches and query state.
    #[inline]
    pub fn cancel_search(&mut self) {
        self.status.is_searching = false;
    }

    /// Advances the active search by up to `chunk_items` logical rows (`0` = scan all remaining).
    ///
    /// Returns `true` while additional rows still remain to be scanned.
    pub fn step(&mut self, source: &dyn VirtualFindSource, chunk_items: usize) -> bool {
        let Some(ref compiled) = self.compiled else {
            self.status.is_searching = false;
            return false;
        };
        if !self.status.is_searching {
            return false;
        }
        let total = self.status.total_items.min(source.item_count());
        self.status.total_items = total;
        if self.status.scanned_items >= total {
            self.status.is_searching = false;
            return false;
        }

        let max_matches = self.query.options.effective_max_matches();
        let end = if chunk_items == 0 {
            total
        } else {
            self.status.scanned_items.saturating_add(chunk_items).min(total)
        };

        let mut hit_cap = false;
        let mut idx = self.status.scanned_items;
        while idx < end {
            let mut stopped = false;
            let _ = source.with_item_text(idx, &mut |text| {
                stopped = compiled.find_in_item(
                    idx,
                    text,
                    max_matches,
                    &mut self.scratch,
                    &mut self.matches,
                );
            });
            if stopped {
                hit_cap = true;
                break;
            }
            idx += 1;
        }

        self.status.scanned_items = idx;
        if hit_cap {
            self.status.truncated = true;
            self.status.is_searching = false;
        } else if self.status.scanned_items >= total {
            self.status.is_searching = false;
        }
        if self.active_index.is_none() && !self.matches.is_empty() {
            self.active_index = Some(0);
        }
        self.status.is_searching
    }

    /// Runs a full synchronous search over `source` for `query`.
    pub fn search_all(&mut self, query: VirtualFindQuery, source: &dyn VirtualFindSource) {
        self.start(query, source.item_count());
        let _ = self.step(source, 0);
    }

    /// Advances to the next match with wrap-around (`last -> 0`).
    pub fn next_match(&mut self) -> Option<&VirtualFindMatch> {
        let len = self.matches.len();
        if len == 0 {
            self.active_index = None;
            return None;
        }
        let next = match self.active_index {
            Some(cur) => (cur + 1) % len,
            None => 0,
        };
        self.active_index = Some(next);
        self.matches.get(next)
    }

    /// Moves to the previous match with wrap-around (`0 -> last`).
    pub fn prev_match(&mut self) -> Option<&VirtualFindMatch> {
        let len = self.matches.len();
        if len == 0 {
            self.active_index = None;
            return None;
        }
        let prev = match self.active_index {
            Some(0) | None => len - 1,
            Some(cur) => cur.min(len) - 1,
        };
        self.active_index = Some(prev);
        self.matches.get(prev)
    }

    /// Selects the match at global index `index` if in range.
    pub fn jump_to_match(&mut self, index: usize) -> Option<&VirtualFindMatch> {
        if index < self.matches.len() {
            self.active_index = Some(index);
            self.matches.get(index)
        } else {
            None
        }
    }

    /// Selects the first match at or after `item_index` (wrapping to `0` if none follow).
    pub fn jump_to_first_at_or_after_item(&mut self, item_index: usize) -> Option<&VirtualFindMatch> {
        if self.matches.is_empty() {
            self.active_index = None;
            return None;
        }
        let pos = self.matches.partition_point(|m| m.item_index < item_index);
        let idx = if pos < self.matches.len() { pos } else { 0 };
        self.active_index = Some(idx);
        self.matches.get(idx)
    }

    /// Immediately removes any recorded matches whose `item_index >= new_item_count` and safely
    /// clamps or clears `active_index` so out-of-bounds indices are never exposed.
    pub fn prune_out_of_bounds(&mut self, new_item_count: usize) {
        let keep = self.matches.partition_point(|m| m.item_index < new_item_count);
        if keep < self.matches.len() {
            self.matches.truncate(keep);
        }
        self.status.total_items = new_item_count;
        if self.status.scanned_items > new_item_count {
            self.status.scanned_items = new_item_count;
        }
        self.active_index = match (self.active_index, self.matches.len()) {
            (_, 0) => None,
            (Some(i), len) => Some(i.min(len - 1)),
            (None, _) => None,
        };
    }
}
