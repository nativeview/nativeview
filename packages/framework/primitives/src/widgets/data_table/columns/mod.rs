//! Headless column management engine ([`ColumnManager`]): drag-to-reorder (pointer + keyboard
//! `Alt+Arrow` with LTR/RTL awareness), manual visibility toggles, container-width priority
//! auto-hiding without overflow, and double-click column resize reset to natural/default width.

mod spec;

pub use spec::{
    ColumnReorderKeyAction, ColumnSpec, DEFAULT_AUTO_HIDE_HYSTERESIS_PX, DEFAULT_COLUMN_WIDTH_PX,
    DEFAULT_MAX_COLUMN_WIDTH_PX, DEFAULT_MIN_COLUMN_WIDTH_PX,
};

/// Headless column layout, ordering, visibility, responsive auto-hiding, and resize controller.
#[derive(Debug, Clone)]
pub struct ColumnManager {
    specs: Vec<ColumnSpec>,
    /// Visual ordering of column spec indices (pinned columns precede unpinned when normalized).
    order: Vec<usize>,
    /// Current widths indexed by spec index.
    widths: Vec<u32>,
    /// User-toggled hidden flags indexed by spec index.
    user_hidden: Vec<bool>,
    /// Container-width priority auto-hidden flags indexed by spec index.
    auto_hidden: Vec<bool>,
    /// Cached ordered list of currently visible spec indices (rebuilt in-place, zero steady allocs).
    visible_cache: Vec<usize>,
    /// Last container width evaluated for priority auto-hiding (`None` = unconstrained).
    container_width_px: Option<u32>,
    /// Hysteresis band (in logical pixels) preventing auto-hide oscillation on restore.
    auto_hide_hysteresis_px: u32,
    /// Reusable scratch buffer for priority ordering so resize updates allocate nothing.
    drop_scratch: Vec<(u8, usize, usize)>,
}

impl ColumnManager {
    /// Constructs a [`ColumnManager`] from `specs`, normalizing width bounds and caching visible
    /// column order.
    pub fn new(mut specs: Vec<ColumnSpec>) -> Self {
        for spec in &mut specs {
            spec.normalize();
        }
        let n = specs.len();
        let mut order: Vec<usize> = Vec::with_capacity(n);
        for (i, spec) in specs.iter().enumerate() {
            if spec.pinned {
                order.push(i);
            }
        }
        for (i, spec) in specs.iter().enumerate() {
            if !spec.pinned {
                order.push(i);
            }
        }
        let widths: Vec<u32> = specs.iter().map(|s| s.default_width_px).collect();
        let mut mgr = Self {
            specs,
            order,
            widths,
            user_hidden: vec![false; n],
            auto_hidden: vec![false; n],
            visible_cache: Vec::with_capacity(n),
            container_width_px: None,
            auto_hide_hysteresis_px: DEFAULT_AUTO_HIDE_HYSTERESIS_PX,
            drop_scratch: Vec::with_capacity(n),
        };
        mgr.rebuild_visible_cache();
        mgr
    }

    /// Configures hysteresis width (px) applied when restoring auto-hidden columns.
    #[inline]
    pub const fn with_auto_hide_hysteresis(mut self, hysteresis_px: u32) -> Self {
        self.auto_hide_hysteresis_px = hysteresis_px;
        self
    }

    /// All column specifications in their original declaration order.
    #[inline]
    pub fn specs(&self) -> &[ColumnSpec] {
        &self.specs
    }

    /// Number of declared columns.
    #[inline]
    pub fn len(&self) -> usize {
        self.specs.len()
    }

    /// Returns `true` when zero columns are declared.
    #[inline]
    pub fn is_empty(&self) -> bool {
        self.specs.is_empty()
    }

    /// Ordered spec indices of all columns (including hidden ones).
    #[inline]
    pub fn order(&self) -> &[usize] {
        &self.order
    }

    /// Ordered spec indices of currently visible columns (excluding user-hidden and auto-hidden).
    /// Zero allocations.
    #[inline]
    pub fn visible_spec_indices(&self) -> &[usize] {
        &self.visible_cache
    }

    /// Number of currently visible columns.
    #[inline]
    pub fn visible_count(&self) -> usize {
        self.visible_cache.len()
    }

    /// Number of currently visible pinned leading columns.
    #[inline]
    pub fn visible_pinned_count(&self) -> usize {
        self.visible_cache
            .iter()
            .take_while(|&&idx| self.specs[idx].pinned)
            .count()
    }

