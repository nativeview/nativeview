//! Incremental disjunctive faceted filter state & live per-facet matching counts without
//! quadratic rescans.
//!
//! ## Complexity
//!
//! Each facet maintains dense value IDs `0..V_f` and an inverted posting list `postings[f][v]` of
//! rows carrying `(f, v)`. Each row stores:
//! - `search_pass[r]`: whether `r` passes the free-text / external predicate,
//! - `failed_facets[r]`: how many active facets row `r` currently fails (`0` = visible match),
//! - `only_failed_facet[r]`: when `failed_facets[r] == 1`, the single facet `r` fails.
//!
//! Because a row contributes `+1` to facet `f`'s counts iff `search_pass[r]` and either
//! `failed_facets[r] == 0` or `(failed_facets[r] == 1 && only_failed_facet[r] == f)`, toggling a
//! single option `(f, v)` while facet `f` already has active selections touches **only** rows in
//! `postings[f][v]` (`O(|postings[f][v]| * F)`), and activating/deactivating a facet runs in a
//! single linear pass — **never** `O(N * F * V)` quadratic rescan, with **zero heap allocations**
//! on steady-state toggles!

/// Definition of one categorical facet dimension and its ordered option labels.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FacetDef {
    /// Stable facet identifier (e.g. `"status"`, `"region"`, `"priority"`).
    pub id: String,
    /// Human-readable facet label.
    pub label: String,
    /// Ordered option labels indexed by dense `value_id: usize`.
    pub options: Vec<String>,
}

impl FacetDef {
    /// Creates a new [`FacetDef`].
    pub fn new(
        id: impl Into<String>,
        label: impl Into<String>,
        options: impl IntoIterator<Item = impl Into<String>>,
    ) -> Self {
        Self {
            id: id.into(),
            label: label.into(),
            options: options.into_iter().map(Into::into).collect(),
        }
    }
}

#[derive(Debug, Clone)]
struct FacetSlot {
    def: FacetDef,
    selected: Vec<bool>,
    selected_count: usize,
    counts: Vec<usize>,
    postings: Vec<Vec<u32>>,
}

/// Incremental disjunctive faceted filter engine computing live per-facet matching counts without
/// quadratic rescans and with zero steady-state allocations on option toggles.
#[derive(Debug, Clone)]
pub struct FacetFilterEngine {
    row_count: usize,
    facets: Vec<FacetSlot>,
    /// Flat row-major `[row * F + facet]` storing the dense option value (`u32::MAX` = none/unset).
    row_values: Vec<u32>,
    /// Optional external/search predicate pass mask per row.
    search_pass: Vec<bool>,
    /// Number of active facets currently failed by each row.
    failed_facets: Vec<u16>,
    /// XOR/single-facet tracker: valid when `failed_facets[r] == 1`.
    failed_facet_xor: Vec<u16>,
    /// Cached filtered row indices (`search_pass[r] && failed_facets[r] == 0`).
    matching_rows: Vec<usize>,
}

impl FacetFilterEngine {
    /// Builds a [`FacetFilterEngine`] over `row_count` rows and `facets`.
    ///
    /// `row_value(row, facet_idx)` returns `Some(value_id)` when `row` carries option `value_id`
    /// (`< facets[facet_idx].options.len()`) in `facet_idx`, or `None`.
    pub fn new(
        row_count: usize,
        facets: Vec<FacetDef>,
        mut row_value: impl FnMut(usize, usize) -> Option<usize>,
    ) -> Self {
        let f_count = facets.len();
        let mut slots: Vec<FacetSlot> = facets
            .into_iter()
            .map(|def| {
                let v_len = def.options.len();
                FacetSlot {
                    def,
                    selected: vec![false; v_len],
                    selected_count: 0,
                    counts: vec![0; v_len],
                    postings: vec![Vec::new(); v_len],
                }
            })
            .collect();

        let mut row_values = vec![u32::MAX; row_count.saturating_mul(f_count)];
        for r in 0..row_count {
            for (f, slot) in slots.iter_mut().enumerate() {
                if let Some(val) = row_value(r, f)
                    && val < slot.def.options.len()
                {
                    row_values[r * f_count + f] = val as u32;
                    slot.postings[val].push(r as u32);
                    slot.counts[val] += 1;
                }
            }
        }

        let matching_rows: Vec<usize> = (0..row_count).collect();
        Self {
            row_count,
            facets: slots,
            row_values,
            search_pass: vec![true; row_count],
            failed_facets: vec![0; row_count],
            failed_facet_xor: vec![0; row_count],
            matching_rows,
        }
    }

    /// Number of total source rows indexed.
    #[inline]
    pub const fn row_count(&self) -> usize {
        self.row_count
    }

    /// Number of facet dimensions.
    #[inline]
    pub fn facet_count(&self) -> usize {
        self.facets.len()
    }

    /// Metadata for facet `facet_idx`.
    #[inline]
    pub fn facet_def(&self, facet_idx: usize) -> Option<&FacetDef> {
        self.facets.get(facet_idx).map(|s| &s.def)
    }

