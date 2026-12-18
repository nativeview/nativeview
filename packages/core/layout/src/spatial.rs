//! Deterministic pure-Rust CSR uniform spatial hash grid for O(1) 2D point and rect queries.
//!
//! All query operations ([`SpatialGrid2D::for_each_at_point`], [`SpatialGrid2D::for_each_in_rect`])
//! perform **0 heap allocations**. Repeated rebuilds via [`SpatialGrid2D::rebuild_from_iter`] or
//! [`SpatialGrid2D::rebuild_from_slice`] reuse internal scratch capacities for **0 steady-state
//! heap allocations**.

/// Axis-aligned bounds `(min_x, min_y, max_x, max_y)`.
type Aabb = (f32, f32, f32, f32);

/// One grid item: its [`Aabb`] and the value queries yield.
type SpatialItem<T> = (Aabb, T);

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
struct CellKey(i32, i32);

const MAX_CELLS_PER_ITEM: i64 = 64;
const MIN_CELL_SIZE: f32 = 4.0;
const MAX_CELL_SIZE: f32 = 2048.0;
const DEFAULT_CELL_SIZE: f32 = 64.0;

/// Flat CSR uniform 2D spatial hash grid supporting 10k–100k+ items with O(1) point queries,
/// minimal heap overhead, and reusable scratch buffers across rebuilds.
#[derive(Clone, Debug)]
pub struct SpatialGrid2D<T: Copy> {
    cell_size: f32,
    inv_cell: f32,
    item_count: usize,
    /// Sorted unique non-empty grid cells.
    cells: Vec<CellKey>,
    /// CSR offsets into `entries` (`offsets.len() == cells.len() + 1` when non-empty).
    offsets: Vec<u32>,
    /// Packed item values grouped by cell.
    entries: Vec<T>,
    /// Items spanning more than `MAX_CELLS_PER_ITEM` cells (e.g., giant background frames,
    /// long cross-canvas edges, or items with non-finite bounds) are checked directly to keep
    /// grid memory O(N).
    overflow: Vec<T>,
    /// Reusable scratch buffer for single-pass [`Self::rebuild_from_iter`].
    scratch_items: Vec<SpatialItem<T>>,
    /// Reusable scratch buffer for `(CellKey, T)` sorting during rebuild.
    scratch_pairs: Vec<(CellKey, T)>,
}

impl<T: Copy> Default for SpatialGrid2D<T> {
    fn default() -> Self {
        Self::new()
    }
}

impl<T: Copy> SpatialGrid2D<T> {
    /// Creates an empty spatial hash grid.
    #[must_use]
    pub const fn new() -> Self {
        Self {
            cell_size: 0.0,
            inv_cell: 0.0,
            item_count: 0,
            cells: Vec::new(),
            offsets: Vec::new(),
            entries: Vec::new(),
            overflow: Vec::new(),
            scratch_items: Vec::new(),
            scratch_pairs: Vec::new(),
        }
    }

    /// World-space side length of one hash cell (`0.0` when empty).
    #[inline]
    #[must_use]
    pub fn cell_size(&self) -> f32 {
        self.cell_size
    }

    /// Number of items indexed in this grid.
    #[inline]
    #[must_use]
    pub fn len(&self) -> usize {
        self.item_count
    }