    /// Looks up a column's spec index by `col_id`. Zero allocations.
    #[inline]
    pub fn spec_index(&self, col_id: &str) -> Option<usize> {
        self.specs.iter().position(|s| s.id == col_id)
    }

    /// Returns the column specification for `spec_idx`.
    #[inline]
    pub fn spec(&self, spec_idx: usize) -> Option<&ColumnSpec> {
        self.specs.get(spec_idx)
    }

    /// Current width in logical pixels of column `spec_idx`.
    #[inline]
    pub fn width_of(&self, spec_idx: usize) -> u32 {
        self.widths.get(spec_idx).copied().unwrap_or(0)
    }

    /// Current width in logical pixels of column `col_id`.
    #[inline]
    pub fn width_by_id(&self, col_id: &str) -> Option<u32> {
        self.spec_index(col_id).map(|i| self.widths[i])
    }

    /// Total width in logical pixels of all currently visible columns.
    #[inline]
    pub fn visible_total_width_px(&self) -> u64 {
        self.visible_cache
            .iter()
            .map(|&idx| u64::from(self.widths[idx]))
            .sum()
    }

    /// Returns `true` when column `spec_idx` is manually hidden by the user.
    #[inline]
    pub fn is_user_hidden(&self, spec_idx: usize) -> bool {
        self.user_hidden.get(spec_idx).copied().unwrap_or(false)
    }

    /// Returns `true` when column `spec_idx` is currently hidden by container-width priority
    /// auto-hiding.
    #[inline]
    pub fn is_auto_hidden(&self, spec_idx: usize) -> bool {
        self.auto_hidden.get(spec_idx).copied().unwrap_or(false)
    }

    /// Number of columns currently hidden by responsive container-width priority auto-hiding.
    #[inline]
    pub fn auto_hidden_count(&self) -> usize {
        self.auto_hidden.iter().filter(|&&h| h).count()
    }

    /// Returns `true` when column `spec_idx` is effectively visible.
    #[inline]
    pub fn is_visible(&self, spec_idx: usize) -> bool {
        spec_idx < self.specs.len() && !self.user_hidden[spec_idx] && !self.auto_hidden[spec_idx]
    }

    /// Sets manual visibility for `col_id` (respects `hideable` and always keeps at least one
    /// visible column when hiding). Returns `true` if visibility changed.
    pub fn set_visible(&mut self, col_id: &str, visible: bool) -> bool {
        let Some(idx) = self.spec_index(col_id) else {
            return false;
        };
        self.set_visible_by_index(idx, visible)
    }

    /// Sets manual visibility for column `spec_idx`. Returns `true` if visibility changed.
    pub fn set_visible_by_index(&mut self, spec_idx: usize, visible: bool) -> bool {
        let Some(spec) = self.specs.get(spec_idx) else {
            return false;
        };
        if !visible {
            if !spec.hideable {
                return false;
            }
            let remaining_user_visible = self.user_hidden.iter().filter(|&&h| !h).count();
            if remaining_user_visible <= 1 {
                return false;
            }
        }
        let target_hidden = !visible;
        if self.user_hidden[spec_idx] == target_hidden {
            return false;
        }
        self.user_hidden[spec_idx] = target_hidden;
        if let Some(cw) = self.container_width_px {
            let _ = self.recompute_auto_hiding(cw, false);
        } else {
            self.auto_hidden[spec_idx] = false;
        }
        self.rebuild_visible_cache();
        true
    }

    /// Toggles manual visibility of `col_id`. Returns `true` if visibility changed.
    pub fn toggle_visible(&mut self, col_id: &str) -> bool {
        let Some(idx) = self.spec_index(col_id) else {
            return false;
        };
        let currently_user_hidden = self.user_hidden[idx];
        self.set_visible_by_index(idx, currently_user_hidden)
    }

    /// Clears all manual hidden flags (re-evaluating responsive auto-hiding if active).
    pub fn show_all(&mut self) -> bool {
        let mut changed = false;
        for h in &mut self.user_hidden {
            if *h {
                *h = false;
                changed = true;
            }
        }
        if changed {
            if let Some(cw) = self.container_width_px {
                let _ = self.recompute_auto_hiding(cw, false);
            }
            self.rebuild_visible_cache();
        }
        changed
    }