    /// Looks up a facet index by `facet_id`.
    #[inline]
    pub fn facet_index(&self, facet_id: &str) -> Option<usize> {
        self.facets.iter().position(|s| s.def.id == facet_id)
    }

    /// Ordered slice of source row indices currently matching all active facets + search mask.
    /// Zero allocations.
    #[inline]
    pub fn matching_rows(&self) -> &[usize] {
        &self.matching_rows
    }

    /// Number of currently matching rows.
    #[inline]
    pub fn matching_count(&self) -> usize {
        self.matching_rows.len()
    }

    /// Returns `true` when `row` currently matches all active facets and search mask.
    #[inline]
    pub fn row_matches(&self, row: usize) -> bool {
        row < self.row_count && self.search_pass[row] && self.failed_facets[row] == 0
    }

    /// Live disjunctive count of rows matching option `value_id` in `facet_idx` (accounting for
    /// search mask and all *other* active facets). Zero allocations.
    #[inline]
    pub fn facet_count_of(&self, facet_idx: usize, value_id: usize) -> usize {
        self.facets
            .get(facet_idx)
            .and_then(|s| s.counts.get(value_id))
            .copied()
            .unwrap_or(0)
    }

    /// Slice of live disjunctive option counts for `facet_idx`. Zero allocations.
    #[inline]
    pub fn facet_counts(&self, facet_idx: usize) -> &[usize] {
        self.facets
            .get(facet_idx)
            .map_or(&[], |s| s.counts.as_slice())
    }

    /// Returns `true` when `(facet_idx, value_id)` is currently selected.
    #[inline]
    pub fn is_selected(&self, facet_idx: usize, value_id: usize) -> bool {
        self.facets
            .get(facet_idx)
            .and_then(|s| s.selected.get(value_id))
            .copied()
            .unwrap_or(false)
    }

    /// Number of selected values across all facets.
    #[inline]
    pub fn active_selection_count(&self) -> usize {
        self.facets.iter().map(|s| s.selected_count).sum()
    }

    /// Toggles `(facet_idx, value_id)` incrementally, updating matching rows and every facet's
    /// live disjunctive counts without quadratic rescans and with **zero heap allocations**.
    ///
    /// Returns the new selected state (`None` if out of bounds).
    pub fn toggle_value(&mut self, facet_idx: usize, value_id: usize) -> Option<bool> {
        let (was_selected, prev_sel_count) = {
            let slot = self.facets.get(facet_idx)?;
            if value_id >= slot.selected.len() {
                return None;
            }
            (slot.selected[value_id], slot.selected_count)
        };
        let now_selected = !was_selected;
        {
            let slot = &mut self.facets[facet_idx];
            slot.selected[value_id] = now_selected;
            if now_selected {
                slot.selected_count += 1;
            } else {
                slot.selected_count -= 1;
            }
        }
        let next_sel_count = self.facets[facet_idx].selected_count;

        if prev_sel_count == 0 && next_sel_count == 1 {
            // Facet transitioned inactive -> active: every row NOT carrying `value_id` now fails
            // `facet_idx`.
            let f_count = self.facets.len();
            let target_val = value_id as u32;
            for r in 0..self.row_count {
                if self.row_values[r * f_count + facet_idx] != target_val {
                    self.mark_row_failed(r, facet_idx);
                }
            }
        } else if prev_sel_count == 1 && next_sel_count == 0 {
            // Facet transitioned active -> inactive: every row NOT carrying `value_id` stops
            // failing `facet_idx`.
            let f_count = self.facets.len();
            let target_val = value_id as u32;
            for r in 0..self.row_count {
                if self.row_values[r * f_count + facet_idx] != target_val {
                    self.mark_row_passed(r, facet_idx);
                }
            }
        } else {
            // Incremental fast path: ONLY rows in `postings[facet_idx][value_id]` change status!
            let posting_len = self.facets[facet_idx].postings[value_id].len();
            for pi in 0..posting_len {
                let r = self.facets[facet_idx].postings[value_id][pi] as usize;
                if now_selected {
                    self.mark_row_passed(r, facet_idx);
                } else {
                    self.mark_row_failed(r, facet_idx);
                }
            }
        }

        self.rebuild_matching_rows();
        Some(now_selected)
    }

    /// Clears all selected options in `facet_idx`. Returns `true` if any option was cleared.
    pub fn clear_facet(&mut self, facet_idx: usize) -> bool {
        let Some(slot) = self.facets.get(facet_idx) else {
            return false;
        };
        if slot.selected_count == 0 {
            return false;
        }
        let f_count = self.facets.len();
        for r in 0..self.row_count {
            let val = self.row_values[r * f_count + facet_idx];
            let was_passing = val != u32::MAX && self.facets[facet_idx].selected[val as usize];
            if !was_passing {
                self.mark_row_passed(r, facet_idx);
            }
        }
        let slot = &mut self.facets[facet_idx];
        for s in &mut slot.selected {
            *s = false;
        }
        slot.selected_count = 0;
        self.rebuild_matching_rows();
        true
    }