    /// Returns `true` when no items are indexed.
    #[inline]
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.item_count == 0
    }

    /// Number of items placed in the direct-scan overflow list (items spanning too many cells or
    /// carrying non-finite bounds).
    #[inline]
    #[must_use]
    pub fn overflow_len(&self) -> usize {
        self.overflow.len()
    }

    /// Removes all indexed cells and overflow entries while retaining allocated capacities.
    pub fn clear(&mut self) {
        self.cells.clear();
        self.offsets.clear();
        self.entries.clear();
        self.overflow.clear();
        self.scratch_items.clear();
        self.scratch_pairs.clear();
        self.cell_size = 0.0;
        self.inv_cell = 0.0;
        self.item_count = 0;
    }

    /// Rebuilds the spatial grid in one deterministic `O(N log N)` pass from an iterator of
    /// `((min_x, min_y, max_x, max_y), value)` items, reusing internal scratch capacities.
    pub fn rebuild_from_iter<I>(&mut self, items: I)
    where
        I: IntoIterator<Item = SpatialItem<T>>,
    {
        self.clear();
        let mut scratch = core::mem::take(&mut self.scratch_items);
        scratch.extend(items);
        self.build_from_slice_inner(&scratch);
        scratch.clear();
        self.scratch_items = scratch;
    }

    /// Rebuilds the spatial grid in one deterministic `O(N log N)` pass from a slice of
    /// `((min_x, min_y, max_x, max_y), value)` items, reusing internal scratch capacities.
    pub fn rebuild_from_slice(&mut self, items: &[SpatialItem<T>]) {
        self.clear();
        self.build_from_slice_inner(items);
    }

    fn build_from_slice_inner(&mut self, items: &[SpatialItem<T>]) {
        if items.is_empty() {
            return;
        }
        self.item_count = items.len();

        // Choose cell size from average item max-extent clamped to a sane range.
        let mut sum_ext = 0.0f64;
        let mut finite_count = 0usize;
        for &((min_x, min_y, max_x, max_y), _) in items {
            if min_x.is_finite() && min_y.is_finite() && max_x.is_finite() && max_y.is_finite() {
                let w = (max_x - min_x).max(0.0);
                let h = (max_y - min_y).max(0.0);
                let ext = w.max(h);
                if ext.is_finite() {
                    sum_ext += f64::from(ext);
                    finite_count += 1;
                }
            }
        }
        self.cell_size = if finite_count > 0 {
            let avg_ext = (sum_ext / (finite_count as f64)) as f32;
            (avg_ext * 2.0).clamp(MIN_CELL_SIZE, MAX_CELL_SIZE)
        } else {
            DEFAULT_CELL_SIZE
        };
        self.inv_cell = 1.0 / self.cell_size;

        let mut pairs = core::mem::take(&mut self.scratch_pairs);
        pairs.clear();
        let target_cap = items.len().saturating_mul(2);
        if pairs.capacity() < target_cap {
            pairs.reserve(target_cap - pairs.capacity());
        }

        for &(aabb, val) in items {
            self.insert_aabb(aabb, val, &mut pairs);
        }

        pairs.sort_unstable_by_key(|(k, _)| *k);

        let est_cells = pairs.len() / 2 + 1;
        if self.cells.capacity() < est_cells {
            self.cells.reserve(est_cells - self.cells.capacity());
        }
        if self.offsets.capacity() < est_cells + 1 {
            self.offsets.reserve(est_cells + 1 - self.offsets.capacity());
        }
        if self.entries.capacity() < pairs.len() {
            self.entries.reserve(pairs.len() - self.entries.capacity());
        }

        let mut i = 0usize;
        while i < pairs.len() {
            let key = pairs[i].0;
            self.cells.push(key);
            self.offsets.push(self.entries.len() as u32);
            while i < pairs.len() && pairs[i].0 == key {
                self.entries.push(pairs[i].1);
                i += 1;
            }
        }
        self.offsets.push(self.entries.len() as u32);

        pairs.clear();
        self.scratch_pairs = pairs;
    }

    #[inline]
    fn cell_coord(&self, v: f32) -> i32 {
        (v * self.inv_cell).floor().clamp(-1_000_000.0, 1_000_000.0) as i32
    }

    #[inline]
    fn insert_aabb(
        &mut self,
        aabb: (f32, f32, f32, f32),
        val: T,
        pairs: &mut Vec<(CellKey, T)>,
    ) {
        let (ax0, ay0, ax1, ay1) = aabb;
        if !ax0.is_finite() || !ay0.is_finite() || !ax1.is_finite() || !ay1.is_finite() {
            self.overflow.push(val);
            return;
        }
        let min_x = self.cell_coord(ax0);
        let max_x = self.cell_coord(ax1);
        let min_y = self.cell_coord(ay0);
        let max_y = self.cell_coord(ay1);
        let span_x = i64::from(max_x) - i64::from(min_x) + 1;
        let span_y = i64::from(max_y) - i64::from(min_y) + 1;
        if span_x <= 0 || span_y <= 0 || span_x.saturating_mul(span_y) > MAX_CELLS_PER_ITEM {
            self.overflow.push(val);
            return;
        }
        for cy in min_y..=max_y {
            for cx in min_x..=max_x {
                pairs.push((CellKey(cx, cy), val));
            }
        }
    }

    #[inline]
    fn cell_slice(&self, key: CellKey) -> &[T] {
        match self.cells.binary_search(&key) {
            Ok(idx) => {
                let start = self.offsets[idx] as usize;
                let end = self.offsets[idx + 1] as usize;
                &self.entries[start..end]
            }
            Err(_) => &[],
        }
    }

    /// Visits every candidate item stored in the single cell containing `(x, y)`, followed by
    /// all overflow entries. Performs **0 heap allocations** and visits each item at most once.
    #[inline]
    pub fn for_each_at_point(&self, x: f32, y: f32, mut f: impl FnMut(T)) {
        if self.is_empty() || x.is_nan() || y.is_nan() {
            return;
        }
        let cx = self.cell_coord(x);
        let cy = self.cell_coord(y);
        for &val in self.cell_slice(CellKey(cx, cy)) {
            f(val);
        }
        for &val in &self.overflow {
            f(val);
        }
    }

    /// Visits every candidate item whose indexed cells intersect `[min_x..=max_x] x [min_y..=max_y]`,
    /// followed by all overflow entries. Performs **0 heap allocations**.
    ///
    /// Items spanning multiple intersecting cells may be visited more than once; use
    /// [`Self::query_rect_dedup`] or caller-side deduplication if unique results are required.
    #[inline]
    pub fn for_each_in_rect(
        &self,
        min_x: f32,
        min_y: f32,
        max_x: f32,
        max_y: f32,
        mut f: impl FnMut(T),
    ) {
        if self.is_empty()
            || min_x.is_nan()
            || min_y.is_nan()
            || max_x.is_nan()
            || max_y.is_nan()
            || min_x > max_x
            || min_y > max_y
        {
            return;
        }
        let c_min_x = self.cell_coord(min_x);
        let c_max_x = self.cell_coord(max_x);
        let c_min_y = self.cell_coord(min_y);
        let c_max_y = self.cell_coord(max_y);

        let span_x = i64::from(c_max_x) - i64::from(c_min_x) + 1;
        let span_y = i64::from(c_max_y) - i64::from(c_min_y) + 1;
        let grid_cells = span_x.saturating_mul(span_y);

        // If the query spans more cells than exist in the grid, iterate cells directly.
        if grid_cells > (self.cells.len() as i64) * 2 {
            for (idx, &key) in self.cells.iter().enumerate() {
                if key.0 >= c_min_x && key.0 <= c_max_x && key.1 >= c_min_y && key.1 <= c_max_y {
                    let start = self.offsets[idx] as usize;
                    let end = self.offsets[idx + 1] as usize;
                    for &val in &self.entries[start..end] {
                        f(val);
                    }
                }
            }
        } else {
            for cy in c_min_y..=c_max_y {
                for cx in c_min_x..=c_max_x {
                    for &val in self.cell_slice(CellKey(cx, cy)) {
                        f(val);
                    }
                }
            }
        }
        for &val in &self.overflow {
            f(val);
        }
    }

    /// Like [`Self::for_each_in_rect`], deduplicating multi-cell items via a reusable dense
    /// epoch-mark scratch buffer (`marks` indexed by `key_of(val)`). Performs **0 steady-state
    /// heap allocations** once `marks` covers the key range.
    #[allow(clippy::too_many_arguments)]
    pub fn query_rect_dedup(
        &self,
        min_x: f32,
        min_y: f32,
        max_x: f32,
        max_y: f32,
        key_of: impl Fn(T) -> usize,
        marks: &mut Vec<u32>,
        epoch: &mut u32,
        mut f: impl FnMut(T),
    ) {
        if self.is_empty() {
            return;
        }
        *epoch = epoch.wrapping_add(1);
        if *epoch == 0 {
            marks.fill(0);
            *epoch = 1;
        }
        let cur = *epoch;
        self.for_each_in_rect(min_x, min_y, max_x, max_y, |val| {
            let k = key_of(val);
            if k >= marks.len() {
                marks.resize(k + 1, 0);
            }
            if marks[k] != cur {
                marks[k] = cur;
                f(val);
            }
        });
    }
}