    /// Resizes column `spec_idx` to `width_px`, clamped to `[min_width_px, max_width_px]`.
    /// Zero allocations.
    pub fn resize_column(&mut self, spec_idx: usize, width_px: u32) -> bool {
        let Some(spec) = self.specs.get(spec_idx) else {
            return false;
        };
        if !spec.resizable {
            return false;
        }
        let clamped = width_px.clamp(spec.min_width_px, spec.max_width_px);
        if self.widths[spec_idx] == clamped {
            return false;
        }
        self.widths[spec_idx] = clamped;
        if let Some(cw) = self.container_width_px {
            self.recompute_auto_hiding(cw, false);
        }
        true
    }

    /// Resizes column `spec_idx` by pointer drag delta `delta_x_px` relative to `start_width_px`,
    /// inverting delta in RTL so dragging the trailing edge outward always widens the column.
    /// Zero allocations.
    pub fn resize_by_delta(
        &mut self,
        spec_idx: usize,
        start_width_px: u32,
        delta_x_px: f32,
        is_rtl: bool,
    ) -> bool {
        if !delta_x_px.is_finite() {
            return false;
        }
        let signed = if is_rtl { -delta_x_px } else { delta_x_px };
        let next = (start_width_px as f32 + signed)
            .round()
            .clamp(1.0, u32::MAX as f32) as u32;
        self.resize_column(spec_idx, next)
    }

    /// Resets column `spec_idx` to its natural [`ColumnSpec::default_width_px`] (used on resize
    /// separator double-click or keyboard reset). Zero allocations.
    pub fn reset_column_width(&mut self, spec_idx: usize) -> bool {
        let Some(spec) = self.specs.get(spec_idx) else {
            return false;
        };
        if !spec.resizable {
            return false;
        }
        let def = spec.default_width_px;
        self.resize_column(spec_idx, def)
    }

    /// Resets column `col_id` to its natural [`ColumnSpec::default_width_px`].
    pub fn reset_column_width_by_id(&mut self, col_id: &str) -> bool {
        self.spec_index(col_id)
            .is_some_and(|idx| self.reset_column_width(idx))
    }

    /// Reorders a visible column from `from_visible_idx` to `to_visible_idx` (respecting
    /// `reorderable` and keeping pinned and unpinned bands separated). Zero allocations.
    pub fn move_visible_column(&mut self, from_visible_idx: usize, to_visible_idx: usize) -> bool {
        if from_visible_idx == to_visible_idx
            || from_visible_idx >= self.visible_cache.len()
            || to_visible_idx >= self.visible_cache.len()
        {
            return false;
        }
        let from_spec = self.visible_cache[from_visible_idx];
        let to_spec = self.visible_cache[to_visible_idx];
        if !self.specs[from_spec].reorderable || !self.specs[to_spec].reorderable {
            return false;
        }
        if self.specs[from_spec].pinned != self.specs[to_spec].pinned {
            return false;
        }
        let Some(from_ord) = self.order.iter().position(|&s| s == from_spec) else {
            return false;
        };
        let Some(to_ord) = self.order.iter().position(|&s| s == to_spec) else {
            return false;
        };
        let item = self.order.remove(from_ord);
        self.order.insert(to_ord, item);
        self.rebuild_visible_cache();
        true
    }

    /// Computes the target visible column slot for a header pointer drag starting at
    /// `from_visible_idx` with horizontal displacement `delta_x_px` (mirroring in RTL).
    /// Zero allocations.
    pub fn target_visible_slot_for_drag(
        &self,
        from_visible_idx: usize,
        delta_x_px: f32,
        is_rtl: bool,
    ) -> Option<usize> {
        if from_visible_idx >= self.visible_cache.len() || !delta_x_px.is_finite() {
            return None;
        }
        let from_spec = self.visible_cache[from_visible_idx];
        if !self.specs[from_spec].reorderable {
            return None;
        }
        let logical_delta = if is_rtl { -delta_x_px } else { delta_x_px };
        let pinned_band = self.specs[from_spec].pinned;

        let mut cur_center = 0.0f32;
        let mut start_x = 0.0f32;
        for (vis_idx, &spec_idx) in self.visible_cache.iter().enumerate() {
            let w = self.widths[spec_idx] as f32;
            if vis_idx == from_visible_idx {
                cur_center = start_x + w * 0.5 + logical_delta;
                break;
            }
            start_x += w;
        }

        let mut x = 0.0f32;
        let mut best_slot = from_visible_idx;
        let mut best_dist = f32::INFINITY;
        for (vis_idx, &spec_idx) in self.visible_cache.iter().enumerate() {
            let w = self.widths[spec_idx] as f32;
            if self.specs[spec_idx].reorderable && self.specs[spec_idx].pinned == pinned_band {
                let mid = x + w * 0.5;
                let dist = (cur_center - mid).abs();
                if dist < best_dist {
                    best_dist = dist;
                    best_slot = vis_idx;
                }
            }
            x += w;
        }
        Some(best_slot)
    }

