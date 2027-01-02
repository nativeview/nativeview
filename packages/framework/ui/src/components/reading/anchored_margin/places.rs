//! Where the notes of a margin stand, from what was measured.

use nativeview_abi::num::finite_non_neg_f32;

/// Pure layout input for one entry inside [`resolve_margin_positions`].
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct MarginAnchorItem {
    /// Target block's top offset in content coordinates (dp). Use `f32::NAN` (or any non-finite
    /// value) for unanchored entries that should flow sequentially below preceding entries.
    pub anchor_y: f32,
    /// Measured (or estimated) height of this margin entry in dp.
    pub height: f32,
    /// Whether this entry belongs to the currently active/selected block.
    pub active: bool,
}

/// Resolved vertical placement computed by [`resolve_margin_positions`].
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ResolvedMarginItem {
    /// Resolved top offset in dp inside the margin content container (`>= 0.0`).
    pub top: f32,
    /// Sanitized height in dp (`>= 0.0`).
    pub height: f32,
}

/// Resolves non-overlapping vertical positions for `items` into `out` and returns the total
/// required margin content height in dp.
///
/// - Every entry stands at its anchor, or directly below the previous entry where that one reaches
///   further down. Entries without an anchor (`!anchor_y.is_finite()`) always stand below the
///   previous entry, or at the top when they are the first.
/// - The first anchored entry marked `active` stands exactly at its anchor whenever the entries
///   before it fit above. Those move up for it, each only as far as it has to. When they do not
///   fit, they stand close together from the top and the active entry follows them.
/// - Nothing overlaps, and nothing stands above `0.0`.
pub fn resolve_margin_positions(
    items: &[MarginAnchorItem],
    min_gap_px: f32,
    out: &mut Vec<ResolvedMarginItem>,
) -> f32 {
    out.clear();
    out.reserve(items.len());
    let gap = finite_non_neg_f32(min_gap_px);
    let active = items.iter().position(|it| it.active && it.anchor_y.is_finite());

    // `free` is where the next entry may begin, `packed` where it would if all stood close together.
    let (mut free, mut packed) = (0.0f32, 0.0f32);
    for (i, it) in items.iter().enumerate() {
        let height = finite_non_neg_f32(it.height);
        let anchor = finite_non_neg_f32(it.anchor_y);
        let top = if active == Some(i) { anchor.max(packed) } else { anchor.max(free) };
        out.push(ResolvedMarginItem { top, height });
        free = top + height + gap;
        packed += height + gap;
    }
    if let Some(active) = active {
        // No entry ends up above 0: the active one has room for all of them above it.
        let mut limit = out[active].top;
        for item in out[..active].iter_mut().rev() {
            limit = (limit - gap - item.height).max(0.0);
            if item.top <= limit {
                break;
            }
            item.top = limit;
        }
    }
    out.last().map_or(0.0, |last| last.top + last.height)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn resolves_downward_collisions_with_min_gap() {
        let items = [
            MarginAnchorItem { anchor_y: 100.0, height: 80.0, active: false },
            MarginAnchorItem { anchor_y: 130.0, height: 60.0, active: false },
            MarginAnchorItem { anchor_y: 400.0, height: 50.0, active: false },
        ];
        let mut out = Vec::new();
        let total = resolve_margin_positions(&items, 8.0, &mut out);
        assert_eq!(out[0].top, 100.0);
        assert_eq!(out[1].top, 188.0);
        assert_eq!(out[2].top, 400.0);
        assert_eq!(total, 450.0);
    }

    #[test]
    fn active_entry_pins_at_anchor_and_packs_earlier_upward_without_overlap() {
        let items = [
            MarginAnchorItem { anchor_y: 100.0, height: 120.0, active: false },
            MarginAnchorItem { anchor_y: 150.0, height: 80.0, active: true },
            MarginAnchorItem { anchor_y: 180.0, height: 40.0, active: false },
        ];
        let mut out = Vec::new();
        let total = resolve_margin_positions(&items, 8.0, &mut out);
        assert_eq!(out[0].top, 22.0);
        assert_eq!(out[1].top, 150.0);
        assert_eq!(out[2].top, 238.0);
        assert_eq!(total, 278.0);
    }

    #[test]
    fn upward_packing_clamps_to_zero_and_cascades_downward() {
        let items = [
            MarginAnchorItem { anchor_y: 10.0, height: 120.0, active: false },
            MarginAnchorItem { anchor_y: 80.0, height: 60.0, active: true },
        ];
        let mut out = Vec::new();
        let total = resolve_margin_positions(&items, 8.0, &mut out);
        assert_eq!(out[0].top, 0.0);
        assert_eq!(out[1].top, 128.0);
        assert_eq!(total, 188.0);
    }

    #[test]
    fn unanchored_entries_stack_sequentially_without_gaps_or_overlap() {
        let items = [
            MarginAnchorItem { anchor_y: f32::NAN, height: 40.0, active: false },
            MarginAnchorItem { anchor_y: f32::NAN, height: 60.0, active: false },
            MarginAnchorItem { anchor_y: f32::NAN, height: 50.0, active: false },
        ];
        let mut out = Vec::new();
        let total = resolve_margin_positions(&items, 8.0, &mut out);
        assert_eq!(out[0].top, 0.0);
        assert_eq!(out[1].top, 48.0);
        assert_eq!(out[2].top, 116.0);
        assert_eq!(total, 166.0);
    }

    #[test]
    fn mixed_anchored_and_unanchored_entries_keep_all_items_non_overlapping() {
        let items = [
            MarginAnchorItem { anchor_y: 100.0, height: 40.0, active: false },
            MarginAnchorItem { anchor_y: f32::NAN, height: 30.0, active: false },
            MarginAnchorItem { anchor_y: 300.0, height: 50.0, active: false },
        ];
        let mut out = Vec::new();
        let total = resolve_margin_positions(&items, 8.0, &mut out);
        assert_eq!(out[0].top, 100.0);
        assert_eq!(out[1].top, 148.0);
        assert_eq!(out[2].top, 300.0);
        assert_eq!(total, 350.0);
    }

    fn margin(rows: &[(f32, f32)], active: Option<usize>) -> Vec<MarginAnchorItem> {
        let row = |(i, &(anchor_y, height))| MarginAnchorItem { anchor_y, height, active: active == Some(i) };
        rows.iter().enumerate().map(row).collect()
    }

    fn tops(rows: &[(f32, f32)], active: Option<usize>) -> Vec<f32> {
        let mut out = Vec::new();
        resolve_margin_positions(&margin(rows, active), 8.0, &mut out);
        out.iter().map(|item| item.top).collect()
    }

    #[test]
    fn the_active_entry_keeps_its_place_and_the_ones_before_it_move_no_further_than_needed() {
        let rows = [(74.0, 76.0), (143.0, 103.0), (148.0, 45.0), (256.0, 8.0)];
        assert_eq!(tops(&rows, None), [74.0, 158.0, 269.0, 322.0]);
        assert_eq!(tops(&rows, Some(3)), [8.0, 92.0, 203.0, 256.0]);
    }

    #[test]
    fn an_entry_without_an_anchor_stays_below_the_one_before_it_when_a_later_one_is_active() {
        let rows = [(100.0, 40.0), (f32::NAN, 30.0), (1_000.0, 50.0)];
        assert_eq!(tops(&rows, Some(2)), tops(&rows, None));
    }

    #[test]
    fn random_margins_never_overlap_and_the_active_entry_keeps_its_place_when_it_can() {
        let mut state = 0x9E37_79B9_7F4A_7C15_u64;
        let mut below = |end: u32| {
            state ^= state << 13;
            state ^= state >> 7;
            state ^= state << 17;
            (state >> 32) as u32 % end
        };
        for round in 0..50_000 {
            let count = 1 + below(12) as usize;
            let room = 1 + below(1_500);
            // Whole pixels, so that sums are exact. Anchors are not always in order.
            let mut rows: Vec<(f32, f32)> = (0..count).map(|_| (below(room) as f32, below(140) as f32)).collect();
            if below(4) != 0 {
                rows.sort_by(|a, b| a.0.total_cmp(&b.0));
            }
            for row in &mut rows {
                match below(12) {
                    0 => row.0 = f32::NAN,
                    1 => row.0 = -row.0,
                    _ => {}
                }
            }
            let gap = below(20) as f32;
            let active = below(count as u32) as usize;
            let solve = |active| {
                let mut out = Vec::new();
                let total = resolve_margin_positions(&margin(&rows, active), gap, &mut out);
                assert_eq!(total, out[count - 1].top + out[count - 1].height);
                out
            };
            let (rest, got) = (solve(None), solve(Some(active)));
            let case = format!("round {round}, gap {gap}, active {active}: {rows:?} -> {got:?}");
            for out in [&rest, &got] {
                assert!(out[0].top >= 0.0, "{case}");
                assert!(out.windows(2).all(|w| w[1].top >= w[0].top + w[0].height + gap), "{case}");
            }
            if !rows[active].0.is_finite() {
                assert_eq!(rest, got, "{case}");
                continue;
            }
            let needed: f32 = rows[..active].iter().map(|row| row.1 + gap).sum();
            let anchor = rows[active].0.max(0.0);
            assert_eq!(got[active].top, anchor.max(needed), "{case}");
            // Before it: only up, and only an entry that the next one pushes.
            for (pair, rest) in got[..=active].windows(2).zip(&rest) {
                let pushed = pair[1].top - gap - pair[0].height;
                assert_eq!(pair[0].top, rest.top.min(pushed), "{case}");
            }
        }
    }
}