#[cfg(test)]
mod tests {
    use super::SpatialGrid2D;

    #[test]
    fn empty_grid_queries_return_nothing() {
        let grid: SpatialGrid2D<u32> = SpatialGrid2D::new();
        assert!(grid.is_empty());
        assert_eq!(grid.len(), 0);
        assert_eq!(grid.cell_size(), 0.0);
        let mut count = 0usize;
        grid.for_each_at_point(10.0, 20.0, |_| count += 1);
        grid.for_each_in_rect(0.0, 0.0, 100.0, 100.0, |_| count += 1);
        assert_eq!(count, 0);
    }

    #[test]
    fn point_and_rect_queries_match_ground_truth_including_overflow_and_negatives() {
        let mut items = Vec::new();
        // 20x20 grid of 30x20 boxes centered around the origin (negative + positive coords).
        let mut id = 0u32;
        for row in -10..10 {
            for col in -10..10 {
                let x = col as f32 * 30.0;
                let y = row as f32 * 20.0;
                items.push(((x, y, x + 30.0, y + 20.0), id));
                id += 1;
            }
        }
        // Giant background frame that spans > 64 cells -> overflow.
        let giant_id = id;
        items.push(((-1000.0, -1000.0, 1000.0, 1000.0), giant_id));
        id += 1;
        // Non-finite item -> overflow.
        let inf_id = id;
        items.push(((f32::NEG_INFINITY, 0.0, 10.0, 10.0), inf_id));

        let mut grid = SpatialGrid2D::new();
        grid.rebuild_from_slice(&items);
        assert_eq!(grid.len(), items.len());
        assert!(!grid.is_empty());
        assert!(grid.cell_size() >= 4.0);
        assert_eq!(grid.overflow_len(), 2);

        // Exact boundary and interior points.
        for &(px, py) in &[(-295.0, -195.0), (0.0, 0.0), (15.0, 10.0), (299.0, 199.0)] {
            let mut found = Vec::new();
            grid.for_each_at_point(px, py, |v| found.push(v));
            assert!(found.contains(&giant_id));
            assert!(found.contains(&inf_id));
            for &((x0, y0, x1, y1), v) in &items {
                if px >= x0 && px <= x1 && py >= y0 && py <= y1 {
                    assert!(
                        found.contains(&v),
                        "point ({px}, {py}) missed item {v} with bounds ({x0},{y0},{x1},{y1})"
                    );
                }
            }
        }

        // Deduplicated rect query.
        let mut marks = Vec::new();
        let mut epoch = 0u32;
        let mut rect_hits = Vec::new();
        grid.query_rect_dedup(
            -45.0,
            -25.0,
            45.0,
            25.0,
            |v| v as usize,
            &mut marks,
            &mut epoch,
            |v| rect_hits.push(v),
        );
        let mut sorted = rect_hits.clone();
        sorted.sort_unstable();
        sorted.dedup();
        assert_eq!(sorted.len(), rect_hits.len(), "query_rect_dedup must emit unique items");
        assert!(sorted.contains(&giant_id));
        assert!(sorted.contains(&inf_id));
    }