    /// Handles keyboard column reordering (`Alt+ArrowLeft` / `Alt+ArrowRight`) with RTL visual
    /// direction awareness. Zero allocations.
    pub fn handle_reorder_key(
        &mut self,
        visible_idx: usize,
        key: &str,
        alt: bool,
        is_rtl: bool,
    ) -> Option<ColumnReorderKeyAction> {
        if !alt || visible_idx >= self.visible_cache.len() {
            return None;
        }
        let delta: isize = match key {
            "ArrowLeft" => {
                if is_rtl {
                    1
                } else {
                    -1
                }
            }
            "ArrowRight" => {
                if is_rtl {
                    -1
                } else {
                    1
                }
            }
            _ => return None,
        };
        let target = visible_idx.checked_add_signed(delta)?;
        if target >= self.visible_cache.len() {
            return None;
        }
        let spec_index = self.visible_cache[visible_idx];
        if self.move_visible_column(visible_idx, target) {
            Some(ColumnReorderKeyAction {
                from_visible_idx: visible_idx,
                to_visible_idx: target,
                spec_index,
            })
        } else {
            None
        }
    }

    /// Updates the available container width in logical pixels for responsive priority auto-hiding.
    ///
    /// Pass `Some(width_px)` to drop lower-priority (higher `priority` number) hideable columns
    /// until visible width fits `width_px` without overflow (always preserving at least one column),
    /// or `None` to disable responsive auto-hiding. Returns `true` if effective visibility changed.
    /// Strictly **zero allocations** in steady state.
    pub fn update_container_width(&mut self, container_width_px: Option<u32>) -> bool {
        if self.container_width_px == container_width_px {
            return false;
        }
        self.container_width_px = container_width_px;
        match container_width_px {
            Some(cw) => self.recompute_auto_hiding(cw, true),
            None => {
                let mut changed = false;
                for flag in &mut self.auto_hidden {
                    if *flag {
                        *flag = false;
                        changed = true;
                    }
                }
                if changed {
                    self.rebuild_visible_cache();
                }
                changed
            }
        }
    }

    fn recompute_auto_hiding(&mut self, container_width_px: u32, use_hysteresis: bool) -> bool {
        let mut changed = false;
        let limit = u64::from(container_width_px);
        let hyst = if use_hysteresis {
            u64::from(self.auto_hide_hysteresis_px)
        } else {
            0
        };
        let mut used_w: u64 = 0;
        let mut kept_count: usize = 0;

        self.drop_scratch.clear();
        for (ord_pos, &spec_idx) in self.order.iter().enumerate() {
            if self.user_hidden[spec_idx] {
                if self.auto_hidden[spec_idx] {
                    self.auto_hidden[spec_idx] = false;
                    changed = true;
                }
                continue;
            }
            let spec = &self.specs[spec_idx];
            if !spec.hideable || spec.pinned {
                used_w = used_w.saturating_add(u64::from(self.widths[spec_idx]));
                kept_count += 1;
                if self.auto_hidden[spec_idx] {
                    self.auto_hidden[spec_idx] = false;
                    changed = true;
                }
            } else {
                self.drop_scratch.push((spec.priority, ord_pos, spec_idx));
            }
        }

        self.drop_scratch
            .sort_unstable_by(|a, b| a.0.cmp(&b.0).then_with(|| a.1.cmp(&b.1)));
        for i in 0..self.drop_scratch.len() {
            let (_, _, spec_idx) = self.drop_scratch[i];
            let w = u64::from(self.widths[spec_idx]);
            let threshold = if self.auto_hidden[spec_idx] {
                limit.saturating_sub(hyst)
            } else {
                limit
            };
            let should_keep = kept_count == 0 || used_w.saturating_add(w) <= threshold;
            if should_keep {
                used_w = used_w.saturating_add(w);
                kept_count += 1;
            }
            if self.auto_hidden[spec_idx] != !should_keep {
                self.auto_hidden[spec_idx] = !should_keep;
                changed = true;
            }
        }
        if changed {
            self.rebuild_visible_cache();
        }
        changed
    }

    #[inline]
    fn rebuild_visible_cache(&mut self) {
        self.visible_cache.clear();
        for &spec_idx in &self.order {
            if !self.user_hidden[spec_idx] && !self.auto_hidden[spec_idx] {
                self.visible_cache.push(spec_idx);
            }
        }
    }
}