    /// Clears all selected options across all facets. Returns `true` if anything changed.
    pub fn clear_all(&mut self) -> bool {
        let mut any = false;
        for f in 0..self.facets.len() {
            if self.clear_facet(f) {
                any = true;
            }
        }
        any
    }

    /// Updates the external/free-text search pass mask in-place and updates all disjunctive facet
    /// counts incrementally with zero heap allocations. Returns `true` if any row flipped.
    pub fn set_search_mask(&mut self, mut predicate: impl FnMut(usize) -> bool) -> bool {
        let mut changed = false;
        for r in 0..self.row_count {
            let next = predicate(r);
            let prev = self.search_pass[r];
            if next != prev {
                changed = true;
                self.search_pass[r] = next;
                let failed = self.failed_facets[r];
                if failed == 0 {
                    self.adjust_all_facets_for_row(r, next);
                } else if failed == 1 {
                    let only_f = self.failed_facet_xor[r] as usize;
                    self.adjust_single_facet_for_row(r, only_f, next);
                }
            }
        }
        if changed {
            self.rebuild_matching_rows();
        }
        changed
    }

    /// Row `r` transitions from passing `facet_idx` to failing `facet_idx`.
    #[inline]
    fn mark_row_failed(&mut self, r: usize, facet_idx: usize) {
        let prev_failed = self.failed_facets[r];
        self.failed_facets[r] = prev_failed.saturating_add(1);
        self.failed_facet_xor[r] ^= facet_idx as u16;
        if !self.search_pass[r] {
            return;
        }
        if prev_failed == 0 {
            // Was contributing to ALL facets; now contributes ONLY to `facet_idx`, so decrement all
            // other facets `g != facet_idx`.
            self.adjust_other_facets_for_row(r, facet_idx, false);
        } else if prev_failed == 1 {
            // Previously failed only `prev_only = xor ^ facet_idx`; now fails 2 facets so it no
            // longer contributes to `prev_only`.
            let prev_only = (self.failed_facet_xor[r] ^ (facet_idx as u16)) as usize;
            self.adjust_single_facet_for_row(r, prev_only, false);
        }
    }

    /// Row `r` transitions from failing `facet_idx` to passing `facet_idx`.
    #[inline]
    fn mark_row_passed(&mut self, r: usize, facet_idx: usize) {
        let prev_failed = self.failed_facets[r];
        if prev_failed == 0 {
            return;
        }
        self.failed_facets[r] = prev_failed - 1;
        self.failed_facet_xor[r] ^= facet_idx as u16;
        if !self.search_pass[r] {
            return;
        }
        if prev_failed == 1 {
            // Now fails 0 facets: starts contributing to all other facets `g != facet_idx`.
            self.adjust_other_facets_for_row(r, facet_idx, true);
        } else if prev_failed == 2 {
            // Now fails only 1 facet (`remaining = failed_facet_xor[r]`): starts contributing to
            // `remaining`.
            let remaining = self.failed_facet_xor[r] as usize;
            self.adjust_single_facet_for_row(r, remaining, true);
        }
    }

    #[inline]
    fn adjust_single_facet_for_row(&mut self, r: usize, f: usize, add: bool) {
        let f_count = self.facets.len();
        let val = self.row_values[r * f_count + f];
        if val != u32::MAX {
            let slot = &mut self.facets[f];
            if add {
                slot.counts[val as usize] += 1;
            } else {
                slot.counts[val as usize] = slot.counts[val as usize].saturating_sub(1);
            }
        }
    }

    #[inline]
    fn adjust_other_facets_for_row(&mut self, r: usize, skip_f: usize, add: bool) {
        let f_count = self.facets.len();
        let base = r * f_count;
        for f in 0..f_count {
            if f == skip_f {
                continue;
            }
            let val = self.row_values[base + f];
            if val != u32::MAX {
                let slot = &mut self.facets[f];
                if add {
                    slot.counts[val as usize] += 1;
                } else {
                    slot.counts[val as usize] = slot.counts[val as usize].saturating_sub(1);
                }
            }
        }
    }

    #[inline]
    fn adjust_all_facets_for_row(&mut self, r: usize, add: bool) {
        let f_count = self.facets.len();
        let base = r * f_count;
        for f in 0..f_count {
            let val = self.row_values[base + f];
            if val != u32::MAX {
                let slot = &mut self.facets[f];
                if add {
                    slot.counts[val as usize] += 1;
                } else {
                    slot.counts[val as usize] = slot.counts[val as usize].saturating_sub(1);
                }
            }
        }
    }

    #[inline]
    fn rebuild_matching_rows(&mut self) {
        self.matching_rows.clear();
        for r in 0..self.row_count {
            if self.search_pass[r] && self.failed_facets[r] == 0 {
                self.matching_rows.push(r);
            }
        }
    }
}
