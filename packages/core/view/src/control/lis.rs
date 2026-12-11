//! Zero-allocation O(K log K) Longest Increasing Subsequence (LIS) anchor solver for keyed list
//! reconciliation ([`super::list::For`], [`super::list::ForKeyed`]).

/// Reusable scratch buffers for computing the exact LIS anchor set over matched old row indices
/// with zero steady-state heap allocations.
#[derive(Default)]
pub(super) struct LisScratch {
    /// `tails_val[len - 1]` = smallest ending `old_idx` of an increasing subsequence of length `len`.
    tails_val: Vec<usize>,
    /// `tails_pos[len - 1]` = position in `new_to_old` corresponding to `tails_val[len - 1]`.
    tails_pos: Vec<usize>,
    /// Predecessor position in `new_to_old` (`usize::MAX` for subsequence starts).
    prev: Vec<usize>,
    /// `in_lis[pos] == true` iff `pos` is an anchored LIS element that stays in relative order.
    in_lis: Vec<bool>,
}

impl LisScratch {
    /// Computes the Longest Increasing Subsequence over matched old indices in `new_to_old`
    /// (skipping `usize::MAX` sentinels for newly inserted items).
    ///
    /// Returns the number of anchored elements (`lis_len`). Every anchored position has
    /// `self.is_anchor(pos) == true`, and the minimal number of row moves required is
    /// `matched_count - lis_len`.
    pub(super) fn compute(&mut self, new_to_old: &[usize]) -> usize {
        let n = new_to_old.len();
        self.tails_val.clear();
        self.tails_pos.clear();
        self.prev.clear();
        self.prev.resize(n, usize::MAX);
        self.in_lis.clear();
        self.in_lis.resize(n, false);

        for (pos, &old_idx) in new_to_old.iter().enumerate() {
            if old_idx == usize::MAX {
                continue;
            }
            // Matched old indices are strictly unique because duplicate keys are deduplicated.
            let slot = self.tails_val.partition_point(|&v| v < old_idx);
            if slot > 0 {
                self.prev[pos] = self.tails_pos[slot - 1];
            }
            if slot == self.tails_val.len() {
                self.tails_val.push(old_idx);
                self.tails_pos.push(pos);
            } else {
                self.tails_val[slot] = old_idx;
                self.tails_pos[slot] = pos;
            }
        }

        let lis_len = self.tails_pos.len();
        if let Some(&last_pos) = self.tails_pos.last() {
            let mut cur = last_pos;
            while cur != usize::MAX {
                self.in_lis[cur] = true;
                cur = self.prev[cur];
            }
        }
        lis_len
    }

    /// Returns `true` when `pos` belongs to the computed LIS anchor set.
    #[inline]
    #[allow(dead_code)]
    pub(super) fn is_anchor(&self, pos: usize) -> bool {
        self.in_lis.get(pos).copied().unwrap_or(false)
    }
}

#[cfg(test)]
mod tests {
    use super::LisScratch;

    fn assert_valid_lis(new_to_old: &[usize], scratch: &LisScratch, expected_len: usize) {
        let mut anchors = Vec::new();
        for (pos, &old_idx) in new_to_old.iter().enumerate() {
            if scratch.is_anchor(pos) {
                assert_ne!(old_idx, usize::MAX, "new item cannot be an anchor");
                anchors.push(old_idx);
            }
        }
        assert_eq!(anchors.len(), expected_len);
        for w in anchors.windows(2) {
            assert!(w[0] < w[1], "anchors must be strictly increasing: {anchors:?}");
        }
    }

    #[test]
    fn lis_handles_empty_all_new_sorted_reversed_and_single_moves() {
        let mut scratch = LisScratch::default();

        // Empty
        assert_eq!(scratch.compute(&[]), 0);
        assert_valid_lis(&[], &scratch, 0);

        // All new
        let all_new = [usize::MAX, usize::MAX, usize::MAX];
        assert_eq!(scratch.compute(&all_new), 0);
        assert_valid_lis(&all_new, &scratch, 0);

        // Already sorted
        let sorted = [0, 1, 2, 3, 4];
        assert_eq!(scratch.compute(&sorted), 5);
        assert_valid_lis(&sorted, &scratch, 5);

        // Strictly reversed: LIS length is 1
        let reversed = [4, 3, 2, 1, 0];
        assert_eq!(scratch.compute(&reversed), 1);
        assert_valid_lis(&reversed, &scratch, 1);

        // Single element moved from front to end: 4 of 5 stay anchored (only 1 move!)
        let move_front_to_end = [1, 2, 3, 4, 0];
        assert_eq!(scratch.compute(&move_front_to_end), 4);
        assert_valid_lis(&move_front_to_end, &scratch, 4);
        assert!(!scratch.is_anchor(4));

        // Single element moved from end to front: 4 of 5 stay anchored (only 1 move!)
        let move_end_to_front = [4, 0, 1, 2, 3];
        assert_eq!(scratch.compute(&move_end_to_front), 4);
        assert_valid_lis(&move_end_to_front, &scratch, 4);
        assert!(!scratch.is_anchor(0));

        // Interleaved inserts + deletes + moves
        let mixed = [usize::MAX, 2, 0, usize::MAX, 3, 1, 5, 6];
        // Best increasing subsequence: [2, 3, 5, 6] or [0, 1, 5, 6] (len 4)
        assert_eq!(scratch.compute(&mixed), 4);
        assert_valid_lis(&mixed, &scratch, 4);
    }
}