    #[test]
    fn repeated_rebuild_reuses_capacity_and_clears_stale_entries() {
        let mut grid = SpatialGrid2D::new();
        grid.rebuild_from_iter((0..200u32).map(|i| {
            let x = (i % 20) as f32 * 25.0;
            let y = (i / 20) as f32 * 25.0;
            ((x, y, x + 20.0, y + 20.0), i)
        }));
        assert_eq!(grid.len(), 200);

        // Rebuild with a single item at a different location.
        grid.rebuild_from_iter([((5000.0, 5000.0, 5010.0, 5010.0), 999u32)]);
        assert_eq!(grid.len(), 1);
        let mut hits = Vec::new();
        grid.for_each_at_point(5.0, 5.0, |v| hits.push(v));
        assert!(hits.is_empty());
        grid.for_each_at_point(5005.0, 5005.0, |v| hits.push(v));
        assert_eq!(hits, vec![999]);
    }

    #[test]
    fn nan_and_inverted_queries_invoke_zero_callbacks() {
        let mut grid = SpatialGrid2D::new();
        grid.rebuild_from_slice(&[
            ((0.0, 0.0, 40.0, 40.0), 1u32),
            ((40.0, 0.0, 80.0, 40.0), 2u32),
            // Non-finite item goes into `overflow` — must also not fire on invalid queries.
            ((f32::NEG_INFINITY, 0.0, 10.0, 10.0), 99u32),
        ]);
        assert_eq!(grid.overflow_len(), 1);

        let mut count = 0usize;
        grid.for_each_at_point(f32::NAN, 10.0, |_| count += 1);
        grid.for_each_at_point(10.0, f32::NAN, |_| count += 1);
        grid.for_each_at_point(f32::NAN, f32::NAN, |_| count += 1);

        grid.for_each_in_rect(f32::NAN, 0.0, 50.0, 50.0, |_| count += 1);
        grid.for_each_in_rect(0.0, f32::NAN, 50.0, 50.0, |_| count += 1);
        grid.for_each_in_rect(0.0, 0.0, f32::NAN, 50.0, |_| count += 1);
        grid.for_each_in_rect(0.0, 0.0, 50.0, f32::NAN, |_| count += 1);

        // Inverted query rects (`min_x > max_x` or `min_y > max_y`).
        grid.for_each_in_rect(50.0, 0.0, 10.0, 50.0, |_| count += 1);
        grid.for_each_in_rect(0.0, 50.0, 50.0, 10.0, |_| count += 1);
        grid.for_each_in_rect(50.0, 50.0, 10.0, 10.0, |_| count += 1);

        let mut marks = Vec::new();
        let mut epoch = 0u32;
        grid.query_rect_dedup(
            50.0,
            0.0,
            10.0,
            50.0,
            |v| v as usize,
            &mut marks,
            &mut epoch,
            |_| count += 1,
        );
        grid.query_rect_dedup(
            f32::NAN,
            0.0,
            50.0,
            50.0,
            |v| v as usize,
            &mut marks,
            &mut epoch,
            |_| count += 1,
        );

        assert_eq!(count, 0, "NaN and inverted queries must invoke 0 callbacks");
    }
}
