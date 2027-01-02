//! Searches along one column of a [`MasonryLayout`], for keyboard navigation.

use crate::layout::masonry::MasonryLayout;
use crate::px::Px16Sum;

impl MasonryLayout {
    pub(super) fn find_nearest_in_column(
        &self,
        target_col: usize,
        target_mid: Px16Sum,
    ) -> Option<usize> {
        let mut best: Option<(usize, u64)> = None;
        let check_col = |col: usize, best: &mut Option<(usize, u64)>| {
            let entries = &self.col_entries[col];
            if entries.is_empty() {
                return;
            }
            let pos = entries.partition_point(|e| e.main_end <= target_mid);
            // Walk backward from `pos` until finding the first entry covering `target_col`
            // (or until distance can no longer improve on `best`).
            let mut back = pos;
            while back > 0 {
                back -= 1;
                let e = entries[back];
                if let Some((_, best_dist)) = *best
                    && e.main_end < target_mid
                    && target_mid.saturating_sub(e.main_end).raw() >= best_dist
                {
                    break;
                }
                let idx = e.item_index as usize;
                let rect = self.placements[idx];
                let c0 = rect.col_start as usize;
                let c1 = c0 + rect.col_span as usize;
                if target_col >= c0 && target_col < c1 {
                    let mid = e
                        .main_start
                        .saturating_add(Px16Sum(u64::from(rect.main_size_px16.raw()) / 2));
                    let dist = mid.abs_diff(target_mid).raw();
                    if best.is_none_or(|(_, d)| dist < d) {
                        *best = Some((idx, dist));
                    }
                    break;
                }
            }

            // Walk forward from `pos` until finding the first entry covering `target_col`
            // (or until distance can no longer improve on `best`).
            for e in &entries[pos..] {
                if let Some((_, best_dist)) = *best
                    && e.main_start > target_mid
                    && e.main_start.saturating_sub(target_mid).raw() >= best_dist
                {
                    break;
                }
                let idx = e.item_index as usize;
                let rect = self.placements[idx];
                let c0 = rect.col_start as usize;
                let c1 = c0 + rect.col_span as usize;
                if target_col >= c0 && target_col < c1 {
                    let mid = e.main_start.saturating_add(Px16Sum(
                        u64::from(rect.main_size_px16.raw()) / 2,
                    ));
                    let dist = mid.abs_diff(target_mid).raw();
                    if best.is_none_or(|(_, d)| dist < d) {
                        *best = Some((idx, dist));
                    }
                    break;
                }
            }
        };

        check_col(target_col, &mut best);
        if self.has_multi_span {
            for c in 0..target_col {
                check_col(c, &mut best);
            }
        }
        best.map(|(idx, _)| idx)
    }

    pub(super) fn find_prev_in_column(&self, cur_idx: usize, cur_col: usize) -> Option<usize> {
        let cur_rect = self.placements[cur_idx];
        let mut best: Option<(usize, Px16Sum)> = None;
        let consider_col = |col: usize, best: &mut Option<(usize, Px16Sum)>| {
            let entries = &self.col_entries[col];
            if entries.is_empty() {
                return;
            }
            let pos = entries.partition_point(|e| e.main_end <= cur_rect.main_offset_px16);
            let mut back = pos;
            while back > 0 {
                back -= 1;
                let e = entries[back];
                if let Some((_, best_end)) = *best
                    && e.main_end <= best_end
                {
                    break;
                }
                let idx = e.item_index as usize;
                if idx == cur_idx {
                    continue;
                }
                let rect = self.placements[idx];
                let c0 = rect.col_start as usize;
                let c1 = c0 + rect.col_span as usize;
                if cur_col >= c0 && cur_col < c1 {
                    if best.is_none_or(|(_, end)| e.main_end > end) {
                        *best = Some((idx, e.main_end));
                    }
                    break;
                }
            }
        };

        consider_col(cur_col, &mut best);
        if self.has_multi_span {
            for c in 0..cur_col {
                consider_col(c, &mut best);
            }
        }
        Some(best.map_or(cur_idx, |(idx, _)| idx))
    }

    pub(super) fn find_next_in_column(&self, cur_idx: usize, cur_col: usize) -> Option<usize> {
        let cur_rect = self.placements[cur_idx];
        let cur_end = cur_rect.main_end_px16();
        let mut best: Option<(usize, Px16Sum)> = None;
        let consider_col = |col: usize, best: &mut Option<(usize, Px16Sum)>| {
            let entries = &self.col_entries[col];
            if entries.is_empty() {
                return;
            }
            let pos = entries.partition_point(|e| e.main_start < cur_end);
            for e in &entries[pos..] {
                if let Some((_, best_start)) = *best
                    && e.main_start >= best_start
                {
                    break;
                }
                let idx = e.item_index as usize;
                if idx == cur_idx {
                    continue;
                }
                let rect = self.placements[idx];
                let c0 = rect.col_start as usize;
                let c1 = c0 + rect.col_span as usize;
                if cur_col >= c0 && cur_col < c1 {
                    if best.is_none_or(|(_, st)| e.main_start < st) {
                        *best = Some((idx, e.main_start));
                    }
                    break;
                }
            }
        };

        consider_col(cur_col, &mut best);
        if self.has_multi_span {
            for c in 0..cur_col {
                consider_col(c, &mut best);
            }
        }
        Some(best.map_or(cur_idx, |(idx, _)| idx))
    }
}
