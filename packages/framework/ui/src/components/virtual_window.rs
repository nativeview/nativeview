//! Shared internal uniform-row virtual window helper for `TreeView` and `CodeEditor`, backed by
//! `nativeview_virtual_list::{LinearLayout, SizeModel, Px16, Px16Sum, ScrollAlign}`.

use nativeview_reactive::StoredValue;
use nativeview_virtual_list::{
    IndexCatalog, LinearLayout, PlacedItem, Px16, Px16Sum, ScrollAlign, SizeModel,
    ViewportGeometry, VirtualLayout,
};

/// Computed visible row slice and vertical spacer extents for a uniform-height virtualized list.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct UniformWindow {
    /// Inclusive first visible row index.
    pub start: usize,
    /// Exclusive last visible row index.
    pub end: usize,
    /// Leading spacer height in logical pixels.
    pub top_spacer_px: f32,
    /// Trailing spacer height in logical pixels.
    pub bottom_spacer_px: f32,
}

/// Reactive uniform-row virtual window handle shared by [`crate::TreeView`] and
/// [`crate::CodeEditor`].
#[derive(Clone, Copy)]
pub struct UniformVirtualWindow {
    sizes: StoredValue<SizeModel>,
    last_row_h: StoredValue<u32>,
    scratch: StoredValue<Vec<PlacedItem>>,
}

impl UniformVirtualWindow {
    /// Creates a new virtual window sized for `init_len` rows of height `init_row_h` px.
    pub fn new(init_len: usize, init_row_h: u32) -> Self {
        Self {
            sizes: StoredValue::new(SizeModel::new(init_len, Px16::from_px_u32(init_row_h.max(1)))),
            last_row_h: StoredValue::new(init_row_h.max(1)),
            scratch: StoredValue::new(Vec::with_capacity(48)),
        }
    }

    /// Synchronizes the backing [`SizeModel`] with `len` rows of height `row_h` px.
    pub fn sync(self, len: usize, row_h: u32) {
        let rh = row_h.max(1);
        let prev = self.last_row_h.get();
        self.sizes.with_mut(|s| {
            if prev != rh {
                *s = SizeModel::new(len, Px16::from_px_u32(rh));
                self.last_row_h.set(rh);
            } else {
                let cur = s.len();
                if len > cur {
                    s.append(len - cur);
                } else if len < cur {
                    s.truncate(len);
                }
            }
        });
    }

    /// Returns the total scrollable content height in logical pixels.
    #[inline]
    pub fn total_height(self) -> f64 {
        self.sizes.with(|s| LinearLayout::default().total_extent(s).to_f64())
    }

    /// Computes the visible `[start, end)` window and spacer heights for the current scroll state.
    pub fn compute(
        self,
        len: usize,
        row_h: u32,
        scroll_offset: f64,
        viewport_height: f64,
        overscan_rows: usize,
    ) -> UniformWindow {
        let rh = row_h.max(1);
        self.sync(len, rh);
        let vp = sanitize_extent(viewport_height);
        let ov_px = Px16::from_px_u32((overscan_rows.min(u32::MAX as usize) as u32).saturating_mul(rh));
        let geom = ViewportGeometry {
            scroll_offset_px16: Px16Sum::from_f64(scroll_offset),
            viewport_main_px16: Px16::from_f64(vp),
            viewport_cross_px16: Px16::ZERO,
            overscan_before_px16: ov_px,
            overscan_after_px16: ov_px,
        };
        let catalog = IndexCatalog::new(len);
        self.sizes.with(|s| {
            self.scratch.with_mut(|buf| {
                let win = LinearLayout::default().compute_visible(s, &catalog, &geom, buf);
                UniformWindow {
                    start: win.start_index,
                    end: win.end_index,
                    top_spacer_px: win.leading_spacer_px16.to_f32(),
                    bottom_spacer_px: win.trailing_spacer_px16.to_f32(),
                }
            })
        })
    }

    /// Computes the target scroll offset needed to bring `index` into view using `align`.
    pub fn scroll_to_index(
        self,
        len: usize,
        row_h: u32,
        cur_scroll: f64,
        viewport_height: f64,
        index: usize,
        align: ScrollAlign,
    ) -> f64 {
        self.sync(len, row_h);
        let vp = sanitize_extent(viewport_height);
        self.sizes.with(|s| {
            LinearLayout::default()
                .scroll_target_for_index(
                    index,
                    align,
                    s,
                    Px16::from_f64(vp),
                    Px16Sum::from_f64(cur_scroll),
                )
                .map_or(cur_scroll, Px16Sum::to_f64)
        })
    }
}

/// Returns the next non-zero monotonic sequence token (`0` wraps to `1`).
#[inline]
pub fn next_nonzero_seq(seq: u32) -> u32 {
    let next = seq.wrapping_add(1);
    if next == 0 { 1 } else { next }
}

/// Clamps non-finite or negative viewport extents to `0.0`.
#[inline]
pub fn sanitize_extent(v: f64) -> f64 {
    if v.is_finite() { v.max(0.0) } else { 0.0 }
}

/// Clamps scroll offset `y` into `[0.0, max(0.0, total - vp)]`.
#[inline]
pub fn clamp_scroll(y: f64, total: f64, vp: f64) -> f64 {
    if !y.is_finite() || y <= 0.0 {
        return 0.0;
    }
    let max_scroll = (total - vp).max(0.0);
    y.min(max_scroll)
}
